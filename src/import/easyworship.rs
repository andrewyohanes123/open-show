//! EasyWorship profiles (`.ewprofile`), schedules (`.ewsx`), packages
//! (`.ewpck`) and song databases, both ways.
//!
//! All of them are ZIP archives around SQLite files, except for a profile
//! that is still installed, which is a folder. Versions before 6 used Paradox
//! tables, which cannot be read here.

use super::{ImportedSong, rtf, song_file};
use crate::{db::songs::Song, media};
use anyhow::{Context as _, Result, bail, ensure};
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::json;
use std::{
    collections::BTreeMap,
    fs::File,
    io::{BufReader, Read, Write},
    path::{Path, PathBuf},
};
use zip::{ZipArchive, ZipWriter, write::SimpleFileOptions};

const SOURCE: &str = "EasyWorship";
/// Far more than any song database, but not enough to exhaust the memory.
const DATABASE_LIMIT: u64 = 1 << 30;

#[derive(Debug, Default)]
pub struct Profile {
    pub songs: Vec<ImportedSong>,
    /// Pictures, videos, sound and PowerPoint files that came with it.
    pub files: Vec<Resource>,
    pub problems: Vec<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Resource {
    pub name: String,
    pub size: u64,
    place: Place,
}

#[derive(Clone, Debug, PartialEq)]
enum Place {
    Disk(PathBuf),
    Archive(PathBuf, String),
}

impl Resource {
    pub fn is_presentation(&self) -> bool {
        is_presentation(Path::new(&self.name))
    }

