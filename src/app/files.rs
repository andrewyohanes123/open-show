//! Finds the files of a schedule again after it came from another computer,
//! where they were in other folders.

use super::Item;
use crate::{media::Media, object::Content, slide::Theme};
use std::path::{Path, PathBuf};

/// Where a path leads nowhere, a file of the same name in one of the folders
/// takes its place. Without one it stays, as it may be right elsewhere.
fn find(path: &mut PathBuf, folders: &[&Path]) {
    if path.is_file() {
        return;
    }
    let name = name_of(path);
    let found = folders.iter().map(|folder| folder.join(&name)).find(|file| file.is_file());
    if let Some(found) = found {
        *path = found;
    }
}

fn in_media(media: &mut Media, visit: &mut impl FnMut(&mut PathBuf)) {
    visit(&mut media.path);
    if let Some(poster) = &mut media.poster {
        visit(poster);
    }
}

fn in_theme(theme: &mut Theme, visit: &mut impl FnMut(&mut PathBuf)) {
    if let Some(media) = &mut theme.media {
        in_media(media, visit);
    }
}

/// Visits the path of every file that an item shows.
pub fn in_item(item: &mut Item, visit: &mut impl FnMut(&mut PathBuf)) {
    in_theme(&mut item.theme, visit);
    for slide in &mut item.slides {
        if let Some(media) = &mut slide.media {
            in_media(media, visit);
        }
        for object in &mut slide.objects {
            if let Content::Picture { path } = &mut object.content {
                visit(path);
            }
        }
    }
}

pub fn find_in_theme(theme: &mut Theme, folders: &[&Path]) {
    in_theme(theme, &mut |path| find(path, folders));
}

pub fn find_in_item(item: &mut Item, folders: &[&Path]) {
    in_item(item, &mut |path| find(path, folders));
}

/// The name of a file from any kind of computer. Windows and Linux each have
/// to understand the paths of the other.
pub fn name_of(path: &Path) -> String {
    let text = path.to_string_lossy();
    text.rsplit(['/', '\\']).next().unwrap_or_default().to_owned()
}
