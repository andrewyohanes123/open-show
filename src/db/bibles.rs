//! Bible storage, book names and reference parsing.

use super::{Database, fts_query};
use crate::import::ImportedVerse;
use anyhow::Result;
use rusqlite::{Row, params};

/// USFM code, English name, Indonesian name, extra abbreviations.
pub const BOOKS: [(&str, &str, &str, &str); 66] = [
    ("GEN", "Genesis", "Kejadian", "gn kej"),
    ("EXO", "Exodus", "Keluaran", "ex kel"),
    ("LEV", "Leviticus", "Imamat", "lv im"),
    ("NUM", "Numbers", "Bilangan", "nm bil"),
    ("DEU", "Deuteronomy", "Ulangan", "dt ul"),
    ("JOS", "Joshua", "Yosua", "yos"),
    ("JDG", "Judges", "Hakim-hakim", "jdg hak"),
    ("RUT", "Ruth", "Rut", "rt"),
    ("1SA", "1 Samuel", "1 Samuel", "1sm"),
    ("2SA", "2 Samuel", "2 Samuel", "2sm"),
    ("1KI", "1 Kings", "1 Raja-raja", "1kgs 1raj"),
    ("2KI", "2 Kings", "2 Raja-raja", "2kgs 2raj"),
    ("1CH", "1 Chronicles", "1 Tawarikh", "1taw"),
    ("2CH", "2 Chronicles", "2 Tawarikh", "2taw"),
    ("EZR", "Ezra", "Ezra", "ezr"),
    ("NEH", "Nehemiah", "Nehemia", "neh"),
    ("EST", "Esther", "Ester", "est"),
    ("JOB", "Job", "Ayub", "ayb"),
    ("PSA", "Psalms", "Mazmur", "ps mzm"),
    ("PRO", "Proverbs", "Amsal", "prv ams"),
    ("ECC", "Ecclesiastes", "Pengkhotbah", "qoh pkh"),
    ("SNG", "Song of Solomon", "Kidung Agung", "sng sos kid"),
    ("ISA", "Isaiah", "Yesaya", "yes"),
    ("JER", "Jeremiah", "Yeremia", "yer"),
    ("LAM", "Lamentations", "Ratapan", "rat"),
    ("EZK", "Ezekiel", "Yehezkiel", "ezk yeh"),
    ("DAN", "Daniel", "Daniel", "dn"),
    ("HOS", "Hosea", "Hosea", "hos"),
    ("JOL", "Joel", "Yoel", "jol yl"),
    ("AMO", "Amos", "Amos", "am"),
    ("OBA", "Obadiah", "Obaja", "ob"),
    ("JON", "Jonah", "Yunus", "yun"),
    ("MIC", "Micah", "Mikha", "mi"),
    ("NAM", "Nahum", "Nahum", "nam nah"),
    ("HAB", "Habakkuk", "Habakuk", "hab"),
    ("ZEP", "Zephaniah", "Zefanya", "zef"),
    ("HAG", "Haggai", "Hagai", "hag"),
    ("ZEC", "Zechariah", "Zakharia", "za"),
    ("MAL", "Malachi", "Maleakhi", "mal"),
    ("MAT", "Matthew", "Matius", "mt"),
    ("MRK", "Mark", "Markus", "mrk mk"),
    ("LUK", "Luke", "Lukas", "lk"),
    ("JHN", "John", "Yohanes", "jhn jn yoh"),
    ("ACT", "Acts", "Kisah Para Rasul", "kis"),
    ("ROM", "Romans", "Roma", "rm"),
    ("1CO", "1 Corinthians", "1 Korintus", "1kor"),
    ("2CO", "2 Corinthians", "2 Korintus", "2kor"),
    ("GAL", "Galatians", "Galatia", "gal"),
    ("EPH", "Ephesians", "Efesus", "ef"),
    ("PHP", "Philippians", "Filipi", "php flp"),
    ("COL", "Colossians", "Kolose", "kol"),
    ("1TH", "1 Thessalonians", "1 Tesalonika", "1tes"),
    ("2TH", "2 Thessalonians", "2 Tesalonika", "2tes"),
    ("1TI", "1 Timothy", "1 Timotius", "1tim"),
    ("2TI", "2 Timothy", "2 Timotius", "2tim"),
    ("TIT", "Titus", "Titus", "tit"),
    ("PHM", "Philemon", "Filemon", "phm flm"),
    ("HEB", "Hebrews", "Ibrani", "ibr"),
    ("JAS", "James", "Yakobus", "jas yak"),
    ("1PE", "1 Peter", "1 Petrus", "1ptr"),
    ("2PE", "2 Peter", "2 Petrus", "2ptr"),
    ("1JN", "1 John", "1 Yohanes", "1jn 1yoh"),
    ("2JN", "2 John", "2 Yohanes", "2jn 2yoh"),
    ("3JN", "3 John", "3 Yohanes", "3jn 3yoh"),
    ("JUD", "Jude", "Yudas", "yud"),
    ("REV", "Revelation", "Wahyu", "why"),
];