    /// The file itself, first unpacked into `dir` if it is in an archive.
    pub fn fetch(&self, dir: &Path) -> Result<PathBuf> {
        let (archive, entry) = match &self.place {
            Place::Disk(path) => return Ok(path.clone()),
            Place::Archive(archive, entry) => (archive, entry),
        };
        std::fs::create_dir_all(dir)?;
        let target = free_name(dir, &self.name);
        let mut archive = ZipArchive::new(BufReader::new(File::open(archive)?))?;
        let mut entry = archive.by_name(entry)?;
        let copied = std::io::copy(&mut entry, &mut File::create(&target)?);
        if let Err(error) = copied {
            // Half a file would only cause trouble later.
            let _ = std::fs::remove_file(&target);
            return Err(error).with_context(|| format!("cannot unpack {}", self.name));
        }
        Ok(target)
    }
}

fn is_presentation(path: &Path) -> bool {
    let extension = path.extension().unwrap_or_default().to_string_lossy().to_lowercase();
    matches!(extension.as_str(), "ppt" | "pptx" | "pps" | "ppsx" | "odp")
}

fn free_name(dir: &Path, name: &str) -> PathBuf {
    let name = Path::new(name);
    let stem = name.file_stem().unwrap_or_default().to_string_lossy();
    let extension = name.extension().unwrap_or_default().to_string_lossy();
    let names = (2..).map(|copy| format!("{stem} {copy}.{extension}"));
    std::iter::once(format!("{stem}.{extension}"))
        .chain(names)
        .map(|name| dir.join(name))
        .find(|path| !path.exists())
        .expect("there is always another number")
}

/// Whether this looks like something [`open`] is for.
pub fn recognises(path: &Path) -> bool {
    let extension = path.extension().unwrap_or_default().to_string_lossy().to_lowercase();
    matches!(extension.as_str(), "ewprofile" | "ewsx" | "ewpck" | "ews" | "db")
        || path.is_dir()
        || extension == "zip" && archive_kind(path).unwrap_or(false)
}

fn archive_kind(path: &Path) -> Result<bool> {
    let archive = ZipArchive::new(BufReader::new(File::open(path)?))?;
    Ok(archive.file_names().any(|name| {
        matches!(file_name(name).to_lowercase().as_str(), "songs.db" | "main.db")
    }))
}

fn file_name(entry: &str) -> &str {
    entry.rsplit(['/', '\\']).next().unwrap_or(entry)
}

fn folder(entry: &str) -> &str {
    &entry[..entry.len() - file_name(entry).len()]
}

pub fn open(path: &Path) -> Result<Profile> {
    let mut start = [0; 4];
    if path.is_dir() {
        return open_folder(path);
    }
    File::open(path)?.read_exact(&mut start).context("the file is empty")?;
    if &start == b"PK\x03\x04" {
        return open_archive(path);
    }
    ensure!(
        file_name(&path.to_string_lossy()).eq_ignore_ascii_case("songs.db"),
        "choose an .ewprofile, an .ewsx or the Songs.db of a profile"
    );
    open_folder(path.parent().unwrap_or(Path::new(".")))
}

fn open_archive(path: &Path) -> Result<Profile> {
    let mut archive = ZipArchive::new(BufReader::new(File::open(path)?))
        .context("this is not a file EasyWorship made, or it is damaged")?;
    let mut profile = Profile::default();
    let names: Vec<String> = archive.file_names().map(str::to_owned).collect();
    let mut old = false;
    for name in &names {
        let words = match file_name(name).to_lowercase().as_str() {
            "songs.db" => {
                let sibling = format!("{}songwords.db", folder(name).to_lowercase());
                names.iter().find(|other| other.to_lowercase() == sibling)
            }
            "main.db" => None,
            _ => continue,
        };
        let main = read_entry(&mut archive, name)?;
        if !main.starts_with(b"SQLite format 3\0") {
            old = true;
            continue;
        }
        let main = database(main)?;
        match words {
            Some(words) => {
                let words = database(read_entry(&mut archive, words)?)?;
                library(&main, &words, &mut profile)?;
            }
            None if file_name(name).eq_ignore_ascii_case("main.db") => {
                schedule(&main, &mut profile)?;
            }
            None => profile.problems.push(format!("{name} has no lyrics beside it")),
        }
    }
    for name in &names {
        if is_resource(name) {
            let size = archive.by_name(name)?.size();
            profile.files.push(Resource {
                name: file_name(name).to_owned(),
                size,
                place: Place::Archive(path.to_owned(), name.clone()),
            });
        }
    }
    finish(profile, old)
}

fn open_folder(path: &Path) -> Result<Profile> {
    let mut profile = Profile::default();
    let mut files = Vec::new();
    walk(path, 0, &mut files)?;
    let mut old = false;
    let named = |file: &Path, name: &str| {
        file.file_name().is_some_and(|own| own.eq_ignore_ascii_case(name))
    };
    for songs in files.iter().filter(|file| named(file, "songs.db")) {
        let main = std::fs::read(songs)?;
        if !main.starts_with(b"SQLite format 3\0") {
            old = true;
            continue;
        }
        let words = files
            .iter()
            .find(|file| named(file, "songwords.db") && file.parent() == songs.parent())
            .context("SongWords.db is missing beside Songs.db")?;
        library(&database(main)?, &database(std::fs::read(words)?)?, &mut profile)?;
    }
    // Songs.db sits a few folders below the one with the pictures.
    let resources = path.ancestors().take(5).map(|dir| dir.join("Resources")).find(|dir| dir.is_dir());
    if let Some(resources) = resources.filter(|dir| !dir.starts_with(path)) {
        walk(&resources, 0, &mut files)?;
    }
    for file in files.iter().filter(|file| is_resource(&file.to_string_lossy())) {
        profile.files.push(Resource {
            name: file.file_name().unwrap_or_default().to_string_lossy().into_owned(),
            size: file.metadata().map_or(0, |file| file.len()),
            place: Place::Disk(file.clone()),
        });
    }
    finish(profile, old)
}

fn finish(profile: Profile, old: bool) -> Result<Profile> {
    if profile.songs.is_empty() && profile.files.is_empty() {
        ensure!(
            !old,
            "this profile is from EasyWorship 2009 or older; open it once in a newer EasyWorship \
             and export it from there"
        );
        bail!("no songs or media found in this file");
    }
    Ok(profile)
}

fn walk(dir: &Path, depth: usize, files: &mut Vec<PathBuf>) -> Result<()> {
    for entry in std::fs::read_dir(dir)?.flatten() {
        let (path, kind) = (entry.path(), entry.file_type()?);
        if kind.is_file() {
            files.push(path);
        } else if kind.is_dir() && depth < 8 {
            walk(&path, depth + 1, files)?;
        }
    }
    Ok(())
}

/// A file someone put into EasyWorship, unlike the previews it makes itself.
fn is_resource(path: &str) -> bool {
    let place = path.to_lowercase().replace('\\', "/");
    let kept = place.contains("resources/") || place.starts_with("media/");
    let own = ["thumbnails/", "datacache/", "/themes/", "/temp/"];
    let file = Path::new(path);
    kept && !own.iter().any(|dir| place.contains(dir))
        && (media::classify(file).is_some() || is_presentation(file))
}

fn read_entry(archive: &mut ZipArchive<BufReader<File>>, name: &str) -> Result<Vec<u8>> {
    let entry = archive.by_name(name)?;
    let size = entry.size();
    ensure!(size <= DATABASE_LIMIT, "{name} is too large to be a song database");
    let mut bytes = Vec::with_capacity(size as usize);
    // EasyWorship writes wrong checksums for the database in a schedule, so a
    // complaint at the very end does not matter.
    let read = entry.take(DATABASE_LIMIT).read_to_end(&mut bytes);
    if bytes.len() as u64 != size {
        read.with_context(|| format!("{name} is damaged"))?;
        bail!("{name} is incomplete");
    }
    Ok(bytes)
}

/// Works on a copy in memory, so the original can never be changed.
pub(super) fn database(mut bytes: Vec<u8>) -> Result<Connection> {
    ensure!(bytes.starts_with(b"SQLite format 3\0") && bytes.len() > 100, "not a database");
    // A copy has no write-ahead log, whatever the header says.
    if bytes[18] == 2 {
        (bytes[18], bytes[19]) = (1, 1);
    }
    let mut connection = Connection::open_in_memory()?;
    let size = bytes.len();
    connection.deserialize_read_exact("main", bytes.as_slice(), size, true)?;
    connection.create_collation("UTF8_U_CI", |a, b| a.to_lowercase().cmp(&b.to_lowercase()))?;
    Ok(connection)
}

/// The song library of a profile or package.
fn library(songs: &Connection, words: &Connection, profile: &mut Profile) -> Result<()> {
    let mut statement = songs.prepare(
        "SELECT rowid, title, author, copyright, administrator, reference_number FROM song
         ORDER BY rowid",
    )?;
    let mut lyrics = words.prepare("SELECT words FROM word WHERE song_id=?1")?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        let id: i64 = row.get(0)?;
        let text = |index: usize| -> Result<String> {
            Ok(row.get_ref(index)?.as_str_or_null().ok().flatten().unwrap_or("").trim().to_owned())
        };
        let words: Option<Option<String>> = lyrics
            .query_row([id], |row| {
                Ok(row.get_ref(0)?.as_bytes_or_null()?.map(|b| String::from_utf8_lossy(b).into()))
            })
            .optional()?;
        let copyright = match (text(3)?, text(4)?) {
            (copyright, administrator) if administrator.is_empty() => copyright,
            (copyright, administrator) if copyright.is_empty() => administrator,
            (copyright, administrator) => format!("{copyright} ({administrator})"),
        };
        let sections = sections(&[words.flatten().unwrap_or_default()]);
        add(profile, song(text(1)?, text(2)?, copyright, &text(5)?, sections));
    }
    Ok(())
}

