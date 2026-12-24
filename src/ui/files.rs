//! Asks the operator for files, starting in the folder that was used last.

use anyhow::Result;
use gpui_kit::{App, Global, Window};
use std::path::{Path, PathBuf};

/// The folder of the last file that was opened or saved.
#[derive(Default)]
pub struct LastFolder(pub Option<PathBuf>);

impl Global for LastFolder {}

/// Remembers where a chosen file was.
pub fn used(path: &Path, cx: &mut App) {
    let folder = path.parent().map(Path::to_owned);
    if cx.default_global::<LastFolder>().0 != folder {
        cx.set_global(LastFolder(folder));
    }
}

/// The last folder, unless it is gone, such as that of a USB stick.
fn last_folder(cx: &App) -> Option<PathBuf> {
    cx.try_global::<LastFolder>()?.0.clone().filter(|folder| folder.is_dir())
}

/// Files to open; none if the operator changed their mind.
pub fn choose(
    multiple: bool,
    window: &Window,
    cx: &App,
) -> impl Future<Output = Result<Vec<PathBuf>>> + 'static {
    system::choose(multiple, last_folder(cx), window, cx)
}

/// Where to save a file, with a name to start from.
pub fn choose_new(name: &str, cx: &App) -> impl Future<Output = Result<Option<PathBuf>>> + 'static {
    let start = last_folder(cx).or_else(std::env::home_dir).unwrap_or_default();
    let picked = cx.prompt_for_new_path(&start, Some(name));
    // A dialog that was closed with the app has no answer either.
    async move { picked.await.unwrap_or(Ok(None)) }
}

#[cfg(not(target_os = "linux"))]
mod system {
    use super::*;
    use gpui_kit::PathPromptOptions;

    /// Windows remembers the last folder of each app by itself.
    pub fn choose(
        multiple: bool,
        _: Option<PathBuf>,
        _: &Window,
        cx: &App,
    ) -> impl Future<Output = Result<Vec<PathBuf>>> + 'static {
        let options = PathPromptOptions { files: true, directories: false, multiple, prompt: None };
        let picked = cx.prompt_for_paths(options);
        async move { Ok(picked.await.unwrap_or(Ok(None))?.unwrap_or_default()) }
    }
}

#[cfg(target_os = "linux")]
mod system {
    use super::*;
    use anyhow::Context as _;
    use ashpd::{Error, WindowIdentifier, desktop::file_chooser::OpenFileRequest};
    use raw_window_handle::{HasDisplayHandle, HasWindowHandle};

    /// Asks the desktop directly, as GPUI has no way to name a folder.
    pub fn choose(
        multiple: bool,
        folder: Option<PathBuf>,
        window: &Window,
        _: &App,
    ) -> impl Future<Output = Result<Vec<PathBuf>>> + 'static {
        let own = HasWindowHandle::window_handle(window).ok().map(|handle| handle.as_raw());
        let display = HasDisplayHandle::display_handle(window).ok().map(|handle| handle.as_raw());
        async move {
            // Keeps the dialog in front of the window it belongs to.
            let parent = match own {
                Some(own) => WindowIdentifier::from_raw_handle(&own, display.as_ref()).await,
                None => None,
            };
            let request = OpenFileRequest::default()
                .identifier(parent)
                .modal(true)
                .title("Open File")
                .multiple(multiple)
                .current_folder::<PathBuf>(folder)?
                .send()
                .await
                .context("the desktop cannot ask for files; is xdg-desktop-portal installed?")?;
            match request.response() {
                Ok(files) => {
                    let paths = files.uris().iter().filter_map(|uri| {
                        url::Url::parse(uri.as_str()).ok()?.to_file_path().ok()
                    });
                    Ok(paths.collect())
                }
                Err(Error::Response(_)) => Ok(Vec::new()),
                Err(error) => Err(error.into()),
            }
        }
    }
}
