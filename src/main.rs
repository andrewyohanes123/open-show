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
        let state = cx.new(|_| state);
        // Leaves room for the title bar and the taskbar on small screens.
        // Wayland does not say which display is the primary one.
        let screen = cx.primary_display().or_else(|| cx.displays().into_iter().next());
        let screen = screen.map(|display| display.bounds().size);
        let screen = screen.unwrap_or(size(px(1600.0), px(1000.0)));
        let fitting = size(px(1440.0).min(screen.width * 0.9), px(900.0).min(screen.height * 0.85));
        let bounds = Bounds::centered(None, fitting, cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            app_id: Some("openshow".into()),
            // Desktops that draw no frame of their own, such as GNOME, get ours.
            window_decorations: Some(WindowDecorations::Client),
            ..TitleBar::window_options()
        };
        gpui_kit::open_window(options, cx, move |window, cx| {
            window.set_window_title("OpenShow");
            // The output window must not outlive the operator's.
            window.on_window_should_close(cx, |_, cx| {
                cx.quit();
                true
            });
            cx.new(|cx| Shell::new(state, window, cx))
        })
        .detach_and_log_err(cx);
    });
    Ok(())
}
