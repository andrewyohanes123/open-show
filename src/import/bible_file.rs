//! Opens Bible files in any supported format, plain or in a zip archive:
//! USFX, USFM, OSIS, Zefania and OpenSong, modules of MyBible and MySword,
//! and tables.

mod csv;
mod module;
mod usfm;
mod xml;

use super::{ImportedVerse, song_file, usfx};
use crate::db::bibles::{book_from_name, book_name};
use anyhow::{Context as _, Result, bail, ensure};
use std::{
    collections::{BTreeMap, BTreeSet},
    io::{Cursor, Read},
    path::{Path, PathBuf},
};

/// Far larger than any real Bible; stops a malicious archive filling memory.
const MAX_BYTES: u64 = 200 * 1024 * 1024;

const USFM: &str = "USFM";

/// Endings of Bible files. OpenSong has none.
const ENDINGS: [&str; 11] = [
    ".xml", ".usfm", ".sfm", ".usfx", ".osis", ".csv", ".tsv", ".sqlite3", ".bbl.mybible",
    ".mybible", ".zip",
];

/// Chapters in each book. Joel and Malachi have one more or less, depending
/// on the tradition.
const CHAPTERS: [u16; 66] = [
    50, 40, 27, 36, 34, 24, 21, 4, 31, 24, 22, 25, 29, 36, 10, 13, 10, 42, 150, 31, 12, 8, 66, 52,
    5, 48, 12, 14, 3, 9, 1, 4, 7, 3, 3, 3, 2, 14, 3, 28, 16, 24, 21, 28, 16, 16, 13, 6, 6, 4, 4, 5,
    3, 6, 4, 3, 1, 13, 5, 5, 3, 5, 1, 1, 1, 22,
];

/// A Bible as it was found, with whatever the file says about itself.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct BibleFile {
    pub format: &'static str,
    pub name: String,
    pub abbreviation: String,
    pub language: String,
    pub copyright: String,
    pub verses: Vec<ImportedVerse>,
    /// Books that are not among the 66, or have a name nobody knows.
    pub unknown: Vec<String>,
}

/// Reads the verses of a single Bible, such as a download.
pub fn parse(bytes: &[u8]) -> Result<Vec<ImportedVerse>> {
    let (mut bibles, problems) = collect(vec![("".into(), bytes.to_vec())]);
    match (bibles.len(), problems.into_iter().next()) {
        (0, Some(problem)) => Err(problem.1),
        _ => Ok(bibles.swap_remove(0).verses),
    }
}

/// Reads every Bible in the files, and says what could not be read. Several
/// files with one book each make up a single Bible.
pub fn read(paths: &[PathBuf]) -> (Vec<BibleFile>, Vec<String>) {
    let mut files = Vec::new();
    let mut problems = Vec::new();
    for path in paths {
        match load(path) {
            Ok(bytes) => files.push((path.clone(), bytes)),
            Err(error) => problems.push((path.clone(), error)),
        }
    }
    let (bibles, unreadable) = collect(files);
    problems.extend(unreadable);
    let problems = problems.into_iter().map(|(path, error)| {
        format!("{}: {error:#}", path.file_name().unwrap_or_default().to_string_lossy())
    });
    (bibles, problems.collect())
}

fn load(path: &Path) -> Result<Vec<u8>> {
    ensure!(std::fs::metadata(path)?.len() <= MAX_BYTES, "too large to be a Bible");
    Ok(std::fs::read(path)?)
}

type Problems = Vec<(PathBuf, anyhow::Error)>;

