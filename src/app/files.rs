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
    // Windows and Linux each have to understand the paths of the other.
    let text = path.to_string_lossy();
    let name = text.rsplit(['/', '\\']).next().unwrap_or_default();
    let found = folders.iter().map(|folder| folder.join(name)).find(|file| file.is_file());
    if let Some(found) = found {
        *path = found;
    }
}

fn find_media(media: &mut Media, folders: &[&Path]) {
    find(&mut media.path, folders);
    if let Some(poster) = &mut media.poster {
        find(poster, folders);
    }
}

pub fn find_in_theme(theme: &mut Theme, folders: &[&Path]) {
    if let Some(media) = &mut theme.media {
        find_media(media, folders);
    }
}

pub fn find_in_item(item: &mut Item, folders: &[&Path]) {
    find_in_theme(&mut item.theme, folders);
    for slide in &mut item.slides {
        if let Some(media) = &mut slide.media {
            find_media(media, folders);
        }
        for object in &mut slide.objects {
            if let Content::Picture { path } = &mut object.content {
                find(path, folders);
            }
        }
    }
}
