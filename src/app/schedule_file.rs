//! The file a schedule is saved in: a ZIP archive that holds the schedule and
//! every picture, video and sound it shows, those behind its themes included,
//! as well as the fonts of its words. All of it is packed with DEFLATE, the
//! algorithm of gzip. Inside a ZIP archive, version 0.4 and later can read it.
//! So it can be opened on another computer without bringing anything else.

use super::{
    Item,
    files::{find_in_item, fonts_in_item, in_item, name_of},
};
use crate::{backgrounds, fonts, media::classify};
use anyhow::{Context as _, Result, ensure};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeSet, HashMap},
    fs::File,
    io::{BufReader, BufWriter, Read, Seek, Write},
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
    /// Names of font files in the archive. Version 0.5.0 ignores them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    fonts: Vec<String>,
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
    /// Fonts that came in a schedule. Without it none are sent either.
    pub fonts: Option<PathBuf>,
}

/// What is in a file that was saved, and what is not.
#[derive(Debug, Default, PartialEq)]
pub struct Saved {
    /// How many pictures, videos and sounds are in it.
    pub media: usize,
    /// Size of the file.
    pub bytes: u64,
    /// Names of files that are gone.
    pub missing: Vec<String>,
    /// Fonts, each with the reason.
    pub fonts: Vec<String>,
}

/// What was in a file, and the names of what could not be used.
#[derive(Debug, Default)]
pub struct Opened {
    pub items: Vec<Item>,
    pub missing: Vec<String>,
    /// New ones it brought, for [`fonts::add`].
    pub fonts: Vec<PathBuf>,
    /// Those that are neither in the file nor on this computer.
    pub unknown_fonts: Vec<String>,
}

/// Saves a schedule with its files. Returns what had to be left out.
/// Slow with long videos; not for the main thread.
pub fn save(path: &Path, mut items: Vec<Item>, places: &Places) -> Result<Saved> {
    let mut paths: Vec<PathBuf> = Vec::new();
    for item in &mut items {
        in_item(item, &mut |path| {
            if !paths.contains(path) {
                paths.push(path.clone());
            }
        });
    }
    let sent = places.fonts.is_some().then(|| fonts::files_of(&fonts_of(&items)));
    let fonts::Files { paths: fonts, left_out } = sent.unwrap_or_default();
    // Replaces what a link leads to, and not the link.
    let target = path.canonicalize().unwrap_or_else(|_| path.to_owned());
    // The last version stays until the new one is complete.
    let mut partial = target.clone().into_os_string();
    partial.push(".partial");
    let partial = PathBuf::from(partial);
    let saved = write(&partial, &target, items, paths, fonts).and_then(|(media, missing)| {
        std::fs::rename(&partial, &target)?;
        let bytes = std::fs::metadata(&target)?.len();
        Ok(Saved { media, bytes, missing, fonts: left_out })
    });
    if saved.is_err() {
        let _ = std::fs::remove_file(&partial);
    }
    saved.with_context(|| format!("cannot save {}", path.display()))
}

fn fonts_of(items: &[Item]) -> BTreeSet<fonts::Used> {
    let mut used = BTreeSet::new();
    items.iter().for_each(|item| fonts_in_item(item, &mut used));
    used
}

