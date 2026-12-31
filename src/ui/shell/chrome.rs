//! The frame of the main window: title bar with menus, command bar, status
//! bar, and what each command does.

use super::*;
use crate::{app::Preferences, media::proxy};
use gpui_kit::component::{GlobalState, TitleBar};

/// Below this width the command bar shows only icons.
const NARROW: f32 = 1000.0;
/// From this width on it also shows the keys.
const WIDE: f32 = 1360.0;

/// Digits typed to go to a verse, a chorus or a slide.
#[derive(Default)]
pub(super) struct Jump {
    letter: Option<char>,
    digits: String,
}

impl Jump {
    fn label(&self) -> String {
        let name = match self.letter {
            Some('v') => "verse",
            Some('c') => "chorus",
            Some('b') => "bridge",
            _ => "slide",
        };
        format!("Go to {name} {}  ·  press Enter", self.digits)
    }
}

fn menus(appearance: Appearance, prefs: &Preferences) -> Vec<Menu> {
    use Command::*;
    let item = |command: Command| MenuItem::Action {
        name: command.label().into(),
        action: command.action(),
        os_action: None,
        checked: match command {
            FollowSystem => appearance == Appearance::System,
            LightMode => appearance == Appearance::Light,
            DarkMode => appearance == Appearance::Dark,
            StudioMode => prefs.studio,
            SongCredits => prefs.credits,
            _ => false,
        },
        disabled: false,
    };
    let menu = |name: &'static str, groups: &[&[Command]]| {
        let mut items = Vec::new();
        for group in groups {
            if !items.is_empty() {
                items.push(MenuItem::separator());
            }
            items.extend(group.iter().copied().map(item));
        }
        Menu::new(name).items(items)
    };
    let mut view = menu("View", &[
        &[StudioMode],
        &[ShowSongs, ShowScriptures, ShowMedia, ShowPresentations, ShowThemes, ShowScreens],
    ]);
    view.items.push(MenuItem::separator());
    view.items.push(MenuItem::Submenu(menu("Appearance", &[
        &[FollowSystem, LightMode, DarkMode],
    ])));
    view.items.push(MenuItem::separator());
    view.items.push(item(Shortcuts));
    let mut file = menu("File", &[
        &[Home],
        &[NewSchedule, OpenSchedule, SaveSchedule, SaveScheduleAs],
        &[ImportSongs, ImportBible, ImportMedia, ImportPresentation],
        &[ExportSongs, UsageReport],
        &[Quit],
    ]);
    // Right below "Open schedule".
    file.items.insert(4, MenuItem::Submenu(home::recent_menu(&prefs.recent)));
    vec![
        file,
        menu(
            "Schedule",
            &[
                &[NextItem, PreviousItem],
                &[UndoChange, RedoChange],
                &[EditItem, DuplicateItem, CutItem, CopyItem, PasteItem, RemoveItem],
                &[ThemeForAll, ThemeColors],
            ],
        ),
        menu("Create", &[&[NewSong, NewPresentation, ThemesFromFiles], &[CopyStyle]]),
        menu("Live", &[
            &[GoLive],
            &[ClearText, Black, Logo],
            &[NextSlide, PreviousSlide, FirstSlide, LastSlide],
            &[PauseClip, SongCredits],
            &[Output, SwitchRatio, SwapScreens],
        ]),
        menu("Alerts", &[&[Alerts], &[LiveMessage, StageMessage, ChildNumber]]),
        view,
    ]
}

/// Puts the menus in place; needed again when a tick in them moves.
pub(super) fn load_menus(prefs: &Preferences, cx: &mut App) {
    let appearance = cx.try_global::<Appearance>().copied().unwrap_or_default();
    let menus = menus(appearance, prefs).into_iter().map(Menu::owned).collect();
    GlobalState::global_mut(cx).set_app_menus(menus);
}

