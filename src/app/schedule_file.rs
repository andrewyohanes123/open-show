//! The file a schedule is saved in: a ZIP archive that holds the schedule and
//! every picture, video and sound it shows, those behind its themes included.
//! So it can be opened on another computer without bringing anything else.

use super::{
    Item,
    files::{find_in_item, in_item, name_of},
};
use crate::{backgrounds, media::classify};
use anyhow::{Context as _, Result, ensure};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    fs::File,
    io::{BufReader, BufWriter, Read, Write},
    path::{Path, PathBuf},
};
use zip::{CompressionMethod, ZipArchive, ZipWriter, write::SimpleFileOptions};

/// Version 1 was only the schedule, without an archive around it.
const VERSION: u32 = 2;
const SCHEDULE: &str = "schedule.json";

#[derive(Serialize, Deserialize)]
struct Contents {
    version: u32,
    items: Vec<Item>,
    #[serde(default)]
    files: Vec<Enclosed>,
}

/// Read by itself first, as nothing is known of other versions.
#[derive(Deserialize)]
struct Version {
    version: u32,
}

#[derive(Serialize, Deserialize)]
struct Enclosed {
    /// Where it was on the computer that saved it. The items still say this.
    path: PathBuf,
    /// Its name in the archive.
    name: String,
}

/// Folders beside the library.
#[derive(Clone, Debug, Default)]
pub struct Places {
    /// The moving backgrounds that come with OpenShow.
    pub backgrounds: Option<PathBuf>,
    /// Files that came in a schedule from another computer.
    pub received: Option<PathBuf>,
}

/// What was in a file, and the names of what could not be used.
#[derive(Debug, Default)]
pub struct Opened {
    pub items: Vec<Item>,
    pub missing: Vec<String>,
}

/// Saves a schedule with its files. Returns the names of those that are gone.
/// Slow with long videos; not for the main thread.
pub fn save(path: &Path, mut items: Vec<Item>, places: &Places) -> Result<Vec<String>> {
    let mut paths: Vec<PathBuf> = Vec::new();
    for item in &mut items {
        in_item(item, &mut |path| {
            let here = path.parent();
            // Every OpenShow brings these.
            let ours = here.is_some()
                && here == places.backgrounds.as_deref()
                && backgrounds::is_clip(path);
            if !ours && !paths.contains(path) {
                paths.push(path.clone());
            }
        });
    }
    // Replaces what a link leads to, and not the link.
    let target = path.canonicalize().unwrap_or_else(|_| path.to_owned());
    // The last version stays until the new one is complete.
    let mut partial = target.clone().into_os_string();
    partial.push(".partial");
    let partial = PathBuf::from(partial);
    let saved = write(&partial, items, paths).and_then(|missing| {
        std::fs::rename(&partial, &target)?;
        Ok(missing)
    });
    if saved.is_err() {
        let _ = std::fs::remove_file(&partial);
    }
    saved.with_context(|| format!("cannot save {}", path.display()))
}

fn write(path: &Path, items: Vec<Item>, paths: Vec<PathBuf>) -> Result<Vec<String>> {
    let mut archive = ZipWriter::new(BufWriter::new(File::create(path)?));
    let (mut files, mut missing) = (Vec::new(), Vec::new());
    for path in paths {
        let Some(mut file) = File::open(&path).ok().filter(|_| path.is_file()) else {
            missing.push(name_of(&path));
            continue;
        };
        let name = format!("files/{}/{}", files.len() + 1, safe_name(&path));
        let large = file.metadata()?.len() >= u64::from(u32::MAX);
        // Pictures and videos hardly get smaller.
        let options = SimpleFileOptions::default()
            .compression_method(CompressionMethod::Stored)
            .large_file(large);
        archive.start_file(&name, options)?;
        std::io::copy(&mut file, &mut archive)
            .with_context(|| format!("cannot add {}", path.display()))?;
        files.push(Enclosed { path, name });
    }
    archive.start_file(SCHEDULE, SimpleFileOptions::default())?;
    let contents = Contents { version: VERSION, items, files };
    archive.write_all(&serde_json::to_vec_pretty(&contents)?)?;
    let file = archive.finish()?.into_inner().map_err(|error| error.into_error())?;
    file.sync_all()?;
    Ok(missing)
}

