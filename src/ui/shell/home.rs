//! What OpenShow starts with: the schedules that were open lately, and the
//! way to a new one. The outputs go on behind it.

use super::*;
use crate::{app::Recent, ui::files};
use jiff::{Timestamp, Zoned, tz::TimeZone};
use std::path::Path;

pub(super) struct Home {
    /// The file the arrow keys are at.
    at: usize,
    scroll: ScrollHandle,
    /// Files that are not there, such as those on a USB stick.
    missing: Vec<PathBuf>,
    _search: Task<()>,
}

/// Opens one of the last schedules from the menu.
#[derive(Clone, Debug, PartialEq, Action)]
#[action(namespace = openshow, no_json)]
pub(super) struct OpenRecent(pub PathBuf);

fn title(path: &Path) -> String {
    path.file_stem().unwrap_or_default().to_string_lossy().into_owned()
}

/// The folder of a file, as short as people write it.
fn folder(path: &Path, own: Option<&Path>) -> String {
    let folder = path.parent().unwrap_or(path);
    match own.filter(|_| cfg!(unix)).and_then(|own| folder.strip_prefix(own).ok()) {
        Some(rest) if rest.as_os_str().is_empty() => "~".to_owned(),
        Some(rest) => format!("~/{}", rest.display()),
        None => folder.display().to_string(),
    }
}

/// When a file was last open.
fn moment(opened: i64, now: &Zoned) -> String {
    let Ok(opened) = Timestamp::from_second(opened) else { return String::new() };
    let opened = opened.to_zoned(now.time_zone().clone());
    let time = opened.strftime("%H:%M");
    if opened.date() == now.date() {
        format!("Today {time}")
    } else if now.date().yesterday().is_ok_and(|yesterday| opened.date() == yesterday) {
        format!("Yesterday {time}")
    } else {
        opened.strftime("%-d %b %Y").to_string()
    }
}

/// The last schedules for the menu. Only those of the same name need more
/// than that to be told apart.
pub(super) fn recent_menu(recent: &[Recent]) -> Menu {
    let mut items: Vec<MenuItem> = recent
        .iter()
        .map(|Recent { path, .. }| {
            let name = title(path);
            let same = recent.iter().filter(|other| title(&other.path) == name).count();
            let place = path.parent().and_then(Path::file_name).filter(|_| same > 1);
            let name = match place {
                Some(place) => format!("{name}  ({})", place.to_string_lossy()),
                None => name,
            };
            MenuItem::action(name, OpenRecent(path.clone()))
        })
        .collect();
    if !items.is_empty() {
        items.push(MenuItem::separator());
    }
    let clear = Command::ClearRecent;
    items.push(MenuItem::Action {
        name: clear.label().into(),
        action: clear.action(),
        os_action: None,
        checked: false,
        disabled: recent.is_empty(),
    });
    Menu::new("Open recent").items(items)
}

impl Shell {
    pub(super) fn show_home(&mut self, cx: &mut Context<Self>) {
        let files = self.state.read(cx).prefs.recent.iter().map(|recent| recent.path.clone());
        let files: Vec<PathBuf> = files.collect();
        // A folder on the network may take its time to answer.
        let look = cx.background_spawn(async move {
            files.into_iter().filter(|file| !file.is_file()).collect::<Vec<_>>()
        });
        let search = cx.spawn(async move |this, cx| {
            let missing = look.await;
            let _ = this.update(cx, |this, cx| {
                if let Some(home) = &mut this.home {
                    home.missing = missing;
                    cx.notify();
                }
            });
        });
        self.home = Some(Home {
            at: 0,
            scroll: ScrollHandle::new(),
            missing: Vec::new(),
            _search: search,
        });
        cx.notify();
    }

    pub(super) fn toggle_home(&mut self, cx: &mut Context<Self>) {
        if self.home.take().is_none() {
            self.show_home(cx);
        }
    }

    /// Puts a schedule that was opened or saved at the top of the list.
    pub(super) fn used_schedule(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        self.remember(cx, |prefs| prefs.used(path, Timestamp::now().as_second()));
        self.reload_menus(cx);
    }

    pub(super) fn clear_recent(&mut self, cx: &mut Context<Self>) {
        self.remember(cx, |prefs| prefs.recent.clear());
        self.reload_menus(cx);
    }