impl Shell {
    pub(super) fn run(&mut self, command: Command, window: &mut Window, cx: &mut Context<Self>) {
        use Command::*;
        self.jump = None;
        match command {
            GoLive => self.change(cx, AppState::go_live),
            ClearText => self.change(cx, |state| state.toggle_screen(Screen::Clear)),
            Black => self.change(cx, |state| state.toggle_screen(Screen::Black)),
            Logo => self.change(cx, |state| state.toggle_screen(Screen::Logo)),
            SwapScreens => self.swap_screens(window, cx),
            Output => self.toggle_output(window, cx),
            SwitchRatio => {
                let other = match self.state.read(cx).ratio {
                    Ratio::Wide => Ratio::Standard,
                    Ratio::Standard => Ratio::Wide,
                };
                self.set_ratio(other, window, cx);
            }
            PauseClip => {
                if let Some(clip) = self.state.read(cx).live_clip(cx).cloned() {
                    clip.update(cx, |clip, cx| clip.toggle_pause(cx));
                }
            }
            SongCredits => {
                self.remember(cx, |prefs| prefs.credits = !prefs.credits);
                // The outputs have to hear of it, too.
                self.change(cx, |_| {});
                self.reload_menus(cx);
            }
            StudioMode => {
                let studio = !self.state.read(cx).prefs.studio;
                let saved = self.state.update(cx, |state, _| state.set_studio(studio));
                self.report(saved, cx);
                self.change(cx, |_| {});
                self.reload_menus(cx);
            }
            NextSlide => self.change(cx, |state| state.step(true)),
            PreviousSlide => self.change(cx, |state| state.step(false)),
            FirstSlide => self.change(cx, |state| state.go_to(0)),
            LastSlide => self.change(cx, AppState::go_to_last),
            NextItem => self.change(cx, |state| state.step_item(true)),
            PreviousItem => self.change(cx, |state| state.step_item(false)),
            JumpVerse => self.start_jump('v'),
            JumpChorus => self.start_jump('c'),
            JumpBridge => self.start_jump('b'),
            Home => self.toggle_home(cx),
            ClearRecent => self.clear_recent(cx),
            NewSchedule => self.proceed(Next::New, cx),
            OpenSchedule => self.choose_schedule(window, cx),
            SaveSchedule => self.save_schedule(None, cx),
            SaveScheduleAs => self.save_schedule_as(None, cx),
            EditItem => {
                if let Some(index) = self.state.read(cx).selected() {
                    self.edit_entry(index, window, cx);
                }
            }
            RemoveItem => {
                if let Some(index) = self.state.read(cx).selected() {
                    self.change(cx, |state| state.remove(index));
                }
            }
            DuplicateItem => {
                if let Some(index) = self.state.read(cx).selected() {
                    self.duplicate_entry(index, cx);
                }
            }
            CutItem => {
                if let Some(index) = self.state.read(cx).selected() {
                    self.cut_entry(index, cx);
                }
            }
            CopyItem => {
                if let Some(index) = self.state.read(cx).selected() {
                    self.copy_entry(index, cx);
                }
            }
            PasteItem => self.paste_entry(self.state.read(cx).selected(), cx),
            ThemeForAll => self.use_theme_for_all(self.state.read(cx).theme, cx),
            ThemeColors => {
                if let Some(index) = self.state.read(cx).selected() {
                    self.use_theme_colors(index, cx);
                }
            }
            UndoChange => self.travel(true, window, cx),
            RedoChange => self.travel(false, window, cx),
            CopyStyle => self.open_copy_style(self.state.read(cx).theme, window, cx),
            Alerts => self.open_alerts(self.alert_target, window, cx),
            LiveMessage => self.open_alerts(AlertTarget::Live, window, cx),
            StageMessage => self.open_alerts(AlertTarget::Stage, window, cx),
            ChildNumber => self.open_alerts(AlertTarget::Child, window, cx),
            ShowSongs | ShowScriptures | ShowMedia | ShowPresentations | ShowThemes | ShowScreens => {
                if let Some(tab) = Tab::shown_by(command) {
                    self.show_tab(tab, cx);
                }
            }
            NewSong | NewPresentation => {
                let deck = command == NewPresentation;
                let target = if deck { Target::Presentation(None) } else { Target::Library };
                let theme = self.state.read(cx).current_theme().clone();
                let slides = deck.then(Vec::new);
                self.edit(Song::default(), slides, target, theme, window, cx);
            }
            ImportSongs => self.import_songs(window, cx),
            ImportBible => self.import_bible(window, cx),
            ImportMedia => self.import_files(Import::Media, window, cx),
            ImportPresentation => self.import_files(Import::Presentation, window, cx),
            ThemesFromFiles => self.import_files(Import::Themes, window, cx),
            ExportSongs => self.export_songs(cx),
            UsageReport => self.save_usage_report(cx),
            FollowSystem => self.set_appearance(Appearance::System, window, cx),
            LightMode => self.set_appearance(Appearance::Light, window, cx),
            DarkMode => self.set_appearance(Appearance::Dark, window, cx),
            Shortcuts => self.open_shortcuts(window, cx),
            Quit => self.close(window, cx),
            // The editor's own; see `SongEditor` and `RichEditor`.
            SaveEdit | ZoomIn | ZoomOut | ZoomFit | ZoomFull | AddTextBox | AddPicture | AddShape | Duplicate | BringForward
            | SendBackward | SplitSlide | Indent | Outdent
            | InsertTab | Undo | Redo | Bold | Italic | Underline | AlignLeft | AlignCenter
            | AlignRight | AlignJustify => {}
        }
        cx.notify();
    }