pub fn book_from_code(code: &str) -> Option<u8> {
    let index = BOOKS.iter().position(|(usfm, ..)| usfm.eq_ignore_ascii_case(code))?;
    Some(index as u8 + 1)
}

pub fn book_name(book: u8, language: &str) -> &'static str {
    let Some((_, english, indonesian, _)) = BOOKS.get(usize::from(book).wrapping_sub(1)) else {
        return "";
    };
    if language == "ind" { indonesian } else { english }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Reference {
    pub book: u8,
    pub chapter: u16,
    /// `None` means the whole chapter.
    pub verses: Option<(u16, u16)>,
}

/// Parses "john 3:16", "yoh 3.16-18", "1 kor 13" and similar.
pub fn parse_reference(input: &str) -> Option<Reference> {
    let input = input.trim().to_lowercase();
    // The book name may itself start with a digit, so look past it.
    let start = input.char_indices().skip(1).find(|(_, c)| c.is_ascii_digit())?.0;
    let name = squash(&input[..start]);
    let numbers: Vec<u16> = input[start..]
        .split(|c: char| !c.is_ascii_digit())
        .filter(|part| !part.is_empty())
        .map(|part| part.parse().ok())
        .collect::<Option<_>>()?;
    let book = find_book(&name)?;
    let chapter = *numbers.first()?;
    let verses = numbers.get(1).map(|&first| {
        let last = numbers.get(2).copied().unwrap_or(first);
        (first, last.max(first))
    });
    Some(Reference { book, chapter, verses })
}

fn squash(name: &str) -> String {
    name.chars().filter(|c| c.is_alphanumeric()).collect::<String>().to_lowercase()
}