    pub(super) fn forget(&mut self, path: &Path, cx: &mut Context<Self>) {
        self.remember(cx, |prefs| prefs.recent.retain(|recent| recent.path != path));
        let last = self.state.read(cx).prefs.recent.len().saturating_sub(1);
        if let Some(home) = &mut self.home {
            home.at = home.at.min(last);
        }
        self.reload_menus(cx);
        cx.notify();
    }

    pub(super) fn open_recent(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        // Stays in the list: the USB stick may only have to be plugged in.
        if !path.is_file() {
            let place = folder(&path, std::env::home_dir().as_deref());
            self.status = Some(format!("{} was not found in {place}", title(&path)).into());
            if let Some(home) = &mut self.home
                && !home.missing.contains(&path)
            {
                home.missing.push(path);
            }
            cx.notify();
            return;
        }
        files::used(&path, cx);
        self.proceed(Next::Open(path), cx);
    }

    /// Whether a command chosen on the home screen is of no use there. One
    /// that needs what is behind it leaves the home screen first.
    pub(super) fn home_keeps(&mut self, command: Command) -> bool {
        use Command::*;
        if self.home.is_none() {
            return false;
        }
        match command {
            GoLive | EditItem | DuplicateItem | CutItem | CopyItem | PasteItem | RemoveItem
            | UndoChange | RedoChange | ThemeForAll | ThemeColors => true,
            _ if command.group() == "Move" => true,
            _ => {
                if command.group() == "Library" {
                    self.home = None;
                }
                false
            }
        }
    }

    /// The keys of the home screen. Returns whether this was one of them.
    pub(super) fn home_key(&mut self, key: &Keystroke, cx: &mut Context<Self>) -> bool {
        let recent = &self.state.read(cx).prefs.recent;
        let Some(home) = self.home.as_mut().filter(|_| !key.modifiers.modified()) else {
            return false;
        };
        let last = recent.len().saturating_sub(1);
        match key.key.as_str() {
            "up" => home.at = home.at.saturating_sub(1),
            "down" => home.at = (home.at + 1).min(last),
            "home" => home.at = 0,
            "end" => home.at = last,
            "enter" => {
                if let Some(recent) = recent.get(home.at) {
                    let path = recent.path.clone();
                    self.open_recent(path, cx);
                }
                return true;
            }
            "escape" => self.home = None,
            _ => return false,
        }
        if let Some(home) = &self.home {
            home.scroll.scroll_to_item(home.at);
        }
        cx.notify();
        true
    }

