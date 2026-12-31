//! Application state: the schedule and what is being previewed and shown.

mod files;
mod history;
mod place;
mod preferences;
pub mod schedule_file;

pub use history::{Done, shortened};
pub use preferences::{Preferences, Recent, SlideView, WindowSize};

use crate::{
    backgrounds::CLIPS,
    db::{
        Database,
        bibles::{Bible, Reference, Verse, book_name, title_of},
        songs::{Section, Song},
    },
    media::{
        Media, MediaKind,
        adjust::Adjust,
        player::Player,
        proxy::{self, Wanted},
        tone::{self, Brightness, Tone},
    },
    object::Content,
    slide::{Ratio, Slide, Theme, playing, playing_tone},
    text::model::{Align, Document},
};
use anyhow::{Context as _, Result};
use gpui_kit::{App, AppContext as _, Context, Entity, EntityId, Task};
use history::{History, Shift, step_name};
use place::Place;
use schedule_file::Places;
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

/// Longer sections are split so the text stays readable from the back row.
const LINES_PER_SLIDE: usize = 6;

/// How long a song is on the screen before the usage report counts it, so
/// that passing over songs on the way to another one leaves no trace.
const COUNTED_AFTER: Duration = Duration::from_secs(10);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Song,
    Scripture,
    Media,
    Presentation,
}

/// An entry in the schedule. It carries its own copy of the content, so
/// editing it never changes the library.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Item {
    pub title: String,
    pub kind: Kind,
    pub slides: Vec<Slide>,
    pub theme: Theme,
    /// Library song this came from, for usage reporting.
    pub song: Option<i64>,
    #[serde(default)]
    pub ccli: String,
}

impl Item {
    pub fn from_song(song: &Song, theme: &Theme) -> Self {
        // A bare number means nothing to a congregation, unlike "KJ 2".
        let number = Some(&song.number).filter(|number| number.contains(char::is_alphabetic));
        let credits = number.into_iter().chain([&song.author, &song.copyright]);
        let credits: Vec<&str> =
            credits.map(String::as_str).filter(|credit| !credit.is_empty()).collect();
        let caption = credits.join("  ·  ");
        let mut slides = Vec::new();
        for section in &song.sections {
            let lines = &section.document.paragraphs;
            // Even parts, so no slide is left with a single stray line.
            let parts = lines.len().div_ceil(LINES_PER_SLIDE).max(1);
            let chunks = lines.chunks(lines.len().div_ceil(parts).max(1));
            let count = chunks.len();
            for (index, paragraphs) in chunks.enumerate() {
                let label = match count {
                    1 => section.label.clone(),
                    _ => format!("{} ({}/{count})", section.label, index + 1),
                };
                slides.push(Slide {
                    label,
                    document: Document { paragraphs: paragraphs.to_vec() },
                    ..Slide::default()
                });
            }
        }
        if let Some(first) = slides.first_mut() {
            first.caption = caption;
        }
        Self {
            title: song.title.clone(),
            kind: Kind::Song,
            slides,
            theme: theme.clone(),
            song: song.id,
            ccli: song.ccli.clone(),
        }
    }

    /// One slide per verse, with each translation under the previous one.
    /// One slide for each verse. Every translation has the same passages, which
    /// need not follow each other; the first translation has to know them all.
    pub fn from_scripture(texts: &[(Bible, Vec<Vec<Verse>>)], theme: &Theme) -> Option<Self> {
        let (primary, passages) = texts.first()?;
        let versions: Vec<&str> =
            texts.iter().map(|(bible, _)| bible.abbreviation.as_str()).collect();
        let versions = versions.join(" / ");
        let span = |verses: &Vec<Verse>| {
            let (first, last) = (verses.first()?, verses.last()?);
            let verses = Some((first.verse, last.verse));
            Some(Reference { book: first.book, chapter: first.chapter, verses })
        };
        let spans: Vec<Reference> = passages.iter().map(span).collect::<Option<_>>()?;
        let one_book = spans.iter().all(|span| span.book == spans[0].book);
        let slide = |passage: usize, verse: &Verse| {
            let texts: Vec<&str> = texts
                .iter()
                .filter_map(|(_, passages)| {
                    passages.get(passage)?.iter().find(|other| other.verse == verse.verse)
                })
                .map(|verse| verse.text.as_str())
                .collect();
            let mut document = Document::from_plain(&texts.join("\n\n"));
            let count = document.paragraphs.len();
            document.update_paragraphs(0..count, |style| style.align = Align::Left);
            let number = format!("{}:{}", verse.chapter, verse.verse);
            let place = format!("{} {number}", book_name(verse.book, &primary.language));
            Slide {
                caption: format!("{place}  ({versions})"),
                label: if one_book { number } else { place },
                document,
                ..Slide::default()
            }
        };
        let slides: Vec<Slide> = passages
            .iter()
            .enumerate()
            .flat_map(|(passage, verses)| verses.iter().map(move |verse| (passage, verse)))
            .map(|(passage, verse)| slide(passage, verse))
            .collect();
        if slides.is_empty() {
            return None;
        }
        Some(Self {
            title: format!("{} ({versions})", title_of(&spans, &primary.language)),
            kind: Kind::Scripture,
            slides,
            theme: theme.clone(),
            song: None,
            ccli: String::new(),
        })
    }

    /// A presentation written or changed in OpenShow.
    pub fn from_deck(title: &str, slides: Vec<Slide>, theme: &Theme) -> Self {
        let (title, theme) = (title.to_owned(), theme.clone());
        Self { title, kind: Kind::Presentation, slides, theme, song: None, ccli: String::new() }
    }

    pub fn countdown(seconds: u32, theme: &Theme) -> Self {
        let slide = Slide::countdown(seconds);
        Self {
            title: format!("Countdown {}", slide.document.to_plain()),
            kind: Kind::Media,
            slides: vec![slide],
            theme: theme.clone(),
            song: None,
            ccli: String::new(),
        }
    }

    /// This entry with what comes back from the editor.
    pub fn edited(&self, song: &Song, slides: &[Slide], theme: &Theme) -> Self {
        if self.kind == Kind::Presentation {
            return Self::from_deck(&song.title, slides.to_vec(), theme);
        }
        let mut item = Self::from_song(song, theme);
        // The credits of a song that is not in the library are only here, so
        // the editor could not show them.
        if self.song.is_none()
            && let (Some(first), Some(old)) = (item.slides.first_mut(), self.slides.first())
            && first.caption.is_empty()
        {
            first.caption = old.caption.clone();
        }
        item
    }

    /// Gives this another look.
    pub fn set_theme(&mut self, theme: Theme) {
        let old = std::mem::replace(&mut self.theme, theme).family;
        if old != self.theme.family {
            self.slides.iter_mut().for_each(|slide| slide.forget_font(&old));
        }
    }

    pub fn has_own_colors(&self) -> bool {
        self.slides.iter().any(Slide::has_own_colors)
    }

    pub fn use_theme_colors(&mut self) {
        self.slides.iter_mut().for_each(Slide::use_theme_colors);
    }

    /// Pictures and imported slides bring a look that no theme replaces.
    pub fn has_own_look(&self) -> bool {
        self.slides.iter().any(|slide| slide.media.is_some())
    }

    /// Whether the editor can open it; pictures and videos have no words.
    pub fn editable(&self) -> bool {
        matches!(self.kind, Kind::Song | Kind::Presentation)
    }

    /// The parts of a song for the editor, or `None` for anything else.
    /// Slides split from one part are joined again.
    pub fn sections(&self) -> Option<Vec<Section>> {
        if self.kind != Kind::Song {
            return None;
        }
        let mut sections: Vec<Section> = Vec::new();
        for slide in &self.slides {
            let part = slide.label.rsplit_once(" (").and_then(|(name, part)| {
                let (index, count) = part.strip_suffix(')')?.split_once('/')?;
                count.parse::<usize>().ok()?;
                Some((name, index.parse::<usize>().ok()?))
            });
            match (part, sections.last_mut()) {
                (Some((name, index)), Some(last)) if index > 1 && last.label == name => {
                    last.document.paragraphs.extend(slide.document.paragraphs.iter().cloned());
                }
                _ => sections.push(Section {
                    label: part.map_or(slide.label.as_str(), |(name, _)| name).to_owned(),
                    document: slide.document.clone(),
                }),
            }
        }
        Some(sections)
    }

    /// One slide per picture, video or sound.
    pub fn from_media(title: String, kind: Kind, media: Vec<Media>) -> Self {
        let count = media.len();
        let slides = media
            .into_iter()
            .enumerate()
            .map(|(index, media)| Slide {
                label: if count == 1 { title.clone() } else { format!("Slide {}", index + 1) },
                media: Some(media),
                ..Slide::default()
            })
            .collect();
        // Black bars, not a coloured gradient, around odd shapes.
        let theme = Theme { name: String::new(), background: (0, 0), ..Theme::default() };
        Self { title, kind, slides, theme, song: None, ccli: String::new() }
    }

