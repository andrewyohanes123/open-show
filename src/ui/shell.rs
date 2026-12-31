//! The main window: schedule, library, preview and live.

mod alerts;
mod bibles;
mod chrome;
mod home;
mod menus;
mod schedule_file;
mod session;
mod stages;
mod themes;

use super::{
    adjust_editor::{AdjustEditor, AdjustEvent},
    commands::{self, Command, Keys, Run, Scope, key_name},
    palette::{self, Appearance, palette},
    scale,
    shortcuts::{ShortcutsDialog, ShortcutsEvent},
    song_editor::{Looks, SongEditor, SongEditorEvent, Target},
    theme_editor::{AdjustPicture, ThemeChanged, ThemeEditor, theme_tile},
    widgets::*,
};
use crate::{
    app::{AppState, Cue, Item, Kind, Role, Screen, ScreenSetup, SlideView},
    db::{
        bibles::{Bible, Reference, Verse, book_name, parse_passages, passages_of},
        media::MediaEntry,
        songs::{Song, SongSummary},
        data_dir,
    },
    import::{
        ImportedVerse,
        catalog::{self, OFFERS, Source},
        easyworship,
        song_file,
    },
    media::{self, Media, MediaKind, look::Look, tone::Brightness},
    output::{self, OutputView, Place},
    slide::{Ratio, Slide, Theme, slide_view},
};
use gpui_kit::{
    component::{
        input::{Input, InputEvent, InputState},
        menu::{AppMenuBar, ContextMenuExt, PopupMenuItem},
        resizable::{
            ResizablePanelEvent, ResizableState, h_resizable, resizable_panel, v_resizable,
        },
        tooltip::Tooltip,
    },
    prelude::*,
    *,
};
use alerts::AlertTarget;
use bibles::{BibleForm, Picked};
use chrome::Jump;
use home::{Home, OpenRecent};
use menus::Doomed;
use schedule_file::{Next, Saving};
use std::{ops::Range, path::PathBuf};

const SEARCH_LIMIT: u32 = 200;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tab {
    Songs,
    Scriptures,
    Media,
    Presentations,
    Themes,
    Screens,
}

impl Tab {
    const ALL: [(Self, Command); 6] = [
        (Self::Songs, Command::ShowSongs),
        (Self::Scriptures, Command::ShowScriptures),
        (Self::Media, Command::ShowMedia),
        (Self::Presentations, Command::ShowPresentations),
        (Self::Themes, Command::ShowThemes),
        (Self::Screens, Command::ShowScreens),
    ];

    fn command(self) -> Command {
        Self::ALL[self as usize].1
    }

    fn shown_by(command: Command) -> Option<Self> {
        Self::ALL.into_iter().find(|(_, other)| *other == command).map(|(tab, _)| tab)
    }

    /// Whether it holds things that can go live.
    fn is_content(self) -> bool {
        !matches!(self, Self::Themes | Self::Screens)
    }
}

/// Something dragged onto, or within, the schedule.
#[derive(Clone)]
enum Dragged {
    Song(i64, SharedString),
    Entry(usize, SharedString),
}

struct Ghost(SharedString);

impl Render for Ghost {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .px_3()
            .py_1()
            .rounded_md()
            .text_sm()
            .bg(rgb(palette().accent))
            .text_color(rgb(palette().on_accent))
            .child(self.0.clone())
    }
}

/// What imported files become.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Import {
    Media,
    Presentation,
    /// Media, and a theme with each of them behind the text.
    Themes,
}

/// A dialog in front of the window.
enum Overlay {
    Shortcuts { dialog: Entity<ShortcutsDialog>, _events: Subscription },
    Alerts,
    /// Asks before unsaved changes are dropped.
    Unsaved(Next),
    /// Asks before a file from outside closes the editor.
    LeaveEditor(PathBuf),
    /// Details of a Bible that is imported or renamed.
    Bible(Box<BibleForm>),
    /// Asks before a Bible is removed.
    RemoveBible(Bible),
    /// Themes that get the style of another one, and whether its colours, too.
    CopyStyle { from: usize, chosen: Vec<usize>, colors: bool },
    /// Asks before something is deleted from the library.
    Delete(Doomed),
    /// Brightness, contrast and colour of a picture or video.
    Adjust { dialog: Entity<AdjustEditor>, _events: Subscription },
}

/// What an adjustment is for.
#[derive(Clone, Copy)]
enum Adjusted {
    /// An entry of the library, and items that show it for itself.
    Media(i64),
    /// The picture behind the current theme.
    Theme,
}

pub struct Shell {
    state: Entity<AppState>,
    focus: FocusHandle,
    /// Panel sizes, kept here so they survive a visit to the editor.
    splits: [Entity<ResizableState>; 3],
    /// What the panels start with: width of the schedule, height of the
    /// library if it was chosen, and the share of Preview.
    start: (f32, Option<f32>, f32),
    layout_timer: Option<Task<()>>,
    tab: Tab,
    song_search: Entity<InputState>,
    songs: Vec<SongSummary>,
    song: Option<i64>,
    /// Media that came with an EasyWorship profile, offered but not yet added.
    found: Vec<easyworship::Resource>,
    verse_search: Entity<InputState>,
    bibles: Vec<Bible>,
    /// Chosen translations in display order; at most two.
    versions: Vec<i64>,
    verses: Vec<Verse>,
    picked: Picked,
    /// Bible whose licence is being shown before it is added.
    offer: Option<usize>,
    media: Vec<MediaEntry>,
    media_selected: Option<i64>,
    trim: [Entity<InputState>; 2],
    presentations: Vec<(i64, Item)>,
    /// The slides of the preview and live areas, and which one they last showed.
    strips: [(ScrollHandle, Option<usize>); 2],
    /// What the wheel turned with Ctrl, until it is enough for another size.
    wheel: f32,
    schedule_scroll: (ScrollHandle, Option<usize>),
    /// An item of a schedule, to be pasted into this one or another.
    copied: Option<Item>,
    /// The status, if it is about the last thing that was done.
    note: Option<SharedString>,
    /// The entry before which something dragged over the schedule would land.
    landing: Option<usize>,
    song_scroll: UniformListScrollHandle,
    verse_scroll: UniformListScrollHandle,
    theme_scroll: (ScrollHandle, Option<usize>),
    alert: Entity<InputState>,
    alert_target: AlertTarget,
    menu_bar: Entity<AppMenuBar>,
    overlay: Option<Overlay>,
    /// Covers the schedule, the stages and the library while it is shown.
    home: Option<Home>,
    song_editor: Option<(Entity<SongEditor>, Subscription)>,
    theme_editor: Entity<ThemeEditor>,
    /// Length of a new countdown, and the address of a page to capture.
    countdown: Entity<InputState>,
    page: Entity<InputState>,
    output_on: bool,
    outputs: Vec<OutputWindow>,
    /// Lets an output with the keyboard give commands.
    runner: output::Runner,
    jump: Option<Jump>,
    /// The file the schedule was opened from or saved to, and its contents.
    schedule_path: Option<PathBuf>,
    saved: Vec<Item>,
    saving: Saving,
    opening: Option<Task<()>>,
    /// Counts the schedules, to tell them apart.
    session: usize,
    /// Waits until a dialog is closed.
    to_open: Option<PathBuf>,
    status: Option<SharedString>,
    _subscriptions: Vec<Subscription>,
}