/// The songs in a schedule, which carries its own copies.
fn schedule(main: &Connection, profile: &mut Profile) -> Result<()> {
    let mut statement = main.prepare(
        "SELECT rowid, title, author, copyright, reference_number FROM presentation
         WHERE presentation_type=6 ORDER BY order_index",
    )?;
    let mut slides = main.prepare(
        "SELECT text.rtf FROM slide
         JOIN element ON element.slide_id=slide.rowid
         JOIN resource_text AS text ON text.resource_id=element.foreground_resource_id
         WHERE slide.presentation_id=?1 AND element.element_type=6
           AND element.element_style_type=4
         ORDER BY slide.order_index",
    )?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        let id: i64 = row.get(0)?;
        let text = |index: usize| -> Result<String> {
            Ok(row.get_ref(index)?.as_str_or_null().ok().flatten().unwrap_or("").trim().to_owned())
        };
        let slides: Vec<String> = slides
            .query_map([id], |row| {
                Ok(String::from_utf8_lossy(row.get_ref(0)?.as_bytes_or_null()?.unwrap_or(b"")).into())
            })?
            .collect::<Result<_, _>>()?;
        add(profile, song(text(1)?, text(2)?, text(3)?, &text(4)?, sections(&slides)));
    }
    Ok(())
}

fn song(
    title: String,
    author: String,
    copyright: String,
    reference: &str,
    sections: Vec<(String, String)>,
) -> ImportedSong {
    // Churches also use this field for hymn numbers such as "KJ 12".
    let ccli = reference.len() >= 4 && reference.chars().all(|c| c.is_ascii_digit());
    let (ccli, number) = if ccli { (reference, "") } else { ("", reference) };
    ImportedSong {
        title,
        author,
        copyright,
        ccli: ccli.to_owned(),
        number: number.to_owned(),
        source: SOURCE.to_owned(),
        sections,
        ..ImportedSong::default()
    }
}

