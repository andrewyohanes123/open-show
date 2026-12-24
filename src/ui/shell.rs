//! The main window: schedule, library, preview and live.

mod alerts;
mod chrome;

use super::{
    commands::{self, Command, Keys, Run, Scope, key_name},
    palette::{self, Appearance, palette},
    shortcuts::{ShortcutsDialog, ShortcutsEvent},
    song_editor::{SongEditor, SongEditorEvent, Target},
    theme_editor::{ThemeChanged, ThemeEditor},
    widgets::*,
};
use crate::{
    app::{AppState, Cue, Item, Kind, Role, Screen, ScreenSetup},
    db::{
        bibles::{Bible, Verse, book_name, parse_reference},
        media::MediaEntry,
        songs::{Song, SongSummary},
        data_dir,
    },
    import::{
        ImportedVerse, bible_file,
        catalog::{self, OFFERS, Source},
        easyworship,
        song_file,
    },
    media::{self, Media, MediaKind, look::Look},
    output::{self, OutputView, Place},
    slide::{Slide, Theme, slide_view},
};
use gpui_kit::{
    component::{
        input::{Input, InputEvent, InputState},
        menu::AppMenuBar,
        resizable::{ResizableState, h_resizable, resizable_panel, v_resizable},
        tooltip::Tooltip,
    },
    prelude::*,
    *,
};
use alerts::AlertTarget;
use chrome::Jump;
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
    NewSchedule,
}

pub struct Shell {
    state: Entity<AppState>,
    focus: FocusHandle,
    /// Panel sizes, kept here so they survive a visit to the editor.
    splits: [Entity<ResizableState>; 3],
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
    /// Bible whose licence is being shown before it is added.
    offer: Option<usize>,
    media: Vec<MediaEntry>,
    media_selected: Option<i64>,
    trim: [Entity<InputState>; 2],
    presentations: Vec<(i64, Item)>,
    /// Slide strips of the preview and live areas, and what they last showed.
    strips: [(ScrollHandle, Option<usize>); 2],
    theme_scroll: ScrollHandle,
    alert: Entity<InputState>,
    alert_target: AlertTarget,
    menu_bar: Entity<AppMenuBar>,
    overlay: Option<Overlay>,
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
    status: Option<SharedString>,
    _subscriptions: Vec<Subscription>,
}