impl Shell {
    pub fn new(state: Entity<AppState>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let mut input = |placeholder: &'static str| {
            cx.new(|cx| InputState::new(window, cx).placeholder(placeholder))
        };
        let song_search = input("Search title, number or words");
        let verse_search = input("John 3:16; mzm 23:1-3 or a word");
        let alert = input("Type the message, then press Enter");
        let trim = [input("Start (s)"), input("End (s)")];
        let (countdown, page) = (input("5:00"), input("Web address"));
        let theme = state.read(cx).current_theme().clone();
        let theme_editor = cx.new(|cx| ThemeEditor::new(theme, window, cx));
        let subscriptions = vec![
            cx.subscribe_in(&theme_editor, window, |this, _, changed: &ThemeChanged, window, cx| {
                let theme = changed.0.clone();
                this.configure(window, cx, |state| state.change_theme(state.theme, theme));
            }),
            cx.subscribe_in(&theme_editor, window, |this, _, asked: &AdjustPicture, window, cx| {
                this.adjust(&asked.0, Adjusted::Theme, window, cx);
            }),
            cx.observe_in(&state, window, |this, _, window, cx| {
                this.follow_slides(cx);
                this.follow_theme(window, cx);
                cx.notify();
            }),
            cx.subscribe(&song_search, |this, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    this.find_songs(cx);
                }
            }),
            cx.subscribe(&verse_search, |this, _, event: &InputEvent, cx| match event {
                InputEvent::Change => this.find_verses(cx),
                InputEvent::PressEnter { .. } => {
                    this.preview_reference(cx);
                }
                _ => {}
            }),
            cx.subscribe_in(&alert, window, |this, _, event: &InputEvent, window, cx| {
                if matches!(event, InputEvent::PressEnter { .. }) {
                    this.show_alert(window, cx);
                }
            }),
            cx.observe_window_appearance(window, |_, window, cx| {
                let chosen = cx.try_global::<Appearance>().copied().unwrap_or_default();
                palette::apply(chosen, window.appearance(), cx);
            }),
        ];
        // Before the menus and fields see it, so `V 2 Enter` stays together.
        let (shell, own) = (cx.weak_entity(), window.window_handle());
        cx.intercept_keystrokes(move |event, window, cx| {
            let swapped = shell.read_with(cx, |shell, cx| shell.leaves_output(event, window, cx));
            if swapped.unwrap_or(false) {
                let shell = shell.clone();
                cx.defer(move |cx| {
                    let _ = own.update(cx, |_, window, cx| {
                        shell.update(cx, |shell, cx| shell.swap_screens(window, cx))
                    });
                });
                cx.stop_propagation();
                return;
            }
            let taken = shell.update(cx, |shell, cx| {
                let main = window.window_handle() == own;
                if shell.overlay.is_some() {
                    return main && shell.leave_overlay(&event.keystroke, window, cx);
                }
                let main = main && shell.focus.is_focused(window);
                if main && shell.home.is_some() {
                    return shell.home_key(&event.keystroke, cx);
                }
                (main || shell.is_swapped(window)) && shell.jump_key(&event.keystroke, cx)
            });
            if taken.unwrap_or(false) {
                cx.stop_propagation();
            }
        })
        .detach();
        cx.observe_window_bounds(window, |this, window, cx| {
            this.follow_screen(window, cx);
            // Measured once the new size is on the screen.
            cx.on_next_frame(window, |this, window, cx| {
                this.fit_panels(window, cx);
                this.remember_layout_soon(window, cx);
            });
        })
        .detach();
        cx.observe_window_display(window, |this, window, cx| this.follow_screen(window, cx)).detach();
        let (shell, own) = (cx.weak_entity(), window.window_handle());
        cx.observe_displays(move |_, cx| {
            let shell = shell.clone();
            cx.defer(move |cx| {
                let _ = own.update(cx, |_, window, cx| {
                    shell.update(cx, |shell, cx| shell.displays_changed(window, cx))
                });
            });
        })
        .detach();
        let shell = cx.weak_entity();
        let runner: output::Runner = std::rc::Rc::new(move |command, cx| {
            let shell = shell.clone();
            // Deferred, as the command may close the window it came from.
            cx.defer(move |cx| {
                let _ = own.update(cx, |_, window, cx| {
                    shell.update(cx, |shell, cx| shell.run(command, window, cx))
                });
            });
        });
        let shell = cx.weak_entity();
        cx.on_window_closed(move |cx, id| {
            // Deferred, as the shell itself may be the one closing the window.
            let shell = shell.clone();
            cx.defer(move |cx| {
                let _ = shell.update(cx, |shell, cx| shell.window_closed(id, cx));
            });
        })
        .detach();
        let prefs = state.read(cx).prefs.clone();
        chrome::load_menus(&prefs, cx);
        let tab = Command::by_id(&prefs.tab).and_then(Tab::shown_by).unwrap_or(Tab::Songs);
        let mut this = Self {
            state,
            focus: cx.focus_handle(),
            splits: [(); 3].map(|_| cx.new(|_| ResizableState::default())),
            start: (
                prefs.schedule.unwrap_or_else(|| sized(270.0).into()),
                prefs.library,
                prefs.preview.unwrap_or(0.5).clamp(0.1, 0.9),
            ),
            layout_timer: None,
            tab,
            song_search,
            songs: Vec::new(),
            song: None,
            found: Vec::new(),
            verse_search,
            bibles: Vec::new(),
            versions: Vec::new(),
            verses: Vec::new(),
            picked: Picked::default(),
            offer: None,
            media: Vec::new(),
            media_selected: None,
            trim,
            presentations: Vec::new(),
            theme_scroll: Default::default(),
            strips: Default::default(),
            wheel: 0.0,
            schedule_scroll: Default::default(),
            copied: None,
            note: None,
            landing: None,
            song_scroll: UniformListScrollHandle::new(),
            verse_scroll: UniformListScrollHandle::new(),
            alert,
            alert_target: AlertTarget::Live,
            menu_bar: AppMenuBar::new(cx),
            overlay: None,
            home: None,
            song_editor: None,
            theme_editor,
            countdown,
            page,
            output_on: false,
            outputs: Vec::new(),
            runner,
            jump: None,
            schedule_path: None,
            saved: Vec::new(),
            saving: Saving::default(),
            opening: None,
            session: 0,
            to_open: None,
            status: None,
            _subscriptions: subscriptions,
        };
        this.watch_session(window, cx);
        this.show_home(cx);
        this.load_bibles(cx);
        this.find_songs(cx);
        this.load_media(cx);
        // Under Wayland a window learns its scale only after it has opened.
        if !scale::on_wayland() {
            scale::follow(window, cx);
        }
        this.follow_ratio(window, cx);
        window.focus(&this.focus, cx);
        this
    }

    /// Suits the window to the screen it is on, which it may only know now.
    fn follow_screen(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        scale::follow(window, cx);
        self.follow_ratio(window, cx);
    }

    /// Shows slides in the proportions the audience sees.
    fn follow_ratio(&mut self, window: &Window, cx: &mut Context<Self>) {
        let displays = self.displays(window, cx);
        let audience = |display: &&Display| display.role == Role::Audience;
        let ratio = displays
            .iter()
            .filter(audience)
            .find(|display| !display.operator)
            .or_else(|| displays.iter().find(audience))
            .or_else(|| displays.iter().find(|display| display.operator))
            .map_or(Ratio::default(), Display::ratio);
        self.state.update(cx, |state, cx| {
            if state.ratio != ratio {
                state.ratio = ratio;
                cx.notify();
            }
        });
    }

    fn report<T>(&mut self, result: anyhow::Result<T>, cx: &mut Context<Self>) -> Option<T> {
        cx.notify();
        match result {
            Ok(value) => Some(value),
            Err(error) => {
                self.status = Some(format!("{error:#}").into());
                None
            }
        }
    }

    /// Reads song files, ZIPs of them, and anything EasyWorship writes.
    fn import_songs(&mut self, window: &Window, cx: &mut Context<Self>) {
        self.choose_files(true, window, cx, |this, paths, _, cx| this.read_songs(paths, cx));
    }

    fn read_songs(&mut self, paths: Vec<PathBuf>, cx: &mut Context<Self>) {
        self.status = Some("Importing songs…".into());
        cx.notify();
        cx.spawn(async move |this, cx| {
            let work = cx.background_spawn(async move {
                let mut all = easyworship::Profile::default();
                for path in paths {
                    let read = if easyworship::recognises(&path) {
                        easyworship::open(&path)
                    } else {
                        song_file::read(&path).map(|(songs, problems)| {
                            easyworship::Profile { songs, problems, files: Vec::new() }
                        })
                    };
                    match read {
                        Ok(read) => {
                            all.songs.extend(read.songs);
                            all.files.extend(read.files);
                            all.problems.extend(read.problems);
                        }
                        Err(error) => {
                            let name = path.file_name().unwrap_or_default().to_string_lossy();
                            all.problems.push(format!("{name}: {error:#}"));
                        }
                    }
                }
                all
            });
            let read = work.await;
            let _ = this.update(cx, |this, cx| {
                let easyworship::Profile { songs, files, problems } = read;
                let count = songs.len();
                let added = this.state.update(cx, |state, _| state.db.import_songs(songs));
                let Some(added) = this.report(added, cx) else { return };
                let mut status = format!("{added} songs imported");
                if added < count {
                    status += &format!(", {} already there", count - added);
                }
                if let Some(first) = problems.first() {
                    status += &format!(", {} not read ({first})", problems.len());
                }
                this.status = Some(status.into());
                this.found = files;
                this.find_songs(cx);
                cx.notify();
            });
        })
        .detach();
    }

    /// Saves every song as a profile for EasyWorship.
    fn export_songs(&mut self, cx: &mut Context<Self>) {
        self.choose_new_file("OpenShow.ewprofile", "ewprofile", cx, |this, path, cx| {
            this.status = Some("Exporting songs…".into());
            let songs = this.state.read(cx).db.all_songs();
            let Some(songs) = this.report(songs, cx) else { return };
            let target = path.clone();
            let work = cx.background_spawn(async move {
                let name = target.file_stem().unwrap_or_default().to_string_lossy().into_owned();
                easyworship::export(&target, &name, &songs)
            });
            cx.spawn(async move |this, cx| {
                let count = work.await;
                let _ = this.update(cx, |this, cx| {
                    if let Some(count) = this.report(count, cx) {
                        this.status =
                            Some(format!("{count} songs saved to {}", path.display()).into());
                    }
                });
            })
            .detach();
        });
    }

    /// Adds the pictures, videos and presentations of an imported profile.
    fn add_found(&mut self, cx: &mut Context<Self>) {
        let found = std::mem::take(&mut self.found);
        cx.spawn(async move |this, cx| {
            let mut problems = Vec::new();
            let total = found.len();
            for (index, file) in found.into_iter().enumerate() {
                let title = std::path::Path::new(&file.name);
                let title = title.file_stem().unwrap_or_default().to_string_lossy().into_owned();
                let _ = this.update(cx, |this, cx| {
                    this.status = Some(format!("Adding {} of {total}: {title}", index + 1).into());
                    cx.notify();
                });
                let presentation = file.is_presentation();
                let work = cx.background_spawn(async move {
                    let path = file.fetch(&data_dir()?.join("imported"))?;
                    import_file(&path, presentation)
                });
                let result = work.await;
                let _ = this.update(cx, |this, cx| {
                    problems.extend(this.store_files(title, presentation, result, cx));
                });
            }
            let _ = this.update(cx, |this, cx| this.imported(problems, cx));
        })
        .detach();
    }

    fn store_files(
        &mut self,
        title: String,
        presentation: bool,
        files: anyhow::Result<Vec<Media>>,
        cx: &mut Context<Self>,
    ) -> Option<String> {
        let db = &self.state.read(cx).db;
        let stored = files.and_then(|files| {
            if presentation {
                let mut item = Item::from_media(title.clone(), Kind::Presentation, files);
                for slide in &mut item.slides {
                    // Notes placed on the picture have to stay there.
                    let picture = slide.media.as_ref().and_then(Media::still);
                    let picture = picture.and_then(|path| image::image_dimensions(path).ok());
                    slide.ratio = picture.map_or(Ratio::default(), |(width, height)| {
                        Ratio::of(size(px(width as f32), px(height as f32)))
                    });
                }
                return db.save_presentation(None, &item).map(|_| ());
            }
            files.iter().try_for_each(|file| db.add_media(&title, file).map(|_| ()))
        });
        self.load_media(cx);
        stored.err().map(|error| format!("{title}: {error:#}"))
    }

    fn imported(&mut self, problems: Vec<String>, cx: &mut Context<Self>) {
        let done = "Import finished".to_owned();
        let status = if problems.is_empty() { done } else { problems.join("; ") };
        self.status = Some(status.into());
        cx.notify();
    }

    fn find_songs(&mut self, cx: &mut Context<Self>) {
        let query = self.song_search.read(cx).value();
        let found = self.state.read(cx).db.search_songs(&query);
        if let Some(songs) = self.report(found, cx) {
            self.songs = songs;
        }
    }

    fn find_verses(&mut self, cx: &mut Context<Self>) {
        let query = self.verse_search.read(cx).value();
        let Some(&bible) = self.versions.first() else { return };
        let db = &self.state.read(cx).db;
        let typed = parse_passages(&query).known;
        let found = if typed.is_empty() {
            db.search_verses(bible, &query, SEARCH_LIMIT)
        } else {
            let passages = typed.iter().map(|reference| db.passage(bible, *reference));
            passages.collect::<anyhow::Result<Vec<_>>>().map(|passages| passages.concat())
        };
        if let Some(verses) = self.report(found, cx) {
            self.verses = verses;
            self.picked = Picked::default();
        }
    }

    /// Prepares the passages that are typed. Returns `false`, and says why, if
    /// one of them does not exist.
    fn preview_reference(&mut self, cx: &mut Context<Self>) -> bool {
        let typed = parse_passages(&self.verse_search.read(cx).value());
        self.picked = Picked::default();
        match (typed.known.as_slice(), typed.unknown) {
            // Those are words to search for.
            ([], _) => true,
            (_, Some(unknown)) => {
                self.status = Some(format!("“{unknown}” is not a passage").into());
                cx.notify();
                false
            }
            (known, None) => self.preview_scripture(known, cx),
        }
    }

    /// These passages as one item, if the translation has them all. Otherwise
    /// says why not.
    fn scripture(&mut self, references: &[Reference], cx: &mut Context<Self>) -> Option<Item> {
        let chosen: Vec<Bible> = self
            .versions
            .iter()
            .filter_map(|id| self.bibles.iter().find(|bible| bible.id == *id).cloned())
            .collect();
        let item = self.state.read(cx).scripture_item(references, &chosen);
        let item = self.report(item, cx)?;
        if item.is_none() {
            let missing = match references.len() {
                1 => "That passage is not in this translation",
                _ => "One of these passages is not in this translation",
            };
            self.status = Some(missing.into());
            cx.notify();
        }
        item
    }

    /// Prepares these passages as one item. Returns whether that was possible.
    fn preview_scripture(&mut self, references: &[Reference], cx: &mut Context<Self>) -> bool {
        let Some(item) = self.scripture(references, cx) else {
            return false;
        };
        self.state.update(cx, |state, cx| {
            state.show(item);
            cx.notify();
        });
        true
    }

    /// Prepares a song. Returns whether that was possible.
    fn preview_song(&mut self, id: i64, cx: &mut Context<Self>) -> bool {
        self.song = Some(id);
        let item = self.state.read(cx).song_item(id);
        let Some(item) = self.report(item, cx) else {
            return false;
        };
        self.state.update(cx, |state, cx| {
            state.show(item);
            cx.notify();
        });
        true
    }

    fn schedule_song(&mut self, id: i64, cx: &mut Context<Self>) {
        let item = self.state.read(cx).song_item(id);
        if let Some(item) = self.report(item, cx) {
            self.add_to_schedule(item, cx);
        }
    }

    fn add_to_schedule(&mut self, item: Item, cx: &mut Context<Self>) {
        self.insert_in_schedule(self.state.read(cx).schedule.len(), item, cx);
    }

    fn insert_in_schedule(&mut self, index: usize, item: Item, cx: &mut Context<Self>) {
        self.state.update(cx, |state, cx| {
            state.insert(index, item);
            // It may be far below what is live.
            self.schedule_scroll.0.scroll_to_item(index);
            cx.notify();
        });
    }

    /// Shows the current theme in its editor and among the others, whenever it
    /// is another one than before.
    fn follow_theme(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let state = self.state.read(cx);
        let (handle, shown) = &mut self.theme_scroll;
        if *shown == Some(state.theme) {
            return;
        }
        *shown = Some(state.theme);
        handle.scroll_to_item(state.theme);
        let theme = state.current_theme().clone();
        self.theme_editor.update(cx, |editor, cx| editor.set_theme(theme, window, cx));
    }

    /// Scrolls each strip to its current slide, but only when that changed, so
    /// the operator can still browse ahead by hand.
    fn follow_slides(&mut self, cx: &App) {
        let state = self.state.read(cx);
        let (handle, shown) = &mut self.schedule_scroll;
        if *shown != state.selected() {
            *shown = state.selected();
            if let Some(index) = state.selected() {
                handle.scroll_to_item(index);
            }
        }
        let slides = [&state.preview, &state.live].map(|cue| cue.as_ref().map(|cue| cue.slide));
        for ((handle, shown), slide) in self.strips.iter_mut().zip(slides) {
            if *shown != slide {
                *shown = slide;
                if let Some(slide) = slide {
                    handle.scroll_to_item(slide);
                }
            }
        }
    }

    fn load_media(&mut self, cx: &mut Context<Self>) {
        let db = &self.state.read(cx).db;
        let (media, presentations) = (db.media(), db.presentations());
        if let Some(media) = self.report(media, cx) {
            self.media_selected =
                self.media_selected.filter(|id| media.iter().any(|entry| entry.id == *id));
            self.media = media;
        }
        if let Some(presentations) = self.report(presentations, cx) {
            self.presentations = presentations;
        }
    }

    /// Imports chosen files one by one, off the main thread.
    fn import_files(&mut self, into: Import, window: &mut Window, cx: &mut Context<Self>) {
        self.choose_files(true, window, cx, move |this, paths, window, cx| {
            this.read_files(into, paths, window, cx)
        });
    }

    fn read_files(
        &mut self,
        into: Import,
        paths: Vec<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        cx.spawn_in(window, async move |this, cx| {
            let presentation = into == Import::Presentation;
            let mut problems = Vec::new();
            for path in paths {
                let title = path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
                let _ = this.update(cx, |this, cx| {
                    this.status = Some(format!("Importing {title}…").into());
                    cx.notify();
                });
                let work = cx.background_spawn(async move {
                    let files = import_file(&path, presentation)?;
                    let themes = into == Import::Themes;
                    let looks = files.iter().filter(|_| themes).map(Look::of);
                    let looks = looks.collect::<anyhow::Result<Vec<_>>>()?;
                    anyhow::Ok((files, looks))
                });
                let result = work.await;
                let _ = this.update_in(cx, |this, window, cx| {
                    let result = result.map(|(files, looks)| {
                        for (file, look) in files.iter().zip(looks) {
                            this.theme_from(&title, file.clone(), look, window, cx);
                        }
                        files
                    });
                    problems.extend(this.store_files(title, presentation, result, cx));
                });
            }
            let _ = this.update(cx, |this, cx| this.imported(problems, cx));
        })
        .detach();
    }

    /// Adds the current theme once more, with something else behind the text.
    fn theme_from(
        &mut self,
        title: &str,
        media: Media,
        look: Look,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.configure(window, cx, |state| {
            let theme = state.current_theme().behind(media, look);
            state.add_theme(Theme { name: title.to_owned(), ..theme });
        });
        self.show_tab(Tab::Themes, cx);
    }

    fn save_usage_report(&mut self, cx: &mut Context<Self>) {
        self.choose_new_file("song-usage.csv", "csv", cx, |this, path, cx| {
            let csv = this.state.read(cx).db.usage_csv();
            let saved = csv.and_then(|csv| Ok(std::fs::write(&path, csv)?));
            if this.report(saved, cx).is_some() {
                this.status = Some(format!("Saved {}", path.display()).into());
            }
        });
    }

    fn select_media(&mut self, id: i64, window: &mut Window, cx: &mut Context<Self>) {
        let Some(entry) = self.media.iter().find(|entry| entry.id == id).cloned() else { return };
        self.media_selected = Some(id);
        let seconds = |ms: u64| format!("{}", ms as f64 / 1000.0);
        let start = Some(entry.media.trim_start_ms).filter(|ms| *ms > 0).map(seconds);
        let values = [start, entry.media.trim_end_ms.map(seconds)];
        for (field, value) in self.trim.iter().zip(values) {
            field.update(cx, |field, cx| field.set_value(value.unwrap_or_default(), window, cx));
        }
        self.change(cx, |state| {
            state.show(Item::from_media(entry.title, Kind::Media, vec![entry.media]))
        });
    }

    fn save_trim(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.media_selected else { return };
        let read = |field: &Entity<InputState>| -> anyhow::Result<Option<u64>> {
            let text = field.read(cx).value().trim().replace(',', ".");
            if text.is_empty() {
                return Ok(None);
            }
            let seconds: f64 = text.parse().map_err(|_| anyhow::anyhow!("{text} is not a time"))?;
            anyhow::ensure!(seconds >= 0.0 && seconds.is_finite(), "{text} is not a time");
            Ok(Some((seconds * 1000.0) as u64))
        };
        let times = read(&self.trim[0]).and_then(|start| Ok((start, read(&self.trim[1])?)));
        let saved = times.and_then(|(start, end)| {
            self.keep(cx, |state| state.trim_media(id, start.unwrap_or(0), end))
        });
        if self.report(saved, cx).is_some() {
            self.status = Some("Trim saved".into());
            self.load_media(cx);
            self.select_media(id, window, cx);
        }
    }

    fn adjust(&mut self, media: &Media, what: Adjusted, window: &mut Window, cx: &mut Context<Self>) {
        let dialog = cx.new(|cx| AdjustEditor::new(media, cx));
        let events = cx.subscribe_in(&dialog, window, move |this, _, event, window, cx| {
            this.close_overlay(window, cx);
            let AdjustEvent::Done(adjust) = *event else { return };
            match what {
                Adjusted::Theme => {
                    this.theme_editor.update(cx, |editor, cx| editor.adjust(adjust, cx))
                }
                Adjusted::Media(id) => {
                    let saved = this.keep(cx, |state| state.adjust_media(id, adjust));
                    if this.report(saved, cx).is_some() {
                        this.load_media(cx);
                        this.select_media(id, window, cx);
                    }
                }
            }
        });
        self.open_overlay(Overlay::Adjust { dialog, _events: events }, window, cx);
    }

    /// Adds a theme like the current one with this picture or video behind the
    /// text.
    fn use_as_background(&mut self, id: i64, window: &mut Window, cx: &mut Context<Self>) {
        let entry = self.media.iter().find(|entry| entry.id == id);
        let Some(entry) = entry.filter(|entry| entry.media.kind != MediaKind::Audio).cloned() else {
            return;
        };
        let media = entry.media.clone();
        // Large photos take a moment to read.
        let look = cx.background_spawn(async move { Look::of(&media).unwrap_or_default() });
        cx.spawn_in(window, async move |this, cx| {
            let look = look.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.theme_from(&entry.title, entry.media, look, window, cx);
                cx.notify();
            });
        })
        .detach();
    }

    fn use_as_logo(&mut self, id: i64, window: &mut Window, cx: &mut Context<Self>) {
        let entry = self.media.iter().find(|entry| entry.id == id);
        let Some(path) = entry.map(|entry| entry.media.path.clone()) else {
            return;
        };
        // Choosing the current logo again goes back to the built-in one.
        self.configure(window, cx, |state| {
            let logo = Some(path).filter(|path| state.logo.as_ref() != Some(path));
            state.set_logo(logo);
        });
    }

    fn show_countdown(&mut self, cx: &mut Context<Self>) {
        let text = self.countdown.read(cx).value().trim().to_owned();
        let text = if text.is_empty() { "5:00".to_owned() } else { text };
        let (minutes, seconds) = text.split_once(':').unwrap_or((&text, "0"));
        match (minutes.parse::<u32>(), seconds.parse::<u32>()) {
            (Ok(minutes @ 0..=999), Ok(seconds @ 0..=59)) if minutes + seconds > 0 => {
                self.change(cx, |state| {
                    let theme = state.current_theme().clone();
                    state.show(Item::countdown(minutes * 60 + seconds, &theme));
                });
            }
            _ => self.status = Some(format!("{text} is not a time; try 5 or 4:30").into()),
        }
        cx.notify();
    }

    fn capture_page(&mut self, cx: &mut Context<Self>) {
        let address = self.page.read(cx).value().trim().to_owned();
        if address.is_empty() {
            return;
        }
        self.status = Some(format!("Capturing {address}…").into());
        cx.notify();
        let page = address.clone();
        let work = cx.background_spawn(async move { media::capture_page(&page) });
        cx.spawn(async move |this, cx| {
            let captured = work.await;
            let _ = this.update(cx, |this, cx| {
                let db = &this.state.read(cx).db;
                let stored = captured.and_then(|media| db.add_media(&address, &media));
                if this.report(stored, cx).is_some() {
                    this.status = Some(format!("Captured {address}").into());
                    this.load_media(cx);
                }
            });
        })
        .detach();
    }

    /// Changes themes or screens and remembers the result.
    fn configure(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        change: impl FnOnce(&mut AppState),
    ) {
        self.change(cx, change);
        let state = self.state.read(cx);
        let (saved, theme) = (state.save_settings(), state.current_theme().clone());
        self.report(saved, cx);
        self.theme_editor.update(cx, |editor, cx| editor.set_theme(theme, window, cx));
        self.sync_outputs(window, cx);
    }

    /// Says in the status bar what was just done. The next change clears it, so
    /// that it never seems to be about that one.
    fn note(&mut self, text: impl Into<SharedString>, cx: &mut Context<Self>) {
        self.status = Some(text.into());
        self.note = self.status.clone();
        cx.notify();
    }

    /// Changes something in the library.
    fn keep<T>(
        &mut self,
        cx: &mut Context<Self>,
        change: impl FnOnce(&mut AppState) -> anyhow::Result<T>,
    ) -> anyhow::Result<T> {
        let mut kept = None;
        self.change(cx, |state| kept = Some(change(state)));
        kept.expect("the change was just made")
    }

    fn change(&mut self, cx: &mut Context<Self>, change: impl FnOnce(&mut AppState)) {
        if self.note.take().is_some_and(|note| self.status.as_ref() == Some(&note)) {
            self.status = None;
        }
        self.state.update(cx, |state, cx| {
            change(state);
            state.sync_live(cx);
            cx.notify();
        });
    }

    fn edit(
        &mut self,
        song: Song,
        slides: Option<Vec<Slide>>,
        target: Target,
        theme: Theme,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let state = self.state.read(cx);
        // A song in the library has no theme of its own.
        let themes = if target == Target::Library { Vec::new() } else { state.themes.clone() };
        let looks = Looks { theme, themes, screen: state.ratio };
        let editor = cx.new(|cx| SongEditor::new(song, slides, target, looks, window, cx));
        let subscription =
            cx.subscribe_in(&editor, window, |this, _, event: &SongEditorEvent, window, cx| {
                match event {
                    SongEditorEvent::Save { song, slides, theme, target } => {
                        this.store(song, slides, theme, *target, cx)
                    }
                    SongEditorEvent::Cancel => {}
                    SongEditorEvent::CloseWindow => return this.close(window, cx),
                }
                this.song_editor = None;
                window.focus(&this.focus, cx);
                cx.notify();
            });
        self.song_editor = Some((editor, subscription));
        cx.notify();
    }

    fn store(
        &mut self,
        song: &Song,
        slides: &[Slide],
        theme: &Theme,
        target: Target,
        cx: &mut Context<Self>,
    ) {
        match target {
            Target::Library => {
                let saved = self.keep(cx, |state| state.save_song(song));
                if let Some(id) = self.report(saved, cx) {
                    self.find_songs(cx);
                    self.preview_song(id, cx);
                }
            }
            Target::Schedule(index) => self.change(cx, |state| {
                if let Some(entry) = state.schedule.get(index) {
                    state.replace(index, entry.edited(song, slides, theme));
                }
            }),
            Target::Presentation(id) => {
                let item = Item::from_deck(&song.title, slides.to_vec(), theme);
                let saved = self.keep(cx, |state| state.save_presentation(id, &item));
                if self.report(saved, cx).is_some() {
                    self.load_media(cx);
                    self.change(cx, |state| state.show(item));
                }
            }
        }
    }

    fn edit_library_song(&mut self, id: i64, window: &mut Window, cx: &mut Context<Self>) {
        let song = self.state.read(cx).db.song(id);
        if let Some(Some(song)) = self.report(song, cx) {
            let theme = self.state.read(cx).current_theme().clone();
            self.edit(song, None, Target::Library, theme, window, cx);
        }
    }

    fn edit_presentation(&mut self, id: i64, window: &mut Window, cx: &mut Context<Self>) {
        let Some((_, item)) = self.presentations.iter().find(|(known, _)| *known == id) else {
            return;
        };
        let (item, theme) = (item.clone(), item.theme.clone());
        let deck = Song { title: item.title, ..Song::default() };
        let target = Target::Presentation(Some(id));
        self.edit(deck, Some(item.slides), target, theme, window, cx);
    }

    fn edit_entry(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let state = self.state.read(cx);
        let Some(item) = state.schedule.get(index) else { return };
        let (slides, sections) = match item.kind {
            Kind::Presentation => (Some(item.slides.clone()), Vec::new()),
            _ => match item.sections() {
                Some(sections) => (None, sections),
                None => return,
            },
        };
        let theme = item.theme.clone();
        let details = item.song.and_then(|id| state.db.song(id).ok().flatten());
        let details =
            details.unwrap_or_else(|| Song { ccli: item.ccli.clone(), ..Song::default() });
        let song = Song { title: item.title.clone(), sections, ..details };
        self.edit(song, slides, Target::Schedule(index), theme, window, cx);
    }

    fn toggle_output(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.output_on = !self.output_on;
        self.sync_outputs(window, cx);
        cx.notify();
    }

    /// Shows slides in another ratio to the audience. Until there is one, the
    /// operator's own display counts, as for the previews.
    fn set_ratio(&mut self, ratio: Ratio, window: &mut Window, cx: &mut Context<Self>) {
        let mut displays = self.displays(window, cx);
        let audience = displays.iter().any(|display| display.role == Role::Audience);
        displays.retain(|display| match audience {
            true => display.role == Role::Audience,
            false => display.operator,
        });
        self.configure(window, cx, |state| {
            for display in displays {
                let own = Ratio::of(display.display.bounds().size);
                state.screens.entry(display.key).or_default().set_ratio(ratio, own);
            }
        });
    }

    /// All displays with their setup. The operator's own display stays free
    /// unless it was chosen, or is the only one; it then gets a window.
    fn displays(&self, window: &Window, cx: &App) -> Vec<Display> {
        let operator = window.display(cx).map(|display| display.id());
        let mut displays = cx.displays();
        // The system lists them in a different order every time.
        displays.sort_by_key(|display| {
            let origin = display.bounds().origin;
            (f32::from(origin.x) as i32, f32::from(origin.y) as i32, output::display_key(display))
        });
        let alone = displays.len() == 1;
        let screens = &self.state.read(cx).screens;
        displays
            .into_iter()
            .map(|display| {
                let operator = alone || Some(display.id()) == operator;
                let key = output::display_key(&display);
                let setup = screens.get(&key).cloned().unwrap_or_default();
                let usual = if operator && !alone { Role::Off } else { Role::Audience };
                let role = setup.role.unwrap_or(usual);
                Display { key, display, operator, role, setup }
            })
            .collect()
    }

    /// Opens and closes output windows to match the switch and the setup.
    fn sync_outputs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.follow_ratio(window, cx);
        let mut wanted = self.displays(window, cx);
        wanted.retain(|display| self.output_on && display.role != Role::Off);
        self.close_outputs_except(&wanted, cx);
        for display in wanted {
            let place = if display.operator { Place::Window } else { Place::Screen };
            self.open_output(display, place, cx);
        }
    }

    /// Follows a projector being unplugged and connected again, without the
    /// operator having to do anything in the middle of a service.
    fn displays_changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.follow_ratio(window, cx);
        let mut wanted = self.displays(window, cx);
        wanted.retain(|display| self.output_on && display.role != Role::Off);
        self.close_outputs_except(&wanted, cx);
        // Losing the projector must not throw a window over the controls.
        for display in wanted.into_iter().filter(|display| !display.operator) {
            self.open_output(display, Place::Screen, cx);
        }
        cx.notify();
    }

    /// With one monitor, puts the output in front of the controls, or takes it
    /// away again. The same key works in both.
    fn swap_screens(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(index) = self.outputs.iter().position(|output| output.place == Place::Swapped) {
            let output = self.outputs.remove(index);
            if let Some(handle) = output.handle {
                let _ = handle.update(cx, |_, window, _| window.remove_window());
            }
            window.activate_window();
            return;
        }
        let Some(display) = self.displays(window, cx).into_iter().find(|it| it.operator) else {
            return;
        };
        if cx.displays().len() > 1 {
            self.status = Some("The output has a screen of its own; use Start instead".into());
            return;
        }
        // The window it may have here would only be in the way.
        self.output_on = false;
        self.sync_outputs(window, cx);
        self.open_output(display, Place::Swapped, cx);
    }

    /// Escape always leads back from the output to the controls, whatever keys
    /// were chosen, unless it was given another job.
    fn leaves_output(&self, event: &KeystrokeEvent, window: &Window, cx: &App) -> bool {
        let choices = &cx.global::<Keys>().choices;
        event.keystroke.key == "escape"
            && self.jump.is_none()
            && self.is_swapped(window)
            && choices.owner("escape", Command::NewSong).is_none()
    }

    fn is_swapped(&self, window: &Window) -> bool {
        let id = window.window_handle().window_id();
        self.outputs.iter().any(|output| {
            output.place == Place::Swapped
                && output.handle.is_some_and(|handle| handle.window_id() == id)
        })
    }

    fn close_outputs_except(&mut self, wanted: &[Display], cx: &mut Context<Self>) {
        self.outputs.retain(|output| {
            let keep = output.place == Place::Swapped
                || wanted.iter().any(|display| display.key == output.key);
            if let Some(handle) = output.handle.filter(|_| !keep) {
                let _ = handle.update(cx, |_, window, _| window.remove_window());
            }
            keep
        });
    }

    fn open_output(&mut self, display: Display, place: Place, cx: &mut Context<Self>) {
        let ratio = display.ratio();
        let Display { key, display, .. } = display;
        if self.outputs.iter().any(|output| output.key == key) {
            return;
        }
        self.outputs.push(OutputWindow { key: key.clone(), place, handle: None });
        let opening = output::open(self.state.clone(), &display, place, ratio, self.runner.clone(), cx);
        cx.spawn(async move |this, cx| {
            let opened = opening.await;
            let _ = this.update(cx, |this, cx| {
                let handle = this.report(opened, cx);
                let slot = this.outputs.iter().position(|output| output.key == key);
                match (slot, handle) {
                    (Some(slot), Some(handle)) => this.outputs[slot].handle = Some(handle),
                    (Some(slot), None) => {
                        this.outputs.remove(slot);
                    }
                    // Switched off again before the window was ready.
                    (None, Some(handle)) => {
                        let _ = handle.update(cx, |_, window, _| window.remove_window());
                    }
                    (None, None) => {}
                }
            });
        })
        .detach();
    }

    /// Someone may close an output that runs in a window like any other.
    fn window_closed(&mut self, id: WindowId, cx: &mut Context<Self>) {
        let closed = |output: &OutputWindow| {
            output.handle.is_some_and(|handle| handle.window_id() == id)
        };
        if let Some(index) = self.outputs.iter().position(closed) {
            let output = self.outputs.remove(index);
            if output.place == Place::Window && self.outputs.is_empty() {
                self.output_on = false;
            }
            cx.notify();
        }
    }

    /// The entry before which something let go now would land: the first one
    /// with its middle below the pointer.
    fn landing_at(&self, window: &Window, cx: &App) -> usize {
        let (handle, _) = &self.schedule_scroll;
        let y = window.mouse_position().y - handle.offset().y;
        let count = self.state.read(cx).schedule.len();
        let entries = (0..count).map_while(|index| handle.bounds_for_item(index));
        entries.take_while(|entry| entry.center().y < y).count()
    }

    fn schedule(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        let state = self.state.read(cx);
        let count = state.schedule.len();
        // Counted again, as the list may have scrolled below the pointer.
        let landing = self.landing.filter(|_| cx.has_active_drag());
        let landing = landing.map(|_| self.landing_at(window, cx));
        let (selected, live) = (state.selected(), state.live_entry());
        let studio = state.prefs.studio;
        let rows = state.schedule.iter().enumerate().map(|(index, item)| {
            let title: SharedString = item.title.clone().into();
            let glyph = match item.kind {
                Kind::Song => "music",
                Kind::Scripture => "book-open-text",
                Kind::Media => "image",
                Kind::Presentation => "presentation",
            };
            let ink = if live == Some(index) { palette().live } else { palette().muted };
            let small = |button: Stateful<Div>| button.h_6().min_w_6().px_1();
            row(("entry", index), selected == Some(index))
                .pr_1()
                .child(icon(glyph).text_color(rgb(ink)))
                .child(div().flex_1().min_w_0().truncate().child(title.clone()))
                .child(
                    div()
                        .flex()
                        .flex_none()
                        // Selecting may show an item to everyone, editing must not.
                        .when(item.editable(), |this| {
                            this.child(small(icon_button(("edit", index), "pencil", "Edit", false))
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    cx.stop_propagation();
                                    this.edit_entry(index, window, cx)
                                })))
                        })
                        .child(
                            small(icon_button(("remove", index), "x", "Delete from the schedule", false))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    cx.stop_propagation();
                                    this.change(cx, |state| state.remove(index))
                                })),
                        ),
                )
                .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                    window.focus(&this.focus, cx);
                    match event.click_count() {
                        2 if studio => this.edit_entry(index, window, cx),
                        _ => this.change(cx, |state| state.select(index)),
                    }
                }))
                .on_drag(Dragged::Entry(index, title), |dragged, _, _, cx| ghost(dragged, cx))
                .when(landing == Some(index), |this| this.child(landing_mark().top(px(-1.5))))
                .when(landing == Some(count) && index + 1 == count, |this| {
                    this.child(landing_mark().bottom(px(-1.5)))
                })
                .context_menu(Self::entry_menu(index, cx))
        });
        div()
            .id("schedule-panel")
            .size_full()
            .flex()
            .flex_col()
            .child(heading("Schedule", palette().muted))
            .child(
                div()
                    .id("schedule")
                    .flex_1()
                    .min_h_0()
                    .p_2()
                    .drag_over::<Dragged>(|style, _, _, _| style.bg(rgb(palette().raised)))
                    .on_drag_move(cx.listener(|this, event: &DragMoveEvent<Dragged>, window, cx| {
                        let over = event.bounds.contains(&event.event.position);
                        let landing = over.then(|| this.landing_at(window, cx));
                        if this.landing != landing {
                            this.landing = landing;
                            cx.notify();
                        }
                    }))
                    .on_drop(cx.listener(|this, dragged: &Dragged, window, cx| {
                        this.landing = None;
                        this.drop_on_schedule(dragged, this.landing_at(window, cx), cx)
                    }))
                    .children(rows)
                    .when(count == 0, |this| {
                        this.child(hint("Drag songs here, or press + in the library"))
                    })
                    .scrolls_down()
                    .follow(&self.schedule_scroll.0),
            )
            .context_menu(Self::schedule_menu(cx))
    }

    /// Puts something before entry `index`, or at the end.
    fn drop_on_schedule(&mut self, dragged: &Dragged, index: usize, cx: &mut Context<Self>) {
        match dragged {
            Dragged::Entry(from, _) => {
                // Those after its old place have moved up by one.
                let to = if index > *from { index - 1 } else { index };
                self.change(cx, |state| state.reorder(*from, to))
            }
            Dragged::Song(id, _) => {
                let item = self.state.read(cx).song_item(*id);
                if let Some(item) = self.report(item, cx) {
                    self.insert_in_schedule(index, item, cx);
                }
            }
        }
    }

    /// Keeps the lists from crowding out the slides in a window made smaller.
    fn fit_panels(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let room = window.viewport_size();
        for (group, panel, most) in [(0, 0, room.width * 0.3), (1, 1, room.height * 0.4)] {
            self.splits[group].update(cx, |split, cx| {
                if split.sizes().get(panel).is_some_and(|size| *size > most) {
                    split.resize_panel(panel, most, window, cx);
                }
            });
        }
    }

    fn library(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        let body = match self.tab {
            Tab::Songs => self.song_list(window, cx).into_any_element(),
            Tab::Scriptures => self.verse_list(cx).into_any_element(),
            Tab::Media => self.media_list(cx).into_any_element(),
            Tab::Presentations => self.presentation_list(cx).into_any_element(),
            Tab::Themes => self.theme_list(cx).into_any_element(),
            Tab::Screens => self.screen_list(window, cx).into_any_element(),
        };
        let tab = |glyph, value: Tab| {
            let command = value.command();
            let on = self.tab == value;
            let ink = if on { palette().text } else { palette().muted };
            div()
                .id(command.id())
                .relative()
                .flex()
                .flex_none()
                .items_center()
                .gap_2()
                .h_10()
                .px_3()
                .text_sm()
                .cursor_pointer()
                .text_color(rgb(ink))
                .hover(|style| style.text_color(rgb(palette().text)))
                .when(on, |this| {
                    this.font_weight(FontWeight::SEMIBOLD).child(
                        div().absolute().bottom_0().left_3().right_3().h(px(3.0)).rounded_full()
                            .bg(rgb(palette().accent)),
                    )
                })
                .child(icon(glyph).text_color(rgb(ink)))
                .child(command.label())
                .tooltip(command_tip(command, cx))
                .on_click(Self::runs(command, cx))
        };
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(
                div()
                    .flex()
                    .flex_none()
                    .px_1()
                    .mb_2()
                    .border_b_1()
                    .border_color(rgb(palette().line))
                    .child(tab("music", Tab::Songs))
                    .child(tab("book-open-text", Tab::Scriptures))
                    .child(tab("image", Tab::Media))
                    .child(tab("presentation", Tab::Presentations))
                    .child(tab("palette", Tab::Themes))
                    .child(tab("monitor", Tab::Screens)),
            )
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .child(div().flex_1().min_w_0().h_full().child(body))
                    .children(self.prepared(cx)),
            )
    }

    fn song_list(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        // The tools that are used least give up their names first.
        let state = self.state.read(cx);
        let studio = state.prefs.studio;
        let taken = if studio || state.preview.is_none() { px(0.0) } else { sized(stages::PREPARED) };
        let narrow = window.viewport_size().width - taken < sized(1180.0);
        let name = move |name: &'static str| if narrow { "" } else { name };
        let list = uniform_list(
            "song-list",
            self.songs.len(),
            cx.processor(move |this, range: Range<usize>, _, cx| {
                range
                    .filter_map(|index| this.songs.get(index).cloned().map(|song| (index, song)))
                    .map(|(index, song)| {
                        let id = song.id;
                        let title: SharedString = song.title.into();
                        // "KJ 2" already names its book.
                        let place = match song.number.contains(char::is_alphabetic) {
                            true => song.number,
                            false => format!("{} {}", song.songbook, song.number),
                        };
                        row(("song", index), this.song == Some(id))
                            .child(div().flex_1().min_w_0().truncate().child(title.clone()))
                            .child(div().w(sized(260.0)).truncate().text_color(rgb(palette().muted))
                                .child(song.author))
                            .child(div().w(sized(120.0)).truncate().text_color(rgb(palette().muted))
                                .child(place))
                            .child(icon_button(("add-song", index), "plus", "Add to the schedule", false).on_click(
                                cx.listener(move |this, _, _, cx| {
                                    cx.stop_propagation();
                                    this.schedule_song(id, cx);
                                }),
                            ))
                            .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                                window.focus(&this.focus, cx);
                                this.preview_song(id, cx);
                                match event.click_count() {
                                    2 if studio => this.edit_library_song(id, window, cx),
                                    2 => this.change(cx, AppState::go_live),
                                    _ => {}
                                }
                            }))
                            .on_drag(Dragged::Song(id, title.clone()), |dragged, _, _, cx| ghost(dragged, cx))
                            .context_menu(Self::song_menu(id, title, cx))
                    })
                    .collect::<Vec<_>>()
            }),
        )
        .track_scroll(&self.song_scroll)
        .size_full();
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap_1()
                    .px_2()
                    .pb_2()
                    .child(div().w(sized(320.0)).min_w(sized(180.0)).child(Input::new(&self.song_search)))
                    .child(button("new-song", Some("plus"), "New song", false)
                        .on_click(Self::runs(Command::NewSong, cx)))
                    .child(button("edit-song", Some("pencil"), "Edit", false).on_click(
                        cx.listener(|this, _, window, cx| {
                            if let Some(id) = this.song {
                                this.edit_library_song(id, window, cx);
                            }
                        }),
                    ))
                    .child(button("import-songs", Some("file-down"), name("Import songs"), false)
                        .tooltip(|window, cx| {
                            Tooltip::new(
                                "Import songs: text, RTF, OpenLyrics, OpenSong, a ZIP of them, \
                                 or an EasyWorship profile or schedule",
                            )
                            .build(window, cx)
                        })
                        .on_click(Self::runs(Command::ImportSongs, cx)))
                    .child(button("export-songs", Some("file-up"), name("Export to EasyWorship"), false)
                        .tooltip(command_tip(Command::ExportSongs, cx))
                        .on_click(cx.listener(|this, _, _, cx| this.export_songs(cx))))
                    .child(div().flex_1())
                    .child(button("usage", Some("file-spreadsheet"), name("Usage report"), false)
                        .tooltip(command_tip(Command::UsageReport, cx))
                        .on_click(cx.listener(|this, _, _, cx| this.save_usage_report(cx)))),
            )
            .when(!self.found.is_empty(), |this| {
                let presentations = self.found.iter().filter(|file| file.is_presentation()).count();
                let size = readable_size(self.found.iter().map(|file| file.size).sum());
                let offer = format!(
                    "Also in this profile: {} media, {presentations} PowerPoint ({size})",
                    self.found.len() - presentations,
                );
                this.child(
                    div()
                        .flex()
                        .flex_none()
                        .items_center()
                        .gap_1()
                        .mx_2()
                        .mb_2()
                        .px_3()
                        .py_1()
                        .rounded_md()
                        .bg(rgb(palette().raised))
                        .text_sm()
                        .child(div().flex_1().min_w_0().truncate().child(offer))
                        .child(button("add-found", Some("plus"), "Add them", false)
                            .on_click(cx.listener(|this, _, _, cx| this.add_found(cx))))
                        .child(icon_button("skip-found", "x", "Not now", false).on_click(
                            cx.listener(|this, _, _, cx| {
                                this.found.clear();
                                cx.notify();
                            }),
                        )),
                )
            })
            .when(self.songs.is_empty(), |this| this.child(hint("No song matches")))
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .px_3()
                    .child(list)
                    .child(scrollbars(&self.song_scroll, ScrollbarAxis::Vertical)),
            )
    }

    fn media_list(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let selected = self.media.iter().find(|entry| Some(entry.id) == self.media_selected);
        let timed = selected.is_some_and(|entry| entry.media.kind != MediaKind::Image);
        let visual = selected.is_some_and(|entry| entry.media.kind != MediaKind::Audio);
        let logo = self.state.read(cx).logo.as_ref();
        let as_logo = selected
            .filter(|entry| entry.media.kind == MediaKind::Image)
            .map(|entry| logo == Some(&entry.media.path));
        let tiles = self.media.iter().map(|entry| {
            let id = entry.id;
            let glyph = match entry.media.kind {
                MediaKind::Image => "image",
                MediaKind::Video => "film",
                MediaKind::Audio => "music",
            };
            let item = Item::from_media(entry.title.clone(), Kind::Media, vec![entry.media.clone()]);
            let current = self.media_selected == Some(id);
            tile(("media", id as usize), glyph, &item, self.state.read(cx).ratio, current)
                .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                    window.focus(&this.focus, cx);
                    this.select_media(id, window, cx);
                    if event.click_count() == 2 {
                        this.change(cx, AppState::go_live);
                    }
                }))
                .context_menu(Self::media_menu(id, cx))
        });
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .flex_none()
                    .items_center()
                    .gap_1()
                    .px_2()
                    .pb_2()
                    .child(button("import-media", Some("file-down"), "Import files", false)
                        .on_click(Self::runs(Command::ImportMedia, cx)))
                    .child(div().w(sized(80.0)).child(Input::new(&self.countdown)))
                    .child(button("countdown", Some("timer"), "Countdown", false)
                        .on_click(cx.listener(|this, _, _, cx| this.show_countdown(cx))))
                    .child(div().w(sized(220.0)).child(Input::new(&self.page)))
                    .child(button("capture", Some("globe"), "Capture page", false)
                        .on_click(cx.listener(|this, _, _, cx| this.capture_page(cx))))
                    .when(selected.is_some(), |this| {
                        this.child(button("add-media", Some("plus"), "Add to schedule", false)
                            .on_click(cx.listener(|this, _, _, cx| this.schedule_preview(cx))))
                            .child(button("delete-media", Some("trash"), "Remove", false).on_click(
                                cx.listener(|this, _, _, cx| {
                                    if let Some(id) = this.media_selected {
                                        this.delete_media(id, cx);
                                    }
                                }),
                            ))
                    })
                    .when_some(selected.filter(|_| visual), |this, entry| {
                        let (id, media) = (entry.id, entry.media.clone());
                        let adjusted = !media.adjust.is_plain();
                        this.child(button("adjust", Some("sliders-horizontal"), "Adjust", adjusted)
                            .tooltip(tip_of("Brightness, contrast and colour"))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.adjust(&media, Adjusted::Media(id), window, cx)
                            })))
                    })
                    .when(visual, |this| {
                        this.child(button("background", Some("palette"), "Use as background", false)
                            .on_click(cx.listener(|this, _, window, cx| {
                                if let Some(id) = this.media_selected {
                                    this.use_as_background(id, window, cx);
                                }
                            })))
                    })
                    .when_some(as_logo, |this, on| {
                        this.child(button("use-logo", Some("church"), "Use as logo", on).on_click(
                            cx.listener(|this, _, window, cx| {
                                if let Some(id) = this.media_selected {
                                    this.use_as_logo(id, window, cx);
                                }
                            }),
                        ))
                    })
                    .when(timed, |this| {
                        this.child(div().w(sized(110.0)).child(Input::new(&self.trim[0])))
                            .child(div().w(sized(110.0)).child(Input::new(&self.trim[1])))
                            .child(button("trim", Some("scissors"), "Trim", false).on_click(
                                cx.listener(|this, _, window, cx| this.save_trim(window, cx)),
                            ))
                    }),
            )
            .child(grid("media-grid").children(tiles).when(self.media.is_empty(), |this| {
                this.child(hint("Import pictures, videos or music to use them here"))
            }).scrolls_down())
    }

    fn schedule_preview(&mut self, cx: &mut Context<Self>) {
        if let Some(cue) = self.state.read(cx).preview.clone() {
            self.add_to_schedule(cue.item, cx);
        }
    }

    fn presentation_list(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let tiles = self.presentations.iter().map(|(id, item)| {
            let (id, shown, title) = (*id, item.clone(), item.title.clone());
            tile(("presentation", id as usize), "presentation", item, self.state.read(cx).ratio, false)
                .child(
                    div()
                        .flex()
                        .child(icon_button(("schedule-deck", id as usize), "plus", "Add to the schedule", false)
                            .on_click(cx.listener({
                                let item = item.clone();
                                move |this, _, _, cx| {
                                    cx.stop_propagation();
                                    this.add_to_schedule(item.clone(), cx)
                                }
                            })))
                        .child(icon_button(("edit-deck", id as usize), "pencil", "Edit", false)
                            .on_click(cx.listener(move |this, _, window, cx| {
                                cx.stop_propagation();
                                this.edit_presentation(id, window, cx)
                            })))
                        .child(icon_button(("delete-deck", id as usize), "trash", "Delete", false)
                            .on_click(cx.listener(move |this, _, window, cx| {
                                cx.stop_propagation();
                                let doomed = Doomed::Presentation(id, title.clone());
                                this.open_overlay(Overlay::Delete(doomed), window, cx);
                            }))),
                )
                .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                    window.focus(&this.focus, cx);
                    let item = shown.clone();
                    let double = event.click_count() == 2;
                    this.change(cx, |state| {
                        state.show(item);
                        if double {
                            state.go_live();
                        }
                    });
                }))
                .context_menu(Self::deck_menu(id, cx))
        });
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(
                div().flex().flex_none().gap_1().px_2().pb_2().child(
                    button("new-deck", Some("plus"), "New presentation", false)
                        .on_click(Self::runs(Command::NewPresentation, cx)),
                ).child(
                    button("import-deck", Some("file-down"), "Import PowerPoint", false)
                        .on_click(Self::runs(Command::ImportPresentation, cx)),
                ),
            )
            .child(grid("deck-grid").children(tiles).when(self.presentations.is_empty(), |this| {
                this.child(hint("Import a .pptx or .odp file to show its slides"))
            }).scrolls_down())
    }

    fn theme_list(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let state = self.state.read(cx);
        let several = state.themes.len() > 1;
        let tiles = state.themes.iter().enumerate().map(|(index, theme)| {
            let on = state.theme == index;
            theme_tile(("theme", index), theme.clone(), (state.ratio, TILE), on)
                .on_click(cx.listener(move |this, _, window, cx| {
                    window.focus(&this.focus, cx);
                    this.configure(window, cx, |state| state.choose_theme(index))
                }))
                .context_menu(Self::theme_menu(index, cx))
        });
        div()
            .size_full()
            .flex()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .flex()
                            .flex_none()
                            .flex_wrap()
                            .gap_1()
                            .px_2()
                            .pb_2()
                            .child(button("theme-for-all", Some("list-checks"), "Use for all items", false)
                                .tooltip(tip_of("Give every item in the schedule this theme"))
                                .on_click(Self::runs(Command::ThemeForAll, cx)))
                            .when(several, |this| {
                                this.child(button("copy-style", Some("paintbrush"), "Copy style", false)
                                    .tooltip(command_tip(Command::CopyStyle, cx))
                                    .on_click(Self::runs(Command::CopyStyle, cx)))
                            })
                            .child(button("file-themes", Some("image-plus"), "New from picture or video", false)
                                .on_click(Self::runs(Command::ThemesFromFiles, cx)))
                            .child(button("copy-theme", Some("copy-plus"), "Duplicate", false)
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.configure(window, cx, |state| {
                                        state.add_theme(state.current_theme().clone())
                                    })
                                })))
                            .when(several, |this| {
                                this.child(button("delete-theme", Some("trash"), "Delete", false)
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.configure(window, cx, |state| {
                                            state.remove_theme(state.theme)
                                        })
                                    })))
                            }),
                    )
                    .child(grid("theme-grid").children(tiles).scrolls_down().follow(&self.theme_scroll.0)),
            )
            .child(self.theme_editor.clone())
    }

    fn screen_list(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        let displays = self.displays(window, cx);
        let alone = displays.len() == 1;
        let names: Vec<String> =
            self.state.read(cx).themes.iter().map(|theme| theme.name.clone()).collect();
        let cards = displays.into_iter().enumerate().map(|(index, display)| {
            let Display { key, display, operator, role, setup } = display;
            let size = display.bounds().size;
            let (width, height) = (f32::from(size.width), f32::from(size.height));
            let mut title = format!("Screen {}  ·  {width:.0} × {height:.0}", index + 1);
            if let Some(socket) = output::socket(&display) {
                title += &format!("  ·  {socket}");
            }
            // Every choice on the card changes one thing and keeps the others.
            let choose = |change: Box<dyn Fn(&mut ScreenSetup)>| {
                let key = key.clone();
                cx.listener(move |this: &mut Self, _: &ClickEvent, window, cx| {
                    this.configure(window, cx, |state| {
                        change(state.screens.entry(key.clone()).or_default())
                    })
                })
            };
            let role_button = |id: &'static str, glyph, label, new: Role| {
                button((id, index), Some(glyph), label, role == new)
                    .on_click(choose(Box::new(move |setup| setup.role = Some(new))))
            };
            let shape = |id: &'static str, label: String, new: Option<Ratio>| {
                button((id, index), None, label, setup.ratio == new)
                    .on_click(choose(Box::new(move |setup| setup.ratio = new)))
            };
            let look = |at: usize, label: String, theme: Option<String>| {
                row(("screen-theme", index * 1000 + at), setup.theme == theme)
                    .child(label)
                    .on_click(choose(Box::new(move |setup| setup.theme = theme.clone())))
            };
            let note = match (operator, alone) {
                (true, true) => "The only screen: the output opens in a window",
                (true, false) => "Your screen: the output opens in a window",
                _ => "The output fills this screen",
            };
            let caption = |text: &'static str| {
                div().text_xs().text_color(rgb(palette().muted)).child(text)
            };
            // Beside the choices, so all of them fit into a low window.
            let setting = |name: &'static str| {
                let name = caption(name).w(sized(66.0)).flex_none();
                div().flex().flex_none().items_center().gap_1().child(name)
            };
            let level = setup.brightness;
            let brighter = |id: &'static str, glyph, tip, new: Brightness| {
                icon_button((id, index), glyph, tip, false)
                    .when(new == level, |this| this.opacity(0.4))
                    .on_click(choose(Box::new(move |setup| setup.brightness = new)))
            };
            let audience = role == Role::Audience;
            let own = Ratio::of(display.bounds().size);
            div()
                .w(sized(if audience { 560.0 } else { 330.0 }))
                .h_full()
                .flex_none()
                .flex()
                .gap_3()
                .p_3()
                .rounded(CORNER * 2.0)
                .border_1()
                .border_color(rgb(palette().line))
                .bg(rgb(palette().base))
                .child(
                    div()
                        .id(("screen-setup", index))
                        .flex_1()
                        .min_w_0()
                        .h_full()
                        .flex()
                        .flex_col()
                        .gap_1p5()
                        .pr_3()
                        .child(div().font_weight(FontWeight::SEMIBOLD).child(title))
                        .child(div().text_xs().text_color(rgb(palette().muted)).child(note))
                        .child(
                            div()
                                .flex()
                                .flex_none()
                                .gap_1()
                                .child(role_button("role-off", "monitor-off", "Off", Role::Off))
                                .child(role_button("role-audience", "users", "Audience", Role::Audience))
                                .child(role_button("role-stage", "mic-vocal", "Stage", Role::Stage)),
                        )
                        .when(audience, |this| {
                            this.child(
                                    setting("Shape")
                                        .child(shape("shape-own", format!("Auto ({})", own.label()), None)
                                            .tooltip(tip_of("Follows the shape of this screen")))
                                        .child(shape("shape-wide", "16:9".into(), Some(Ratio::Wide)))
                                        .child(shape("shape-standard", "4:3".into(), Some(Ratio::Standard))),
                                )
                                .child(
                                    setting("Brightness")
                                        .child(brighter("darker", "minus", "Darker", level.step(false)))
                                        .child(
                                            div().w(sized(52.0)).text_sm().text_center()
                                                .child(format!("{} %", level.percent())),
                                        )
                                        .child(brighter("brighter", "plus", "Brighter, for a weak projector", level.step(true)))
                                        .when(level != Brightness::default(), |this| {
                                            let normal = choose(Box::new(|setup| {
                                                setup.brightness = Brightness::default()
                                            }));
                                            this.child(button(("normal", index), None, "Normal", false)
                                                .on_click(normal))
                                        }),
                                )
                        })
                        .scrolls_down(),
                )
                .when(audience, |this| {
                    this.child(
                        div()
                            .w(sized(200.0))
                            .flex_none()
                            .h_full()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(caption("Look"))
                            .child(
                                div()
                                    .id(("screen-themes", index))
                                    .flex_1()
                                    .min_h_0()
                                    .pr_3()
                                    .child(look(0, "Theme of each item".into(), None))
                                    .children(names.iter().enumerate().map(|(at, name)| {
                                        look(at + 1, name.clone(), Some(name.clone()))
                                    }))
                                    .scrolls_down(),
                            ),
                    )
                })
        });
        div().id("screens-list").size_full().flex().gap_3().px_3().pb_3()
            .children(cards)
            .scrolls_across()
    }
}