fn add(profile: &mut Profile, song: ImportedSong) {
    if song.sections.is_empty() {
        profile.problems.push(format!("{} has no lyrics", song.title));
    } else {
        profile.songs.push(song);
    }
}

/// One section per slide. Slides without a name of their own continue the
/// section before them.
fn sections(texts: &[String]) -> Vec<(String, String)> {
    let mut sections: Vec<(String, String)> = Vec::new();
    let mut label: Option<String> = None;
    let mut lines: Vec<String> = Vec::new();
    let mut verses = 0;
    let mut close = |lines: &mut Vec<String>, label: &Option<String>| {
        let text = lines.join("\n").trim().to_owned();
        lines.clear();
        if text.is_empty() {
            return;
        }
        let label = label.clone().unwrap_or_else(|| {
            verses += 1;
            format!("Verse {verses}")
        });
        sections.push((label, text));
    };
    for text in texts {
        let paragraphs = rtf::paragraphs(text);
        // Newer versions mark names and slides, older ones only write them.
        let marked = text.contains("\\sdeasyworship");
        for paragraph in paragraphs {
            let words = paragraph.text.trim();
            let name = match marked {
                true if paragraph.label => Some(words),
                true => None,
                false => Some(words).filter(|words| is_label(words)),
            };
            if let Some(name) = name {
                close(&mut lines, &label);
                let name = song_file::heading(name).unwrap_or_else(|| name.to_owned());
                label = Some(name).filter(|name| !name.is_empty());
            } else if paragraph.slide_break || words.is_empty() && !marked {
                close(&mut lines, &label);
            } else {
                lines.push(words.to_owned());
            }
        }
        close(&mut lines, &label);
    }
    sections
}

/// Names such as "Chorus 1 :" or "Chorus (pre)" on a line of their own.
fn is_label(line: &str) -> bool {
    let plain = line.split('(').next().unwrap_or(line);
    song_file::heading(plain).is_some()
}

const SONGS: &str = r#"
CREATE TABLE revision (
"rowid"       integer PRIMARY KEY NOT NULL,
revision_num  integer,
tablename     text NOT NULL,
"key"         int8
);
CREATE TABLE song (
"rowid"           integer PRIMARY KEY AUTOINCREMENT NOT NULL UNIQUE,
song_item_uid     text UNIQUE,
song_rev_uid      text,
song_uid          text,
title             text NOT NULL COLLATE UTF8_U_CI,
author            text COLLATE UTF8_U_CI,
copyright         text COLLATE UTF8_U_CI,
administrator     text COLLATE UTF8_U_CI,
description       text,
tags              text COLLATE UTF8_U_CI,
reference_number  text COLLATE UTF8_U_CI,
vendor_id         integer,
presentation_id   integer,
layout_revision   integer DEFAULT 1,
revision          integer DEFAULT 1
);
CREATE UNIQUE INDEX idx_revisions_tablename_key ON revision (tablename, "key");
CREATE INDEX song_Index06 ON song (song_item_uid);
CREATE INDEX song_Index10 ON song (song_uid, song_rev_uid);
INSERT INTO revision (revision_num, tablename, "key") VALUES (1, 'song', 0);
"#;

const WORDS: &str = r#"
CREATE TABLE word (
"rowid"                 integer PRIMARY KEY NOT NULL UNIQUE,
song_id                 integer,
words                   rtf,
slide_uids              text,
slide_layout_revisions  int64a,
slide_revisions         int64a
);
CREATE UNIQUE INDEX word_song_id ON word (song_id);
"#;

