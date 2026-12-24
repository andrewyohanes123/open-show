// A console window would open beside the app on Windows.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use anyhow::Result;
use gpui_kit::{
    component::{Theme, ThemeMode},
    prelude::*,
    *,
};
use openshow::{app::AppState, db::Database, text::editor, ui::shell::Shell};

static PRESET: &[u8] = include_bytes!("../assets/preset.db");

fn main() -> Result<()> {
    let db = Database::open_user_library(PRESET)?;
    gpui_kit::application().with_assets(gpui_kit::assets::AllAssets).run(move |cx| {
        gpui_kit::init(cx);
        editor::init(cx);
        Theme::change(ThemeMode::Dark, None, cx);
        let mut state = AppState::new(db);
        if let Err(error) = state.load_settings() {
            // Damaged settings must not keep a service from starting.
            eprintln!("using default settings: {error:#}");
        }
        let state = cx.new(|_| state);
        let bounds = Bounds::centered(None, size(px(1440.0), px(900.0)), cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            app_id: Some("openshow".into()),
            ..WindowOptions::default()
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