fn collect(files: Vec<(PathBuf, Vec<u8>)>) -> (Vec<BibleFile>, Problems) {
    let mut problems = Vec::new();
    // Each file with the one it came from, which is itself unless zipped.
    let mut parts: Vec<(PathBuf, String, Vec<u8>)> = Vec::new();
    for (path, bytes) in files {
        let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
        if !bytes.starts_with(b"PK\x03\x04") {
            parts.push((path, name, bytes));
            continue;
        }
        match unpack(&bytes) {
            Ok(files) => {
                parts.extend(files.into_iter().map(|(name, bytes)| (path.clone(), name, bytes)));
            }
            Err(error) => problems.push((path, error)),
        }
    }
    let books = parts.iter().find_map(|(_, name, bytes)| {
        let table = is_table(name).then(|| song_file::decode(bytes))?;
        csv::books(&table)
    });
    let mut found: Vec<(PathBuf, BibleFile)> = Vec::new();
    let mut failed: Vec<(PathBuf, String, anyhow::Error)> = Vec::new();
    for (path, name, bytes) in parts {
        let mut bible = match read_part(&name, bytes, books.as_ref()) {
            Ok(Some(bible)) => bible,
            Ok(None) => continue,
            Err(error) => {
                failed.push((path, name, error));
                continue;
            }
        };
        tidy_verses(&mut bible.verses);
        let own: BTreeSet<u8> = bible.verses.iter().map(|verse| verse.book).collect();
        let same = found.iter_mut().find(|(other, whole)| {
            whole.format == bible.format
                && (whole.format == USFM || *other == path)
                && !whole.verses.iter().any(|verse| own.contains(&verse.book))
        });
        match same {
            Some((_, whole)) => whole.add(bible),
            None => found.push((path, bible)),
        }
    }
    // Archives also hold notes about the Bible, which are no problem.
    for (path, _, error) in failed {
        let known = found.iter().any(|(other, _)| *other == path)
            || problems.iter().any(|(other, _)| *other == path);
        if !known {
            problems.push((path, error));
        }
    }
    let bibles = found.into_iter().map(|(path, mut bible)| {
        bible.complete(&path);
        bible
    });
    (bibles.collect(), problems)
}

/// The files in an archive that may be Bibles, in the order of their names,
/// which usually start with the number of the book.
fn unpack(bytes: &[u8]) -> Result<Vec<(String, Vec<u8>)>> {
    let mut archive = zip::ZipArchive::new(Cursor::new(bytes)).context("damaged zip archive")?;
    let mut names: Vec<String> = archive.file_names().map(str::to_owned).collect();
    names.sort();
    let mut files = Vec::new();
    let mut budget = MAX_BYTES;
    for name in names {
        let lower = name.to_lowercase();
        let file = lower.rsplit('/').next().unwrap_or_default();
        let known = ENDINGS.iter().any(|ending| file.ends_with(ending))
            || (!file.is_empty() && !file.contains('.'));
        if !known || lower.contains("__macosx") {
            continue;
        }
        let mut content = Vec::new();
        archive.by_name(&name)?.take(budget).read_to_end(&mut content)?;
        budget -= content.len() as u64;
        ensure!(budget > 0, "the archive is too large to be a Bible");
        files.push((name, content));
    }
    ensure!(!files.is_empty(), "no Bible in this archive");
    Ok(files)
}

fn is_table(name: &str) -> bool {
    let name = name.to_lowercase();
    [".csv", ".tsv", ".txt"].iter().any(|ending| name.ends_with(ending))
}

