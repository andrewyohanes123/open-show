// A console window would open beside the app on Windows.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use anyhow::Result;
use gpui_kit::{component::TitleBar, prelude::*, *};
use openshow::{
    app::AppState,
    db::{Database, data_dir},
    fonts, instance,
    media::proxy,
    text::editor,
    ui::{commands, palette, scale, screens, shell::Shell},
};
use std::path::PathBuf;

static PRESET: &[u8] = include_bytes!("../assets/preset.db");

/// The schedule to open, as the desktop passes it on after a double click.
fn chosen_file() -> Option<PathBuf> {
    let file = std::env::args_os().nth(1).filter(|file| !file.is_empty())?;
    std::path::absolute(file).ok()
}

fn main() -> Result<()> {
    let file = chosen_file();
    if let (Some(file), Ok(folder)) = (&file, data_dir())
        && instance::hand_over(&folder, file)
    {
        return Ok(());
    }
    let db = Database::open_user_library(PRESET)?;
    gpui_kit::application().with_assets(gpui_kit::assets::AllAssets).run(move |cx| {
        gpui_kit::init(cx);
        editor::init(cx);
        palette::init(cx);
        let fonts_folder = data_dir().ok().map(|dir| dir.join("fonts"));
        fonts::load(fonts_folder.clone(), cx.text_system());
        // Damaged settings fall back to the defaults here, too.
        let appearance = db.setting("appearance").ok().flatten().unwrap_or_default();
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
        state.places.received = data_dir().ok().map(|dir| dir.join("received"));
        state.places.fonts = fonts_folder;
        // Without this a second window opens instead.
        let files = data_dir().and_then(|dir| instance::listen(&dir)).unwrap_or_else(|error| {
            eprintln!("files open in a window of their own: {error:#}");
            None
        });
        let copies = data_dir().ok().map(|dir| dir.join("proxies"));
        proxy::init(copies, state.prefs.screen, cx);
        let chosen = state.prefs.window;
        let state = cx.new(|_| state);
        let screens = screens::screens(cx);
        scale::guess(&screens);
        palette::apply(appearance, cx.window_appearance(), cx);
        let size = scale::window_size(chosen, &screens);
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
                closing.update(cx, |shell, cx| shell.close(window, cx));
                false
            });
            if let Some(file) = file {
                shell.update(cx, |shell, cx| shell.open_file(file, window, cx));
            }
            if let Some(files) = files {
                let shell = shell.downgrade();
                window
                    .spawn(cx, async move |cx| {
                        while let Ok(file) = files.recv().await {
                            let opened = shell.update_in(cx, |shell, window, cx| {
                                shell.open_file(file, window, cx)
                            });
                            if opened.is_err() {
                                break;
                            }
                        }
                    })
                    .detach();
            }
            shell
        })
        .detach_and_log_err(cx);
    });
    Ok(())
}