impl Shell {
    pub fn new(state: Entity<AppState>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let mut input = |placeholder: &'static str| {
            cx.new(|cx| InputState::new(window, cx).placeholder(placeholder))
        };
        let song_search = input("Search title, number or words");
        let verse_search = input("John 3:16, yoh 3:16-18 or a word");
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
            cx.observe(&state, |this, _, cx| {
                this.follow_slides(cx);
                cx.notify();
            }),
            cx.subscribe(&song_search, |this, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    this.find_songs(cx);
                }
            }),
            cx.subscribe(&verse_search, |this, _, event: &InputEvent, cx| match event {
                InputEvent::Change => this.find_verses(cx),
                InputEvent::PressEnter { .. } => this.preview_reference(cx),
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
                (main || shell.is_swapped(window)) && shell.jump_key(&event.keystroke, cx)
            });
            if taken.unwrap_or(false) {
                cx.stop_propagation();
            }
        })
        .detach();
        cx.observe_window_bounds(window, |_, window, cx| {
            // Measured once the new size is on the screen.
            cx.on_next_frame(window, |this, window, cx| this.fit_panels(window, cx));
        })
        .detach();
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
        let appearance = cx.try_global::<Appearance>().copied().unwrap_or_default();
        chrome::load_menus(appearance, cx);
        let mut this = Self {
            state,
            focus: cx.focus_handle(),
            splits: [(); 3].map(|_| cx.new(|_| ResizableState::default())),
            tab: Tab::Songs,
            song_search,
            songs: Vec::new(),
            song: None,
            found: Vec::new(),
            verse_search,
            bibles: Vec::new(),
            versions: Vec::new(),
            verses: Vec::new(),
            offer: None,
            media: Vec::new(),
            media_selected: None,
            trim,
            presentations: Vec::new(),
            theme_scroll: ScrollHandle::new(),
            strips: Default::default(),
            alert,
            alert_target: AlertTarget::Live,
            menu_bar: AppMenuBar::new(cx),
            overlay: None,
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
            status: None,
            _subscriptions: subscriptions,
        };
        this.load_bibles(cx);
        this.find_songs(cx);
        this.load_media(cx);
        window.focus(&this.focus, cx);
        this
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

    fn load_bibles(&mut self, cx: &mut Context<Self>) {
        let bibles = self.state.read(cx).db.bibles();
        if let Some(bibles) = self.report(bibles, cx) {
            self.versions.retain(|id| bibles.iter().any(|bible| bible.id == *id));
            if self.versions.is_empty() {
                self.versions.extend(bibles.first().map(|bible| bible.id));
            }
            self.bibles = bibles;
        }
    }

    /// Runs after the operator has seen the licence of an offered Bible.
    fn add_bible(&mut self, index: usize, cx: &mut Context<Self>) {
        self.offer = None;
        match OFFERS[index].source {
            Source::Download(url) => {
                self.status = Some(format!("Downloading {}…", OFFERS[index].abbreviation).into());
                let work = cx.background_spawn(async move { catalog::download(url) });
                cx.spawn(async move |this, cx| {
                    let verses = work.await;
                    let _ = this.update(cx, |this, cx| this.store_bible(index, verses, cx));
                })
                .detach();
            }
            Source::LicensedFile => {
                let picked = cx.prompt_for_paths(PathPromptOptions {
                    files: true,
                    directories: false,
                    multiple: false,
                    prompt: None,
                });
                cx.spawn(async move |this, cx| {
                    let Ok(Ok(Some(paths))) = picked.await else { return };
                    let Some(path) = paths.into_iter().next() else { return };
                    let work = cx.background_spawn(async move {
                        bible_file::parse(&std::fs::read(path)?)
                    });
                    let verses = work.await;
                    let _ = this.update(cx, |this, cx| this.store_bible(index, verses, cx));
                })
                .detach();
            }
        }
        cx.notify();
    }

    fn store_bible(
        &mut self,
        index: usize,
        verses: anyhow::Result<Vec<ImportedVerse>>,
        cx: &mut Context<Self>,
    ) {
        let Some(verses) = self.report(verses, cx) else { return };
        let bible = OFFERS[index].bible();
        let saved = self.state.update(cx, |state, _| state.db.save_bible(&bible, &verses));
        if self.report(saved, cx).is_some() {
            self.status =
                Some(format!("{} added: {} verses", bible.abbreviation, verses.len()).into());
            self.load_bibles(cx);
        }
    }

    /// Reads song files, ZIPs of them, and anything EasyWorship writes.
    fn import_songs(&mut self, cx: &mut Context<Self>) {
        let picked = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: None,
        });
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(paths))) = picked.await else { return };
            let _ = this.update(cx, |this, cx| {
                this.status = Some("Importing songs…".into());
                cx.notify();
            });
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
        let start = std::env::home_dir().unwrap_or_default();
        let picked = cx.prompt_for_new_path(&start, Some("OpenShow.ewprofile"));
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(path))) = picked.await else { return };
            let path = named(path, "ewprofile");
            let Ok(songs) = this.update(cx, |this, cx| {
                this.status = Some("Exporting songs…".into());
                cx.notify();
                let songs = this.state.read(cx).db.all_songs();
                this.report(songs, cx)
            }) else {
                return;
            };
            let Some(songs) = songs else { return };
            let target = path.clone();
            let work = cx.background_spawn(async move {
                let name = target.file_stem().unwrap_or_default().to_string_lossy().into_owned();
                easyworship::export(&target, &name, &songs)
            });
            let count = work.await;
            let _ = this.update(cx, |this, cx| {
                if let Some(count) = this.report(count, cx) {
                    this.status =
                        Some(format!("{count} songs saved to {}", path.display()).into());
                    cx.notify();
                }
            });
        })
        .detach();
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
                let item = Item::from_media(title.clone(), Kind::Presentation, files);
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
        let found = match parse_reference(&query) {
            Some(reference) => db.passage(bible, reference),
            None => db.search_verses(bible, &query, SEARCH_LIMIT),
        };
        if let Some(verses) = self.report(found, cx) {
            self.verses = verses;
        }
    }

    fn preview_reference(&mut self, cx: &mut Context<Self>) {
        let query = self.verse_search.read(cx).value();
        if let Some(reference) = parse_reference(&query) {
            self.preview_scripture(reference, cx);
        }
    }

    fn preview_scripture(
        &mut self,
        reference: crate::db::bibles::Reference,
        cx: &mut Context<Self>,
    ) {
        let chosen: Vec<Bible> = self
            .versions
            .iter()
            .filter_map(|id| self.bibles.iter().find(|bible| bible.id == *id).cloned())
            .collect();
        let item = self.state.read(cx).scripture_item(reference, &chosen);
        match self.report(item, cx) {
            Some(Some(item)) => self.state.update(cx, |state, cx| {
                state.show(item);
                cx.notify();
            }),
            Some(None) => self.status = Some("That passage is not in this translation".into()),
            None => {}
        }
    }

    fn preview_song(&mut self, id: i64, cx: &mut Context<Self>) {
        self.song = Some(id);
        let item = self.state.read(cx).song_item(id);
        if let Some(item) = self.report(item, cx) {
            self.state.update(cx, |state, cx| {
                state.show(item);
                cx.notify();
            });
        }
    }

    fn add_to_schedule(&mut self, item: Item, cx: &mut Context<Self>) {
        self.state.update(cx, |state, cx| {
            state.add(item);
            cx.notify();
        });
    }

    /// Scrolls each strip to its current slide, but only when that changed, so
    /// the operator can still browse ahead by hand.
    fn follow_slides(&mut self, cx: &App) {
        let state = self.state.read(cx);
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
            self.media = media;
        }
        if let Some(presentations) = self.report(presentations, cx) {
            self.presentations = presentations;
        }
    }

    /// Imports chosen files one by one, off the main thread.
    fn import_files(&mut self, into: Import, window: &mut Window, cx: &mut Context<Self>) {
        let picked = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: None,
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = picked.await else { return };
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
        self.theme_scroll.scroll_to_item(self.state.read(cx).theme);
        self.tab = Tab::Themes;
    }

    fn save_usage_report(&mut self, cx: &mut Context<Self>) {
        let start = std::env::home_dir().unwrap_or_default();
        let picked = cx.prompt_for_new_path(&start, Some("song-usage.csv"));
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(path))) = picked.await {
                let path = named(path, "csv");
                let _ = this.update(cx, |this, cx| {
                    let csv = this.state.read(cx).db.usage_csv();
                    let saved = csv.and_then(|csv| Ok(std::fs::write(&path, csv)?));
                    if this.report(saved, cx).is_some() {
                        this.status = Some(format!("Saved {}", path.display()).into());
                    }
                });
            }
        })
        .detach();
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
        let saved = read(&self.trim[0]).and_then(|start| {
            let end = read(&self.trim[1])?;
            self.state.read(cx).db.trim_media(id, start.unwrap_or(0), end)
        });
        if self.report(saved, cx).is_some() {
            self.status = Some("Trim saved".into());
            self.load_media(cx);
            self.select_media(id, window, cx);
        }
    }

    /// Puts the selected picture or video behind the text of the current theme.
    fn use_as_background(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.media_selected else { return };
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

    fn use_as_logo(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let id = self.media_selected;
        let entry = self.media.iter().find(|entry| Some(entry.id) == id);
        let Some(path) = entry.map(|entry| entry.media.path.clone()) else { return };
        // Choosing the current logo again goes back to the built-in one.
        self.configure(window, cx, |state| {
            state.logo = Some(path).filter(|path| state.logo.as_ref() != Some(path));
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

    fn change(&self, cx: &mut Context<Self>, change: impl FnOnce(&mut AppState)) {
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
        let editor = cx.new(|cx| SongEditor::new(song, slides, target, theme, window, cx));
        let subscription =
            cx.subscribe_in(&editor, window, |this, _, event: &SongEditorEvent, window, cx| {
                if let SongEditorEvent::Save(song, slides, target) = event {
                    this.store(song, slides, *target, cx);
                }
                this.song_editor = None;
                window.focus(&this.focus, cx);
                cx.notify();
            });
        self.song_editor = Some((editor, subscription));
        cx.notify();
    }

    fn store(&mut self, song: &Song, slides: &[Slide], target: Target, cx: &mut Context<Self>) {
        match target {
            Target::Library => {
                let saved = self.state.update(cx, |state, _| state.db.save_song(song));
                if let Some(id) = self.report(saved, cx) {
                    self.find_songs(cx);
                    self.preview_song(id, cx);
                }
            }
            Target::Schedule(index) => self.change(cx, |state| {
                if let Some(entry) = state.schedule.get_mut(index) {
                    let theme = entry.theme.clone();
                    *entry = match entry.kind {
                        Kind::Presentation => {
                            Item::from_deck(&song.title, slides.to_vec(), &theme)
                        }
                        _ => Item::from_song(song, &theme),
                    };
                    state.select(index);
                }
            }),
            Target::Presentation(id) => {
                let old = self.presentations.iter().find(|(old, _)| Some(*old) == id);
                let state = self.state.read(cx);
                let theme = old.map_or(state.current_theme(), |(_, item)| &item.theme);
                let item = Item::from_deck(&song.title, slides.to_vec(), theme);
                let saved = state.db.save_presentation(id, &item);
                if self.report(saved, cx).is_some() {
                    self.load_media(cx);
                    self.change(cx, |state| state.show(item));
                }
            }
        }
    }

    fn edit_library_song(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.song else { return };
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
        let details = item.song.and_then(|id| state.db.song(id).ok().flatten()).unwrap_or_default();
        let song = Song { title: item.title.clone(), sections, ..details };
        self.edit(song, slides, Target::Schedule(index), theme, window, cx);
    }

    fn save_schedule(&mut self, cx: &mut Context<Self>) {
        let start = self.schedule_path.as_deref().and_then(std::path::Path::parent);
        let start = start.map(PathBuf::from).or_else(std::env::home_dir).unwrap_or_default();
        let name = self.schedule_path.as_deref().and_then(std::path::Path::file_name);
        let name = name.map_or("service.openshow".into(), |name| name.to_string_lossy());
        let picked = cx.prompt_for_new_path(&start, Some(&name));
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(path))) = picked.await {
                let path = named(path, "openshow");
                let _ = this.update(cx, |this, cx| this.write_schedule(path, cx));
            }
        })
        .detach();
    }

    fn write_schedule(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        let state = self.state.read(cx);
        let (result, items) = (state.save_schedule(&path), state.schedule.clone());
        if self.report(result, cx).is_some() {
            self.status = Some(format!("Saved {}", path.display()).into());
            (self.schedule_path, self.saved) = (Some(path), items);
        }
    }

    fn open_schedule(&mut self, cx: &mut Context<Self>) {
        let picked = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: None,
        });
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(paths))) = picked.await
                && let Some(path) = paths.into_iter().next()
            {
                let _ = this.update(cx, |this, cx| {
                    let result = this.state.update(cx, |state, cx| {
                        cx.notify();
                        state.open_schedule(&path)
                    });
                    if this.report(result, cx).is_some() {
                        this.saved = this.state.read(cx).schedule.clone();
                        this.schedule_path = Some(path);
                    }
                });
            }
        })
        .detach();
    }

    /// Starts over, but not without asking when that would lose something.
    fn new_schedule(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.state.read(cx).schedule == self.saved {
            self.clear_schedule(cx);
        } else {
            self.open_overlay(Overlay::NewSchedule, window, cx);
        }
    }

    fn clear_schedule(&mut self, cx: &mut Context<Self>) {
        (self.schedule_path, self.saved) = (None, Vec::new());
        self.change(cx, |state| {
            state.schedule.clear();
            state.selected = None;
        });
    }

    fn new_schedule_dialog(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let content = div()
            .child(div().px_5().pb_5().text_sm().child(
                "The schedule has changes that are not saved. Starting a new one drops them.",
            ))
            .child(
                dialog_buttons()
                    .child(outlined(button("keep", None, "Cancel", false)).on_click(
                        cx.listener(|this, _, window, cx| this.close_overlay(window, cx)),
                    ))
                    .child(outlined(button("save-first", None, "Save…", false)).on_click(
                        cx.listener(|this, _, window, cx| {
                            this.close_overlay(window, cx);
                            this.run(Command::SaveSchedule, window, cx);
                        }),
                    ))
                    .child(button("drop", None, "New schedule", true).on_click(cx.listener(
                        |this, _, window, cx| {
                            this.close_overlay(window, cx);
                            this.clear_schedule(cx);
                        },
                    ))),
            );
        dialog("Start a new schedule?", 460.0, content)
    }

    fn toggle_output(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.output_on = !self.output_on;
        self.sync_outputs(window, cx);
        cx.notify();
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
                let setup = screens.get(&key).cloned().unwrap_or(ScreenSetup {
                    role: if operator && !alone { Role::Off } else { Role::Audience },
                    theme: None,
                });
                Display { key, display, operator, setup }
            })
            .collect()
    }

    /// Opens and closes output windows to match the switch and the setup.
    fn sync_outputs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mut wanted = self.displays(window, cx);
        wanted.retain(|display| self.output_on && display.setup.role != Role::Off);
        self.close_outputs_except(&wanted, cx);
        for display in wanted {
            let place = if display.operator { Place::Window } else { Place::Screen };
            self.open_output(display, place, cx);
        }
    }

    /// Follows a projector being unplugged and connected again, without the
    /// operator having to do anything in the middle of a service.
    fn displays_changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mut wanted = self.displays(window, cx);
        wanted.retain(|display| self.output_on && display.setup.role != Role::Off);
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
            self.status = Some("The output has a screen of its own; use Output instead".into());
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
        let Display { key, display, .. } = display;
        if self.outputs.iter().any(|output| output.key == key) {
            return;
        }
        self.outputs.push(OutputWindow { key: key.clone(), place, handle: None });
        let opening = output::open(self.state.clone(), &display, place, self.runner.clone(), cx);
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

    fn schedule(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let state = self.state.read(cx);
        let selected = state.selected;
        let rows = state.schedule.iter().enumerate().map(|(index, item)| {
            let title: SharedString = item.title.clone().into();
            let glyph = match item.kind {
                Kind::Song => "music",
                Kind::Scripture => "book-open-text",
                Kind::Media => "image",
                Kind::Presentation => "presentation",
            };
            row(("entry", index), selected == Some(index))
                .child(icon(glyph).text_color(rgb(palette().muted)))
                .child(div().flex_1().min_w_0().truncate().child(title.clone()))
                .child(icon_button(("remove", index), "x", "Remove from the schedule", false).on_click(cx.listener(
                    move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.change(cx, |state| state.remove(index))
                    },
                )))
                .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                    window.focus(&this.focus, cx);
                    match event.click_count() {
                        2 => this.edit_entry(index, window, cx),
                        _ => this.change(cx, |state| state.select(index)),
                    }
                }))
                .on_drag(Dragged::Entry(index, title), |dragged, _, _, cx| ghost(dragged, cx))
                .on_drop(cx.listener(move |this, dragged: &Dragged, _, cx| {
                    cx.stop_propagation();
                    this.drop_on_schedule(dragged, index, cx)
                }))
        });
        let count = state.schedule.len();
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(heading("Schedule", palette().muted))
            .child(
                div()
                    .id("schedule")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .p_2()
                    .drag_over::<Dragged>(|style, _, _, _| style.bg(rgb(palette().raised)))
                    .on_drop(cx.listener(move |this, dragged: &Dragged, _, cx| {
                        this.drop_on_schedule(dragged, count.saturating_sub(1), cx)
                    }))
                    .children(rows)
                    .when(count == 0, |this| {
                        this.child(hint("Drag songs here, or press + in the library"))
                    }),
            )
    }

    fn drop_on_schedule(&mut self, dragged: &Dragged, to: usize, cx: &mut Context<Self>) {
        match dragged {
            Dragged::Entry(from, _) => self.change(cx, |state| state.reorder(*from, to)),
            Dragged::Song(id, _) => {
                let item = self.state.read(cx).song_item(*id);
                if let Some(item) = self.report(item, cx) {
                    self.add_to_schedule(item, cx);
                }
            }
        }
    }

    fn stage(&self, live: bool, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        // A low window keeps its height for the slide itself.
        let tile = if window.viewport_size().height < px(760.0) { 92.0 } else { 148.0 };
        let state = self.state.read(cx);
        let cue: Option<&Cue> = if live { state.live.as_ref() } else { state.preview.as_ref() };
        let color = if live { palette().live } else { palette().accent };
        let title = if live { "Live" } else { "Preview" };
        let hidden = live && state.screen != Screen::Show;
        let active = cue.is_some() && live == state.on_live;
        let tiles = cue.into_iter().flat_map(|cue| {
            cue.item.slides.iter().enumerate().map(|(index, slide)| {
                let current = index == cue.slide;
                div()
                    .id((title, index))
                    .w(px(tile))
                    .flex_none()
                    .cursor_pointer()
                    .child(
                        div()
                            .h(px(tile * 9.0 / 16.0))
                            .border_2()
                            .border_color(rgb(if current { color } else { palette().line }))
                            .child(slide_view(Some(slide.clone()), cue.item.theme.clone())),
                    )
                    .child(div().pt_1().text_xs().truncate().text_color(rgb(palette().muted))
                        .child(slide.label.clone()))
                    .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                        window.focus(&this.focus, cx);
                        let double = event.click_count() == 2;
                        this.change(cx, |state| {
                            state.on_live = live;
                            let cue = if live { &mut state.live } else { &mut state.preview };
                            if let Some(cue) = cue {
                                cue.slide = index;
                            }
                            if double && !live {
                                state.go_live();
                            }
                        })
                    }))
            })
        });
        let name = cue.map(|cue| cue.item.title.clone()).unwrap_or_default();
        let clip = state.live_clip(cx).filter(|_| live);
        let clip = clip.map(|clip| (clip.clone(), clip.read(cx).paused()));
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(
                heading(title, color)
                    // The arrow keys move through this one.
                    .when(active, |this| {
                        this.child(
                            div()
                                .id(("active", usize::from(live)))
                                .tooltip(tip_of("The arrow keys move through these slides"))
                                .child(icon("keyboard").text_color(rgb(palette().muted))),
                        )
                    })
                    .child(div().flex_1().min_w_0().truncate().font_weight(FontWeight::NORMAL)
                        .text_color(rgb(palette().muted)).child(name))
                    .when_some(clip, |this, (clip, paused)| {
                        let (glyph, label) =
                            if paused { ("play", "Play") } else { ("pause", "Pause") };
                        this.child(button("pause", Some(glyph), label, false).h_7().on_click(
                            move |_, _, cx| clip.update(cx, |clip, cx| clip.toggle_pause(cx)),
                        ))
                    })
                    .when(!live, |this| {
                        this.child(button("go-live", Some("play"), "Go live", cue.is_some())
                            .h_7()
                            .tooltip(command_tip(Command::GoLive, cx))
                            .on_click(Self::runs(Command::GoLive, cx)))
                    }),
            )
            .child(div().flex_1().min_h_0().p_3().bg(rgb(palette().field)).children(cue.map(|cue| {
                let slide = if live { state.live_slide() } else { cue.current().cloned() };
                match state.screen {
                    Screen::Black if live => div().size_full().bg(black()).into_any_element(),
                    Screen::Logo if live => output::logo(&state.logo, px(40.0)),
                    _ => slide_view(slide.filter(|_| !hidden), cue.item.theme.clone())
                        .into_any_element(),
                }
            })))
            .child(
                div()
                    .id(if live { "live-tiles" } else { "preview-tiles" })
                    .h(px(tile * 9.0 / 16.0 + 43.0))
                    .flex_none()
                    .flex()
                    .gap_2()
                    .p_2()
                    .overflow_x_scroll()
                    .track_scroll(&self.strips[usize::from(live)].0)
                    .children(tiles),
            )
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
        let tab = |glyph, command: Command, value: Tab| {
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
                    .child(tab("music", Command::ShowSongs, Tab::Songs))
                    .child(tab("book-open-text", Command::ShowScriptures, Tab::Scriptures))
                    .child(tab("image", Command::ShowMedia, Tab::Media))
                    .child(tab("presentation", Command::ShowPresentations, Tab::Presentations))
                    .child(tab("palette", Command::ShowThemes, Tab::Themes))
                    .child(tab("monitor", Command::ShowScreens, Tab::Screens)),
            )
            .child(div().flex_1().min_h_0().child(body))
    }

    fn song_list(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        // The tools that are used least give up their names first.
        let narrow = window.viewport_size().width < px(1180.0);
        let name = move |name: &'static str| if narrow { "" } else { name };
        let list = uniform_list(
            "song-list",
            self.songs.len(),
            cx.processor(|this, range: Range<usize>, _, cx| {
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
                            .child(div().w(px(260.0)).truncate().text_color(rgb(palette().muted))
                                .child(song.author))
                            .child(div().w(px(120.0)).truncate().text_color(rgb(palette().muted))
                                .child(place))
                            .child(icon_button(("add-song", index), "plus", "Add to the schedule", false).on_click(
                                cx.listener(move |this, _, _, cx| {
                                    cx.stop_propagation();
                                    let item = this.state.read(cx).song_item(id);
                                    if let Some(item) = this.report(item, cx) {
                                        this.add_to_schedule(item, cx);
                                    }
                                }),
                            ))
                            .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                                window.focus(&this.focus, cx);
                                this.preview_song(id, cx);
                                if event.click_count() == 2 {
                                    this.edit_library_song(window, cx);
                                }
                            }))
                            .on_drag(Dragged::Song(id, title), |dragged, _, _, cx| ghost(dragged, cx))
                    })
                    .collect::<Vec<_>>()
            }),
        )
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
                    .child(div().w(px(320.0)).min_w(px(180.0)).child(Input::new(&self.song_search)))
                    .child(button("new-song", Some("plus"), "New song", false)
                        .on_click(Self::runs(Command::NewSong, cx)))
                    .child(button("edit-song", Some("pencil"), "Edit", false).on_click(
                        cx.listener(|this, _, window, cx| this.edit_library_song(window, cx)),
                    ))
                    .child(button("import-songs", Some("file-down"), name("Import songs"), false)
                        .tooltip(|window, cx| {
                            Tooltip::new(
                                "Import songs: text, RTF, OpenLyrics, OpenSong, a ZIP of them, \
                                 or an EasyWorship profile or schedule",
                            )
                            .build(window, cx)
                        })
                        .on_click(cx.listener(|this, _, _, cx| this.import_songs(cx))))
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
            .child(div().flex_1().min_h_0().px_2().child(list))
    }

    fn verse_list(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let versions = self.bibles.iter().enumerate().map(|(index, bible)| {
            let id = bible.id;
            let place = self.versions.iter().position(|chosen| *chosen == id);
            row(("bible", index), place.is_some())
                .child(div().w_12().font_weight(FontWeight::SEMIBOLD).child(bible.abbreviation.clone()))
                .child(div().flex_1().min_w_0().truncate().text_color(rgb(palette().muted))
                    .child(bible.name.clone()))
                .on_click(cx.listener(move |this, _, _, cx| {
                    match this.versions.iter().position(|chosen| *chosen == id) {
                        Some(at) if this.versions.len() > 1 => {
                            this.versions.remove(at);
                        }
                        Some(_) => {}
                        None => {
                            this.versions.truncate(1);
                            this.versions.push(id);
                        }
                    }
                    this.find_verses(cx);
                }))
        });
        let offers = OFFERS.iter().enumerate().filter_map(|(index, offer)| {
            if self.bibles.iter().any(|bible| bible.abbreviation == offer.abbreviation) {
                return None;
            }
            let (glyph, action) = match offer.source {
                Source::Download(_) => ("download", "Accept and download"),
                Source::LicensedFile => ("file-down", "Choose licensed file"),
            };
            let open = self.offer == Some(index);
            Some(
                div()
                    .child(
                        row(("offer", index), open)
                            .text_color(rgb(palette().muted))
                            .child(icon(glyph).text_color(rgb(palette().muted)))
                            .child(div().w_10().child(offer.abbreviation))
                            .child(div().flex_1().min_w_0().truncate().child(offer.name))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.offer = (!open).then_some(index);
                                cx.notify();
                            })),
                    )
                    .when(open, |this| {
                        this.child(
                            div()
                                .p_2()
                                .flex()
                                .flex_col()
                                .gap_1()
                                .text_xs()
                                .child(offer.license)
                                .child(div().text_color(rgb(palette().muted)).child(offer.attribution))
                                .child(button(("accept", index), None, action, true).on_click(
                                    cx.listener(move |this, _, _, cx| this.add_bible(index, cx)),
                                )),
                        )
                    }),
            )
        });
        let nothing_found =
            self.verses.is_empty() && !self.verse_search.read(cx).value().trim().is_empty();
        let language = self
            .versions
            .first()
            .and_then(|id| self.bibles.iter().find(|bible| bible.id == *id))
            .map(|bible| bible.language.clone())
            .unwrap_or_default();
        let list = uniform_list(
            "verse-list",
            self.verses.len(),
            cx.processor(move |this, range: Range<usize>, _, cx| {
                range
                    .filter_map(|index| this.verses.get(index).cloned().map(|verse| (index, verse)))
                    .map(|(index, verse)| {
                        let reference = crate::db::bibles::Reference {
                            book: verse.book,
                            chapter: verse.chapter,
                            verses: Some((verse.verse, verse.verse)),
                        };
                        let place = format!(
                            "{} {}:{}",
                            book_name(verse.book, &language),
                            verse.chapter,
                            verse.verse
                        );
                        row(("verse", index), false)
                            .child(div().w(px(150.0)).flex_none().truncate()
                                .text_color(rgb(palette().accent)).child(place))
                            .child(div().flex_1().min_w_0().truncate().child(verse.text))
                            .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                                window.focus(&this.focus, cx);
                                this.preview_scripture(reference, cx);
                                if event.click_count() == 2 {
                                    this.change(cx, AppState::go_live);
                                }
                            }))
                    })
                    .collect::<Vec<_>>()
            }),
        )
        .size_full();
        div()
            .size_full()
            .flex()
            .child(
                div()
                    .id("versions")
                    .w(px(240.0))
                    .flex_none()
                    .px_2()
                    .overflow_y_scroll()
                    .children(versions)
                    .children(offers)
                    .child(hint("Pick a second translation to show both together")),
            )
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
                            .items_center()
                            .gap_1()
                            .px_2()
                            .pb_2()
                            .child(div().w(px(320.0)).child(Input::new(&self.verse_search)))
                            .child(button("add-passage", Some("plus"), "Add passage", false)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.preview_reference(cx);
                                    let cue = this.state.read(cx).preview.clone();
                                    if let Some(cue) = cue
                                        && cue.item.kind == Kind::Scripture
                                    {
                                        this.add_to_schedule(cue.item, cx);
                                    }
                                }))),
                    )
                    .when(nothing_found, |this| {
                        this.child(hint("No verse matches in the first translation"))
                    })
                    .child(div().flex_1().min_h_0().px_2().child(list)),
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
            tile(("media", id as usize), glyph, &item, current)
                .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                    window.focus(&this.focus, cx);
                    this.select_media(id, window, cx);
                    if event.click_count() == 2 {
                        this.change(cx, AppState::go_live);
                    }
                }))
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
                    .child(div().w(px(80.0)).child(Input::new(&self.countdown)))
                    .child(button("countdown", Some("timer"), "Countdown", false)
                        .on_click(cx.listener(|this, _, _, cx| this.show_countdown(cx))))
                    .child(div().w(px(220.0)).child(Input::new(&self.page)))
                    .child(button("capture", Some("globe"), "Capture page", false)
                        .on_click(cx.listener(|this, _, _, cx| this.capture_page(cx))))
                    .when(selected.is_some(), |this| {
                        this.child(button("add-media", Some("plus"), "Add to schedule", false)
                            .on_click(cx.listener(|this, _, _, cx| this.schedule_preview(cx))))
                            .child(button("delete-media", Some("trash"), "Remove", false).on_click(
                                cx.listener(|this, _, _, cx| {
                                    if let Some(id) = this.media_selected.take() {
                                        let deleted = this.state.read(cx).db.delete_media(id);
                                        this.report(deleted, cx);
                                        this.load_media(cx);
                                    }
                                }),
                            ))
                    })
                    .when(visual, |this| {
                        this.child(button("background", Some("palette"), "Use as background", false)
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.use_as_background(window, cx)
                            })))
                    })
                    .when_some(as_logo, |this, on| {
                        this.child(button("use-logo", Some("church"), "Use as logo", on).on_click(
                            cx.listener(|this, _, window, cx| this.use_as_logo(window, cx)),
                        ))
                    })
                    .when(timed, |this| {
                        this.child(div().w(px(110.0)).child(Input::new(&self.trim[0])))
                            .child(div().w(px(110.0)).child(Input::new(&self.trim[1])))
                            .child(button("trim", Some("scissors"), "Trim", false).on_click(
                                cx.listener(|this, _, window, cx| this.save_trim(window, cx)),
                            ))
                    }),
            )
            .child(grid("media-grid").children(tiles).when(self.media.is_empty(), |this| {
                this.child(hint("Import pictures, videos or music to use them here"))
            }))
    }

    fn schedule_preview(&mut self, cx: &mut Context<Self>) {
        if let Some(cue) = self.state.read(cx).preview.clone() {
            self.add_to_schedule(cue.item, cx);
        }
    }

    fn presentation_list(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let tiles = self.presentations.iter().map(|(id, item)| {
            let (id, shown) = (*id, item.clone());
            tile(("presentation", id as usize), "presentation", item, false)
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
                            .on_click(cx.listener(move |this, _, _, cx| {
                                cx.stop_propagation();
                                let deleted = this.state.read(cx).db.delete_presentation(id);
                                this.report(deleted, cx);
                                this.load_media(cx);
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
            }))
    }

    fn theme_list(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let state = self.state.read(cx);
        let several = state.themes.len() > 1;
        let tiles = state.themes.iter().enumerate().map(|(index, theme)| {
            let slide = crate::slide::Slide {
                document: crate::text::model::Document::from_plain("Sample text"),
                ..Default::default()
            };
            let current = state.theme == index;
            div()
                .id(("theme", index))
                .w(px(176.0))
                .cursor_pointer()
                .child(
                    div()
                        .h(px(99.0))
                        .border_2()
                        .border_color(rgb(if current { palette().accent } else { palette().line }))
                        .child(slide_view(Some(slide), theme.clone())),
                )
                .child(div().pt_1().text_sm().truncate().child(theme.name.clone()))
                .on_click(cx.listener(move |this, _, window, cx| {
                    window.focus(&this.focus, cx);
                    this.configure(window, cx, |state| {
                        state.theme = index;
                        let theme = state.themes[index].clone();
                        if let Some(cue) = &mut state.preview {
                            cue.item.theme = theme.clone();
                        }
                        if let Some(entry) =
                            state.selected.and_then(|at| state.schedule.get_mut(at))
                        {
                            entry.theme = theme;
                        }
                    })
                }))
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
                            .gap_1()
                            .px_2()
                            .pb_2()
                            .child(button("file-themes", Some("image-plus"), "New from picture or video", false)
                                .on_click(Self::runs(Command::ThemesFromFiles, cx)))
                            .child(button("copy-theme", Some("copy-plus"), "Duplicate", false)
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.configure(window, cx, |state| {
                                        state.add_theme(state.current_theme().clone())
                                    });
                                    this.theme_scroll.scroll_to_item(this.state.read(cx).theme)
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
                    .child(grid("theme-grid").track_scroll(&self.theme_scroll).children(tiles)),
            )
            .child(self.theme_editor.clone())
    }

    fn screen_list(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        let displays = self.displays(window, cx);
        let alone = displays.len() == 1;
        let names: Vec<String> =
            self.state.read(cx).themes.iter().map(|theme| theme.name.clone()).collect();
        let cards = displays.into_iter().enumerate().map(|(index, display)| {
            let Display { key, display, operator, setup } = display;
            let size = display.bounds().size;
            let (width, height) = (f32::from(size.width), f32::from(size.height));
            let mut title = format!("Screen {}  ·  {width:.0} × {height:.0}", index + 1);
            if let Some(socket) = output::socket(&display) {
                title += &format!("  ·  {socket}");
            }
            let role = |id: &'static str, glyph, label, role: Role| {
                let (key, setup) = (key.clone(), setup.clone());
                button((id, index), Some(glyph), label, setup.role == role).on_click(cx.listener(
                    move |this, _, window, cx| {
                        let setup = ScreenSetup { role, ..setup.clone() };
                        this.configure(window, cx, |state| {
                            state.screens.insert(key.clone(), setup);
                        })
                    },
                ))
            };
            let theme = |at: usize, label: String, theme: Option<String>| {
                let (key, setup) = (key.clone(), setup.clone());
                let on = setup.theme == theme;
                row(("screen-theme", index * 1000 + at), on).child(label).on_click(cx.listener(
                    move |this, _, window, cx| {
                        let setup = ScreenSetup { theme: theme.clone(), ..setup.clone() };
                        this.configure(window, cx, |state| {
                            state.screens.insert(key.clone(), setup);
                        })
                    },
                ))
            };
            let note = match (operator, alone) {
                (true, true) => "The only screen: the output opens in a window",
                (true, false) => "Your screen: the output opens in a window",
                _ => "The output fills this screen",
            };
            div()
                .w(px(330.0))
                .h_full()
                .flex_none()
                .flex()
                .flex_col()
                .gap_2()
                .p_3()
                .rounded(CORNER * 2.0)
                .border_1()
                .border_color(rgb(palette().line))
                .bg(rgb(palette().base))
                .child(div().font_weight(FontWeight::SEMIBOLD).child(title))
                .child(div().text_xs().text_color(rgb(palette().muted)).child(note))
                .child(
                    div()
                        .flex()
                        .gap_1()
                        .child(role("role-off", "monitor-off", "Off", Role::Off))
                        .child(role("role-audience", "users", "Audience", Role::Audience))
                        .child(role("role-stage", "mic-vocal", "Stage", Role::Stage)),
                )
                .when(setup.role == Role::Audience, |this| {
                    this.child(div().text_xs().text_color(rgb(palette().muted)).child("Look")).child(
                        div()
                            .id(("screen-themes", index))
                            .flex_1()
                            .min_h_0()
                            .overflow_y_scroll()
                            .child(theme(0, "Theme of each item".into(), None))
                            .children(names.iter().enumerate().map(|(at, name)| {
                                theme(at + 1, name.clone(), Some(name.clone()))
                            })),
                    )
                })
        });
        div().id("screens-list").size_full().flex().gap_3().px_3().pb_3().overflow_x_scroll()
            .children(cards)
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
    setup: ScreenSetup,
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

/// Completes a file name typed without its ending.
fn named(mut path: std::path::PathBuf, extension: &str) -> std::path::PathBuf {
    if path.extension().is_none() {
        path.set_extension(extension);
    }
    path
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
        .overflow_y_scroll()
}

/// A thumbnail of an item's first slide with its title.
fn tile(
    id: impl Into<ElementId>,
    glyph: &'static str,
    item: &Item,
    selected: bool,
) -> Stateful<Div> {
    let border = if selected { palette().accent } else { palette().line };
    div()
        .id(id)
        .w(px(176.0))
        .cursor_pointer()
        .child(
            div()
                .h(px(99.0))
                .border_2()
                .border_color(rgb(border))
                .child(slide_view(item.slides.first().cloned(), item.theme.clone())),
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

fn ghost(dragged: &Dragged, cx: &mut App) -> Entity<Ghost> {
    let (Dragged::Song(_, title) | Dragged::Entry(_, title)) = dragged;
    let title = title.clone();
    cx.new(|_| Ghost(title))
}

impl Render for Shell {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let library = (window.viewport_size().height * 0.38).clamp(px(200.0), px(360.0));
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
                    this.run(command.0, window, cx)
                }))
                .child(self.title_bar(cx))
                .child(self.command_bar(window, cx))
                .child(
                    div().flex_1().min_h_0().px(px(5.0)).child(
                        h_resizable("columns")
                            .with_state(&self.splits[0])
                            .child(
                                resizable_panel()
                                    .size(px(270.0))
                                    .fixed()
                                    .child(card(self.schedule(cx))),
                            )
                            .child(
                                resizable_panel().child(
                                    v_resizable("rows")
                                        .with_state(&self.splits[1])
                                        .child(resizable_panel().child(
                                            h_resizable("stages")
                                                .with_state(&self.splits[2])
                                                .child(resizable_panel().child(card(self.stage(false, window, cx))))
                                                .child(resizable_panel().child(card(self.stage(true, window, cx)))),
                                        ))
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
                )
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