/// Returns how many files are in it, and the names of those that are gone.
fn write(
    path: &Path,
    last: &Path,
    items: Vec<Item>,
    paths: Vec<PathBuf>,
    fonts: Vec<PathBuf>,
) -> Result<(usize, Vec<String>)> {
    let mut last = File::open(last).ok().and_then(|file| ZipArchive::new(BufReader::new(file)).ok());
    let mut archive = ZipWriter::new(BufWriter::new(File::create(path)?));
    let (mut files, mut missing) = (Vec::new(), Vec::new());
    for path in paths {
        let Some(mut file) = File::open(&path).ok().filter(|_| path.is_file()) else {
            missing.push(name_of(&path));
            continue;
        };
        let name = format!("files/{}/{}", files.len() + 1, safe_name(&path));
        let size = file.metadata()?.len();
        let packed = last.as_mut().and_then(|last| Some((packed(last, &mut file, size)?, last)));
        if let Some((index, last)) = packed {
            archive.raw_copy_file_rename(last.by_index_raw(index)?, &name)?;
        } else {
            file.rewind()?;
            // What cannot get smaller gets a little larger.
            let large = size > 4_000_000_000;
            let options = SimpleFileOptions::default()
                .compression_method(CompressionMethod::Deflated)
                .large_file(large);
            archive.start_file(&name, options)?;
            std::io::copy(&mut file, &mut archive)
                .with_context(|| format!("cannot add {}", path.display()))?;
        }
        files.push(Enclosed { path, name });
    }
    let mut enclosed = Vec::new();
    for path in fonts {
        let font = std::fs::read(&path).with_context(|| format!("cannot add {}", path.display()))?;
        let name = format!("fonts/{}/{}", enclosed.len() + 1, safe_name(&path));
        archive.start_file(&name, SimpleFileOptions::default())?;
        archive.write_all(&font)?;
        enclosed.push(name);
    }
    archive.start_file(SCHEDULE, SimpleFileOptions::default())?;
    let count = files.len();
    let contents = Contents { version: VERSION, items, files, fonts: enclosed };
    archive.write_all(&serde_json::to_vec_pretty(&contents)?)?;
    let file = archive.finish()?.into_inner().map_err(|error| error.into_error())?;
    file.sync_all()?;
    Ok((count, missing))
}

/// Where the last version of a schedule has a file packed already. Packing a
/// long video takes a while, and it seldom changes from one save to the next.
fn packed(last: &mut ZipArchive<BufReader<File>>, file: &mut File, size: u64) -> Option<usize> {
    let alike = |entry: zip::read::ZipFile<BufReader<File>>| {
        entry.size() == size && entry.compression() == CompressionMethod::Deflated
    };
    let alike: Vec<usize> =
        (0..last.len()).filter(|index| last.by_index_raw(*index).is_ok_and(alike)).collect();
    // Compared as a whole, so nothing damaged is taken over.
    alike.into_iter().find(|index| {
        last.by_index(*index).is_ok_and(|entry| is_equal(entry, file).unwrap_or(false))
    })
}

fn is_equal(mut entry: impl Read, file: &mut File) -> std::io::Result<bool> {
    file.rewind()?;
    let (mut one, mut other) = (vec![0; 1 << 16], vec![0; 1 << 16]);
    loop {
        // At the end the archive checks the sum.
        let count = entry.read(&mut one)?;
        if count == 0 {
            return Ok(file.read(&mut other)? == 0);
        }
        file.read_exact(&mut other[..count])?;
        if one[..count] != other[..count] {
            return Ok(false);
        }
    }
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
    let Contents { mut items, files, fonts: enclosed, .. } = contents;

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
    let mut fonts = Vec::new();
    for name in enclosed {
        let (Some(archive), Some(folder)) = (&mut archive, &places.fonts) else { break };
        match unpack_font(archive, &name, folder) {
            Ok(font) => fonts.extend(font),
            Err(error) => missing.push(format!("{} ({error:#})", name_of(Path::new(&name)))),
        }
    }
    let used = if places.fonts.is_some() { fonts_of(&items) } else { BTreeSet::new() };
    let mut unknown_fonts = fonts::unknown(&used);
    unknown_fonts.retain(|family| !fonts.iter().any(|file| fonts::has_family(file, family)));
    Ok(Opened { items, missing, fonts, unknown_fonts })
}