    pub(super) fn home_view(
        &self,
        home: &Home,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let state = self.state.read(cx);
        let recent = &state.prefs.recent;
        let (now, own) = (Zoned::now().with_time_zone(TimeZone::system()), std::env::home_dir());
        let rows = recent.iter().enumerate().map(|(index, Recent { path, opened })| {
            let missing = home.missing.contains(path);
            let (chosen, forgotten) = (path.clone(), path.clone());
            let muted = |text: String| div().text_xs().text_color(rgb(palette().muted)).child(text);
            let when = if missing { "Not found".to_owned() } else { moment(*opened, &now) };
            row(("recent", index), index == home.at)
                .h(sized(52.0))
                .flex_none()
                .gap_3()
                .group("recent")
                .child(icon("file-clock").text_color(rgb(palette().accent)))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .when(missing, |this| this.opacity(0.5))
                        .child(
                            div().truncate().font_weight(FontWeight::SEMIBOLD).child(title(path)),
                        )
                        .child(muted(folder(path, own.as_deref())).truncate()),
                )
                .child(muted(when).flex_none())
                .child(
                    icon_button(("forget", index), "x", "Take off this list", false)
                        .invisible()
                        .group_hover("recent", |style| style.visible())
                        .on_click(cx.listener(move |this, _, _, cx| {
                            // The row would open it.
                            cx.stop_propagation();
                            this.forget(&forgotten, cx);
                        })),
                )
                .on_click(cx.listener(move |this, _, window, cx| {
                    window.focus(&this.focus, cx);
                    this.open_recent(chosen.clone(), cx);
                }))
                .context_menu(Self::file_menu(path.clone(), cx))
        });
        let list = if recent.is_empty() {
            hint("Schedules you open or save appear here.").into_any_element()
        } else {
            let list = div().id("recent-files").flex_1().min_h_0();
            let list = list.pl_2().pr_3().pb_2().children(rows).scrolls_down();
            list.follow(&home.scroll).into_any_element()
        };
        let choice = |glyph: &'static str, label: String, command: Command, on: bool| {
            let key = commands::hint(command, cx);
            let ink = if on { palette().on_accent } else { palette().muted };
            outlined(button(("home", command as usize), Some(glyph), "", on))
                .w_full()
                .h_10()
                .justify_start()
                .child(div().flex_1().min_w_0().truncate().child(label))
                .children(key.map(|key| div().text_xs().text_color(rgb(ink)).child(key)))
                .on_click(Self::runs(command, cx))
        };
        // Only when there is something to go back to.
        let back = match &self.schedule_path {
            Some(path) => Some(title(path)),
            None if state.schedule.is_empty() => None,
            None => Some("the schedule".to_owned()),
        };
        let narrow = window.viewport_size().width < sized(760.0);
        div()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .p_6()
            .child(
                div()
                    .size_full()
                    .max_w(sized(980.0))
                    .max_h(sized(720.0))
                    .flex()
                    .gap_6()
                    .child(
                        div()
                            .w(sized(if narrow { 200.0 } else { 260.0 }))
                            .flex_none()
                            .flex()
                            .flex_col()
                            .gap_2()
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_3()
                                    .pb_4()
                                    .child(icon("church").size_8().text_color(rgb(palette().accent)))
                                    .child(
                                        div()
                                            .text_2xl()
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .child("OpenShow"),
                                    ),
                            )
                            .child(choice(
                                "file-plus",
                                "New schedule".to_owned(),
                                Command::NewSchedule,
                                back.is_none(),
                            ))
                            .child(choice(
                                "folder-open",
                                "Open a file…".to_owned(),
                                Command::OpenSchedule,
                                false,
                            ))
                            .children(back.map(|name| {
                                choice("arrow-left", format!("Back to {name}"), Command::Home, true)
                            })),
                    )
                    .child(
                        div().flex_1().min_w_0().child(card(
                            div()
                                .size_full()
                                .flex()
                                .flex_col()
                                .child(heading("Recent schedules", palette().accent).when(
                                    !recent.is_empty(),
                                    |this| {
                                        this.child(div().flex_1()).child(
                                            button("clear-recent", None, "Clear list", false)
                                                .h_7()
                                                .font_weight(FontWeight::NORMAL)
                                                .on_click(Self::runs(Command::ClearRecent, cx)),
                                        )
                                    },
                                ))
                                .child(list),
                        )),
                    ),
            )
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    // Named imports: GPUI's glob would shadow the built-in `#[test]`.
    use super::{folder, moment, recent_menu};
    use crate::app::Recent;
    use gpui_kit::MenuItem;
    use std::path::Path;

    #[test]
    fn a_recent_file_says_when_it_was_open() {
        let now: jiff::Zoned = "2026-12-25T07:30:00+08:00[Asia/Makassar]".parse().unwrap();
        let ago = |hours: i64| moment(now.timestamp().as_second() - hours * 3600, &now);
        assert_eq!(ago(1), "Today 06:30");
        assert_eq!(ago(8), "Yesterday 23:30");
        assert_eq!(ago(40), "23 Dec 2026");
        assert_eq!(moment(i64::MAX, &now), "");
    }

    #[test]
    #[cfg(unix)]
    fn folders_are_written_short() {
        let own = Some(Path::new("/home/ana"));
        assert_eq!(folder(Path::new("/home/ana/Documents/a.openshow"), own), "~/Documents");
        assert_eq!(folder(Path::new("/home/ana/a.openshow"), own), "~");
        assert_eq!(folder(Path::new("/media/usb/a.openshow"), own), "/media/usb");
        assert_eq!(folder(Path::new("/home/anabel/a.openshow"), own), "/home/anabel");
    }

    #[test]
    fn schedules_of_the_same_name_show_their_folder_in_the_menu() {
        let names = |paths: &[&str]| {
            let recent: Vec<Recent> =
                paths.iter().map(|path| Recent { path: path.into(), opened: 0 }).collect();
            let items = recent_menu(&recent).items;
            let names = items.iter().filter_map(|item| match item {
                MenuItem::Action { name, disabled, .. } => Some((name.to_string(), *disabled)),
                _ => None,
            });
            names.collect::<Vec<_>>()
        };
        let clear = "Clear recent schedules".to_owned();
        assert_eq!(names(&[]), [(clear.clone(), true)]);
        assert_eq!(
            names(&["/a/Sunday.openshow", "/b/Sunday.openshow", "/b/Youth.openshow"]),
            [
                ("Sunday  (a)".to_owned(), false),
                ("Sunday  (b)".to_owned(), false),
                ("Youth".to_owned(), false),
                (clear, false)
            ]
        );
    }
}