    /// Runs a command chosen with the mouse.
    pub(super) fn runs(
        command: Command,
        cx: &Context<Self>,
    ) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
        cx.listener(move |this, _, window, cx| {
            window.focus(&this.focus, cx);
            this.run(command, window, cx);
        })
    }

    fn start_jump(&mut self, letter: char) {
        self.jump = Some(Jump { letter: Some(letter), digits: String::new() });
    }

    /// Follows `V 2 Enter`, `C Enter` and `14 Enter`. Returns whether the key
    /// belonged to such a sequence and must do nothing else.
    pub(super) fn jump_key(&mut self, key: &Keystroke, cx: &mut Context<Self>) -> bool {
        let modifiers = key.modifiers;
        if modifiers.control || modifiers.alt || modifiers.platform || key.is_modifier_key() {
            return false;
        }
        let digit = key.key.len() == 1 && key.key.as_bytes()[0].is_ascii_digit();
        let used = || cx.global::<Keys>().choices.owner(&key_name(key), Command::NewSong).is_some();
        if self.jump.is_none() && (!digit || used()) {
            return false;
        }
        cx.notify();
        let jump = self.jump.get_or_insert_default();
        match key.key.as_str() {
            _ if digit && jump.digits.len() < 3 => jump.digits.push_str(&key.key),
            _ if digit => {}
            "backspace" => {
                jump.digits.pop();
            }
            "escape" => self.jump = None,
            "enter" => {
                let Jump { letter, digits } = self.jump.take().unwrap_or_default();
                let number = digits.parse::<usize>().unwrap_or(1).max(1);
                self.change(cx, |state| {
                    let slide = match letter {
                        Some(letter) => {
                            state.active().and_then(|cue| cue.item.section(letter, number))
                        }
                        None => Some(number - 1),
                    };
                    if let Some(slide) = slide {
                        state.go_to(slide);
                    }
                });
            }
            // Any other key means the operator changed their mind.
            _ => {
                self.jump = None;
                return false;
            }
        }
        true
    }

    fn set_appearance(
        &mut self,
        appearance: Appearance,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        palette::apply(appearance, window.appearance(), cx);
        self.reload_menus(cx);
        let saved = self.state.read(cx).db.set_setting("appearance", &appearance);
        self.report(saved, cx);
    }

    pub(super) fn reload_menus(&mut self, cx: &mut Context<Self>) {
        let prefs = self.state.read(cx).prefs.clone();
        load_menus(&prefs, cx);
        self.menu_bar.update(cx, |bar, cx| bar.reload(cx));
    }

    fn open_shortcuts(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let dialog = cx.new(|cx| ShortcutsDialog::new(window, cx));
        let events = cx.subscribe_in(&dialog, window, |this, _, event, window, cx| match event {
            ShortcutsEvent::Changed(choices) => {
                let saved = this.state.read(cx).db.set_setting("shortcuts", choices);
                this.report(saved, cx);
            }
            ShortcutsEvent::Close => this.close_overlay(window, cx),
        });
        self.open_overlay(Overlay::Shortcuts { dialog, _events: events }, window, cx);
    }

    pub(super) fn open_overlay(
        &mut self,
        overlay: Overlay,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.overlay = Some(overlay);
        // A menu gives the keyboard back to the window once it has closed.
        cx.on_next_frame(window, |this, window, cx| match &this.overlay {
            Some(Overlay::Shortcuts { dialog, .. }) => {
                dialog.update(cx, |dialog, cx| dialog.focus(window, cx));
            }
            Some(Overlay::Alerts) => {
                this.alert.update(cx, |alert, cx| alert.focus(window, cx));
            }
            Some(Overlay::Bible(form)) => form.focus(window, cx),
            Some(Overlay::Adjust { dialog, .. }) => {
                dialog.update(cx, |dialog, cx| dialog.focus(window, cx));
            }
            _ => {}
        });
        cx.notify();
    }

    pub(super) fn close_overlay(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.overlay = None;
        match &self.song_editor {
            Some((editor, _)) => editor.update(cx, |editor, cx| editor.take_focus(window, cx)),
            None => window.focus(&self.focus, cx),
        }
        if let Some(path) = self.to_open.take() {
            self.open_file(path, window, cx);
        }
        cx.notify();
    }

    /// Closes the dialog with Escape, unless Escape is the key being chosen.
    pub(super) fn leave_overlay(
        &mut self,
        key: &Keystroke,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let busy = match &self.overlay {
            Some(Overlay::Shortcuts { dialog, .. }) => dialog.read(cx).is_recording(),
            _ => false,
        };
        let leave = key.key == "escape" && !busy;
        if leave {
            self.close_overlay(window, cx);
        }
        leave
    }

    pub(super) fn title_bar(&self, cx: &Context<Self>) -> impl IntoElement {
        let name = match &self.schedule_path {
            Some(path) => path.file_stem().unwrap_or_default().to_string_lossy().into_owned(),
            None => "Untitled schedule".to_owned(),
        };
        let changed = if self.state.read(cx).schedule == self.saved { "" } else { " •" };
        TitleBar::new()
            .h(sized(TITLE_BAR))
            .on_close_window(cx.listener(|this, _, window, cx| this.close(window, cx)))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .h_full()
                    .child(icon("church").text_color(rgb(palette().accent)))
                    .child(div().h_full().w(sized(400.0)).child(self.menu_bar.clone())),
            )
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .text_xs()
                    .text_color(rgb(palette().muted))
                    .child(match self.home {
                        Some(_) => "OpenShow".to_owned(),
                        None => format!("{name}{changed} – OpenShow"),
                    }),
            )
            // Keeps the name in the middle, opposite the menus.
            .child(div().w(sized(200.0)).min_w_0())
    }

    pub(super) fn command_bar(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        let state = self.state.read(cx);
        let (screen, on_output) = (state.screen, self.output_on);
        let alerts = [&state.message, &state.nursery, &state.stage_message];
        let alerts = alerts.iter().any(|alert| alert.is_some());
        let width = window.viewport_size().width;
        let tool = |glyph: &'static str, label: &'static str, command: Command, on: bool| {
            let key = commands::hint(command, cx).filter(|_| width >= sized(WIDE));
            let words = if width < sized(NARROW) { "" } else { label };
            let ink = if on { palette().on_accent } else { palette().muted };
            button(command.id(), Some(glyph), words, on)
                .tooltip(command_tip(command, cx))
                .children(key.map(|key| div().text_xs().text_color(rgb(ink)).child(key)))
                .on_click(Self::runs(command, cx))
        };
        let output = if on_output { ("circle-stop", "Stop") } else { ("play", "Start") };
        let ratios = Ratio::ALL.into_iter().enumerate().map(|(index, ratio)| {
            button(("screen-ratio", index), None, ratio.label(), state.ratio == ratio)
                .tooltip(tip_of(format!("Show the slides in {} to the audience", ratio.label())))
                .on_click(cx.listener(move |this, _, window, cx| {
                    window.focus(&this.focus, cx);
                    this.set_ratio(ratio, window, cx);
                }))
        });
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap_1()
            .h_11()
            .px_2()
            .child(
                icon_button("home", "house", Command::Home.label(), self.home.is_some())
                    .on_click(Self::runs(Command::Home, cx)),
            )
            .child(tool("folder-open", "Open", Command::OpenSchedule, false))
            .child(tool("save", "Save", Command::SaveSchedule, false))
            .child(divider())
            .child(tool("bell-ring", "Alerts", Command::Alerts, alerts))
            .child(tool("columns-2", "Studio mode", Command::StudioMode, state.prefs.studio))
            .child(div().flex_1())
            .child(tool("image", "Logo", Command::Logo, screen == Screen::Logo))
            .child(tool("eraser", "Clear text", Command::ClearText, screen == Screen::Clear))
            .child(tool("monitor-off", "Black", Command::Black, screen == Screen::Black))
            .child(divider())
            .children(ratios)
            .child(divider())
            .child(tool(output.0, output.1, Command::Output, on_output))
    }

    pub(super) fn status_bar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let state = self.state.read(cx);
        let mut players = state.players.iter();
        let playback_error = players.find_map(|player| player.read(cx).error.clone());
        let status = match &self.jump {
            Some(jump) => Some(SharedString::from(jump.label())),
            None => self.status.clone(),
        };
        let screens = self.outputs.len();
        let output = match (self.output_on, screens) {
            (false, _) => "Output off".to_owned(),
            (true, 1) => "Output on 1 screen".to_owned(),
            (true, _) => format!("Output on {screens} screens"),
        };
        let appearance = cx.try_global::<Appearance>().copied().unwrap_or_default();
        let alerts = AlertTarget::ALL.into_iter().filter_map(|target| {
            let text = target.text(state)?.clone();
            Some(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap_1()
                    .max_w(sized(260.0))
                    .pl_2()
                    .rounded(CORNER)
                    .bg(rgb(palette().live))
                    .text_color(rgb(palette().on_live))
                    .child(icon(target.glyph()).size_3().text_color(rgb(palette().on_live)))
                    .child(div().min_w_0().truncate().child(text))
                    .child(
                        div()
                            .id(target.label())
                            .px_1()
                            .cursor_pointer()
                            .tooltip(tip_of("Stop showing this"))
                            .child(icon("x").size_3().text_color(rgb(palette().on_live)))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.change(cx, |state| target.set(state, None))
                            })),
                    ),
            )
        });
        let alerts: Vec<_> = alerts.collect();
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap_3()
            .h_7()
            .px_3()
            .text_xs()
            .text_color(rgb(palette().muted))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(div().min_w_0().truncate().children(status))
                    .children(state.undoable().map(|name| {
                        div()
                            .id("undo-change")
                            .flex()
                            .flex_none()
                            .items_center()
                            .gap_1()
                            .cursor_pointer()
                            .text_color(rgb(palette().accent))
                            .tooltip(command_tip(Command::UndoChange, cx))
                            .child(icon("undo-2").size_3().text_color(rgb(palette().accent)))
                            .child(format!("Undo {name}"))
                            .on_click(Self::runs(Command::UndoChange, cx))
                    })),
            )
            .children(playback_error.map(|error| {
                div().max_w(sized(400.0)).truncate().text_color(rgb(palette().live)).child(error)
            }))
            .children(alerts)
            .children(proxy::is_working(cx).then_some("Preparing adjusted pictures and videos…"))
            .child(output)
            .child(format!("{} songs", self.songs.len()))
            .child(
                div()
                    .id("appearance")
                    .flex()
                    .items_center()
                    .gap_1()
                    .cursor_pointer()
                    .tooltip(tip_of("Light, dark, or the same as the computer"))
                    .child(icon(appearance.glyph()).size_3p5().text_color(rgb(palette().muted)))
                    .child(appearance.label())
                    .on_click(cx.listener(move |this, _, window, cx| {
                        let next = match appearance {
                            Appearance::System => Appearance::Light,
                            Appearance::Light => Appearance::Dark,
                            Appearance::Dark => Appearance::System,
                        };
                        this.set_appearance(next, window, cx);
                    })),
            )
    }

    pub(super) fn overlay_view(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        Some(match self.overlay.as_ref()? {
            Overlay::Shortcuts { dialog, .. } => dialog.clone().into_any_element(),
            Overlay::Alerts => self.alerts_dialog(cx).into_any_element(),
            Overlay::Unsaved(next) => self.unsaved_dialog(next, cx).into_any_element(),
            Overlay::LeaveEditor(path) => self.leave_editor_dialog(path, cx).into_any_element(),
            Overlay::Bible(form) => self.bible_dialog(form, cx).into_any_element(),
            Overlay::RemoveBible(bible) => self.remove_bible_dialog(bible, cx).into_any_element(),
            Overlay::CopyStyle { from, chosen, colors } => {
                self.copy_style_dialog(*from, chosen, *colors, cx).into_any_element()
            }
            Overlay::Delete(doomed) => self.delete_dialog(doomed, cx).into_any_element(),
            Overlay::Adjust { dialog, .. } => dialog.clone().into_any_element(),
        })
    }
}