/// Writes the songs as a profile that EasyWorship's own Profile Transfer Tool
/// can import. Returns how many songs it holds.
///
/// Two things are left out on purpose. `SongKeys.db` is a search index that
/// EasyWorship can rebuild. The indexes on titles and authors depend on
/// EasyWorship's own sorting, and a wrong order would hide songs.
pub fn export(path: &Path, name: &str, songs: &[Song]) -> Result<usize> {
    ensure!(!songs.is_empty(), "there are no songs to export");
    // The name becomes a folder on Windows.
    let name: String =
        name.chars().map(|c| if c.is_alphanumeric() || " -_".contains(c) { c } else { ' ' }).collect();
    let name = Some(name.trim()).filter(|name| !name.is_empty()).unwrap_or("OpenShow");

    let mut library = Connection::open_in_memory()?;
    let mut lyrics = Connection::open_in_memory()?;
    library.create_collation("UTF8_U_CI", |a, b| a.to_lowercase().cmp(&b.to_lowercase()))?;
    library.execute_batch(SONGS)?;
    lyrics.execute_batch(WORDS)?;
    let uid = || format!("1-{}", uuid::Uuid::new_v4().to_string().to_uppercase());
    {
        let (library, lyrics) = (library.transaction()?, lyrics.transaction()?);
        for song in songs {
            let own = uid();
            let reference = if song.ccli.is_empty() { &song.number } else { &song.ccli };
            library.execute(
                "INSERT INTO song (song_item_uid, song_uid, title, author, copyright,
                 administrator, description, tags, reference_number, vendor_id, presentation_id)
                 VALUES (?1, ?1, ?2, ?3, ?4, '', '', ?5, ?6, 0, 0)",
                params![own, song.title, song.author, song.copyright, song.songbook, reference],
            )?;
            let (words, slides) = lyrics_rtf(song);
            let uids: Vec<String> = (0..slides).map(|_| uid()).collect();
            lyrics.execute(
                "INSERT INTO word (song_id, words, slide_uids) VALUES (?1, ?2, ?3)",
                params![library.last_insert_rowid(), words, uids.join(",")],
            )?;
        }
        library.commit()?;
        lyrics.commit()?;
    }
    let library = library.serialize("main")?.to_vec();
    let lyrics = lyrics.serialize("main")?.to_vec();

    let base = format!("profiles/{name}/{name} Data/v6.1/Databases/Data");
    let settings = format!(
        "[Profile]\r\nAppInstDataDir=C:\\Users\\Public\\Documents\\Softouch\\Easyworship\\{name}\\\r\n\
         Options=Default\r\n"
    );
    let version = "7.4.0.4\r\n6.5.1.0\r\n";
    let mut files = BTreeMap::new();
    files.insert(format!("profiles/{name}/{name}.ewp"), settings.into_bytes());
    files.insert(format!("{base}/Songs.db"), library);
    files.insert(format!("{base}/SongWords.db"), lyrics);
    files.insert(format!("{base}/version.dat"), version.as_bytes().to_vec());
    let size: usize = files.values().map(Vec::len).sum();
    let manifest = json!({
        "version": "1.0",
        "createdDate": jiff::Zoned::now().strftime("%Y-%m-%d %H:%M:%S").to_string(),
        "sourcePlatform": "Windows",
        "profiles": [{
            "profileName": name,
            // Counted from EasyWorship 2009, so 2 is version 7.
            "ewVersionIndex": 2,
            "ewVersionPretty": "EasyWorship 7",
            "hasResources": false,
            "dataSizeBytes": size,
        }],
    });
    files.insert("manifest.json".into(), serde_json::to_vec_pretty(&manifest)?);

    // Finished under another name first, so a full disk cannot leave a
    // damaged file where a good one was.
    let partial = path.with_extension("partial");
    let write = || -> Result<()> {
        let mut archive = ZipWriter::new(File::create(&partial)?);
        for (name, bytes) in &files {
            archive.start_file(name, SimpleFileOptions::default())?;
            archive.write_all(bytes)?;
        }
        archive.finish()?.sync_all()?;
        Ok(std::fs::rename(&partial, path)?)
    };
    if let Err(error) = write() {
        let _ = std::fs::remove_file(&partial);
        return Err(error.context(format!("cannot write {}", path.display())));
    }
    Ok(songs.len())
}