    /// Finds the slide for a shortcut such as `v2`, `c` or `b1`.
    pub fn section(&self, letter: char, number: usize) -> Option<usize> {
        let name = match letter {
            'v' => "verse",
            'c' => "chorus",
            'b' => "bridge",
            _ => return None,
        };
        let matching = |wanted: &str| {
            self.slides.iter().position(|slide| {
                let label = slide.label.to_lowercase();
                let label = label.split(" (").next().unwrap_or_default();
                label == wanted
            })
        };
        matching(&format!("{name} {number}"))
            .or_else(|| (number == 1).then(|| matching(name)).flatten())
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Cue {
    pub item: Item,
    pub slide: usize,
}

impl Cue {
    pub fn current(&self) -> Option<&Slide> {
        self.item.slides.get(self.slide)
    }

    fn step(&mut self, forward: bool) -> bool {
        let next = if forward { Some(self.slide + 1) } else { self.slide.checked_sub(1) };
        match next {
            Some(slide) if slide < self.item.slides.len() => {
                self.slide = slide;
                true
            }
            _ => false,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Screen {
    #[default]
    Show,
    /// Background without text.
    Clear,
    Black,
    Logo,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    Off,
    #[default]
    Audience,
    /// Large plain text, the next slide and a clock for those on stage.
    Stage,
}

/// What one display is used for.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ScreenSetup {
    /// Unless it was chosen, it depends on the other displays.
    pub role: Option<Role>,
    /// Name of a theme that replaces the item's own on this screen.
    pub theme: Option<String>,
    /// Unless it was chosen, the one that suits the display.
    pub ratio: Option<Ratio>,
    pub brightness: Brightness,
}

impl ScreenSetup {
    /// What a display that shows something at all is used for.
    pub fn role(&self) -> Role {
        self.role.unwrap_or_default()
    }

    /// Chooses the ratio for a display that has the ratio `own` by itself.
    /// With that one it goes on to follow the display.
    pub fn set_ratio(&mut self, ratio: Ratio, own: Ratio) {
        self.ratio = Some(ratio).filter(|ratio| *ratio != own);
    }
}

/// A countdown that is running on the live screen.
struct Clock {
    slide: (String, usize),
    ends: Instant,
    /// Redraws the screens as the seconds change.
    _tick: Task<()>,
}

/// How long the live song has been on the screen.
#[derive(Default)]
struct Airing {
    since: Option<Instant>,
    counted: bool,
    /// Looks again once the song has been there for long enough.
    timer: Option<Task<()>>,
}

pub struct AppState {
    pub db: Database,
    pub schedule: Vec<Item>,
    /// In Studio mode the entry in Preview, in Live mode the one on the screen.
    selected: Place,
    /// What is prepared. In Live mode only things from the library are.
    pub preview: Option<Cue>,
    pub live: Option<Cue>,
    live_at: Place,
    /// Whether the arrow keys move the live slides rather than the preview.
    /// Only Studio mode has a choice.
    pub on_live: bool,
    pub prefs: Preferences,
    pub screen: Screen,
    pub themes: Vec<Theme>,
    pub theme: usize,
    history: History,
    /// Text running along the bottom of the live screen.
    pub message: Option<String>,
    /// A child's number shown in the corner to call their parents.
    pub nursery: Option<String>,
    /// Only for those on stage.
    pub stage_message: Option<String>,
    /// Play whatever video or sound is live, one per distinct file: screens
    /// with their own theme may need a different background.
    pub players: Vec<Entity<Player>>,
    /// Setup per display, by the display's stable identifier.
    pub screens: BTreeMap<String, ScreenSetup>,
    /// Proportions of the screen the audience sees, for the operator's views.
    pub ratio: Ratio,
    pub logo: Option<PathBuf>,
    pub places: Places,
    /// Pixels of every open window the audience sees.
    outputs: HashMap<EntityId, (u32, u32)>,
    settling: Option<Task<()>>,
    clock: Option<Clock>,
    airing: Airing,
}

impl AppState {
    /// Starts, keeps or stops whatever moves on the live slide. Going through a
    /// song over the same moving background must not restart it.
    pub fn sync_live(&mut self, cx: &mut Context<Self>) {
        self.watch_song(cx);
        let audience = self.screens.values().filter(|setup| setup.role() == Role::Audience);
        let mut wanted: Vec<(Media, bool, Vec<Tone>)> = Vec::new();
        if let (Screen::Show | Screen::Clear, Some(cue)) = (self.screen, &self.live) {
            let looks = audience
                .clone()
                .map(|setup| (self.theme_on(setup, &cue.item), setup.brightness))
                // For the operator, and screens nothing was chosen for.
                .chain([(cue.item.theme.clone(), Brightness::default())]);
            for (theme, brightness) in looks {
                let tone = playing_tone(cue.current(), &theme, brightness);
                let Some((media, looping)) = playing(cue.current(), &theme) else { continue };
                match wanted.iter_mut().find(|it| it.0 == media && it.1 == looping) {
                    Some((_, _, tones)) if tones.contains(&tone) => {}
                    Some((_, _, tones)) => tones.push(tone),
                    None => wanted.push((media, looping, vec![tone])),
                }
            }
        }
        let levels: Vec<Brightness> = audience.map(|setup| setup.brightness).collect();
        tone::forget_except(&levels, cx);
        // An adjustment that is changed does not start a video again, unless
        // it plays a copy that has the last one in it.
        for (media, looping, _) in &wanted {
            if self.player(media, *looping, cx).is_some() {
                continue;
            }
            let other = self.players.iter().find(|player| {
                let player = player.read(cx);
                let free = !wanted.iter().any(|it| it.0 == player.media && it.1 == player.looping);
                free && !player.baked && player.looping == *looping && player.media.plays_like(media)
            });
            if let Some(player) = other {
                player.update(cx, |player, _| player.media.adjust = media.adjust);
            }
        }
        self.players.retain(|player| {
            let player = player.read(cx);
            wanted.iter().any(|(media, looping, _)| {
                *media == player.media && *looping == player.looping
            })
        });
        for (media, looping, tones) in wanted {
            if let Some(player) = self.player(&media, looping, cx).cloned() {
                player.update(cx, |player, cx| player.set_tones(tones, cx));
            } else {
                let player = cx.new(|cx| Player::new(media, looping, tones, cx));
                // Shows a later playback error and the pause state.
                let mut shown = (false, false);
                cx.observe(&player, move |this, player, cx| {
                    let player = player.read(cx);
                    let next = (player.error.is_some(), player.paused());
                    if next != shown {
                        shown = next;
                        // Copies are made while nothing plays.
                        this.prepare_copies(cx);
                        cx.notify();
                    }
                })
                .detach();
                self.players.push(player);
            }
        }
        self.prepare_copies(cx);

        let counting = self.live.as_ref().and_then(|cue| {
            Some(((cue.item.title.clone(), cue.slide), cue.current()?.countdown?))
        });
        let running = self.clock.as_ref().map(|clock| &clock.slide);
        if running != counting.as_ref().map(|(slide, _)| slide) {
            self.clock = counting.map(|(slide, seconds)| {
                let tick = cx.spawn(async move |this, cx| {
                    let mut last = None;
                    loop {
                        cx.background_executor().timer(Duration::from_millis(100)).await;
                        let alive = this.update(cx, |this, cx| {
                            let now = this.clock_seconds();
                            if now != last {
                                last = now;
                                cx.notify();
                            }
                        });
                        if alive.is_err() {
                            break;
                        }
                    }
                });
                let ends = Instant::now() + Duration::from_secs(seconds.into());
                Clock { slide, ends, _tick: tick }
            });
        }
    }

    /// Has copies made of everything that is adjusted. What is on the screen
    /// comes first, but nothing may disturb a video playing there.
    fn prepare_copies(&self, cx: &mut Context<Self>) {
        let mut wanted = Vec::new();
        let mut shown = HashSet::new();
        self.adjusted(|media| {
            shown.extend(media.still().map(|still| (still, media.adjust)));
            wanted.extend(Wanted::of(media).filter(|it| !wanted.contains(it)));
        });
        let video = self.players.iter().any(|player| {
            let player = player.read(cx);
            player.media.kind == MediaKind::Video && !player.paused()
        });
        let hold = video && !self.outputs.is_empty();
        tone::forget_adjusted(&shown, cx);
        proxy::want(wanted, hold, cx);
    }

    /// Visits every picture and video that is adjusted, live ones first.
    fn adjusted(&self, mut visit: impl FnMut(&Media)) {
        let mut visit = |media: &Media| {
            if !media.adjust.is_plain() {
                visit(media);
            }
        };
        let cues = self.live.iter().chain(&self.preview).map(|cue| &cue.item);
        for item in cues.chain(&self.schedule) {
            item.theme.media.iter().for_each(&mut visit);
            for slide in &item.slides {
                slide.media.iter().for_each(&mut visit);
                for object in &slide.objects {
                    if let Content::Picture { path, adjust } = &object.content {
                        let media = Media::new(path.clone(), MediaKind::Image);
                        visit(&Media { adjust: *adjust, ..media });
                    }
                }
            }
        }
        self.themes.iter().filter_map(|theme| theme.media.as_ref()).for_each(visit);
    }

    /// Takes note of how large an audience's window is, or that it is gone.
    pub fn set_output(
        &mut self,
        window: EntityId,
        size: Option<(u32, u32)>,
        cx: &mut Context<Self>,
    ) {
        match size {
            Some(size) => drop(self.outputs.insert(window, size)),
            None => drop(self.outputs.remove(&window)),
        }
        self.prepare_copies(cx);
        // It may change a few times until the window fills the screen.
        self.settling = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_secs(2)).await;
            let _ = this.update(cx, |this, cx| this.follow_size(cx));
        }));
    }

    fn follow_size(&mut self, cx: &mut Context<Self>) {
        let sizes = self.outputs.values().copied();
        let largest = sizes.reduce(|a, b| (a.0.max(b.0), a.1.max(b.1)));
        // Remembered, so copies can be made before the output is turned on.
        if let Some(largest) = largest.filter(|largest| self.prefs.screen != Some(*largest)) {
            if let Err(error) = self.remember(|prefs| prefs.screen = Some(largest)) {
                eprintln!("the size of the screen is not remembered: {error:#}");
            }
            proxy::set_screen(largest, cx);
        }
    }

    /// Adjusts a picture or video wherever the schedule shows it for itself.
    fn adjust_entries(&mut self, path: &Path, adjust: Adjust) {
        let shows = |item: &Item| {
            item.kind == Kind::Media
                && item.slides.iter().flat_map(|slide| &slide.media).any(|media| media.path == path)
        };
        let entries: Vec<usize> =
            (0..self.schedule.len()).filter(|i| shows(&self.schedule[*i])).collect();
        self.restyle(&entries, |item| {
            let media = item.slides.iter_mut().filter_map(|slide| slide.media.as_mut());
            media.filter(|media| media.path == path).for_each(|media| media.adjust = adjust);
        });
    }

