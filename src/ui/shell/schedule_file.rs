//! Opening and saving schedules. Both may take a while when there are long
//! videos in them, so neither keeps the window waiting.

use super::*;
use crate::{app::schedule_file, fonts};

/// What to do once nothing would be lost any more.
#[derive(Clone)]
pub(super) enum Next {
    New,
    Open(PathBuf),
}

/// Saving goes one by one, or an older version could be finished last.
#[derive(Default)]
pub(super) struct Saving {
    running: bool,
    waiting: Option<(PathBuf, Option<Next>)>,
    /// The window was asked to close in the meantime.
    then_quit: bool,
}

fn name(path: &std::path::Path) -> String {
    path.file_name().unwrap_or_default().to_string_lossy().into_owned()
}

/// The names of files, as far as there is room for them.
fn listed(names: &[String]) -> String {
    match names {
        [one, two, _, _, ..] => format!("{one}, {two} and {} more", names.len() - 2),
        _ => names.join(", "),
    }
}

impl Shell {
    pub(super) fn save_schedule(&mut self, next: Option<Next>, cx: &mut Context<Self>) {
        match self.schedule_path.clone() {
            Some(path) => self.write_schedule(path, next, cx),
            None => self.save_schedule_as(next, cx),
        }
    }

    pub(super) fn save_schedule_as(&mut self, next: Option<Next>, cx: &mut Context<Self>) {
        let name = self.schedule_path.as_deref().map_or("service.openshow".into(), name);
        self.choose_new_file(&name, "openshow", cx, |this, path, cx| {
            this.write_schedule(path, next, cx)
        });
    }

    fn write_schedule(&mut self, path: PathBuf, next: Option<Next>, cx: &mut Context<Self>) {
        cx.notify();
        if self.saving.running {
            self.saving.waiting = Some((path, next));
            return;
        }
        self.saving.running = true;
        self.status = Some(format!("Saving {}…", name(&path)).into());
        let state = self.state.read(cx);
        let (items, places) = (state.schedule.clone(), state.places.clone());
        let session = self.session;
        let work = cx.background_spawn({
            let (path, items) = (path.clone(), items.clone());
            async move { schedule_file::save(&path, items, &places) }
        });
        cx.spawn(async move |this, cx| {
            let saved = work.await;
            let _ = this.update(cx, |this, cx| {
                this.saving.running = false;
                let saved = this.report(saved, cx);
                let done = saved.is_some();
                if let Some(saved) = saved {
                    let size = saved.bytes as f64 / 1e6;
                    let mut status = format!("Saved {} ({size:.1} MB", path.display());
                    status += &match saved.media {
                        0 => ")".to_owned(),
                        1 => " with 1 file inside)".to_owned(),
                        count => format!(" with {count} files inside)"),
                    };
                    if !saved.missing.is_empty() {
                        let names = listed(&saved.missing);
                        status += &format!(", but without {names}: not found");
                    }
                    if !saved.fonts.is_empty() {
                        status += &format!("  ·  Fonts not in the file: {}", listed(&saved.fonts));
                    }
                    this.status = Some(status.into());
                    this.used_schedule(path.clone(), cx);
                    // Another schedule may have been opened since.
                    if this.session == session {
                        (this.schedule_path, this.saved) = (Some(path), items);
                    }
                }
                if let Some((path, next)) = this.saving.waiting.take() {
                    this.write_schedule(path, next, cx);
                } else if !done {
                    // The reason is in the status bar, which has to stay.
                    this.saving.then_quit = false;
                } else if this.saving.then_quit {
                    cx.quit();
                } else if let Some(next) = next {
                    // Whatever changed while it was saving is not in the file.
                    this.proceed(next, cx);
                }
            });
        })
        .detach();
    }

    /// Ends the app, and with it the outputs, which must not outlive this
    /// window. Waits for a file being written.
    pub fn close(&mut self, window: &Window, cx: &mut Context<Self>) {
        self.remember_layout(window, cx);
        if self.saving.running {
            self.saving.then_quit = true;
            self.status = Some("Closing as soon as the schedule is saved…".into());
            cx.notify();
        } else {
            cx.quit();
        }
    }

    fn is_unsaved(&self, cx: &App) -> bool {
        self.state.read(cx).schedule != self.saved
    }

    pub(super) fn choose_schedule(&mut self, window: &Window, cx: &mut Context<Self>) {
        self.choose_files(false, window, cx, |this, mut paths, _, cx| {
            this.proceed(Next::Open(paths.swap_remove(0)), cx)
        });
    }

    /// Opens a schedule that was given from outside of the window, such as by
    /// a double click on its file.
    pub fn open_file(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        crate::ui::files::used(&path, cx);
        window.activate_window();
        // Of two files opened one after the other, the last one is meant.
        let asking = matches!(self.overlay, Some(Overlay::Unsaved(_) | Overlay::LeaveEditor(_)));
        if self.overlay.is_some() && !asking {
            // Whatever is being typed there comes first.
            self.to_open = Some(path);
            self.status = Some("The schedule opens once this dialog is closed".into());
        } else if self.song_editor.is_some() {
            self.open_overlay(Overlay::LeaveEditor(path), window, cx);
            window.focus(&self.focus, cx);
        } else {
            self.proceed(Next::Open(path), cx);
        }
        cx.notify();
    }