struct OutputWindow {
    /// The display it is on.
    key: String,
    place: Place,
    /// `None` while the window is still opening.
    handle: Option<WindowHandle<OutputView>>,
}

struct Display {
    key: String,
    display: std::rc::Rc<dyn PlatformDisplay>,
    operator: bool,
    /// The one that was chosen, or else the usual one here.
    role: Role,
    setup: ScreenSetup,
}

impl Display {
    fn ratio(&self) -> Ratio {
        self.setup.ratio.unwrap_or_else(|| Ratio::of(self.display.bounds().size))
    }
}

/// Prepares a file for the library. Slow; not for the main thread.
fn import_file(path: &std::path::Path, presentation: bool) -> anyhow::Result<Vec<Media>> {
    if presentation {
        media::import_presentation(path)
    } else {
        media::import(path).map(|media| vec![media])
    }
}

/// A size the way people say it.
fn readable_size(bytes: u64) -> String {
    let megabytes = bytes as f64 / 1e6;
    if megabytes >= 1000.0 {
        format!("{:.1} GB", megabytes / 1000.0)
    } else {
        format!("{:.1} MB", megabytes.max(0.1))
    }
}

fn grid(id: &'static str) -> Stateful<Div> {
    div()
        .id(id)
        .flex_1()
        .min_h_0()
        .flex()
        .flex_wrap()
        .content_start()
        .gap_3()
        .px_3()
        .pb_3()
}