    fn watch_song(&mut self, cx: &mut Context<Self>) {
        self.airing.timer = self.count_song(Instant::now()).map(|left| {
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(left).await;
                let _ = this.update(cx, |this, cx| this.watch_song(cx));
            })
        });
    }

    /// Records the live song for the usage report once it was on the screen
    /// for long enough. Returns how long that still takes.
    fn count_song(&mut self, now: Instant) -> Option<Duration> {
        let song = self.live.as_ref().map(|cue| &cue.item).filter(|item| item.kind == Kind::Song);
        // Whoever prepares the next song behind a black screen sings nothing.
        let shown = matches!(self.screen, Screen::Show | Screen::Clear);
        let Some(song) = song.filter(|_| shown && !self.airing.counted) else {
            self.airing.since = None;
            return None;
        };
        let since = *self.airing.since.get_or_insert(now);
        let left = COUNTED_AFTER.saturating_sub(now.saturating_duration_since(since));
        if !left.is_zero() {
            return Some(left);
        }
        match self.db.log_usage(song.song, &song.title, &song.ccli) {
            Ok(true) => {}
            Ok(false) => return Some(Duration::from_secs(1)),
            // A failed log entry must never stop the service.
            Err(error) => eprintln!("cannot record song usage: {error}"),
        }
        self.airing.counted = true;
        None
    }

    pub fn player(&self, media: &Media, looping: bool, cx: &App) -> Option<&Entity<Player>> {
        self.players.iter().find(|player| {
            let player = player.read(cx);
            player.media == *media && player.looping == looping
        })
    }

    /// The clip or sound shown for itself, which the operator may pause.
    pub fn live_clip(&self, cx: &App) -> Option<&Entity<Player>> {
        self.players.iter().find(|player| !player.read(cx).looping)
    }

    fn clock_seconds(&self) -> Option<u32> {
        let left = self.clock.as_ref()?.ends.saturating_duration_since(Instant::now());
        // Rounded up, so it starts on the full time and ends exactly at zero.
        Some(left.as_millis().div_ceil(1000) as u32)
    }

    /// The live slide with its countdown at the current time.
    pub fn live_slide(&self) -> Option<Slide> {
        let cue = self.live.as_ref()?;
        let slide = self.shown(&cue.item, cue.current()?);
        Some(match (slide.countdown, self.clock_seconds()) {
            (Some(_), Some(seconds)) => slide.at_clock(seconds),
            _ => slide,
        })
    }

    /// A slide as the congregation sees it: the credits of a song only when
    /// they are switched on. The reference of a Bible verse always stays.
    pub fn shown(&self, item: &Item, slide: &Slide) -> Slide {
        let mut slide = slide.clone();
        if item.kind == Kind::Song && !self.prefs.credits {
            slide.caption.clear();
        }
        slide
    }

    /// The look of an item on one screen, which may have a theme of its own.
    pub fn theme_on(&self, setup: &ScreenSetup, item: &Item) -> Theme {
        setup
            .theme
            .as_ref()
            .filter(|_| !item.has_own_look())
            .and_then(|name| self.themes.iter().find(|theme| theme.name == *name))
            .unwrap_or(&item.theme)
            .clone()
    }

    /// Restores what was set up in an earlier session.
    pub fn load_settings(&mut self) -> Result<()> {
        if let Some(themes) = self.db.setting::<Vec<Theme>>("themes")?.filter(|t| !t.is_empty()) {
            self.themes = themes;
        }
        self.theme = self.db.setting("theme")?.unwrap_or(0).min(self.themes.len() - 1);
        let screens = self.db.setting("displays")?;
        self.screens = match screens {
            Some(screens) => screens,
            None => self.db.setting("screens")?.unwrap_or_default(),
        };
        self.logo = self.db.setting::<Option<PathBuf>>("logo")?.flatten();
        // Forgetting the size of a panel is no reason to report a problem.
        self.prefs = self.db.setting("preferences").ok().flatten().unwrap_or_default();
        Ok(())
    }

    /// Changes how the window is left for the next start.
    pub fn remember(&mut self, change: impl FnOnce(&mut Preferences)) -> Result<()> {
        let before = self.prefs.clone();
        change(&mut self.prefs);
        if self.prefs != before {
            self.db.set_setting("preferences", &self.prefs)?;
        }
        Ok(())
    }

    /// Adds a theme for each background that comes with this version, once:
    /// a theme the operator deleted stays away.
    pub fn add_backgrounds(&mut self, dir: &Path) -> Result<()> {
        self.places.backgrounds = Some(dir.to_owned());
        let mut known: Vec<String> = self.db.setting("backgrounds")?.unwrap_or_default();
        let count = known.len();
        for clip in &CLIPS {
            let media = clip.install(dir)?;
            if !known.iter().any(|name| name == clip.file) {
                let mut theme = clip.theme(media);
                theme.name = self.free_theme_name(&theme.name, None);
                self.themes.push(theme);
                known.push(clip.file.to_owned());
            }
        }
        // The library may have been copied from another computer.
        for theme in &mut self.themes {
            files::find_in_theme(theme, &[dir]);
        }
        if known.len() > count {
            self.db.set_setting("themes", &self.themes)?;
            self.db.set_setting("backgrounds", &known)?;
        }
        Ok(())
    }

    pub fn save_settings(&self) -> Result<()> {
        self.db.set_setting("themes", &self.themes)?;
        self.db.set_setting("theme", &self.theme)?;
        // Version 0.3.1 and older read "screens", and would lose all of their
        // settings over a screen without a role. That one stays as they left it.
        self.db.set_setting("displays", &self.screens)?;
        self.db.set_setting("logo", &self.logo)
    }

    /// Chooses the theme for whatever comes next and for the item at hand. In
    /// Live mode that is the one on the screens, which change at once; Studio
    /// mode only prepares it.
    pub fn choose_theme(&mut self, index: usize) {
        let Some(theme) = self.themes.get(index).cloned() else {
            return;
        };
        self.record(step_name("theme", &theme.name), None, |state| {
            state.theme = index;
            let entry = state.selected.entry().and_then(|at| state.schedule.get_mut(at));
            let live = state.live.as_mut().filter(|_| !state.prefs.studio);
            let cues = state.preview.iter_mut().chain(live).map(|cue| &mut cue.item);
            for item in cues.chain(entry) {
                item.set_theme(theme.clone());
            }
        });
    }

    /// Gives one entry of the schedule another theme, and the screens too if
    /// it is on them, except in Studio mode.
    pub fn set_entry_theme(&mut self, entry: usize, theme: usize) {
        let (Some(item), Some(theme)) = (self.schedule.get(entry), self.themes.get(theme)) else {
            return;
        };
        let (name, theme) = (step_name("theme of", &item.title), theme.clone());
        self.record(name, None, |state| {
            state.restyle(&[entry], |item| item.set_theme(theme.clone()));
            state.follow_theme();
        });
    }

    /// Makes the theme of the selected entry the current one, so that is the
    /// one to edit, and new items get it too. A picture has no theme, and that
    /// of an old schedule may be gone; then the current one stays.
    pub fn follow_theme(&mut self) {
        let Some(item) = self.selected().and_then(|index| self.schedule.get(index)) else { return };
        if let Some(at) = self.themes.iter().position(|theme| theme.name == item.theme.name) {
            self.theme = at;
        }
    }

    /// Gives every item in the schedule this theme, except for those that
    /// bring their own look. Returns how many have it now.
    pub fn use_theme_for_all(&mut self, index: usize) -> usize {
        let Some(theme) = self.themes.get(index).cloned() else {
            return 0;
        };
        self.theme = index;
        let all: Vec<usize> = (0..self.schedule.len())
            .filter(|index| !self.schedule[*index].has_own_look())
            .collect();
        self.record("theme for all items".into(), None, |state| {
            state.restyle(&all, |item| item.set_theme(theme.clone()))
        });
        all.len()
    }

    /// Lets the words of an entry have the colours of its theme.
    pub fn use_theme_colors(&mut self, index: usize) {
        self.record("theme colours".into(), None, |state| {
            state.restyle(&[index], Item::use_theme_colors)
        });
    }

    /// Changes the look of entries, and of what is prepared or on the screens
    /// of them. As with themes, Studio mode leaves the screens alone.
    fn restyle(&mut self, entries: &[usize], change: impl Fn(&mut Item)) {
        let selected = self.selected().filter(|index| entries.contains(index));
        let live = self.live_entry().filter(|index| entries.contains(index));
        let live = self.live.as_mut().filter(|_| live.is_some() && !self.prefs.studio);
        let preview = self.preview.as_mut().filter(|_| selected.is_some() && self.prefs.studio);
        for item in preview.into_iter().chain(live).map(|cue| &mut cue.item) {
            change(item);
        }
        for index in entries {
            if let Some(item) = self.schedule.get_mut(*index) {
                change(item);
            }
        }
    }

    /// Gives other themes the text and borders of this one, and with them
    /// every item that uses those.
    pub fn copy_style(&mut self, from: usize, to: &[usize], colors: bool) {
        let Some(style) = self.themes.get(from).cloned() else {
            return;
        };
        self.record(step_name("copied style of", &style.name), None, |state| {
            for &index in to {
                if let Some(theme) = state.themes.get(index).filter(|_| index != from) {
                    state.alter_theme(index, theme.styled_like(&style, colors));
                }
            }
        });
    }

    /// Adds a theme under a name no other theme has, and selects it.
    pub fn add_theme(&mut self, mut theme: Theme) {
        theme.name = self.free_theme_name(&theme.name, None);
        self.record(step_name("new theme", &theme.name), None, |state| {
            state.themes.push(theme);
            state.theme = state.themes.len() - 1;
        });
    }

    /// Chooses the logo, or the built-in one with `None`.
    pub fn set_logo(&mut self, logo: Option<PathBuf>) {
        self.record("choice of logo".into(), None, |state| state.logo = logo);
    }

    /// Screens refer to themes by name, so names must stay distinct.
    fn free_theme_name(&self, wanted: &str, except: Option<usize>) -> String {
        let taken = |name: &str| {
            let mut themes = self.themes.iter().enumerate();
            themes.any(|(index, theme)| Some(index) != except && theme.name == name)
        };
        let wanted = if wanted.trim().is_empty() { "Theme" } else { wanted.trim() };
        let numbered = (2..).map(|number| format!("{wanted} {number}"));
        std::iter::once(wanted.to_owned()).chain(numbered).find(|name| !taken(name)).unwrap()
    }

    /// Applies an edited theme everywhere it is used. In Studio mode that does
    /// not include what the congregation is seeing right now.
    fn alter_theme(&mut self, index: usize, mut theme: Theme) {
        theme.name = self.free_theme_name(&theme.name, Some(index));
        let old = std::mem::replace(&mut self.themes[index], theme.clone()).name;
        let live = self.live.as_mut().filter(|_| !self.prefs.studio);
        let cues = self.preview.iter_mut().chain(live).map(|cue| &mut cue.item);
        for item in self.schedule.iter_mut().chain(cues).filter(|item| item.theme.name == old) {
            item.set_theme(theme.clone());
        }
        for setup in self.screens.values_mut().filter(|s| s.theme.as_ref() == Some(&old)) {
            setup.theme = Some(theme.name.clone());
        }
    }

    pub fn remove_theme(&mut self, index: usize) {
        if self.themes.len() <= 1 || index >= self.themes.len() {
            return;
        }
        let name = self.themes[index].name.clone();
        self.record(step_name("delete theme", &name), None, |state| {
            state.themes.remove(index);
            // The current one stays the current one.
            if index < state.theme {
                state.theme -= 1;
            }
            state.theme = state.theme.min(state.themes.len() - 1);
            for setup in state.screens.values_mut().filter(|s| s.theme.as_ref() == Some(&name)) {
                setup.theme = None;
            }
        });
    }

    pub fn new(db: Database) -> Self {
        Self {
            db,
            schedule: Vec::new(),
            selected: Place::default(),
            preview: None,
            live: None,
            live_at: Place::default(),
            on_live: false,
            prefs: Preferences::default(),
            screen: Screen::default(),
            themes: Theme::presets(),
            theme: 0,
            history: History::default(),
            message: None,
            nursery: None,
            stage_message: None,
            players: Vec::new(),
            screens: BTreeMap::new(),
            ratio: Ratio::default(),
            logo: None,
            places: Places::default(),
            outputs: HashMap::new(),
            settling: None,
            clock: None,
            airing: Airing::default(),
        }
    }

    pub fn current_theme(&self) -> &Theme {
        &self.themes[self.theme]
    }

    pub fn song_item(&self, id: i64) -> Result<Item> {
        let song = self.db.song(id)?.context("the song no longer exists")?;
        Ok(Item::from_song(&song, self.current_theme()))
    }

    /// One item with all of these passages, unless the first translation lacks
    /// one of them.
    pub fn scripture_item(
        &self,
        references: &[Reference],
        bibles: &[Bible],
    ) -> Result<Option<Item>> {
        let mut texts = Vec::new();
        for bible in bibles {
            let passage = |reference: &Reference| self.db.passage(bible.id, *reference);
            let passages = references.iter().map(passage).collect::<Result<Vec<_>>>()?;
            texts.push((bible.clone(), passages));
        }
        Ok(Item::from_scripture(&texts, self.current_theme()))
    }

    /// Adds an item at the end. In Live mode the screen stays as it is.
    pub fn add(&mut self, item: Item) {
        self.insert(self.schedule.len(), item);
    }

    /// Adds an item before entry `index`, or at the end if there is none.
    pub fn insert(&mut self, index: usize, item: Item) {
        self.insert_as("add", index, item);
    }

    /// The same for an item that was copied before.
    pub fn paste(&mut self, index: usize, item: Item) {
        self.insert_as("paste", index, item);
    }

    /// Adds a copy of an entry right after it.
    pub fn duplicate(&mut self, index: usize) {
        if let Some(item) = self.schedule.get(index).cloned() {
            self.insert_as("duplicate", index + 1, item);
        }
    }

    fn insert_as(&mut self, action: &str, index: usize, item: Item) {
        let index = index.min(self.schedule.len());
        self.record(step_name(action, &item.title), Some(Shift::Inserted(index)), |state| {
            state.schedule.insert(index, item);
            state.selected.inserted(index);
            state.live_at.inserted(index);
            if state.prefs.studio {
                state.select(index);
            }
        });
    }

    /// Replaces an entry with what was edited.
    pub fn replace(&mut self, index: usize, item: Item) {
        if index >= self.schedule.len() {
            return;
        }
        self.record(step_name("edit", &item.title), None, |state| {
            state.schedule[index] = item;
            // Live mode shows it only when it is selected again.
            if state.prefs.studio {
                state.select(index);
            } else {
                state.follow_theme();
            }
        });
    }

    pub fn selected(&self) -> Option<usize> {
        self.selected.entry()
    }

    /// Chooses an entry: Live mode shows it, Studio mode prepares it.
    pub fn select(&mut self, index: usize) {
        let Some(item) = self.schedule.get(index).cloned() else { return };
        self.selected = Place::at(index);
        self.follow_theme();
        if self.prefs.studio {
            self.preview = Some(Cue { item, slide: 0 });
            self.on_live = false;
            return;
        }
        if self.live.is_some() && self.live_at == Place::at(index) {
            self.refresh_live();
        } else {
            self.put_live(Cue { item, slide: 0 });
        }
    }

    /// Shows what was edited in the live entry since, on the same slide.
    pub fn refresh_live(&mut self) {
        let entry = self.live_at.entry().and_then(|index| self.schedule.get(index));
        if let (Some(item), Some(live)) = (entry, &mut self.live) {
            live.slide = live.slide.min(item.slides.len().saturating_sub(1));
            live.item = item.clone();
        }
    }

    /// What is prepared from the library rather than from the schedule.
    pub fn library_cue(&self) -> Option<&Cue> {
        self.preview.as_ref().filter(|_| !self.prefs.studio || self.selected().is_none())
    }

    /// The entry that is on the screen, if it is in the schedule.
    pub fn live_entry(&self) -> Option<usize> {
        self.live.as_ref().and(self.live_at.entry())
    }

    /// Selects the entry after or before the selected one, if there is any.
    pub fn step_item(&mut self, forward: bool) {
        if let Some(next) = self.selected.neighbour(forward) {
            self.select(next);
        }
    }

    pub fn remove(&mut self, index: usize) {
        self.remove_as("delete", index);
    }

    /// Takes an entry out to put it elsewhere. What is live stays.
    pub fn cut(&mut self, index: usize) -> Option<Item> {
        self.remove_as("cut", index)
    }

    fn remove_as(&mut self, action: &str, index: usize) -> Option<Item> {
        let item = self.schedule.get(index)?.clone();
        self.record(step_name(action, &item.title), Some(Shift::Removed(index)), |state| {
            state.schedule.remove(index);
            state.selected.removed(index);
            state.live_at.removed(index);
        });
        Some(item)
    }

    pub fn reorder(&mut self, from: usize, to: usize) {
        if from >= self.schedule.len() || to >= self.schedule.len() || from == to {
            return;
        }
        let name = step_name("move", &self.schedule[from].title);
        self.record(name, Some(Shift::Moved(from, to)), |state| {
            let item = state.schedule.remove(from);
            state.schedule.insert(to, item);
            state.selected.moved(from, to);
            state.live_at.moved(from, to);
        });
    }

    /// Prepares something from the library.
    pub fn show(&mut self, item: Item) {
        self.preview = Some(Cue { item, slide: 0 });
        if self.prefs.studio {
            self.selected = self.selected.leave();
            self.on_live = false;
        }
    }

    /// Shows what was prepared.
    pub fn go_live(&mut self) {
        if self.prefs.studio {
            let Some(cue) = self.preview.clone() else { return };
            self.screen = Screen::Show;
            self.put_live(cue);
        } else if let Some(cue) = self.preview.take() {
            self.selected = self.selected.leave();
            self.put_live(cue);
        }
    }

    fn put_live(&mut self, cue: Cue) {
        if self.live.as_ref().is_none_or(|live| live.item != cue.item) {
            self.airing = Airing::default();
        }
        self.live = Some(cue);
        self.live_at = self.selected;
        self.on_live = true;
        // A black screen or the logo stays until the operator takes it away.
        if self.screen == Screen::Clear {
            self.screen = Screen::Show;
        }
        // Showing a countdown again starts it again.
        self.clock = None;
    }

    /// Whether the live entry looks different in the schedule by now, because
    /// it was edited or got another theme.
    pub fn live_changed(&self) -> bool {
        let entry = self.live_entry().and_then(|index| self.schedule.get(index));
        entry.zip(self.live.as_ref()).is_some_and(|(entry, live)| *entry != live.item)
    }

    /// Changes between the modes, and never what is on the screen.
    pub fn set_studio(&mut self, studio: bool) -> Result<()> {
        if studio && !self.prefs.studio {
            if self.preview.is_some() {
                self.selected = self.selected.leave();
            } else {
                self.preview = self.live.clone();
            }
        } else if !studio && self.prefs.studio {
            // What came from the library stays within reach.
            if self.selected().is_some() {
                self.preview = None;
            }
            self.selected = match (&self.live, self.selected()) {
                (Some(_), _) => self.live_at,
                // Nothing is on the screen yet, so this one is still to come.
                (None, Some(next)) => Place::before(next),
                (None, None) => self.selected,
            };
            self.on_live = true;
        }
        self.follow_theme();
        self.remember(|prefs| prefs.studio = studio)
    }

    /// Whether the arrow keys move through what is on the screen.
    pub fn drives_live(&self) -> bool {
        !self.prefs.studio
            || (self.live.is_some() && (self.on_live || self.preview.is_none()))
    }

    /// The item the arrow keys move through. Studio mode has two of them and
    /// takes whichever was used last.
    pub fn active(&mut self) -> Option<&mut Cue> {
        if self.drives_live() { self.live.as_mut() } else { self.preview.as_mut() }
    }

    /// Goes to the next slide or the one before. At either end of an item it
    /// goes on to its neighbour in the schedule.
    pub fn step(&mut self, forward: bool) {
        if self.active().is_some_and(|cue| cue.step(forward)) {
            return;
        }
        let on_live = self.prefs.studio && self.drives_live();
        let place = if on_live { self.live_at } else { self.selected };
        let next = place.neighbour(forward).filter(|next| *next < self.schedule.len());
        if let Some(next) = next {
            self.select(next);
            if !forward {
                self.go_to_last();
            }
        }
    }

    /// Shows a slide of the active item, if it has that many.
    pub fn go_to(&mut self, slide: usize) {
        if let Some(cue) = self.active().filter(|cue| slide < cue.item.slides.len()) {
            cue.slide = slide;
        }
    }

    pub fn go_to_last(&mut self) {
        if let Some(cue) = self.active() {
            cue.slide = cue.item.slides.len().saturating_sub(1);
        }
    }

    pub fn toggle_screen(&mut self, screen: Screen) {
        self.screen = if self.screen == screen { Screen::Show } else { screen };
    }

    /// Goes on with a schedule from a file. Themes it brings from another
    /// computer are added to those of this one; returns their names.
    pub fn take_schedule(&mut self, items: Vec<Item>) -> Result<Vec<String>> {
        let mut added = Vec::new();
        for theme in items.iter().map(|item| &item.theme) {
            let same_look = |own: &Theme| Theme { name: theme.name.clone(), ..own.clone() } == *theme;
            // Those without a name belong to pictures. One of the same name may
            // have been changed since; the items keep the look they had.
            if theme.name.is_empty()
                || self.themes.iter().any(|own| own.name == theme.name || same_look(own))
            {
                continue;
            }
            self.themes.push(theme.clone());
            added.push(theme.name.clone());
        }
        self.preview = None;
        self.replace_schedule(items);
        if !added.is_empty() {
            self.db.set_setting("themes", &self.themes)?;
        }
        Ok(added)
    }

    /// Starts at the top of another schedule. What is live stays until
    /// something else is selected.
    pub fn replace_schedule(&mut self, items: Vec<Item>) {
        self.forget_steps();
        self.schedule = items;
        self.selected = Place::default();
        self.live_at = Place::default();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        db::bibles::parse_passages,
        import::ImportedVerse,
        media::MediaKind,
        object::{Frame, Object},
        slide::Border,
        text::model::{Span, SpanStyle, Vertical},
    };

    fn song() -> Song {
        let section = |label: &str, lines: usize| Section {
            label: label.into(),
            document: Document::from_plain(&vec!["line"; lines].join("\n")),
        };
        Song {
            title: "Sample".into(),
            sections: vec![section("Verse 1", 4), section("Chorus", 9), section("Verse 2", 4)],
            ..Song::default()
        }
    }

    fn state() -> AppState {
        AppState::new(Database::in_memory().unwrap())
    }

    #[test]
    fn long_sections_split_and_shortcuts_find_them() {
        let item = Item::from_song(&song(), &Theme::default());
        let labels: Vec<&str> = item.slides.iter().map(|s| s.label.as_str()).collect();
        assert_eq!(labels, ["Verse 1", "Chorus (1/2)", "Chorus (2/2)", "Verse 2"]);
        let lines: Vec<usize> = item.slides.iter().map(|s| s.document.paragraphs.len()).collect();
        assert_eq!(lines, [4, 5, 4, 4]);
        assert_eq!(item.section('v', 2), Some(3));
        assert_eq!(item.section('c', 1), Some(1));
        assert_eq!(item.section('b', 1), None);
    }

    #[test]
    fn two_translations_share_a_slide() {
        let mut state = state();
        for (abbreviation, text) in [("AAA", "first"), ("BBB", "second")] {
            let bible = Bible { abbreviation: abbreviation.into(), ..Bible::default() };
            let verse = ImportedVerse { book: 43, chapter: 3, verse: 16, text: text.into() };
            state.db.save_bible(&bible, &[verse]).unwrap();
        }
        let bibles = state.db.bibles().unwrap();
        let reference = Reference { book: 43, chapter: 3, verses: Some((16, 16)) };
        let item = state.scripture_item(&[reference], &bibles).unwrap().unwrap();
        assert_eq!(item.title, "John 3:16 (AAA / BBB)");
        assert_eq!(item.slides[0].document.to_plain(), "first\n\nsecond");
        let missing = Reference { verses: Some((99, 99)), ..reference };
        assert!(state.scripture_item(&[missing], &bibles).unwrap().is_none());
        // Rather than an item that lacks one of the passages asked for.
        assert!(state.scripture_item(&[reference, missing], &bibles).unwrap().is_none());
        assert!(state.scripture_item(&[], &bibles).unwrap().is_none());
    }

    #[test]
    fn passages_from_several_books_share_an_item() {
        let mut state = state();
        for (abbreviation, language) in [("AAA", "eng"), ("BBB", "ind")] {
            let (abbreviation, language) = (abbreviation.to_owned(), language.to_owned());
            let verse = |book, chapter, verse| ImportedVerse {
                book,
                chapter,
                verse,
                text: format!("{abbreviation} {book} {chapter}:{verse}"),
            };
            let verses = [verse(19, 23, 1), verse(43, 3, 16), verse(43, 3, 17), verse(43, 3, 18)];
            let bible = Bible { abbreviation: abbreviation.clone(), language, ..Bible::default() };
            state.db.save_bible(&bible, &verses).unwrap();
        }
        let bibles = state.db.bibles().unwrap();
        let typed = parse_passages("yoh 3:18,16; mzm 23:1").known;
        let item = state.scripture_item(&typed, &bibles).unwrap().unwrap();
        assert_eq!(item.title, "John 3:18,16; Psalms 23:1 (AAA / BBB)");
        let labels: Vec<&str> = item.slides.iter().map(|slide| slide.label.as_str()).collect();
        assert_eq!(labels, ["John 3:18", "John 3:16", "Psalms 23:1"]);
        assert_eq!(item.slides[2].caption, "Psalms 23:1  (AAA / BBB)");
        assert_eq!(item.slides[2].document.to_plain(), "AAA 19 23:1\n\nBBB 19 23:1");
        let item = state.scripture_item(&typed[..2], &bibles).unwrap().unwrap();
        assert_eq!(item.slides[0].label, "3:18", "the book goes without saying");
    }

    /// Songs "1", "2" and so on, each with four slides.
    fn service(songs: usize, studio: bool) -> AppState {
        let mut state = state();
        state.prefs.studio = studio;
        for number in 1..=songs {
            let song = Song { title: number.to_string(), ..song() };
            state.add(Item::from_song(&song, &Theme::default()));
        }
        state
    }

    fn at(cue: &Option<Cue>) -> Option<(&str, usize)> {
        cue.as_ref().map(|cue| (cue.item.title.as_str(), cue.slide))
    }

    fn usage(state: &AppState) -> i64 {
        state.db.conn.query_row("SELECT count(*) FROM usage_log", [], |r| r.get(0)).unwrap()
    }

    #[test]
    fn live_mode_is_the_standard_and_shows_what_is_selected() {
        let mut state = service(3, state().prefs.studio);
        // Building the schedule shows nothing yet.
        assert_eq!((at(&state.live), state.selected()), (None, None));
        state.select(1);
        assert_eq!((at(&state.live), state.selected()), (Some(("2", 0)), Some(1)));
        state.step_item(true);
        assert_eq!(at(&state.live), Some(("3", 0)));
        state.step_item(true);
        assert_eq!(at(&state.live), Some(("3", 0)));
        state.step_item(false);
        assert_eq!((at(&state.live), at(&state.preview)), (Some(("2", 0)), None));
    }

    #[test]
    fn slides_run_on_into_the_neighbouring_items() {
        let mut state = service(2, false);
        // The first key of the service starts at the top, not at the end.
        state.step(false);
        assert_eq!(at(&state.live), None);
        let mut seen = Vec::new();
        for _ in 0..9 {
            state.step(true);
            let (title, slide) = at(&state.live).unwrap();
            seen.push(format!("{title}.{slide}"));
        }
        // It stays on the very last slide.
        assert_eq!(seen, ["1.0", "1.1", "1.2", "1.3", "2.0", "2.1", "2.2", "2.3", "2.3"]);
        state.go_to(0);
        state.step(false);
        assert_eq!((at(&state.live), state.selected()), (Some(("1", 3)), Some(0)));
        state.go_to(0);
        state.step(false);
        assert_eq!(at(&state.live), Some(("1", 0)));
    }

    #[test]
    fn items_can_be_put_between_others() {
        let new = || Item { title: "New".into(), ..Item::from_song(&song(), &Theme::default()) };
        let titles = |state: &AppState| {
            state.schedule.iter().map(|item| item.title.clone()).collect::<Vec<_>>().join(" ")
        };
        let mut state = service(3, false);
        state.select(1);
        state.insert(1, new());
        assert_eq!(titles(&state), "1 New 2 3");
        // What was selected and is on the screen stays, one place further on.
        assert_eq!((state.selected(), state.live_entry()), (Some(2), Some(2)));
        assert_eq!(at(&state.live), Some(("2", 0)));
        state.insert(99, new());
        assert_eq!((titles(&state).as_str(), state.selected()), ("1 New 2 3 New", Some(2)));
        let mut state = service(3, true);
        state.insert(0, new());
        assert_eq!((titles(&state).as_str(), state.selected()), ("New 1 2 3", Some(0)));
        assert_eq!(at(&state.preview), Some(("New", 0)));
    }

    #[test]
    fn the_current_theme_is_that_of_the_selected_item() {
        for studio in [false, true] {
            let mut state = service(4, studio);
            let theme = |name: &str| Theme { name: name.into(), ..Theme::default() };
            state.themes = ["One", "Two", "Three"].map(theme).into();
            state.schedule[0].theme = theme("Two");
            state.schedule[1].theme = theme("Three");
            // One that was deleted, and a picture, which never had one.
            state.schedule[2].theme = theme("Gone");
            state.schedule[3].theme = theme("");
            let current = |state: &AppState| state.current_theme().name.clone();
            state.select(0);
            assert_eq!(current(&state), "Two");
            state.step_item(true);
            assert_eq!(current(&state), "Three");
            for index in [2, 3] {
                state.select(index);
                assert_eq!(current(&state), "Three");
            }
            state.select(0);
            state.choose_theme(0);
            assert_eq!((state.schedule[0].theme.name.as_str(), state.theme), ("One", 0));
            state.use_theme_for_all(0);
            state.select(1);
            assert_eq!(current(&state), "One");
            state.undo().unwrap();
            assert_eq!(current(&state), "Three");
        }
    }

    #[test]
    fn only_selecting_changes_the_live_screen() {
        let mut state = service(3, false);
        state.select(1);
        state.step(true);
        let live = state.live.clone();
        state.add(Item::from_song(&song(), &Theme::default()));
        state.show(Item::from_song(&song(), &Theme::default()));
        state.schedule[1].title = "Edited".into();
        state.reorder(0, 2);
        assert_eq!((state.live.clone(), state.selected()), (live.clone(), Some(0)));
        // Saved edits wait until the item is selected again; the slide stays.
        assert!(state.live_changed());
        state.select(0);
        assert_eq!(at(&state.live), Some(("Edited", 1)));
        assert!(!state.live_changed());
        // Once its entry is gone, the item is followed by whatever took its place.
        state.remove(0);
        assert_eq!((at(&state.live), state.selected()), (Some(("Edited", 1)), None));
        state.go_to_last();
        state.step(true);
        assert_eq!((at(&state.live), state.selected()), (Some(("3", 0)), Some(0)));
        // Opening another schedule changes nothing, and it starts at its top.
        let live = state.live.clone();
        state.replace_schedule(service(2, false).schedule);
        assert_eq!((state.live.clone(), state.selected()), (live, None));
        state.step_item(true);
        assert_eq!(at(&state.live), Some(("1", 0)));
    }

    #[test]
    fn a_shorter_edit_does_not_leave_the_screen_empty() {
        let mut state = service(1, false);
        state.select(0);
        state.go_to(3);
        state.schedule[0].slides.truncate(2);
        state.select(0);
        assert_eq!(at(&state.live), Some(("1", 1)));
    }

    #[test]
    fn black_and_logo_stay_while_the_next_item_is_prepared() {
        let mut state = service(2, false);
        for screen in [Screen::Black, Screen::Logo] {
            state.screen = screen;
            state.select(0);
            state.step_item(true);
            state.step(true);
            assert_eq!((state.screen, at(&state.live)), (screen, Some(("2", 1))));
        }
        // Cleared text belongs to the item it was cleared from.
        state.screen = Screen::Clear;
        state.step(true);
        assert_eq!(state.screen, Screen::Clear);
        state.select(0);
        assert_eq!(state.screen, Screen::Show);
    }

    #[test]
    fn a_library_item_goes_live_between_two_entries() {
        let mut state = service(2, false);
        state.select(0);
        let extra = Song { title: "Extra".into(), ..song() };
        state.show(Item::from_song(&extra, &Theme::default()));
        assert_eq!((at(&state.live), at(&state.preview)), (Some(("1", 0)), Some(("Extra", 0))));
        state.go_live();
        assert_eq!((at(&state.live), state.selected()), (Some(("Extra", 0)), None));
        // The key for it does nothing the second time.
        state.step(true);
        state.go_live();
        assert_eq!((at(&state.live), at(&state.preview)), (Some(("Extra", 1)), None));
        state.go_to(0);
        state.step(false);
        assert_eq!(at(&state.live), Some(("1", 3)));
        state.show(Item::from_song(&extra, &Theme::default()));
        state.go_live();
        state.step_item(true);
        assert_eq!(at(&state.live), Some(("2", 0)));
    }

    #[test]
    fn studio_mode_prepares_before_it_shows() {
        let mut state = service(3, true);
        state.select(0);
        state.go_live();
        state.step(true);
        assert_eq!((at(&state.preview), at(&state.live)), (Some(("1", 0)), Some(("1", 1))));
        // Choosing the next item prepares it without touching the live one,
        // and the arrow keys then move through that.
        state.step_item(true);
        state.step(true);
        assert_eq!((at(&state.preview), at(&state.live)), (Some(("2", 1)), Some(("1", 1))));
        state.go_to_last();
        state.step(true);
        assert_eq!((at(&state.preview), at(&state.live)), (Some(("3", 0)), Some(("1", 1))));
        // Past the last live slide, only Preview moves on.
        state.on_live = true;
        state.go_to(3);
        state.step(true);
        assert_eq!((at(&state.preview), at(&state.live)), (Some(("2", 0)), Some(("1", 3))));
        assert!(!state.drives_live());
        state.screen = Screen::Black;
        state.go_live();
        assert_eq!((state.screen, at(&state.live)), (Screen::Show, Some(("2", 0))));
        state.toggle_screen(Screen::Black);
        state.toggle_screen(Screen::Black);
        assert_eq!(state.screen, Screen::Show);
    }

    #[test]
    fn changing_the_mode_never_changes_the_screen() {
        let mut state = service(3, true);
        state.select(0);
        state.go_live();
        state.step(true);
        state.select(2);
        let live = state.live.clone();
        state.set_studio(false).unwrap();
        assert_eq!((state.live.clone(), state.selected()), (live.clone(), Some(0)));
        assert_eq!(at(&state.preview), None);
        state.set_studio(true).unwrap();
        assert_eq!((state.live.clone(), state.preview.clone()), (live.clone(), live.clone()));
        // Something from the library stays prepared across the change.
        state.show(Item::from_song(&song(), &Theme::default()));
        state.set_studio(false).unwrap();
        assert_eq!((state.live.clone(), at(&state.preview)), (live.clone(), Some(("Sample", 0))));
        state.set_studio(true).unwrap();
        assert_eq!((state.live.clone(), at(&state.preview)), (live, Some(("Sample", 0))));
        assert_eq!(state.selected(), None);

        // With nothing on the screen, the prepared item is the first to come.
        let mut state = service(3, true);
        state.select(1);
        state.set_studio(false).unwrap();
        assert_eq!(at(&state.live), None);
        state.step(true);
        assert_eq!(at(&state.live), Some(("2", 0)));
    }

    #[test]
    fn songs_count_after_a_while_on_the_screen() {
        let mut state = service(2, false);
        let start = Instant::now();
        let after = |seconds| start + Duration::from_secs(seconds);
        assert_eq!(state.count_song(start), None);
        state.select(0);
        assert_eq!(state.count_song(start), Some(COUNTED_AFTER));
        // Going on to the second song before that starts over.
        assert_eq!(state.count_song(after(9)), Some(Duration::from_secs(1)));
        state.select(1);
        assert_eq!(state.count_song(after(9)), Some(COUNTED_AFTER));
        state.step(true);
        assert_eq!((state.count_song(after(19)), usage(&state)), (None, 1));
        // Once is enough, also after an edit.
        state.schedule[1].title = "Edited".into();
        state.select(1);
        assert_eq!((state.count_song(after(60)), usage(&state)), (None, 1));
        // Behind a black screen the time stands still.
        state.screen = Screen::Black;
        state.select(0);
        assert_eq!((state.count_song(after(99)), usage(&state)), (None, 1));
        state.screen = Screen::Show;
        assert_eq!(state.count_song(after(100)), Some(COUNTED_AFTER));
        assert_eq!((state.count_song(after(110)), usage(&state)), (None, 2));
        let title: String = state
            .db
            .conn
            .query_row("SELECT title FROM usage_log ORDER BY id DESC", [], |r| r.get(0))
            .unwrap();
        assert_eq!(title, "1");
    }

    #[test]
    fn credits_of_songs_can_be_hidden_but_not_references() {
        let mut state = state();
        let song = Song { author: "Someone".into(), copyright: "© 1990".into(), ..song() };
        let song = Item::from_song(&song, &Theme::default());
        let verse = Verse { book: 43, chapter: 3, verse: 16, text: "Text".into() };
        let bible = Bible { abbreviation: "KJV".into(), ..Bible::default() };
        let texts = [(bible, vec![vec![verse]])];
        let verse = Item::from_scripture(&texts, &Theme::default()).unwrap();
        let caption = |state: &AppState, item: &Item| state.shown(item, &item.slides[0]).caption;
        assert_eq!(caption(&state, &song), "");
        assert_eq!(caption(&state, &verse), "John 3:16  (KJV)");
        state.remember(|prefs| prefs.credits = true).unwrap();
        assert_eq!(caption(&state, &song), "Someone  ·  © 1990");
        state.add(song);
        state.select(0);
        assert_eq!(state.live_slide().unwrap().caption, "Someone  ·  © 1990");
    }

    #[test]
    fn editing_keeps_credits_the_editor_cannot_show() {
        let mut item = Item::from_song(&song(), &Theme::default());
        item.slides[0].caption = "KJ 109".into();
        let sections = item.sections().unwrap();
        let edited = Song { title: "New".into(), sections, ..Song::default() };
        let after = item.edited(&edited, &[], &item.theme);
        assert_eq!((after.title.as_str(), after.slides[0].caption.as_str()), ("New", "KJ 109"));
        // Those of a library song are in the editor and may be taken away.
        item.song = Some(7);
        assert_eq!(item.edited(&edited, &[], &item.theme).slides[0].caption, "");
    }

    #[test]
    fn an_item_can_get_another_theme_in_the_editor() {
        let theme = Theme { name: "Other".into(), ..Theme::default() };
        let item = Item::from_song(&song(), &Theme::default());
        let words = Song { sections: item.sections().unwrap(), ..song() };
        assert_eq!(item.edited(&words, &[], &theme).theme, theme);
        let deck = Item::from_deck("Deck", vec![Slide::default()], &Theme::default());
        let after = deck.edited(&Song::default(), &deck.slides, &theme);
        assert_eq!((after.theme, after.slides), (theme, deck.slides));
    }

    #[test]
    fn preferences_survive_a_restart() {
        let mut state = state();
        state.set_studio(true).unwrap();
        state.remember(|prefs| prefs.folder = Some("/srv/church".into())).unwrap();
        let expected = state.prefs.clone();
        let mut next = AppState::new(state.db);
        next.load_settings().unwrap();
        assert_eq!(next.prefs, expected);
        // Values of another version neither fail nor get in the way.
        let other = serde_json::json!({"studio": true, "new": 1});
        next.db.set_setting("preferences", &other).unwrap();
        next.load_settings().unwrap();
        assert_eq!(next.prefs, Preferences { studio: true, ..Preferences::default() });
    }

    #[test]
    fn split_sections_join_again_for_editing() {
        let item = Item::from_song(&song(), &Theme::default());
        assert_eq!(item.sections().unwrap(), song().sections);
        let picture = Media::new("/tmp/a.png".into(), MediaKind::Image);
        let deck = Item::from_media("Deck".into(), Kind::Presentation, vec![picture]);
        assert_eq!(deck.sections(), None);
    }

    #[test]
    fn theme_changes_reach_the_schedule_and_in_live_mode_the_screen() {
        for (studio, size) in [(false, 60.0), (true, 46.0)] {
            let mut state = service(1, studio);
            state.select(0);
            state.go_live();
            state.change_theme(0, Theme { size: 60.0, ..state.themes[0].clone() });
            assert_eq!(state.schedule[0].theme.size, 60.0);
            assert_eq!(state.live.as_ref().unwrap().item.theme.size, size);
            assert_eq!(state.live_changed(), studio);
        }
    }

    #[test]
    fn words_in_the_font_of_the_theme_follow_it() {
        let words = |family: Option<&str>| {
            let mut document = Document::from_plain("words");
            document.restyle(|style| style.family = family.map(Into::into));
            document
        };
        let theme = |family: &str| Theme { family: family.into(), ..Theme::default() };
        let slide = |first, second| Slide {
            document: words(first),
            objects: vec![Object::new(
                Frame::default(),
                Content::Text { document: words(second), vertical: Vertical::default() },
            )],
            ..Slide::default()
        };
        let slides = vec![slide(Some("Arial"), Some("Georgia")), slide(None, Some("Arial"))];
        let mut item = Item::from_deck("Deck", slides.clone(), &theme("Arial"));
        item.set_theme(Theme { size: 20.0, ..theme("Arial") });
        assert_eq!(item.slides, slides);
        item.set_theme(theme("Verdana"));
        assert_eq!(item.slides, [slide(None, Some("Georgia")), slide(None, None)]);
    }

    #[test]
    fn one_theme_for_all_items_can_be_taken_back() {
        for studio in [false, true] {
            let mut state = state();
            state.prefs.studio = studio;
            let picture = Media::new("/tmp/one.png".into(), MediaKind::Image);
            for item in [
                Item::from_song(&song(), &state.themes[0]),
                Item::from_media("Picture".into(), Kind::Media, vec![picture]),
                Item::from_song(&song(), &state.themes[1]),
            ] {
                state.add(item);
            }
            state.select(2);
            state.go_live();
            let (before, live) = (state.schedule.clone(), state.live.clone());
            let last = state.undoable().map(str::to_owned);

            assert_eq!(state.use_theme_for_all(3), 2);
            let names: Vec<&str> = state.schedule.iter().map(|i| i.theme.name.as_str()).collect();
            // A picture keeps its black bars.
            assert_eq!(names, ["Paper", "", "Paper"]);
            let shown = state.live.as_ref().unwrap().item.theme.name.as_str();
            assert_eq!(shown, if studio { "Lagoon" } else { "Paper" });
            if studio {
                assert_eq!(state.preview.as_ref().unwrap().item.theme.name, "Paper");
            }

            state.undo().unwrap();
            assert_eq!((&state.schedule, &state.live), (&before, &live));
            assert_eq!(state.undoable(), last.as_deref());

            // What was done since is taken back first.
            state.use_theme_for_all(3);
            let themed = state.schedule.clone();
            state.remove(0);
            state.undo().unwrap();
            assert_eq!(state.schedule, themed);
            state.undo().unwrap();
            assert_eq!(state.schedule, before);
        }
    }

    #[test]
    fn a_live_song_from_the_library_is_not_part_of_the_schedule() {
        let mut state = state();
        state.add(Item::from_song(&song(), &Theme::default()));
        state.show(Item::from_song(&song(), &Theme::default()));
        state.go_live();
        assert_eq!(state.use_theme_for_all(3), 1);
        assert_eq!(state.live.as_ref().unwrap().item.theme.name, "Dusk");
    }

    #[test]
    fn a_picture_is_adjusted_wherever_the_schedule_shows_it_for_itself() {
        let [one, two] = ["/tmp/one.png", "/tmp/two.png"]
            .map(|path| Media::new(path.into(), MediaKind::Image));
        // Older versions read what was never adjusted as before.
        assert!(!serde_json::to_string(&one).unwrap().contains("adjust"));
        let theme = Theme { media: Some(one.clone()), ..Theme::default() };
        let mut state = state();
        let id = state.db.add_media("One", &one).unwrap();
        state.add(Item::from_song(&song(), &theme));
        state.add(Item::from_media("One".into(), Kind::Media, vec![one.clone()]));
        state.add(Item::from_media("Two".into(), Kind::Media, vec![two]));
        state.select(1);
        let before = state.schedule.clone();

        let adjust = Adjust { contrast: 30, ..Adjust::default() };
        state.adjust_media(id, adjust).unwrap();
        let stored = |state: &AppState| state.db.media_entry(id).unwrap().unwrap().media.adjust;
        assert_eq!(stored(&state), adjust);
        let of = |item: &Item| item.slides[0].media.as_ref().map(|media| media.adjust);
        assert_eq!(of(&state.schedule[1]), Some(adjust));
        assert_eq!(of(&state.live.as_ref().unwrap().item), Some(adjust));
        // The background of a theme has an adjustment of its own.
        assert_eq!((&state.schedule[0], &state.schedule[2]), (&before[0], &before[2]));
        let mut adjusted = 0;
        state.adjusted(|media| adjusted += usize::from(media.adjust == adjust));
        assert_eq!(adjusted, 2, "live and in the schedule");

        state.undo().unwrap();
        assert_eq!((&state.schedule, stored(&state)), (&before, Adjust::default()));
        assert_eq!(of(&state.live.as_ref().unwrap().item), Some(Adjust::default()));
    }

    #[test]
    fn words_can_have_the_colours_of_the_theme_again() {
        let coloured = |text: &str| {
            let mut document = Document::from_plain(text);
            let style = SpanStyle { color: Some(0xff0000), size: Some(30.0), ..SpanStyle::default() };
            document.paragraphs[0].spans = vec![Span { len: text.len(), style }];
            document
        };
        let mut slide = Slide { document: coloured("Heading"), ..Slide::default() };
        let content = Content::Text { document: coloured("Box"), vertical: Vertical::Top };
        slide.add(Object::new(Frame::new(0.0, 0.0, 100.0, 50.0), content));
        let mut state = state();
        state.add(Item::from_song(&song(), &Theme::default()));
        state.add(Item::from_deck("Deck", vec![slide], &Theme::default()));
        assert!(!state.schedule[0].has_own_colors() && state.schedule[1].has_own_colors());
        state.select(1);

        state.use_theme_colors(1);
        let item = &state.schedule[1];
        assert!(!item.has_own_colors());
        // Nothing but the colour changes, and the screens follow.
        assert_eq!(item.slides[0].document.paragraphs[0].spans[0].style.size, Some(30.0));
        assert_eq!(state.live.as_ref().unwrap().item, *item);
        state.undo().unwrap();
        assert!(state.schedule[1].has_own_colors());
        assert!(state.live.as_ref().unwrap().item.has_own_colors());

        // Several changes are taken back one by one.
        let before = state.schedule.clone();
        state.use_theme_for_all(3);
        state.use_theme_colors(1);
        assert_eq!(state.undoable(), Some("theme colours"));
        state.undo().unwrap();
        assert_eq!(state.undoable(), Some("theme for all items"));
        state.undo().unwrap();
        assert_eq!((&state.schedule, state.undoable()), (&before, Some("add Deck")));
    }

    #[test]
    fn a_style_is_copied_without_name_or_background() {
        let mut state = state();
        state.add(Item::from_song(&song(), &state.themes[3]));
        let paper = state.themes[3].clone();
        let outline = Border { width: 3.0, color: None };
        let border = Border { width: 12.0, color: Some(0xffcc00) };
        state.themes[0] = Theme { size: 70.0, outline, border, ..state.themes[0].clone() };
        // Its own number among them does no harm.
        state.copy_style(0, &[0, 3], false);
        let copy = &state.themes[3];
        assert_eq!((copy.name.as_str(), copy.background), ("Paper", paper.background));
        assert_eq!((copy.size, copy.outline.width, copy.border.width), (70.0, 3.0, 12.0));
        // Dark words keep their colour, and get a light line around them.
        assert_eq!((copy.color, copy.outline_color(), copy.border.color), (paper.color, 0xffffff, None));
        assert_eq!(state.schedule[0].theme, *copy);
        assert_eq!(state.themes[1], Theme::presets()[1]);

        state.copy_style(0, &[3], true);
        let copy = &state.themes[3];
        assert_eq!((copy.color, copy.outline_color(), copy.border_color()), (0xffffff, 0, 0xffcc00));
        assert_eq!((state.theme, copy.background), (0, paper.background));
    }

    #[test]
    fn screens_follow_a_theme_by_its_name() {
        let mut state = state();
        let setup = ScreenSetup { theme: Some("Dusk".into()), ..ScreenSetup::default() };
        state.screens.insert("projector".into(), setup);
        let edited = Theme { name: "Ember".into(), ..state.themes[0].clone() };
        state.change_theme(0, edited);
        // "Ember" is taken by another preset.
        assert_eq!(state.themes[0].name, "Ember 2");
        assert_eq!(state.screens["projector"].theme.as_deref(), Some("Ember 2"));
        state.remove_theme(0);
        assert_eq!(state.screens["projector"].theme, None);
    }

    #[test]
    fn choosing_a_theme_changes_the_screen_at_once_in_live_mode_only() {
        for studio in [false, true] {
            let mut state = service(2, studio);
            state.select(0);
            state.go_live();
            state.step(true);
            let (before, chosen) = (state.live.clone(), state.themes[3].clone());
            state.choose_theme(3);
            let live = state.live.clone().unwrap();
            assert_eq!(live.item.theme == chosen, !studio);
            assert_eq!(live.slide, before.unwrap().slide);
            assert_eq!((&state.schedule[0].theme, state.live_changed()), (&chosen, studio));
            assert_ne!(state.schedule[1].theme, chosen);
        }
        // Something from the library has no entry, but it is on the screen.
        let mut state = service(1, false);
        state.show(Item::from_song(&song(), &Theme::default()));
        state.go_live();
        state.choose_theme(3);
        assert_eq!(state.live.unwrap().item.theme, state.themes[3]);
        assert_ne!(state.schedule[0].theme, state.themes[3]);
    }

    #[test]
    fn schedules_from_another_computer_find_their_files() {
        let dir = std::env::temp_dir().join(format!("openshow-moved-{}", std::process::id()));
        let (service, backgrounds) = (dir.join("service"), dir.join("backgrounds"));
        std::fs::create_dir_all(&service).unwrap();
        std::fs::write(service.join("logo.png"), "").unwrap();
        let mut state = state();
        state.add_backgrounds(&backgrounds).unwrap();
        let clip = CLIPS[0].theme(CLIPS[0].install(&backgrounds).unwrap());
        for home in ["/home/someone/", r"C:\Users\Some One\"] {
            let away = |name: &str| PathBuf::from(format!("{home}{name}"));
            let mut item = Item::from_song(&song(), &clip);
            let media = item.theme.media.as_mut().unwrap();
            media.path = away("doves-blue.webm");
            media.poster = Some(away("doves-blue.jpg"));
            let picture = |name| Object::picture(Frame::default(), away(name));
            item.slides[0].objects = vec![picture("logo.png"), picture("gone.png")];
            let path = service.join("a.openshow");
            schedule_file::save(&path, vec![item], &state.places).unwrap();
            let item = &schedule_file::open(&path, &state.places).unwrap().items[0];
            assert_eq!(item.theme, clip);
            let expected = [service.join("logo.png"), away("gone.png")];
            for (object, path) in item.slides[0].objects.iter().zip(expected) {
                assert_eq!(object, &Object::picture(object.frame, path));
            }
        }
        // A library from there works, too.
        let index = state.themes.iter().position(|theme| theme.name == clip.name).unwrap();
        state.themes[index].media.as_mut().unwrap().path = "/home/someone/doves-blue.webm".into();
        state.add_backgrounds(&backgrounds).unwrap();
        assert_eq!(state.themes[index], clip);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_screen_theme_replaces_text_looks_only() {
        let state = state();
        let setup = ScreenSetup { theme: Some("Paper".into()), ..ScreenSetup::default() };
        let text = Item::from_song(&song(), &Theme::default());
        assert_eq!(state.theme_on(&setup, &text).name, "Paper");
        let picture = Media::new("/tmp/a.png".into(), MediaKind::Image);
        let picture = Item::from_media("Photo".into(), Kind::Media, vec![picture]);
        assert_eq!(state.theme_on(&setup, &picture), picture.theme);
    }

    #[test]
    fn settings_survive_a_restart() {
        for logo in [None, Some(PathBuf::from("/tmp/logo.png"))] {
            let mut state = state();
            state.add_theme(Theme { name: "Dusk".into(), ..Theme::default() });
            state.logo = logo.clone();
            state.save_settings().unwrap();
            let mut next = AppState::new(state.db);
            next.load_settings().unwrap();
            assert_eq!(next.current_theme().name, "Dusk 2");
            assert_eq!(next.logo, logo);
        }
    }

    #[test]
    fn a_schedule_brings_its_themes() {
        let mut state = state();
        let count = state.themes.len();
        let named = |name: &str| Theme { name: name.into(), size: 71.0, ..Theme::default() };
        let item = |theme: &Theme| Item::from_song(&song(), theme);
        let picture = Media::new("/tmp/a.png".into(), MediaKind::Image);
        let picture = Item::from_media("Photo".into(), Kind::Media, vec![picture]);
        // "Dusk" is a theme of this computer already, though it looks different.
        let mut items = vec![item(&named("Harvest")), item(&named("Dusk")), picture];
        items.push(items[0].clone());
        assert_eq!(state.take_schedule(items.clone()).unwrap(), ["Harvest"]);
        assert_eq!((state.schedule.len(), state.themes.len()), (4, count + 1));
        assert_eq!(state.schedule[1].theme.size, 71.0);
        assert_ne!(state.themes[0].size, 71.0);
        assert!(state.take_schedule(items).unwrap().is_empty());
        let mut next = AppState::new(state.db);
        next.load_settings().unwrap();
        assert_eq!(next.themes[count], named("Harvest"));
        // A theme that was only given another name is not needed twice.
        next.change_theme(count, named("Thanksgiving"));
        assert!(next.take_schedule(vec![item(&named("Harvest"))]).unwrap().is_empty());
    }

    #[test]
    fn screens_of_older_versions_keep_their_setup() {
        let old = r#"{"one": {"role": "stage", "theme": "Paper"}, "two": {"role": "off"}}"#;
        let screens: BTreeMap<String, ScreenSetup> = serde_json::from_str(old).unwrap();
        assert_eq!((screens["one"].role(), screens["two"].role()), (Role::Stage, Role::Off));
        assert_eq!(screens["one"].theme.as_deref(), Some("Paper"));
        assert_eq!(screens["one"].brightness, Brightness::default());
        let new = ScreenSetup {
            ratio: Some(Ratio::Standard),
            brightness: Brightness::default().step(true),
            ..ScreenSetup::default()
        };
        let text = serde_json::to_string(&new).unwrap();
        assert!(text.contains(r#""ratio":"4:3","brightness":125"#), "{text}");
        assert_eq!(serde_json::from_str::<ScreenSetup>(&text).unwrap(), new);
    }

    #[test]
    fn a_screen_follows_its_own_ratio_again_once_that_is_chosen() {
        let mut setup = ScreenSetup::default();
        setup.set_ratio(Ratio::Standard, Ratio::Wide);
        assert_eq!(setup.ratio, Some(Ratio::Standard));
        setup.set_ratio(Ratio::Wide, Ratio::Wide);
        assert_eq!(setup, ScreenSetup::default());
    }

    #[test]
    fn an_older_version_can_still_read_its_screens() {
        let db = Database::in_memory().unwrap();
        let old = serde_json::json!({"one": {"role": "stage", "theme": "Paper"}});
        db.set_setting("screens", &old).unwrap();
        let mut state = AppState::new(db);
        state.load_settings().unwrap();
        assert_eq!(state.screens["one"].role(), Role::Stage);

        let setup = ScreenSetup { ratio: Some(Ratio::Standard), ..ScreenSetup::default() };
        state.screens.insert("two".into(), setup.clone());
        state.save_settings().unwrap();
        assert_eq!(state.db.setting::<serde_json::Value>("screens").unwrap(), Some(old));
        state.screens.clear();
        state.load_settings().unwrap();
        assert_eq!((state.screens.len(), &state.screens["two"]), (2, &setup));
    }

    #[test]
    fn backgrounds_become_themes_once() {
        let dir = std::env::temp_dir().join(format!("openshow-app-{}", std::process::id()));
        let mut state = AppState::new(Database::in_memory().unwrap());
        // Someone may already have used the name for a theme of their own.
        state.themes[1].name = CLIPS[0].name.into();
        let before = state.themes.len();
        state.add_backgrounds(&dir).unwrap();
        assert_eq!(state.themes.len(), before + CLIPS.len());
        assert_eq!(state.themes[before].name, format!("{} 2", CLIPS[0].name));
        assert_eq!(state.theme, 0);
        state.remove_theme(before);
        state.save_settings().unwrap();
        state.load_settings().unwrap();
        state.add_backgrounds(&dir).unwrap();
        assert_eq!(state.themes.len(), before + CLIPS.len() - 1);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