    /// Goes on to another schedule, but not without asking when that would
    /// lose something.
    pub(super) fn proceed(&mut self, next: Next, cx: &mut Context<Self>) {
        if self.is_unsaved(cx) {
            self.overlay = Some(Overlay::Unsaved(next));
            cx.notify();
        } else {
            self.replace(next, cx);
        }
    }

    fn replace(&mut self, next: Next, cx: &mut Context<Self>) {
        match next {
            Next::New => {
                self.session += 1;
                self.home = None;
                (self.schedule_path, self.saved) = (None, Vec::new());
                self.change(cx, |state| state.replace_schedule(Vec::new()));
            }
            Next::Open(path) => self.read_schedule(path, cx),
        }
    }

    fn read_schedule(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        self.status = Some(format!("Opening {}…", name(&path)).into());
        cx.notify();
        let state = self.state.read(cx);
        let (before, places) = (state.schedule.clone(), state.places.clone());
        let work = cx.background_spawn({
            let path = path.clone();
            async move { schedule_file::open(&path, &places) }
        });
        // Another file chosen meanwhile takes the place of this one.
        self.opening = Some(cx.spawn(async move |this, cx| {
            let opened = work.await;
            let _ = this.update(cx, |this, cx| {
                let Some(opened) = this.report(opened, cx) else { return };
                if this.state.read(cx).schedule != before {
                    let status = "Not opened, as the schedule was changed meanwhile";
                    this.status = Some(status.into());
                    return;
                }
                if !opened.fonts.is_empty() {
                    fonts::add(&opened.fonts, cx.text_system());
                    cx.refresh_windows();
                }
                let added = this.state.update(cx, |state, _| state.take_schedule(opened.items));
                this.change(cx, |_| {});
                this.session += 1;
                this.saved = this.state.read(cx).schedule.clone();
                let mut status = format!("Opened {}", name(&path));
                this.home = None;
                this.used_schedule(path.clone(), cx);
                this.schedule_path = Some(path);
                match added {
                    Ok(added) if added.is_empty() => {}
                    Ok(added) => status += &format!("  ·  New themes: {}", listed(&added)),
                    Err(error) => status += &format!("  ·  Its themes are not kept: {error:#}"),
                }
                if !opened.missing.is_empty() {
                    status += &format!("  ·  Not found: {}", listed(&opened.missing));
                }
                if !opened.unknown_fonts.is_empty() {
                    let fonts = listed(&opened.unknown_fonts);
                    status += &format!("  ·  Fonts not on this computer: {fonts}");
                }
                this.status = Some(status.into());
            });
        }));
    }

    pub(super) fn unsaved_dialog(&self, next: &Next, cx: &mut Context<Self>) -> impl IntoElement {
        let (title, text, drop) = match next {
            Next::New => (
                "Start a new schedule?",
                "The schedule has changes that are not saved. Starting a new one drops them."
                    .to_owned(),
                "New schedule",
            ),
            Next::Open(path) => (
                "Open another schedule?",
                format!(
                    "The schedule has changes that are not saved. Opening {} drops them.",
                    name(path)
                ),
                "Open without saving",
            ),
        };
        let (saved, dropped) = (next.clone(), next.clone());
        let content = div().child(div().px_5().pb_5().text_sm().child(text)).child(
            dialog_buttons()
                .child(outlined(button("keep", None, "Cancel", false)).on_click(
                    cx.listener(|this, _, window, cx| this.close_overlay(window, cx)),
                ))
                .child(outlined(button("drop", None, drop, false)).on_click(cx.listener(
                    move |this, _, window, cx| {
                        this.close_overlay(window, cx);
                        this.replace(dropped.clone(), cx);
                    },
                )))
                .child(button("save-first", None, "Save first", true).on_click(cx.listener(
                    move |this, _, window, cx| {
                        this.close_overlay(window, cx);
                        this.save_schedule(Some(saved.clone()), cx);
                    },
                ))),
        );
        dialog(title, 480.0, content)
    }

    pub(super) fn leave_editor_dialog(
        &self,
        path: &std::path::Path,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let text = format!(
            "{} is waiting to be opened. What you changed in the editor since you last saved \
             would be lost.",
            name(path)
        );
        let path = path.to_owned();
        let content = div().child(div().px_5().pb_5().text_sm().child(text)).child(
            dialog_buttons()
                .child(outlined(button("keep", None, "Go on editing", false)).on_click(
                    cx.listener(|this, _, window, cx| this.close_overlay(window, cx)),
                ))
                .child(button("leave", None, "Close the editor and open", true).on_click(
                    cx.listener(move |this, _, window, cx| {
                        this.song_editor = None;
                        this.close_overlay(window, cx);
                        this.proceed(Next::Open(path.clone()), cx);
                    }),
                )),
        );
        dialog("Close the editor?", 480.0, content)
    }
}