/// A Bible or a part of one; nothing if the file only lists the books.
fn read_part(name: &str, bytes: Vec<u8>, books: Option<&csv::Books>) -> Result<Option<BibleFile>> {
    if bytes.starts_with(b"SQLite format 3\0") {
        return module::read(bytes).and_then(BibleFile::checked).map(Some);
    }
    ensure!(
        !bytes.iter().take(4000).any(|byte| *byte == 0) || has_utf16_mark(&bytes),
        "not a Bible file, or a locked one"
    );
    let start = String::from_utf8_lossy(&bytes[..bytes.len().min(200)]).to_lowercase();
    if let Some((_, rest)) = start.split_once("encoding=") {
        let encoding: String =
            rest.chars().skip(1).take_while(|c| !matches!(c, '"' | '\'')).collect();
        let known = ["utf-8", "utf8", "utf-16", "us-ascii", "iso-8859-1", "windows-1252"];
        ensure!(known.contains(&encoding.as_str()), "saved in {encoding}; save it as UTF-8 first");
    }
    let text = song_file::decode(&bytes);
    let head: String = text.chars().take(4000).collect::<String>().to_lowercase();
    let mut bible = BibleFile::default();
    if head.contains("<usfx") {
        bible.format = "USFX";
        bible.verses = usfx::parse(&text)?;
    } else if head.contains("<xmlbible") {
        bible.format = "Zefania";
        bible.verses = xml::zefania(&text)?;
    } else if head.contains("<osis") {
        bible.format = "OSIS";
        bible.verses = xml::osis(&text)?;
    } else if head.contains("<bible") && head.contains("<b ") {
        bible.format = "OpenSong";
        (bible.verses, bible.unknown) = xml::opensong(&text)?;
    } else if head.contains("\\id ") {
        bible.format = USFM;
        bible.verses = usfm::read(&text);
    } else if is_table(name) {
        if books.is_some() && csv::books(&text).is_some() {
            return Ok(None);
        }
        bible.format = "CSV";
        (bible.verses, bible.unknown) = csv::read(&text, books.unwrap_or(&BTreeMap::new()))?;
    } else {
        bail!("not a Bible in a format that can be read");
    }
    if text.trim_start_matches('\u{feff}').trim_start().starts_with('<') {
        xml::describe(&text, &mut bible);
    }
    bible.checked().map(Some)
}

fn has_utf16_mark(bytes: &[u8]) -> bool {
    bytes.starts_with(&[0xff, 0xfe]) || bytes.starts_with(&[0xfe, 0xff])
}

/// Which book a name or number stands for, in English, Indonesian, or one of
/// the usual abbreviations.
fn book_named(name: &str) -> Option<u8> {
    let name = name.trim();
    if let Ok(number) = name.parse::<u8>() {
        return (1..=66).contains(&number).then_some(number);
    }
    let code = || xml::OSIS.iter().position(|code| code.eq_ignore_ascii_case(name));
    book_from_name(name).or_else(|| code().map(|at| at as u8 + 1))
}

/// The number at the start of "16", or of "16-17" for verses that are one.
fn leading_number(text: &str) -> Option<u16> {
    let text = text.trim();
    let end = text.find(|c: char| !c.is_ascii_digit()).unwrap_or(text.len());
    text[..end].parse().ok()
}

fn tidy(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Puts verses in order and joins those that came in pieces, such as 16a and
/// 16b. Numbers of zero belong to headings.
fn tidy_verses(verses: &mut Vec<ImportedVerse>) {
    for verse in verses.iter_mut() {
        verse.text = tidy(&verse.text);
    }
    verses.retain(|it| !it.text.is_empty() && it.chapter > 0 && it.verse > 0);
    verses.sort_by_key(|verse| (verse.book, verse.chapter, verse.verse));
    verses.dedup_by(|next, verse| {
        let same = (next.book, next.chapter, next.verse) == (verse.book, verse.chapter, verse.verse);
        if same && next.text != verse.text {
            verse.text = format!("{} {}", verse.text, next.text);
        }
        same
    });
}

/// `eng` for English and `ind` for Indonesian, however a file writes it. Those
/// are the languages with names for the books.
pub fn language_code(name: &str) -> String {
    let name = name.trim().to_lowercase();
    match name.split(['-', '_']).next().unwrap_or_default() {
        "ind" | "in" | "id" | "indonesia" | "indonesian" | "bahasa indonesia" => "ind".into(),
        "eng" | "en" | "english" | "inggris" => "eng".into(),
        _ => name,
    }
}

pub fn language_name(code: &str) -> &str {
    match code {
        "ind" => "Indonesian",
        "eng" => "English",
        other => other,
    }
}

/// Words that no other of the two languages has, counted in a sample.
fn guess_language(verses: &[ImportedVerse]) -> &'static str {
    let (mut indonesian, mut english) = (0, 0);
    for verse in verses.iter().step_by(verses.len() / 500 + 1) {
        for word in verse.text.split(|c: char| !c.is_alphabetic()) {
            match word {
                "yang" | "dan" | "itu" | "tidak" | "akan" | "kepada" => indonesian += 1,
                "the" | "and" | "of" | "that" | "not" | "to" => english += 1,
                _ => {}
            }
        }
    }
    match (indonesian, english) {
        _ if indonesian > 3 * english => "ind",
        _ if english > 3 * indonesian => "eng",
        _ => "",
    }
}