/// Height of a thumbnail.
const TILE: f32 = 99.0;

/// A thumbnail of an item's first slide with its title.
fn tile(
    id: impl Into<ElementId>,
    glyph: &'static str,
    item: &Item,
    ratio: Ratio,
    selected: bool,
) -> Stateful<Div> {
    let border = if selected { palette().accent } else { palette().line };
    div()
        .id(id)
        .w(sized(ratio.width_at(TILE)))
        .cursor_pointer()
        .child(
            div()
                .h(sized(TILE))
                .border_2()
                .border_color(rgb(border))
                .child(slide_view(item.slides.first().cloned(), item.theme.clone(), ratio)),
        )
        .child(
            div()
                .pt_1()
                .flex()
                .items_center()
                .gap_1()
                .text_sm()
                .child(icon(glyph).text_color(rgb(palette().muted)))
                .child(div().flex_1().min_w_0().truncate().child(item.title.clone())),
        )
}

fn row(id: impl Into<ElementId>, selected: bool) -> Stateful<Div> {
    div()
        .id(id)
        .flex()
        .items_center()
        .gap_2()
        .w_full()
        .relative()
        .h_8()
        .px_3()
        .rounded(CORNER)
        .text_sm()
        .cursor_pointer()
        .when(selected, |this| {
            this.bg(rgb(palette().raised)).child(
                div().absolute().left_0().top_2().bottom_2().w(px(3.0)).rounded_full()
                    .bg(rgb(palette().accent)),
            )
        })
        .hover(|style| style.bg(rgb(palette().raised)))
}

