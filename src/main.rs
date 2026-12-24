// A console window would open beside the app on Windows.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use anyhow::Result;
use gpui_kit::{component::TitleBar, prelude::*, *};
use openshow::{
    app::AppState,
    db::{Database, data_dir},
    text::editor,
    ui::{commands, palette, shell::Shell},
};

static PRESET: &[u8] = include_bytes!("../assets/preset.db");

fn main() -> Result<()> {
    let db = Database::open_user_library(PRESET)?;
    gpui_kit::application().with_assets(gpui_kit::assets::AllAssets).run(move |cx| {
        gpui_kit::init(cx);
        editor::init(cx);
        palette::init(cx);
        // Damaged settings fall back to the defaults here, too.
        let appearance = db.setting("appearance").ok().flatten().unwrap_or_default();
        palette::apply(appearance, cx.window_appearance(), cx);
        commands::init(db.setting("shortcuts").ok().flatten().unwrap_or_default(), cx);
        let mut state = AppState::new(db);
        if let Err(error) = state.load_settings() {
            // Damaged settings must not keep a service from starting.
            eprintln!("using default settings: {error:#}");
        }
        // Without its files a background is only a colour, no reason to stop.
        let backgrounds = data_dir().map(|dir| dir.join("backgrounds"));
        if let Err(error) = backgrounds.and_then(|dir| state.add_backgrounds(&dir)) {
            eprintln!("the moving backgrounds are not available: {error:#}");
        }
        let chosen = state.prefs.window;
        let state = cx.new(|_| state);
        // Leaves room for the title bar and the taskbar on small screens.
        // Wayland does not say which display is the primary one.
        let screen = cx.primary_display().or_else(|| cx.displays().into_iter().next());
        let screen = screen.map(|display| display.bounds().size);
        let screen = screen.unwrap_or(size(px(1600.0), px(1000.0)));
        let fitting = size(px(1440.0).min(screen.width * 0.9), px(900.0).min(screen.height * 0.85));
        // The screens may be smaller than the last time. The window opens on
        // any of them, so the largest one sets the limit.
        let largest = cx.displays().iter().fold(screen, |largest, display| {
            largest.max(&display.bounds().size)
        });
        let size = chosen.map_or(fitting, |last| {
            size(px(last.width.max(640.0)), px(last.height.max(480.0))).min(&largest)
        });
        let bounds = Bounds::centered(None, size, cx);
        let bounds = match chosen {
            Some(last) if last.maximized => WindowBounds::Maximized(bounds),
            _ => WindowBounds::Windowed(bounds),
        };
        let options = WindowOptions {
            window_bounds: Some(bounds),
            app_id: Some("openshow".into()),
            // Desktops that draw no frame of their own, such as GNOME, get ours.
            window_decorations: Some(WindowDecorations::Client),
            ..TitleBar::window_options()
        };
        gpui_kit::open_window(options, cx, move |window, cx| {
            window.set_window_title("OpenShow");
            let shell = cx.new(|cx| Shell::new(state, window, cx));
            let closing = shell.clone();
            window.on_window_should_close(cx, move |window, cx| {
                closing.update(cx, |shell, cx| shell.remember_layout(window, cx));
                // The output window must not outlive the operator's.
                cx.quit();
                true
            });
            shell
        })
        .detach_and_log_err(cx);
    });
    Ok(())
}