/// Reads a schedule. Its files go into the library's folder, unless they are
/// on this computer already. Slow with long videos; not for the main thread.
pub fn open(path: &Path, places: &Places) -> Result<Opened> {
    let file = File::open(path).with_context(|| format!("cannot open {}", path.display()))?;
    let mut file = BufReader::new(file);
    let mut start = Vec::new();
    file.by_ref().take(4).read_to_end(&mut start)?;
    let (contents, mut archive) = if start == *b"PK\x03\x04" {
        let mut archive = ZipArchive::new(File::open(path).map(BufReader::new)?)
            .context("this schedule is damaged")?;
        let mut text = Vec::new();
        archive
            .by_name(SCHEDULE)
            .context("this is not an OpenShow schedule")?
            .read_to_end(&mut text)
            .context("this schedule is damaged")?;
        (parse(&text)?, Some(archive))
    } else {
        file.read_to_end(&mut start)?;
        (parse(&start)?, None)
    };
    let Contents { mut items, files, .. } = contents;

    let mut missing = Vec::new();
    let mut found: HashMap<PathBuf, PathBuf> = HashMap::new();
    for Enclosed { path, name } in files {
        let Some(archive) = &mut archive else { break };
        match unpack(archive, &path, &name, places) {
            Ok(place) => drop(found.insert(path, place)),
            Err(error) => missing.push(format!("{} ({error:#})", name_of(&path))),
        }
    }
    let folders: Vec<&Path> =
        path.parent().into_iter().chain(places.backgrounds.as_deref()).collect();
    for item in &mut items {
        in_item(item, &mut |path| {
            if let Some(place) = found.get(path) {
                path.clone_from(place);
            }
        });
        find_in_item(item, &folders);
    }
    Ok(Opened { items, missing })
}

fn parse(text: &[u8]) -> Result<Contents> {
    let Version { version } =
        serde_json::from_slice(text).context("this is not an OpenShow schedule")?;
    ensure!(
        (1..=VERSION).contains(&version),
        "this schedule needs a newer version of OpenShow"
    );
    serde_json::from_slice(text).context("this schedule is damaged")
}

/// Finds or makes a copy of an enclosed file, and returns where it is.
fn unpack(
    archive: &mut ZipArchive<BufReader<File>>,
    path: &Path,
    name: &str,
    places: &Places,
) -> Result<PathBuf> {
    let mut entry = archive.by_name(name).context("not in the file")?;
    let (size, sum) = (entry.size(), entry.crc32());
    // The computer it was saved on still has the original.
    if is_same(path, size, sum) {
        return Ok(path.to_owned());
    }
    let name = safe_name(path);
    // Whoever made the file, nothing but media comes out of it.
    ensure!(classify(Path::new(&name)).is_some(), "not a picture, video or sound");
    let folder = places.received.as_ref().context("there is no folder for it")?;
    // Named after what is in it, so every file is there only once.
    let folder = folder.join(format!("{sum:08x}-{size:x}"));
    let place = folder.join(&name);
    if is_same(&place, size, sum) {
        return Ok(place);
    }
    std::fs::create_dir_all(&folder)?;
    let partial = folder.join(format!("{name}.partial"));
    let copied = File::create(&partial).and_then(|mut file| {
        // Never more than announced. The archive checks the sum at the end.
        std::io::copy(&mut entry.by_ref().take(size), &mut file)?;
        std::io::copy(&mut entry, &mut std::io::sink())?;
        std::fs::rename(&partial, &place)
    });
    if copied.is_err() {
        let _ = std::fs::remove_file(&partial);
    }
    copied?;
    Ok(place)
}

/// Reading a long video only to compare it would take too long, and two of the
/// same size and name are the same.
const COMPARED: u64 = 64 << 20;

fn is_same(path: &Path, size: u64, sum: u32) -> bool {
    let Ok(file) = File::open(path) else { return false };
    if !file.metadata().is_ok_and(|file| file.is_file() && file.len() == size) {
        return false;
    }
    size > COMPARED || checksum(file).is_ok_and(|own| own == sum)
}

fn checksum(mut file: File) -> std::io::Result<u32> {
    let (mut sum, mut part) = (crc32fast::Hasher::new(), vec![0; 1 << 16]);
    loop {
        match file.read(&mut part)? {
            0 => return Ok(sum.finalize()),
            count => sum.update(&part[..count]),
        }
    }
}