/// Lyrics as EasyWorship 7 writes them, and the number of slides.
fn lyrics_rtf(song: &Song) -> (String, usize) {
    let paragraph = |marks: &str, style: u32, text: &str| {
        format!(
            "{{\\pard{marks}\\qc\\qdef\\sdewparatemplatestyle{style}\\plain\
             \\sdewtemplatestyle{style}\\fs40{{\\*\\sdfsreal 20}}{{\\*\\sdfsdef 20}}\\sdfsauto {}\\par}}\r\n",
            rtf::escape(text)
        )
    };
    let mut out = "{\\rtf1\\ansi\\deff0\\sdeasyworship2\r\n{\\fonttbl{\\f0 Tahoma;}}\r\n\
                   {\\colortbl ;}\r\n"
        .to_owned();
    let mut previous = None;
    for (index, section) in song.sections.iter().enumerate() {
        if index > 0 {
            out.push_str(&paragraph("\\sdslidemarker", 101, ""));
        }
        if previous != Some(&section.label) && !section.label.is_empty() {
            out.push_str(&paragraph("\\sdparawysiwghidden", 102, &section.label));
        }
        previous = Some(&section.label);
        for line in &section.document.paragraphs {
            out.push_str(&paragraph("", 101, &line.text));
        }
    }
    out.push('}');
    (out, song.sections.len())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{db::songs::Section, text::model::Document};

    fn section(label: &str, text: &str) -> Section {
        Section { label: label.into(), document: Document::from_plain(text) }
    }

    fn temporary(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!("openshow-{}-{name}", std::process::id()))
    }

    #[test]
    fn exported_songs_come_back_unchanged() {
        let songs = [
            Song {
                title: "Kasih Setia".into(),
                author: "A. Penulis".into(),
                copyright: "Domain publik".into(),
                ccli: "1234567".into(),
                sections: vec![
                    section("Verse 1", "Kasih-Mu — setia\n{selamanya}"),
                    section("Verse 1", "slide kedua"),
                    section("Chorus", "Haleluya"),
                    section("Solo", "é"),
                ],
                ..Song::default()
            },
            Song {
                title: "Suci".into(),
                number: "KJ 2".into(),
                sections: vec![section("Verse 1", "satu")],
                ..Song::default()
            },
        ];
        let path = temporary("round-trip.ewprofile");
        assert_eq!(export(&path, "Gereja: Kami", &songs).unwrap(), 2);
        assert!(recognises(&path));
        let profile = open(&path).unwrap();
        std::fs::remove_file(&path).unwrap();
        assert!(profile.problems.is_empty() && profile.files.is_empty());
        for (song, back) in songs.iter().zip(&profile.songs) {
            assert_eq!((&song.title, &song.author), (&back.title, &back.author));
            assert_eq!((&song.copyright, &song.ccli), (&back.copyright, &back.ccli));
            assert_eq!(song.number, back.number);
            let sections: Vec<(String, String)> = song
                .sections
                .iter()
                .map(|section| (section.label.clone(), section.document.to_plain()))
                .collect();
            assert_eq!(sections, back.sections);
        }
    }

    #[test]
    fn older_lyrics_are_split_at_names_and_empty_lines() {
        let old = r"{\rtf1\ansi{\fonttbl{\f0 Arial;}}{\pard Verse 1\par a\par b\par\par c\par\par BRIDGE :\par d\par}}";
        let expected = [("Verse 1", "a\nb"), ("Verse 1", "c"), ("Bridge", "d")];
        let expected = expected.map(|(label, text)| (label.to_owned(), text.to_owned()));
        assert_eq!(sections(&[old.to_owned()]), expected);
        // Without names, every slide is a verse.
        let plain = r"{\rtf1 a\par\par b\par}".to_owned();
        let labels: Vec<String> = sections(&[plain]).into_iter().map(|(label, _)| label).collect();
        assert_eq!(labels, ["Verse 1", "Verse 2"]);
    }

    #[test]
    fn only_files_people_added_count_as_media() {
        assert!(is_resource("profiles/A/A Data/Resources/Images/salib.jpg"));
        assert!(is_resource("Resources\\PowerPoints\\warta.pptx"));
        assert!(is_resource("media/latar.mp4"));
        assert!(!is_resource("profiles/A/A Data/v6.1/Datacache/Thumbnails/Resources/x.jpg"));
        assert!(!is_resource("Resources/Images/catatan.txt"));
    }

    #[test]
    fn old_and_foreign_files_are_explained() {
        let path = temporary("old.ewprofile");
        let mut archive = ZipWriter::new(File::create(&path).unwrap());
        archive
            .start_file("profiles/A/A Data/Databases/Data/Songs.DB", SimpleFileOptions::default())
            .unwrap();
        archive.write_all(&[0; 200]).unwrap();
        archive.finish().unwrap();
        let error = open(&path).unwrap_err().to_string();
        std::fs::write(&path, b"PK\x03\x04 nothing").unwrap();
        let damaged = open(&path).unwrap_err().to_string();
        std::fs::remove_file(&path).unwrap();
        assert!(error.contains("2009"), "{error}");
        assert!(damaged.contains("damaged"), "{damaged}");
    }
}