/// The line where something dragged would land.
fn landing_mark() -> Div {
    div().absolute().left_1().right_1().h(px(3.0)).rounded_full().bg(rgb(palette().accent))
}

fn ghost(dragged: &Dragged, cx: &mut App) -> Entity<Ghost> {
    let (Dragged::Song(_, title) | Dragged::Entry(_, title)) = dragged;
    let title = title.clone();
    cx.new(|_| Ghost(title))
}

impl Render for Shell {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (schedule, library, _) = self.start;
        let library = library.map(px).unwrap_or_else(|| {
            (window.viewport_size().height * 0.38).clamp(sized(200.0), sized(360.0))
        });
        let content = match &self.song_editor {
            Some((editor, _)) => editor.clone().into_any_element(),
            None => div()
                .size_full()
                .flex()
                .flex_col()
                // A dialog keeps the keyboard to itself.
                .when(self.overlay.is_none(), |this| this.key_context(Scope::MAIN))
                .track_focus(&self.focus)
                .on_action(cx.listener(|this, command: &Run, window, cx| {
                    if !this.home_keeps(command.0) {
                        this.run(command.0, window, cx)
                    }
                }))
                .on_action(cx.listener(|this, file: &OpenRecent, _, cx| {
                    this.open_recent(file.0.clone(), cx)
                }))
                .child(self.title_bar(cx))
                .child(self.command_bar(window, cx))
                .child(match &self.home {
                    Some(home) => {
                        div().flex_1().min_h_0().child(self.home_view(home, window, cx))
                    }
                    None => div().flex_1().min_h_0().px(px(5.0)).child(
                        h_resizable("columns")
                            .with_state(&self.splits[0])
                            .child(
                                resizable_panel()
                                    .size(px(schedule))
                                    .fixed()
                                    .child(card(self.schedule(window, cx))),
                            )
                            .child(
                                resizable_panel().child(
                                    v_resizable("rows")
                                        .with_state(&self.splits[1])
                                        .child(resizable_panel().child(self.stages(window, cx)))
                                        .child(
                                            // Bigger windows give their room to the slides.
                                            resizable_panel()
                                                .size(library)
                                                .fixed()
                                                .child(card(self.library(window, cx))),
                                        ),
                                ),
                            ),
                    ),
                })
                .child(self.status_bar(cx))
                .into_any_element(),
        };
        div()
            .relative()
            .size_full()
            .bg(rgb(palette().base))
            .text_color(rgb(palette().text))
            .child(content)
            .children(self.overlay_view(cx))
    }
}