fn find_book(name: &str) -> Option<u8> {
    // A bare number such as the "3" of "3:16" would otherwise match "3 John".
    if !name.contains(char::is_alphabetic) {
        return None;
    }
    let exact = BOOKS.iter().position(|(code, english, indonesian, short)| {
        squash(code) == name
            || squash(english) == name
            || squash(indonesian) == name
            || short.split(' ').any(|s| s == name)
    });
    let index = exact.or_else(|| {
        BOOKS.iter().position(|(_, english, indonesian, _)| {
            squash(english).starts_with(name) || squash(indonesian).starts_with(name)
        })
    })?;
    Some(index as u8 + 1)
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Bible {
    pub id: i64,
    pub abbreviation: String,
    pub name: String,
    pub language: String,
    pub license: String,
    pub attribution: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Verse {
    pub book: u8,
    pub chapter: u16,
    pub verse: u16,
    pub text: String,
}

fn verse(row: &Row) -> rusqlite::Result<Verse> {
    Ok(Verse { book: row.get(0)?, chapter: row.get(1)?, verse: row.get(2)?, text: row.get(3)? })
}

impl Database {
    /// Stores a Bible, replacing any earlier copy with the same abbreviation.
    pub fn save_bible(&mut self, bible: &Bible, verses: &[ImportedVerse]) -> Result<i64> {
        anyhow::ensure!(!verses.is_empty(), "the file contains no verses");
        let tx = self.conn.transaction()?;
        tx.execute(
            "DELETE FROM verse WHERE bible_id IN (SELECT id FROM bible WHERE abbreviation=?1)",
            [&bible.abbreviation],
        )?;
        tx.execute("DELETE FROM bible WHERE abbreviation=?1", [&bible.abbreviation])?;
        tx.execute(
            "INSERT INTO bible (abbreviation, name, language, license, attribution)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![
                bible.abbreviation, bible.name, bible.language, bible.license, bible.attribution
            ],
        )?;
        let id = tx.last_insert_rowid();
        {
            let mut insert = tx.prepare(
                "INSERT INTO verse (bible_id, book, chapter, verse, text) VALUES (?1, ?2, ?3, ?4, ?5)",
            )?;
            for v in verses {
                insert.execute(params![id, v.book, v.chapter, v.verse, v.text])?;
            }
        }
        tx.commit()?;
        Ok(id)
    }

    pub fn bibles(&self) -> Result<Vec<Bible>> {
        let mut statement = self.conn.prepare_cached(
            "SELECT id, abbreviation, name, language, license, attribution
             FROM bible ORDER BY abbreviation",
        )?;
        let rows = statement.query_map([], |row| {
            Ok(Bible {
                id: row.get(0)?,
                abbreviation: row.get(1)?,
                name: row.get(2)?,
                language: row.get(3)?,
                license: row.get(4)?,
                attribution: row.get(5)?,
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    pub fn passage(&self, bible: i64, reference: Reference) -> Result<Vec<Verse>> {
        let (first, last) = reference.verses.unwrap_or((1, u16::MAX));
        let mut statement = self.conn.prepare_cached(
            "SELECT book, chapter, verse, text FROM verse
             WHERE bible_id=?1 AND book=?2 AND chapter=?3 AND verse BETWEEN ?4 AND ?5
             ORDER BY verse",
        )?;
        let rows = statement
            .query_map(params![bible, reference.book, reference.chapter, first, last], verse)?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    pub fn search_verses(&self, bible: i64, query: &str, limit: u32) -> Result<Vec<Verse>> {
        let Some(fts) = fts_query(query) else { return Ok(Vec::new()) };
        let mut statement = self.conn.prepare_cached(
            "SELECT v.book, v.chapter, v.verse, v.text FROM verse_fts f
             JOIN verse v ON v.id = f.rowid
             WHERE verse_fts MATCH ?1 AND v.bible_id=?2
             ORDER BY v.book, v.chapter, v.verse LIMIT ?3",
        )?;
        let rows = statement.query_map(params![fts, bible, limit], verse)?;
        Ok(rows.collect::<Result<_, _>>()?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_english_and_indonesian_references() {
        let john = |verses| Some(Reference { book: 43, chapter: 3, verses });
        assert_eq!(parse_reference("John 3:16"), john(Some((16, 16))));
        assert_eq!(parse_reference("yoh 3:16-18"), john(Some((16, 18))));
        assert_eq!(parse_reference("Yohanes 3"), john(None));
        let first_john = parse_reference("1 Yohanes 4:8").unwrap();
        assert_eq!((first_john.book, first_john.chapter), (62, 4));
        assert_eq!(parse_reference("1kor 13").unwrap().book, 46);
        assert_eq!(parse_reference("Kis 2:1").unwrap().book, 44);
        assert_eq!(parse_reference("mzm 23").unwrap().book, 19);
        assert_eq!(parse_reference("grace"), None);
        assert_eq!(parse_reference("3:16"), None);
    }

    #[test]
    fn replacing_a_bible_keeps_search_consistent() {
        let mut db = Database::in_memory().unwrap();
        let bible = Bible { abbreviation: "TST".into(), language: "eng".into(), ..Bible::default() };
        let make = |text: &str| {
            vec![ImportedVerse { book: 43, chapter: 3, verse: 16, text: text.into() }]
        };
        db.save_bible(&bible, &make("old wording")).unwrap();
        let id = db.save_bible(&bible, &make("new wording")).unwrap();
        assert_eq!(db.bibles().unwrap().len(), 1);
        assert!(db.search_verses(id, "old", 10).unwrap().is_empty());
        assert_eq!(db.search_verses(id, "new", 10).unwrap().len(), 1);
        assert_eq!(db.passage(id, parse_reference("yoh 3").unwrap()).unwrap().len(), 1);
    }
}
