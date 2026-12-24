//! Application state: the schedule and what is being previewed and shown.

use crate::{
    backgrounds::CLIPS,
    db::{
        Database,
        bibles::{Bible, Reference, Verse, book_name},
        songs::{Section, Song},
    },
    media::{Media, player::Player},
    slide::{Slide, Theme, playing},
    text::model::{Align, Document},
};
use anyhow::{Context as _, Result};
use gpui_kit::{App, AppContext as _, Context, Entity, Task};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

/// Longer sections are split so the text stays readable from the back row.
const LINES_PER_SLIDE: usize = 6;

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
    pub fn from_scripture(
        reference: Reference,
        passages: &[(Bible, Vec<Verse>)],
        theme: &Theme,
    ) -> Option<Self> {
        let (primary, verses) = passages.first()?;
        let book = book_name(reference.book, &primary.language);
        let versions: Vec<&str> =
            passages.iter().map(|(bible, _)| bible.abbreviation.as_str()).collect();
        let versions = versions.join(" / ");
        let slides: Vec<Slide> = verses
            .iter()
            .map(|verse| {
                let texts: Vec<&str> = passages
                    .iter()
                    .filter_map(|(_, verses)| verses.iter().find(|v| v.verse == verse.verse))
                    .map(|v| v.text.as_str())
                    .collect();
                let mut document = Document::from_plain(&texts.join("\n\n"));
                let count = document.paragraphs.len();
                document.update_paragraphs(0..count, |style| style.align = Align::Left);
                Slide {
                    label: format!("{}:{}", verse.chapter, verse.verse),
                    document,
                    caption: format!("{book} {}:{}  ({versions})", verse.chapter, verse.verse),
                    ..Slide::default()
                }
            })
            .collect();
        let (first, last) = (verses.first()?.verse, verses.last()?.verse);
        let range = if first == last { first.to_string() } else { format!("{first}-{last}") };
        Some(Self {
            title: format!("{book} {}:{range} ({versions})", reference.chapter),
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

    fn step(&mut self, delta: isize) -> bool {
        match self.slide.checked_add_signed(delta) {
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
pub struct ScreenSetup {
    pub role: Role,
    /// Name of a theme that replaces the item's own on this screen.
    #[serde(default)]
    pub theme: Option<String>,
}

/// A countdown that is running on the live screen.
struct Clock {
    slide: (String, usize),
    ends: Instant,
    /// Redraws the screens as the seconds change.
    _tick: Task<()>,
}

#[derive(Default, Serialize, Deserialize)]
struct ScheduleFile {
    version: u32,
    items: Vec<Item>,
}

pub struct AppState {
    pub db: Database,
    pub schedule: Vec<Item>,
    pub selected: Option<usize>,
    pub preview: Option<Cue>,
    pub live: Option<Cue>,
    /// Whether the arrow keys move the live slides rather than the preview.
    pub on_live: bool,
    pub screen: Screen,
    pub themes: Vec<Theme>,
    pub theme: usize,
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
    pub logo: Option<PathBuf>,
    clock: Option<Clock>,
}

impl AppState {
    /// Starts, keeps or stops whatever moves on the live slide. Going through a
    /// song over the same moving background must not restart it.
    pub fn sync_live(&mut self, cx: &mut Context<Self>) {
        let mut wanted: Vec<(Media, bool)> = Vec::new();
        if let (Screen::Show | Screen::Clear, Some(cue)) = (self.screen, &self.live) {
            let overrides = self.screens.values().filter(|setup| setup.role == Role::Audience);
            let themes = overrides
                .map(|setup| self.theme_on(setup, &cue.item))
                .chain([cue.item.theme.clone()]);
            for theme in themes {
                wanted.extend(playing(cue.current(), &theme).filter(|next| !wanted.contains(next)));
            }
        }
        self.players.retain(|player| {
            let player = player.read(cx);
            wanted.iter().any(|(media, looping)| {
                *media == player.media && *looping == player.looping
            })
        });
        for (media, looping) in wanted {
            if self.player(&media, looping, cx).is_none() {
                let player = cx.new(|cx| Player::new(media, looping, cx));
                // Shows a later playback error and the pause state.
                let mut shown = (false, false);
                cx.observe(&player, move |_, player, cx| {
                    let player = player.read(cx);
                    let next = (player.error.is_some(), player.paused());
                    if next != shown {
                        shown = next;
                        cx.notify();
                    }
                })
                .detach();
                self.players.push(player);
            }
        }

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
        let slide = self.live.as_ref()?.current()?;
        Some(match (slide.countdown, self.clock_seconds()) {
            (Some(_), Some(seconds)) => slide.at_clock(seconds),
            _ => slide.clone(),
        })
    }

    /// The look of an item on one screen. Pictures and imported slides bring
    /// their own look, so a screen's theme does not apply to them.
    pub fn theme_on(&self, setup: &ScreenSetup, item: &Item) -> Theme {
        let own_look = item.slides.iter().any(|slide| slide.media.is_some());
        setup
            .theme
            .as_ref()
            .filter(|_| !own_look)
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
        self.screens = self.db.setting("screens")?.unwrap_or_default();
        self.logo = self.db.setting::<Option<PathBuf>>("logo")?.flatten();
        Ok(())
    }

    /// Adds a theme for each background that comes with this version, once:
    /// a theme the operator deleted stays away.
    pub fn add_backgrounds(&mut self, dir: &Path) -> Result<()> {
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
        if known.len() > count {
            self.db.set_setting("themes", &self.themes)?;
            self.db.set_setting("backgrounds", &known)?;
        }
        Ok(())
    }

    pub fn save_settings(&self) -> Result<()> {
        self.db.set_setting("themes", &self.themes)?;
        self.db.set_setting("theme", &self.theme)?;
        self.db.set_setting("screens", &self.screens)?;
        self.db.set_setting("logo", &self.logo)
    }

    /// Adds a theme under a name no other theme has, and selects it.
    pub fn add_theme(&mut self, mut theme: Theme) {
        theme.name = self.free_theme_name(&theme.name, None);
        self.themes.push(theme);
        self.theme = self.themes.len() - 1;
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

    /// Applies an edited theme everywhere it is used, except on what the
    /// congregation is seeing right now.
    pub fn change_theme(&mut self, index: usize, mut theme: Theme) {
        theme.name = self.free_theme_name(&theme.name, Some(index));
        let old = std::mem::replace(&mut self.themes[index], theme.clone()).name;
        let cue = self.preview.iter_mut().map(|cue| &mut cue.item);
        for item in self.schedule.iter_mut().chain(cue).filter(|item| item.theme.name == old) {
            item.theme = theme.clone();
        }
        for setup in self.screens.values_mut().filter(|s| s.theme.as_ref() == Some(&old)) {
            setup.theme = Some(theme.name.clone());
        }
    }

    pub fn remove_theme(&mut self, index: usize) {
        if self.themes.len() > 1 && index < self.themes.len() {
            let name = self.themes.remove(index).name;
            self.theme = self.theme.min(self.themes.len() - 1);
            for setup in self.screens.values_mut().filter(|s| s.theme.as_ref() == Some(&name)) {
                setup.theme = None;
            }
        }
    }

    pub fn new(db: Database) -> Self {
        Self {
            db,
            schedule: Vec::new(),
            selected: None,
            preview: None,
            live: None,
            on_live: false,
            screen: Screen::default(),
            themes: Theme::presets(),
            theme: 0,
            message: None,
            nursery: None,
            stage_message: None,
            players: Vec::new(),
            screens: BTreeMap::new(),
            logo: None,
            clock: None,
        }
    }

    pub fn current_theme(&self) -> &Theme {
        &self.themes[self.theme]
    }

    pub fn song_item(&self, id: i64) -> Result<Item> {
        let song = self.db.song(id)?.context("the song no longer exists")?;
        Ok(Item::from_song(&song, self.current_theme()))
    }

    pub fn scripture_item(&self, reference: Reference, bibles: &[Bible]) -> Result<Option<Item>> {
        let mut passages = Vec::new();
        for bible in bibles {
            passages.push((bible.clone(), self.db.passage(bible.id, reference)?));
        }
        Ok(Item::from_scripture(reference, &passages, self.current_theme()))
    }

    pub fn add(&mut self, item: Item) {
        self.schedule.push(item);
        self.select(self.schedule.len() - 1);
    }

    pub fn select(&mut self, index: usize) {
        if let Some(item) = self.schedule.get(index) {
            self.selected = Some(index);
            self.preview = Some(Cue { item: item.clone(), slide: 0 });
            self.on_live = false;
        }
    }

    /// Selects the item after or before the selected one, if there is any.
    pub fn step_item(&mut self, delta: isize) {
        let next = match self.selected {
            Some(selected) => selected.checked_add_signed(delta),
            None if delta < 0 => self.schedule.len().checked_sub(1),
            None => Some(0),
        };
        if let Some(next) = next {
            self.select(next);
        }
    }

    pub fn remove(&mut self, index: usize) {
        if index < self.schedule.len() {
            self.schedule.remove(index);
            self.selected = match self.selected {
                Some(at) if at == index => None,
                Some(at) if at > index => Some(at - 1),
                other => other,
            };
        }
    }

    pub fn reorder(&mut self, from: usize, to: usize) {
        if from < self.schedule.len() && to < self.schedule.len() && from != to {
            let item = self.schedule.remove(from);
            self.schedule.insert(to, item);
            self.selected = Some(to);
        }
    }

    pub fn show(&mut self, item: Item) {
        self.selected = None;
        self.preview = Some(Cue { item, slide: 0 });
        self.on_live = false;
    }

    pub fn go_live(&mut self) {
        let Some(cue) = self.preview.clone() else { return };
        let same_song = self.live.as_ref().is_some_and(|live| live.item == cue.item);
        if cue.item.kind == Kind::Song && !same_song {
            // A failed log entry must never stop the service.
            if let Err(error) = self.db.conn.execute(
                "INSERT INTO usage_log (song_id, title, ccli) VALUES (?1, ?2, ?3)",
                (cue.item.song, &cue.item.title, &cue.item.ccli),
            ) {
                eprintln!("cannot record song usage: {error}");
            }
        }
        self.live = Some(cue);
        self.on_live = true;
        self.screen = Screen::Show;
        // Showing a countdown again starts it again.
        self.clock = None;
    }

    /// The item the arrow keys move through: whichever was used last.
    pub fn active(&mut self) -> Option<&mut Cue> {
        match self.on_live {
            true => self.live.as_mut().or(self.preview.as_mut()),
            false => self.preview.as_mut().or(self.live.as_mut()),
        }
    }

    pub fn step(&mut self, delta: isize) {
        if let Some(cue) = self.active() {
            cue.step(delta);
        }
    }

    /// Shows a slide of the active item, if it has that many.
    pub fn go_to(&mut self, slide: usize) {
        if let Some(cue) = self.active().filter(|cue| slide < cue.item.slides.len()) {
            cue.slide = slide;
        }
    }

    pub fn toggle_screen(&mut self, screen: Screen) {
        self.screen = if self.screen == screen { Screen::Show } else { screen };
    }

    pub fn save_schedule(&self, path: &Path) -> Result<()> {
        let file = ScheduleFile { version: 1, items: self.schedule.clone() };
        std::fs::write(path, serde_json::to_vec_pretty(&file)?)
            .with_context(|| format!("cannot save {}", path.display()))
    }

    pub fn open_schedule(&mut self, path: &Path) -> Result<()> {
        let bytes =
            std::fs::read(path).with_context(|| format!("cannot open {}", path.display()))?;
        let file: ScheduleFile =
            serde_json::from_slice(&bytes).context("this is not an OpenShow schedule")?;
        anyhow::ensure!(file.version == 1, "schedule version {} is not supported", file.version);
        self.schedule = file.items;
        self.selected = None;
        self.preview = None;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{import::ImportedVerse, media::MediaKind};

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
        let item = state.scripture_item(reference, &bibles).unwrap().unwrap();
        assert_eq!(item.title, "John 3:16 (AAA / BBB)");
        assert_eq!(item.slides[0].document.to_plain(), "first\n\nsecond");
        let missing = Reference { verses: Some((99, 99)), ..reference };
        assert!(state.scripture_item(missing, &bibles).unwrap().is_none());
    }

    #[test]
    fn preview_changes_do_not_reach_the_live_screen() {
        let mut state = state();
        state.add(Item::from_song(&song(), &Theme::default()));
        state.go_live();
        state.step(1);
        assert_eq!(state.live.as_ref().unwrap().slide, 1);
        assert_eq!(state.preview.as_ref().unwrap().slide, 0);
        state.step(-5);
        assert_eq!(state.live.as_ref().unwrap().slide, 1);
        state.toggle_screen(Screen::Black);
        assert_eq!(state.screen, Screen::Black);
        state.toggle_screen(Screen::Black);
        assert_eq!(state.screen, Screen::Show);
        let logged: i64 =
            state.db.conn.query_row("SELECT count(*) FROM usage_log", [], |r| r.get(0)).unwrap();
        assert_eq!(logged, 1);
    }

    #[test]
    fn the_arrow_keys_follow_what_was_used_last() {
        let mut state = state();
        for _ in 0..2 {
            state.add(Item::from_song(&song(), &Theme::default()));
        }
        state.select(0);
        state.go_live();
        // Choosing the next item prepares it without touching the live one.
        state.step_item(1);
        state.step(1);
        let slides = |state: &AppState| {
            (state.preview.as_ref().unwrap().slide, state.live.as_ref().unwrap().slide)
        };
        assert_eq!((state.selected, slides(&state)), (Some(1), (1, 0)));
        state.step_item(1);
        assert_eq!(state.selected, Some(1));
        state.on_live = true;
        state.go_to(1);
        state.go_to(99);
        assert_eq!(slides(&state), (1, 1));
        state.step_item(-1);
        assert_eq!((state.selected, state.on_live), (Some(0), false));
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
    fn theme_changes_reach_the_schedule_but_not_the_live_screen() {
        let mut state = state();
        state.add(Item::from_song(&song(), &state.themes[0].clone()));
        state.go_live();
        let setup = ScreenSetup { role: Role::Audience, theme: Some("Dusk".into()) };
        state.screens.insert("projector".into(), setup);
        let edited = Theme { name: "Ember".into(), size: 60.0, ..state.themes[0].clone() };
        state.change_theme(0, edited);
        // "Ember" is taken by another preset.
        assert_eq!(state.themes[0].name, "Ember 2");
        assert_eq!(state.schedule[0].theme.size, 60.0);
        assert_eq!(state.live.as_ref().unwrap().item.theme.size, 46.0);
        assert_eq!(state.screens["projector"].theme.as_deref(), Some("Ember 2"));
        state.remove_theme(0);
        assert_eq!(state.screens["projector"].theme, None);
    }

    #[test]
    fn a_screen_theme_replaces_text_looks_only() {
        let state = state();
        let setup = ScreenSetup { role: Role::Audience, theme: Some("Paper".into()) };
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
    fn schedules_round_trip() {
        let mut state = state();
        state.add(Item::from_song(&song(), &Theme::default()));
        state.add(Item::from_song(&song(), &Theme::presets()[3]));
        let path = std::env::temp_dir().join(format!("openshow-{}.json", std::process::id()));
        state.save_schedule(&path).unwrap();
        let saved = state.schedule.clone();
        state.remove(0);
        state.open_schedule(&path).unwrap();
        std::fs::remove_file(&path).unwrap();
        assert_eq!(state.schedule, saved);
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