impl BibleFile {
    fn checked(self) -> Result<Self> {
        if self.verses.is_empty() && !self.unknown.is_empty() {
            bail!("its books have names that are not known: {}", self.unknown.join(", "));
        }
        ensure!(!self.verses.is_empty(), "no verses found in this file");
        Ok(self)
    }

    /// Adds more books of the same Bible.
    fn add(&mut self, other: Self) {
        self.verses.extend(other.verses);
        self.unknown.extend(other.unknown);
        for (own, other) in [
            (&mut self.name, other.name),
            (&mut self.abbreviation, other.abbreviation),
            (&mut self.language, other.language),
            (&mut self.copyright, other.copyright),
        ] {
            if own.is_empty() {
                *own = other;
            }
        }
        self.verses.sort_by_key(|verse| (verse.book, verse.chapter, verse.verse));
    }

    /// Fills in what the file does not say, as a start for the operator.
    fn complete(&mut self, path: &Path) {
        let file = path.file_name().unwrap_or_default().to_string_lossy();
        let ending = ENDINGS.iter().find(|ending| file.to_lowercase().ends_with(*ending));
        let stem = file.get(..file.len() - ending.map_or(0, |ending| ending.len()));
        let stem = stem.unwrap_or(&file).trim();
        // Files with one book each are named after the book.
        let folder = path.parent().and_then(Path::file_name).unwrap_or_default().to_string_lossy();
        let in_parts = self.format == USFM && ending.is_some_and(|ending| *ending != ".zip");
        let source = if in_parts && !folder.is_empty() { &*folder } else { stem };
        let named = !self.name.is_empty();
        if !named {
            self.name = tidy(&source.replace(['_', '-'], " "));
        }
        if self.abbreviation.is_empty() {
            let short = |text: &str| text.chars().count() <= 8 && !text.contains(' ');
            self.abbreviation = if short(source) && source.contains(char::is_alphabetic) {
                source.to_uppercase()
            } else {
                initials(&self.name)
            };
        }
        self.language = match language_code(&self.language) {
            code if code.is_empty() => guess_language(&self.verses).into(),
            code => code,
        };
    }

    pub fn books(&self) -> usize {
        self.verses.iter().map(|verse| verse.book).collect::<BTreeSet<_>>().len()
    }

    /// Books, chapters and verses that are missing. New translations leave
    /// out some verses on purpose, so this is no error.
    pub fn gaps(&self) -> Vec<String> {
        let mut chapters: BTreeMap<u8, BTreeMap<u16, Vec<u16>>> = BTreeMap::new();
        for verse in &self.verses {
            let book = chapters.entry(verse.book).or_default();
            book.entry(verse.chapter).or_default().push(verse.verse);
        }
        let name = |book: u8| book_name(book, &self.language);
        let has = |mut books: std::ops::RangeInclusive<u8>| books.any(|it| chapters.contains_key(&it));
        let (old, new) = (1..=39, 40..=66);
        let mut gaps = Vec::new();
        for (range, testament) in [(old, "the Old Testament"), (new, "the New Testament")] {
            if !has(range.clone()) {
                gaps.push(testament.to_owned());
                continue;
            }
            for book in range {
                let Some(found) = chapters.get(&book) else {
                    gaps.push(name(book).to_owned());
                    continue;
                };
                for chapter in 1..=CHAPTERS[usize::from(book) - 1] {
                    let Some(verses) = found.get(&chapter) else {
                        gaps.push(format!("{} {chapter}", name(book)));
                        continue;
                    };
                    let last = verses.last().copied().unwrap_or(0);
                    let missing = (1..last).filter(|number| verses.binary_search(number).is_err());
                    gaps.extend(missing.map(|it| format!("{} {chapter}:{it}", name(book))));
                }
            }
        }
        gaps
    }
}