/// The name of a file without anything a system could object to.
fn safe_name(path: &Path) -> String {
    let name = name_of(path);
    let (stem, ending) = name.rsplit_once('.').unwrap_or((&name, ""));
    let clean = |text: &str, most: usize| -> String {
        let allowed = |c: char| if c.is_alphanumeric() || " -_()".contains(c) { c } else { '-' };
        text.chars().map(allowed).take(most).collect()
    };
    // The word in front keeps names such as "con" from meaning something.
    let stem = clean(stem, 60);
    let stem = if stem.trim().len() < 5 { format!("file-{}", stem.trim()) } else { stem };
    format!("{}.{}", stem.trim(), clean(ending, 8))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        app::Kind,
        media::{Media, MediaKind},
        object::{Content, Frame, Object},
        slide::{Slide, Theme},
    };

    struct Folder(PathBuf);

    impl Folder {
        fn new(name: &str) -> Self {
            let folder = format!("openshow-{name}-{}", std::process::id());
            let folder = std::env::temp_dir().join(folder);
            let _ = std::fs::remove_dir_all(&folder);
            std::fs::create_dir_all(&folder).unwrap();
            Self(folder)
        }

        fn file(&self, name: &str, contents: &str) -> PathBuf {
            let path = self.0.join(name);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, contents).unwrap();
            path
        }

        fn places(&self) -> Places {
            let [backgrounds, received] =
                ["backgrounds", "received"].map(|name| Some(self.0.join(name)));
            Places { backgrounds, received }
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// An item with a video behind the words, a picture of its own and one
    /// placed on it.
    fn item(video: &Path, poster: &Path, picture: &Path, placed: &Path) -> Item {
        let media = Media {
            poster: Some(poster.to_owned()),
            ..Media::new(video.to_owned(), MediaKind::Video)
        };
        let theme = Theme { name: "Harvest".into(), media: Some(media), ..Theme::default() };
        let mut slide = Slide {
            media: Some(Media::new(picture.to_owned(), MediaKind::Image)),
            ..Slide::default()
        };
        let content = Content::Picture { path: placed.to_owned() };
        slide.add(Object::new(Frame::new(1.0, 2.0, 3.0, 4.0), content));
        Item { kind: Kind::Presentation, ..Item::from_deck("Deck", vec![slide], &theme) }
    }

    fn paths(items: &[Item]) -> Vec<PathBuf> {
        let mut paths = Vec::new();
        for item in &mut items.to_vec() {
            in_item(item, &mut |path| paths.push(path.clone()));
        }
        paths
    }

    #[test]
    fn a_schedule_brings_its_files_to_another_computer() {
        let (old, new) = (Folder::new("from"), Folder::new("to"));
        let [video, poster] = ["a.webm", "a.png"].map(|name| old.file(name, name));
        // Two files of the same name must not be mixed up.
        let picture = old.file("one/photo.jpg", "first");
        let placed = old.file("two/photo.jpg", "second");
        let before = vec![item(&video, &poster, &picture, &placed); 2];
        let file = new.0.join("service.openshow");
        assert!(save(&file, before.clone(), &old.places()).unwrap().is_empty());

        // On the same computer everything stays where it is.
        let opened = open(&file, &old.places()).unwrap();
        assert_eq!((opened.items, opened.missing.len()), (before.clone(), 0));
        assert!(!old.0.join("received").exists());

        std::fs::remove_dir_all(&old.0).unwrap();
        let opened = open(&file, &new.places()).unwrap();
        assert!(opened.missing.is_empty(), "{:?}", opened.missing);
        let after = paths(&opened.items);
        assert!(after.iter().all(|path| path.starts_with(new.0.join("received"))), "{after:?}");
        let read = |path: &PathBuf| std::fs::read_to_string(path).unwrap();
        assert_eq!(after[..4].iter().map(read).collect::<Vec<_>>(), ["a.webm", "a.png", "first", "second"]);
        assert_eq!(after[2].file_name(), after[3].file_name());
        assert_eq!(opened.items[0].theme.name, "Harvest");

        // Once more it finds the same files, and it can be passed on.
        assert_eq!(open(&file, &new.places()).unwrap().items, opened.items);
        assert!(save(&file, opened.items.clone(), &new.places()).unwrap().is_empty());
        assert_eq!(open(&file, &new.places()).unwrap().items, opened.items);
    }

    #[test]
    fn another_file_in_the_same_place_is_no_match() {
        let (old, new) = (Folder::new("same-from"), Folder::new("same-to"));
        let picture = old.file("photo.jpg", "right");
        let file = new.0.join("a.openshow");
        let before = item(&picture, &picture, &picture, &picture);
        save(&file, vec![before], &old.places()).unwrap();
        std::fs::write(&picture, "wrong").unwrap();
        let after = paths(&open(&file, &new.places()).unwrap().items);
        assert_eq!(std::fs::read_to_string(&after[0]).unwrap(), "right");
    }

    #[test]
    fn missing_files_are_named_and_stop_nothing() {
        let folder = Folder::new("missing");
        let there = folder.file("there.png", "picture");
        let gone = folder.0.join("gone.png");
        let before = vec![item(&gone, &there, &there, &gone)];
        let file = folder.0.join("a.openshow");
        assert_eq!(save(&file, before.clone(), &folder.places()).unwrap(), ["gone.png"]);
        assert_eq!(open(&file, &folder.places()).unwrap().items, before);
    }

    #[test]
    fn backgrounds_of_openshow_are_not_sent_along() {
        let (old, new) = (Folder::new("clips-from"), Folder::new("clips-to"));
        let clip = &backgrounds::CLIPS[0];
        let theirs = clip.install(&old.0.join("backgrounds")).unwrap();
        let ours = clip.install(&new.0.join("backgrounds")).unwrap();
        let file = new.0.join("a.openshow");
        let before = Item::from_deck("Deck", vec![Slide::default()], &clip.theme(theirs));
        save(&file, vec![before], &old.places()).unwrap();
        assert!(std::fs::metadata(&file).unwrap().len() < 10_000);
        std::fs::remove_dir_all(&old.0).unwrap();
        assert_eq!(open(&file, &new.places()).unwrap().items[0].theme, clip.theme(ours));
    }

    #[test]
    fn a_failed_save_leaves_the_last_version_alone() {
        let folder = Folder::new("failed");
        let file = folder.file("a.openshow", "last version");
        // A folder in the way of the new version.
        std::fs::create_dir(folder.0.join("a.openshow.partial")).unwrap();
        assert!(save(&file, Vec::new(), &folder.places()).is_err());
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "last version");
    }

    #[test]
    fn schedules_of_older_versions_still_open() {
        let folder = Folder::new("older");
        let items = vec![Item::from_deck("Deck", vec![Slide::default()], &Theme::default())];
        let text = serde_json::json!({ "version": 1, "items": items });
        let file = folder.file("old.openshow", &text.to_string());
        assert_eq!(open(&file, &folder.places()).unwrap().items, items);
    }

    #[test]
    fn other_files_are_refused_with_a_reason() {
        let folder = Folder::new("refused");
        let reason = |contents: &str| {
            let file = folder.file("a.openshow", contents);
            format!("{:#}", open(&file, &folder.places()).unwrap_err())
        };
        assert!(reason("").contains("not an OpenShow schedule"));
        assert!(reason("{}").contains("not an OpenShow schedule"));
        assert!(reason(r#"{"version": 9, "slides": []}"#).contains("newer version"));
        assert!(reason("PK\x03\x04 cut short").contains("damaged"));
        let mut other = ZipWriter::new(File::create(folder.0.join("b.openshow")).unwrap());
        other.start_file("a.txt", SimpleFileOptions::default()).unwrap();
        other.finish().unwrap();
        let error = open(&folder.0.join("b.openshow"), &folder.places()).unwrap_err();
        assert!(error.to_string().contains("not an OpenShow schedule"));
    }

    #[test]
    fn nothing_but_media_comes_out_and_only_where_it_belongs() {
        let folder = Folder::new("hostile");
        let file = folder.0.join("a.openshow");
        let mut archive = ZipWriter::new(File::create(&file).unwrap());
        let names = ["../../run.sh", "/etc/evil.png", r"C:\Windows\..\nice.png"];
        let mut files = Vec::new();
        for (index, path) in names.into_iter().enumerate() {
            let name = format!("../{index}");
            archive.start_file(&name, SimpleFileOptions::default()).unwrap();
            archive.write_all(b"contents").unwrap();
            files.push(Enclosed { path: path.into(), name });
        }
        archive.start_file(SCHEDULE, SimpleFileOptions::default()).unwrap();
        let [script, picture, other] = names.map(Path::new);
        let items = vec![item(script, picture, other, other)];
        let contents = Contents { version: VERSION, items, files };
        archive.write_all(&serde_json::to_vec(&contents).unwrap()).unwrap();
        archive.finish().unwrap();
        let opened = open(&file, &folder.places()).unwrap();
        assert_eq!(opened.missing.len(), 1, "{:?}", opened.missing);
        assert!(opened.missing[0].starts_with("run.sh"));
        let after = paths(&opened.items);
        assert_eq!(after[0], script);
        let received = folder.0.join("received").canonicalize().unwrap();
        for path in &after[1..] {
            assert!(path.canonicalize().unwrap().starts_with(&received), "{path:?}");
        }
    }

    #[test]
    fn names_suit_every_system() {
        for (path, name) in [
            ("/a/Foto Natal.JPG", "Foto Natal.JPG"),
            (r"C:\a\b:c?.png", "file-b-c-.png"),
            ("/a/con.png", "file-con.png"),
            ("/a/com1.png", "file-com1.png"),
            ("/a/..", "file--."),
        ] {
            assert_eq!(safe_name(Path::new(path)), name);
        }
    }
}
