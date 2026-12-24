//! What the window remembers between starts, and the files it asks for.

use super::*;
use crate::{
    app::{Preferences, WindowSize},
    ui::files::{self, LastFolder},
};
use std::time::Duration;

impl Shell {
    /// Keeps what the operator changes about the window. Called once.
    pub(super) fn watch_session(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        cx.set_global(LastFolder(self.state.read(cx).prefs.folder.clone()));
        let folder = cx.observe_global::<LastFolder>(|this, cx| {
            let folder = cx.global::<LastFolder>().0.clone();
            this.remember(cx, |prefs| prefs.folder = folder);
        });
        self._subscriptions.push(folder);
        for split in &self.splits {
            let resized = cx.subscribe_in(split, window, |this, _, _: &ResizablePanelEvent, window, cx| {
                this.remember_layout_soon(window, cx)
            });
            self._subscriptions.push(resized);
        }
    }

    pub(super) fn remember(&mut self, cx: &mut Context<Self>, change: impl FnOnce(&mut Preferences)) {
        let saved = self.state.update(cx, |state, _| state.remember(change));
        if let Err(error) = saved {
            self.status = Some(format!("{error:#}").into());
        }
    }

    pub(super) fn show_tab(&mut self, tab: Tab, cx: &mut Context<Self>) {
        self.tab = tab;
        self.remember(cx, |prefs| prefs.tab = tab.command().id().to_owned());
    }

    pub(super) fn remember_versions(&mut self, cx: &mut Context<Self>) {
        let named = |id: &i64| self.bibles.iter().find(|bible| bible.id == *id);
        let chosen = self.versions.iter().filter_map(named);
        let chosen = chosen.map(|bible| bible.abbreviation.clone()).collect();
        self.remember(cx, |prefs| prefs.bibles = chosen);
    }

    /// Waits until the window has stopped changing.
    pub(super) fn remember_layout_soon(&mut self, window: &Window, cx: &mut Context<Self>) {
        self.layout_timer = Some(cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(400)).await;
            let _ = this.update_in(cx, |this, window, cx| this.remember_layout(window, cx));
        }));
    }

    pub fn remember_layout(&mut self, window: &Window, cx: &mut Context<Self>) {
        let (bounds, maximized) = match window.inner_window_bounds() {
            WindowBounds::Windowed(bounds) => (bounds, false),
            WindowBounds::Maximized(bounds) => (bounds, true),
            // Nobody wants to start again without a title bar.
            WindowBounds::Fullscreen(bounds) => (bounds, false),
        };
        let size = bounds.size.map(f32::from);
        let [columns, rows, stages] =
            [0, 1, 2].map(|group: usize| self.splits[group].read(cx).sizes().clone());
        self.remember(cx, |prefs| {
            prefs.window =
                Some(WindowSize { width: size.width, height: size.height, maximized });
            if let [schedule, _] = columns[..] {
                prefs.schedule = Some(schedule.into());
            }
            if let [_, library] = rows[..] {
                prefs.library = Some(library.into());
            }
            if let [preview, live] = stages[..] {
                prefs.preview = Some(preview / (preview + live));
            }
        });
    }

    /// Asks for files and goes on with them, if there are any.
    pub(super) fn choose_files(
        &self,
        multiple: bool,
        window: &Window,
        cx: &mut Context<Self>,
        then: impl FnOnce(&mut Self, Vec<PathBuf>, &mut Window, &mut Context<Self>) + 'static,
    ) {
        let picked = files::choose(multiple, window, cx);
        cx.spawn_in(window, async move |this, cx| {
            let picked = picked.await;
            let _ = this.update_in(cx, |this, window, cx| {
                let paths = this.report(picked, cx).unwrap_or_default();
                if let Some(first) = paths.first() {
                    files::used(first, cx);
                    then(this, paths, window, cx);
                }
            });
        })
        .detach();
    }

    /// Asks where to save something, completes a name typed without its
    /// ending, and goes on with the result.
    pub(super) fn choose_new_file(
        &self,
        name: &str,
        extension: &'static str,
        cx: &mut Context<Self>,
        then: impl FnOnce(&mut Self, PathBuf, &mut Context<Self>) + 'static,
    ) {
        let picked = files::choose_new(name, cx);
        cx.spawn(async move |this, cx| {
            let picked = picked.await;
            let _ = this.update(cx, |this, cx| {
                let Some(Some(mut path)) = this.report(picked, cx) else { return };
                if path.extension().is_none() {
                    path.set_extension(extension);
                }
                files::used(&path, cx);
                then(this, path, cx);
            });
        })
        .detach();
    }
}