/// "NLT" for "New Living Translation".
fn initials(name: &str) -> String {
    let small = ["of", "the", "and", "dan", "in", "a"];
    let words = name.split(|c: char| !c.is_alphanumeric()).filter(|word| !word.is_empty());
    let words = words.filter(|word| !small.contains(&word.to_lowercase().as_str()));
    let first = |word: &str| match word.parse::<u32>() {
        Ok(number) => number.to_string(),
        Err(_) => word.chars().take(1).flat_map(char::to_uppercase).collect(),
    };
    words.take(6).map(first).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use rusqlite::Connection;
    use std::io::Write;

    type Row<'a> = (u8, u16, u16, &'a str);

    const WANTED: [Row; 2] = [(43, 3, 16, "Alpha beta, gamma."), (43, 3, 17, "Delta & more")];

    fn rows(verses: &[ImportedVerse]) -> Vec<Row<'_>> {
        verses.iter().map(|v| (v.book, v.chapter, v.verse, v.text.as_str())).collect()
    }

    fn one(name: &str, bytes: &[u8]) -> BibleFile {
        let (mut bibles, problems) = collect(vec![(name.into(), bytes.to_vec())]);
        assert!(problems.is_empty(), "{problems:?}");
        assert_eq!(bibles.len(), 1);
        bibles.remove(0)
    }

    fn problem(name: &str, bytes: &[u8]) -> String {
        let (bibles, problems) = collect(vec![(name.into(), bytes.to_vec())]);
        assert!(bibles.is_empty());
        format!("{:#}", problems[0].1)
    }

    fn module(sql: &str) -> Vec<u8> {
        let mut database = Connection::open_in_memory().unwrap();
        database.execute_batch(sql).unwrap();
        database.serialize("main").unwrap().to_vec()
    }

    fn zipped(files: &[(&str, &[u8])]) -> Vec<u8> {
        let mut archive = zip::ZipWriter::new(Cursor::new(Vec::new()));
        for (name, content) in files {
            archive.start_file(*name, zip::write::SimpleFileOptions::default()).unwrap();
            archive.write_all(content).unwrap();
        }
        archive.finish().unwrap().into_inner()
    }

    const USFM_JOHN: &str = "\\id JHN Test\n\\h John\n\\c 3\n\\s1 A heading\n\\p\n\\v 16 Alpha \\w beta|strong=\"G1\"\\w*,\\f + \\ft a note\\f* gamma.\n\\v 17 Delta\n\\q1 & more\n";
    const ZEFANIA: &str = r#"<?xml version="1.0"?><XMLBIBLE biblename="Test Bible"><INFORMATION>
        <title>Terjemahan Uji</title><identifier>TU</identifier><language>IND</language>
        <rights>© Someone &amp; Co</rights></INFORMATION><BIBLEBOOK bnumber="43">
        <CHAPTER cnumber="3"><CAPTION>Heading</CAPTION>
        <VERS vnumber="16">Alpha beta,<NOTE>a note</NOTE> gamma.</VERS>
        <VERS vnumber="17">Delta &amp; more</VERS></CHAPTER></BIBLEBOOK></XMLBIBLE>"#;
    const OSIS_JOHN: &str = r#"<osis><osisText osisIDWork="TU" xml:lang="en"><header><work>
        <title>Test Version</title><rights>Public domain</rights></work></header>
        <div><title>Heading</title>
        <verse osisID="John.3.16">Alpha beta,<note>a note</note> gamma.</verse>
        <verse sID="a" osisID="John.3.17"/>Delta &amp; more<verse eID="a"/> stray
        </div></osisText></osis>"#;

    #[test]
    fn every_format_reads_the_same_verses() {
        let mybible = module(
            "CREATE TABLE info (name TEXT, value TEXT);
             INSERT INTO info VALUES ('description', 'Test Bible'), ('language', 'id'),
              ('detailed_info', '<b>About</b><br>© 1990 Someone<p>More</p>');
             CREATE TABLE verses (book_number NUMERIC, chapter NUMERIC, verse NUMERIC, text TEXT);
             INSERT INTO verses VALUES
              (500, 3, 16, '<pb/><h>Head</h>Alpha <J>beta<S>11</S></J><f>[1]</f>, <i>gamma</i>.'),
              (500, 3, 17, 'Delta &amp; more'), (170, 1, 1, 'Tobit'), (500, 0, 0, 'About John');",
        );
        let mysword = module(
            "CREATE TABLE Details (Title TEXT, Abbreviation TEXT, Language TEXT, Encryption INT);
             INSERT INTO Details VALUES ('Test Bible', 'TB3', 'ind', 0);
             CREATE TABLE Bible (Book INT, Chapter INT, Verse INT, Scripture TEXT);
             INSERT INTO Bible VALUES
              (43, 3, 16, '<TS1>Head<Ts>Alpha <FR>beta<WG11><Fr><RF q=a>note<Rf>, <FI>gamma<Fi>.<CM>'),
              (43, 3, 17, 'Delta &amp; more<RX45.5.8>'), (43, 3, 0, 'A title');",
        );
        let opensong = r#"<?xml version="1.0" encoding="UTF-8"?><bible><b n="Yohanes"><c n="3">
            <v n="16">Alpha beta, gamma.</v><v n="17">Delta &amp; more</v></c></b></bible>"#;
        let table = "Book,Chapter,Verse,Text\nJohn,3,16,\"Alpha beta, gamma.\"\nJohn,3,17,Delta & more\n";
        let files: [(&str, &str, &[u8]); 7] = [
            ("USFM", "43-JHN.usfm", USFM_JOHN.as_bytes()),
            ("Zefania", "tu.xml", ZEFANIA.as_bytes()),
            ("OSIS", "tu.xml", OSIS_JOHN.as_bytes()),
            ("OpenSong", "Alkitab", opensong.as_bytes()),
            ("CSV", "tu.csv", table.as_bytes()),
            ("MyBible", "TU.SQLite3", &mybible),
            ("MySword", "TU.bbl.mybible", &mysword),
        ];
        for (format, name, bytes) in files {
            let bible = one(name, bytes);
            assert_eq!((bible.format, rows(&bible.verses)), (format, WANTED.to_vec()), "{name}");
            // The same again from an archive, among other things.
            let archive = zipped(&[("notes.txt", b"hi"), ("meta.xml", b"<metadata/>"), (name, bytes)]);
            assert_eq!(rows(&one("all.zip", &archive).verses), WANTED, "{name} in a zip");
        }
    }

    #[test]
    fn files_say_what_they_are_called() {
        let about = |name: &str, bytes: &[u8]| {
            let it = one(name, bytes);
            [it.name, it.abbreviation, it.language, it.copyright]
        };
        let zefania = about("x.xml", ZEFANIA.as_bytes());
        assert_eq!(zefania, ["Test Bible", "TU", "ind", "© Someone & Co"]);
        let osis = about("x.xml", OSIS_JOHN.as_bytes());
        assert_eq!(osis, ["Test Version", "TU", "eng", "Public domain"]);
        // Otherwise the name of the file has to do, and the words themselves.
        let table = |text: &str| format!("43,3,16,{text}\n43,3,17,{text}\n");
        let plain = about("Alkitab_Baru.csv", table("dan itu yang akan").as_bytes());
        assert_eq!(plain, ["Alkitab Baru", "AB", "ind", ""]);
        let plain = about("/bibles/nlt.csv", table("the word of that").as_bytes());
        assert_eq!(plain, ["nlt", "NLT", "eng", ""]);
        assert_eq!(about("New Living Translation 1996.csv", table("x").as_bytes())[1], "NLT1996");
        // Books in single files are named after the folder they are in.
        assert_eq!(about("/bibles/web/43-JHN.usfm", USFM_JOHN.as_bytes())[0], "web");
    }

    #[test]
    fn single_books_make_up_one_bible() {
        let book = |code: &str| format!("\\id {code}\n\\c 1\n\\v 1 Text of {code}\n").into_bytes();
        let file = |name: &str, code: &str| (PathBuf::from(name), book(code));
        let (bibles, problems) = collect(vec![file("b/41.usfm", "MRK"), file("b/40.usfm", "MAT")]);
        assert!(problems.is_empty());
        assert_eq!(bibles.len(), 1);
        let text: Vec<_> = rows(&bibles[0].verses);
        assert_eq!(text, [(40, 1, 1, "Text of MAT"), (41, 1, 1, "Text of MRK")]);
        // The same book again belongs to another one, and so do other files.
        let zefania = |name: &str| (PathBuf::from(name), ZEFANIA.as_bytes().to_vec());
        let twice = vec![file("a.usfm", "MAT"), file("b.usfm", "MAT"), zefania("c.xml"), zefania("d.xml")];
        assert_eq!(collect(twice).0.len(), 4);
        // One bad file does not stop the others.
        let (bibles, problems) = collect(vec![zefania("c.xml"), ("no.xml".into(), b"<a/>".to_vec())]);
        assert_eq!((bibles.len(), problems.len()), (1, 1));
    }

    #[test]
    fn tables_come_in_many_shapes() {
        let read = |text: &str| rows(&one("t.csv", text.as_bytes()).verses).len();
        assert_eq!(read("id;b;c;v;t\r\n43003016;43;3;16;One; more\r\n43003017;43;3;17;\"Two\"\r\n"), 2);
        assert_eq!(read("KJV\tJohn\t3\t16\tOne\nKJV\tJohn\t3\t17\tTwo\n"), 2);
        let quoted = one("t.csv", b"43,3,16,\"He said, \"\"Go\"\"\nand went\"\n");
        assert_eq!(rows(&quoted.verses), [(43, 3, 16, "He said, \"Go\" and went")]);
        // Two files: the books have numbers of their own.
        let books = b"3,2,Yohanes,Yoh\n9,2,Roma,Rm\n".to_vec();
        let verses = b"3,3,16,One\n9,1,1,Two\n4,1,1,Lost\n".to_vec();
        let (bibles, problems) =
            collect(vec![("verses.csv".into(), verses), ("books.csv".into(), books)]);
        assert!(problems.is_empty());
        assert_eq!(rows(&bibles[0].verses), [(4, 1, 1, "Lost"), (43, 3, 16, "One"), (45, 1, 1, "Two")]);
        assert!(problem("t.csv", b"a,b\n1,2\n").contains("book, chapter, verse"));
    }

    #[test]
    fn books_are_known_by_name_or_by_their_order() {
        let named = |name: &str| book_named(name).unwrap_or(0);
        let known = ["I Samuel", "2 Raja-Raja", "Psalm", "Kisah Para Rasul", "1Cor", "REV", "66"];
        assert_eq!(known.map(named), [9, 12, 19, 44, 46, 66, 66]);
        assert_eq!(["Tobit", "Hiob", "67", "0", ""].map(named), [0; 5]);

        let bible = |names: &[String]| {
            let book = |name: &String| {
                format!(r#"<b n="{name}"><c n="1"><v n="1-2">Text</v></c></b>"#)
            };
            format!("<bible>{}</bible>", names.iter().map(book).collect::<String>())
        };
        let mut german: Vec<String> = (1..=66).map(|number| format!("Buch {number}")).collect();
        german[0] = "Genesis".into();
        let whole = one("a.xml", bible(&german).as_bytes());
        assert_eq!((whole.books(), whole.unknown.len()), (66, 0));
        // With a book too many the order means nothing.
        german.insert(17, "Tobit".into());
        let part = one("a.xml", bible(&german).as_bytes());
        assert_eq!((part.books(), part.unknown.len()), (1, 66));
        assert!(problem("a.xml", bible(&["Tobit".into()]).as_bytes()).contains("Tobit"));
    }

    #[test]
    fn pieces_of_a_verse_are_joined() {
        let usfm = "\\id JHN\n\\c 3\n\\v 17 Last\n\\v 16a First\n\\v 16b half\n";
        let bible = one("a.usfm", usfm.as_bytes());
        assert_eq!(rows(&bible.verses), [(43, 3, 16, "First half"), (43, 3, 17, "Last")]);
    }

    #[test]
    fn missing_parts_are_listed() {
        let verse = |book, chapter, verse| ImportedVerse { book, chapter, verse, text: "x".into() };
        let mut bible = BibleFile { language: "eng".into(), ..BibleFile::default() };
        for book in 40..=66 {
            for chapter in 1..=CHAPTERS[usize::from(book) - 1] {
                bible.verses.extend([verse(book, chapter, 1), verse(book, chapter, 2)]);
            }
        }
        assert_eq!(bible.gaps(), ["the Old Testament"]);
        bible.verses.retain(|it| it.book != 41 && (it.book, it.chapter) != (66, 22));
        bible.verses.retain(|it| (it.book, it.chapter, it.verse) != (43, 3, 1));
        assert_eq!(bible.gaps(), ["the Old Testament", "Mark", "John 3:1", "Revelation 22"]);
    }

    #[test]
    fn the_bible_that_comes_with_the_app_has_no_gaps() {
        let database = easyworship_copy(include_bytes!("../../assets/preset.db"));
        let mut statement = database
            .prepare("SELECT book, chapter, verse, text FROM verse ORDER BY book, chapter, verse")
            .unwrap();
        let verses = statement.query_map([], |row| {
            Ok(ImportedVerse {
                book: row.get(0)?,
                chapter: row.get(1)?,
                verse: row.get(2)?,
                text: row.get(3)?,
            })
        });
        let verses = verses.unwrap().collect::<Result<Vec<_>, _>>().unwrap();
        assert_eq!(guess_language(&verses), "eng");
        let bible = BibleFile { verses, ..BibleFile::default() };
        assert_eq!((bible.books(), bible.gaps()), (66, Vec::<String>::new()));
    }

    fn easyworship_copy(bytes: &[u8]) -> Connection {
        super::super::easyworship::database(bytes.to_vec()).unwrap()
    }

    #[test]
    fn unreadable_files_say_why() {
        assert!(problem("a.xml", b"just some text").contains("format"));
        assert!(problem("a.xml", b"<XMLBIBLE></XMLBIBLE>").contains("no verses"));
        assert!(problem("a.bbl", b"\x01\x00\x02 locked").contains("locked"));
        let russian = br#"<?xml version="1.0" encoding="windows-1251"?><XMLBIBLE>"#;
        assert!(problem("a.xml", russian).contains("windows-1251"));
        let details = "CREATE TABLE Bible (Book INT, Chapter INT, Verse INT, Scripture);
                       CREATE TABLE Details (Title TEXT, Encryption INT);";
        let locked = format!("{details} INSERT INTO Details VALUES ('T', 1);");
        assert!(problem("a.mybible", &module(&locked)).contains("locked"));
        let scrambled = format!("{details} INSERT INTO Bible VALUES (43, 3, 16, x'00ff');");
        assert!(problem("a.mybible", &module(&scrambled)).contains("locked"));
        assert!(problem("a.db", &module("CREATE TABLE song (id INT);")).contains("MyBible"));
        assert!(problem("a.zip", &zipped(&[("a.txt", b"hi")])).contains("no Bible"));
        assert!(parse(b"just some text").is_err());
    }
}