/// Makes a copy of an enclosed font, unless this computer has it already.
fn unpack_font(
    archive: &mut ZipArchive<BufReader<File>>,
    name: &str,
    folder: &Path,
) -> Result<Option<PathBuf>> {
    let entry = archive.by_name(name).context("not in the file")?;
    let sum = entry.crc32();
    ensure!(entry.size() <= fonts::MOST_BYTES, "the font is too large");
    let mut font = Vec::new();
    // Never more than allowed, whatever the archive says about its size.
    entry.take(fonts::MOST_BYTES).read_to_end(&mut font)?;
    let name = safe_name(Path::new(name));
    // It goes to the system, which should get nothing but fonts.
    ensure!(fonts::is_font_file(Path::new(&name)) && fonts::is_sound(&font), "not a font");
    if fonts::is_known(font.clone()) {
        return Ok(None);
    }
    let folder = folder.join(format!("{sum:08x}-{:x}", font.len()));
    let place = folder.join(&name);
    if !is_same(&place, font.len() as u64, sum) {
        std::fs::create_dir_all(&folder)?;
        let partial = folder.join(format!("{name}.partial"));
        std::fs::write(&partial, &font)?;
        std::fs::rename(&partial, &place)?;
    }
    Ok(Some(place))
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
    // Every OpenShow brings some backgrounds of its own.
    let own = places.backgrounds.as_ref().filter(|_| backgrounds::is_clip(Path::new(&name_of(path))));
    if let Some(own) = own.map(|folder| folder.join(name_of(path)))
        && is_same(&own, size, sum)
    {
        return Ok(own);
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
        media::{Media, MediaKind, adjust::Adjust},
        object::{Content, Frame, Object},
        slide::{Slide, Theme},
        text::model::Document,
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
            Places { backgrounds, received, fonts: None }
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    const FADED: Adjust = Adjust { brightness: 20, contrast: -40, color: -60, warmth: 50 };

    /// An item with a video behind the words, a picture of its own and one
    /// placed on it. The video and the last picture are adjusted.
    fn item(video: &Path, poster: &Path, picture: &Path, placed: &Path) -> Item {
        let media = Media {
            poster: Some(poster.to_owned()),
            adjust: FADED,
            ..Media::new(video.to_owned(), MediaKind::Video)
        };
        let theme = Theme { name: "Harvest".into(), media: Some(media), ..Theme::default() };
        let mut slide = Slide {
            media: Some(Media::new(picture.to_owned(), MediaKind::Image)),
            ..Slide::default()
        };
        let content = Content::Picture { path: placed.to_owned(), adjust: FADED };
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
        let saved = save(&file, before.clone(), &old.places()).unwrap();
        assert_eq!((saved.media, saved.missing.len(), saved.fonts.len()), (4, 0, 0));
        assert_eq!(saved.bytes, std::fs::metadata(&file).unwrap().len());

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
        // How they are adjusted comes along, and only the originals do.
        assert_eq!(opened.items[0].theme.media.as_ref().unwrap().adjust, FADED);
        let object = &opened.items[0].slides[0].objects[0].content;
        assert!(matches!(object, Content::Picture { adjust: FADED, .. }));

        // Once more it finds the same files, and it can be passed on.
        assert_eq!(open(&file, &new.places()).unwrap().items, opened.items);
        assert_eq!(save(&file, opened.items.clone(), &new.places()).unwrap().media, 4);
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
        assert_eq!(save(&file, before.clone(), &folder.places()).unwrap().missing, ["gone.png"]);
        assert_eq!(open(&file, &folder.places()).unwrap().items, before);
    }

    #[test]
    fn backgrounds_of_openshow_come_along_but_are_not_kept_twice() {
        let (old, new) = (Folder::new("clips-from"), Folder::new("clips-to"));
        let clip = &backgrounds::CLIPS[0];
        let theirs = clip.install(&old.0.join("backgrounds")).unwrap();
        let ours = clip.install(&new.0.join("backgrounds")).unwrap();
        let file = new.0.join("a.openshow");
        let before = Item::from_deck("Deck", vec![Slide::default()], &clip.theme(theirs));
        assert_eq!(save(&file, vec![before], &old.places()).unwrap().media, 2);
        std::fs::remove_dir_all(&old.0).unwrap();
        assert_eq!(open(&file, &new.places()).unwrap().items[0].theme, clip.theme(ours));
        assert!(!new.0.join("received").exists());
        // An OpenShow that does not have it takes the one in the file.
        std::fs::remove_dir_all(new.0.join("backgrounds")).unwrap();
        let opened = open(&file, &new.places()).unwrap();
        assert!(opened.missing.is_empty());
        assert!(paths(&opened.items).iter().all(|path| path.starts_with(new.0.join("received"))));
    }

    #[test]
    fn every_file_is_packed_and_only_once() {
        let folder = Folder::new("packed");
        let sound = folder.file("sound.wav", &"loud and quiet, ".repeat(20_000));
        let photo = folder.file("photo.jpg", "a picture");
        let file = folder.0.join("a.openshow");
        let items = vec![item(&sound, &photo, &photo, &photo)];
        let saved = save(&file, items.clone(), &folder.places()).unwrap();
        assert!(saved.media == 2 && saved.bytes < 10_000, "{saved:?}");
        let archive = || ZipArchive::new(BufReader::new(File::open(&file).unwrap())).unwrap();
        let mut last = archive();
        for index in 0..last.len() {
            assert_eq!(last.by_index(index).unwrap().compression(), CompressionMethod::Deflated);
        }

        // The next version takes over what is the same, and nothing else.
        let mut taken = |path: &Path| {
            let mut file = File::open(path).unwrap();
            let size = file.metadata().unwrap().len();
            packed(&mut last, &mut file, size)
        };
        assert_eq!((taken(&sound), taken(&photo)), (Some(0), Some(1)));
        std::fs::write(&photo, "A PICTURE").unwrap();
        assert_eq!(taken(&photo), None);
        assert_eq!(save(&file, items.clone(), &folder.places()).unwrap().media, 2);
        let mut text = String::new();
        archive().by_index(1).unwrap().read_to_string(&mut text).unwrap();
        assert_eq!(text, "A PICTURE");
        assert_eq!(archive().by_index(0).unwrap().size(), 320_000);
        assert_eq!(open(&file, &folder.places()).unwrap().items, items);
    }

    #[test]
    fn damaged_contents_are_packed_anew() {
        let folder = Folder::new("rotten");
        let photo = folder.file("photo.jpg", &"0123456789".repeat(50));
        let file = folder.0.join("a.openshow");
        let items = vec![item(&photo, &photo, &photo, &photo)];
        save(&file, items.clone(), &folder.places()).unwrap();
        let mut bytes = std::fs::read(&file).unwrap();
        // Behind the first name begins the packed picture.
        let start = 30 + usize::from(bytes[26]) + usize::from(bytes[28]);
        bytes[start + 4] ^= 0xff;
        std::fs::write(&file, bytes).unwrap();
        save(&file, items, &folder.places()).unwrap();
        let mut last = ZipArchive::new(BufReader::new(File::open(&file).unwrap())).unwrap();
        let mut text = String::new();
        last.by_index(0).unwrap().read_to_string(&mut text).unwrap();
        assert_eq!(text, "0123456789".repeat(50));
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
    fn a_schedule_brings_its_fonts_to_another_computer() {
        const FAMILY: &str = "OpenShow Test";
        let (old, new) = (Folder::new("fonts-from"), Folder::new("fonts-to"));
        let places = |folder: &Folder| Places {
            fonts: Some(folder.0.join("fonts")),
            ..folder.places()
        };
        let font = old.0.join("variable.ttf");
        std::fs::write(&font, include_bytes!("../../tests/fixtures/variable.ttf")).unwrap();
        let system = gpui_kit::platform::headless().text_system();
        fonts::add(&[font], &system);

        let mut theme = Theme { family: FAMILY.into(), ..Theme::default() };
        theme.set_weight(800);
        let slide = Slide { document: Document::from_plain("mom"), ..Slide::default() };
        // A picture has a theme as well, but no words that need its font.
        let silent = Theme { family: "Font of nothing".into(), ..Theme::default() };
        let before = vec![
            Item::from_deck("Deck", vec![slide.clone()], &theme),
            Item::from_deck("Picture", vec![Slide::default()], &silent),
        ];
        let file = new.0.join("a.openshow");
        assert!(save(&file, before.clone(), &places(&old)).unwrap().fonts.is_empty());
        // On the same computer there is nothing to do.
        let opened = open(&file, &places(&old)).unwrap();
        assert!(opened.fonts.is_empty() && opened.unknown_fonts.is_empty(), "{opened:?}");

        fonts::forget(FAMILY);
        let opened = open(&file, &places(&new)).unwrap();
        assert_eq!((&opened.items, opened.missing.len()), (&before, 0));
        assert!(opened.unknown_fonts.is_empty(), "{:?}", opened.unknown_fonts);
        let [font] = &opened.fonts[..] else { panic!("{:?}", opened.fonts) };
        assert!(font.starts_with(new.0.join("fonts")) && fonts::is_font_file(font));
        fonts::add(&opened.fonts, &system);
        assert_eq!(fonts::weights_of(&FAMILY.into())[..2], [300, 400]);
        // From there it goes on to the next one.
        assert!(save(&file, opened.items, &places(&new)).unwrap().fonts.is_empty());
        assert!(open(&file, &places(&new)).unwrap().fonts.is_empty());

        // A font nobody has is named on both sides.
        fonts::forget(FAMILY);
        let saved = save(&file, before, &places(&new)).unwrap();
        assert_eq!(saved.fonts, [format!("{FAMILY} (not on this computer)")]);
        assert_eq!(open(&file, &places(&new)).unwrap().unknown_fonts, [FAMILY]);
    }

    #[test]
    fn only_sound_fonts_come_out_of_a_file() {
        let folder = Folder::new("bad-fonts");
        let places = Places { fonts: Some(folder.0.join("fonts")), ..folder.places() };
        let good = include_bytes!("../../tests/fixtures/variable.ttf");
        let mut damaged = good.to_vec();
        damaged.truncate(good.len() / 2);
        let file = folder.0.join("a.openshow");
        let mut archive = ZipWriter::new(File::create(&file).unwrap());
        let entries: [(&str, &[u8]); 4] = [
            ("../../run.sh", good),
            ("fonts/1/script.ttf", b"#!/bin/sh"),
            ("fonts/2/damaged.ttf", &damaged),
            ("fonts/3/collection.ttc", b"ttcf\0\x01\0\0\xff\xff\xff\xff"),
        ];
        for (name, contents) in entries {
            archive.start_file(name, SimpleFileOptions::default()).unwrap();
            archive.write_all(contents).unwrap();
        }
        archive.start_file(SCHEDULE, SimpleFileOptions::default()).unwrap();
        let mut fonts: Vec<String> = entries.map(|entry| entry.0.to_owned()).into();
        fonts.push("fonts/4/not-there.ttf".into());
        let contents = Contents { version: VERSION, items: Vec::new(), files: Vec::new(), fonts };
        archive.write_all(&serde_json::to_vec(&contents).unwrap()).unwrap();
        archive.finish().unwrap();
        let opened = open(&file, &places).unwrap();
        assert_eq!((opened.fonts.len(), opened.missing.len()), (0, 5), "{:?}", opened.missing);
        assert!(!folder.0.join("fonts").exists());
    }

    #[test]
    fn schedules_of_older_versions_still_open() {
        let folder = Folder::new("older");
        let items = vec![Item::from_deck("Deck", vec![Slide::default()], &Theme::default())];
        let text = serde_json::json!({ "version": 1, "items": items });
        let file = folder.file("old.openshow", &text.to_string());
        assert_eq!(open(&file, &folder.places()).unwrap().items, items);

        // Up to 0.5.0 files were in the archive as they are.
        let photo = PathBuf::from("/home/someone/photo.jpg");
        let items = vec![item(&photo, &photo, &photo, &photo)];
        let name = "files/1/photo.jpg".to_owned();
        let contents = serde_json::json!({
            "version": 2, "items": items, "files": [Enclosed { path: photo, name: name.clone() }],
        });
        let mut archive = ZipWriter::new(File::create(&file).unwrap());
        let stored = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
        archive.start_file(name, stored).unwrap();
        archive.write_all(b"a picture").unwrap();
        archive.start_file(SCHEDULE, SimpleFileOptions::default()).unwrap();
        archive.write_all(contents.to_string().as_bytes()).unwrap();
        archive.finish().unwrap();
        let opened = open(&file, &folder.places()).unwrap();
        assert!(opened.missing.is_empty());
        let received = paths(&opened.items);
        assert_eq!(std::fs::read_to_string(&received[0]).unwrap(), "a picture");
        // Saved once more it is packed, and still the same.
        save(&file, opened.items.clone(), &folder.places()).unwrap();
        let mut archive = ZipArchive::new(BufReader::new(File::open(&file).unwrap())).unwrap();
        assert_eq!(archive.by_index(0).unwrap().compression(), CompressionMethod::Deflated);
        assert_eq!(open(&file, &folder.places()).unwrap().items, opened.items);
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
        let contents = Contents { version: VERSION, items, files, fonts: Vec::new() };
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
