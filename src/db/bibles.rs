//! Bible storage, book names and reference parsing.

use super::{Database, fts_query};
use crate::import::ImportedVerse;
use anyhow::Result;
use rusqlite::{OptionalExtension as _, Row, params};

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
    let numbers = numbers_in(&input[start..])?;
    let book = find_book(&name)?;
    Some(Reference { book, chapter: *numbers.first()?, verses: range(&numbers[1..]) })
}

fn numbers_in(text: &str) -> Option<Vec<u16>> {
    let parts = text.split(|c: char| !c.is_ascii_digit()).filter(|part| !part.is_empty());
    parts.map(|part| part.parse().ok()).collect()
}

/// The verses from the first number to the second, if there is one.
fn range(numbers: &[u16]) -> Option<(u16, u16)> {
    let first = *numbers.first()?;
    Some((first, numbers.get(1).map_or(first, |last| first.max(*last))))
}

/// What was typed as one passage or several, in that order.
#[derive(Debug, Default, PartialEq)]
pub struct Passages {
    pub known: Vec<Reference>,
    /// The first part that names no passage. Nothing after it was read.
    pub unknown: Option<String>,
}

/// Parses "yoh 3:16,18; 1 kor 13:4-7" and similar. A part without a book goes
/// on in the one before: with a chapter after a semicolon, or a verse of the
/// same chapter after a comma.
pub fn parse_passages(input: &str) -> Passages {
    let mut passages = Passages::default();
    for piece in input.split(';') {
        for (index, part) in piece.split(',').map(str::trim).enumerate() {
            if part.is_empty() {
                continue;
            }
            if !part.contains(char::is_alphabetic)
                && let Some(last) = passages.known.last().copied()
                && let Some(numbers) = numbers_in(part).filter(|numbers| !numbers.is_empty())
            {
                if index == 0 || part.contains([':', '.']) {
                    let (chapter, verses) = (numbers[0], range(&numbers[1..]));
                    passages.known.push(Reference { chapter, verses, ..last });
                    continue;
                }
                // The comma of "yoh 3,16" stands for a colon.
                if last.verses.is_none() {
                    passages.known.pop();
                }
                passages.known.push(Reference { verses: range(&numbers), ..last });
                continue;
            }
            match parse_reference(part) {
                Some(reference) => passages.known.push(reference),
                None => {
                    passages.unknown = Some(part.to_owned());
                    return passages;
                }
            }
        }
    }
    passages
}

/// The passages that single verses make up, with neighbours joined.
pub fn passages_of<'a>(verses: impl IntoIterator<Item = &'a Verse>) -> Vec<Reference> {
    let mut passages: Vec<Reference> = Vec::new();
    for &Verse { book, chapter, verse, .. } in verses {
        if let Some(Reference { verses: Some((_, end)), .. }) = passages
            .last_mut()
            .filter(|last| (last.book, last.chapter) == (book, chapter))
            && *end + 1 == verse
        {
            *end = verse;
        } else {
            passages.push(Reference { book, chapter, verses: Some((verse, verse)) });
        }
    }
    passages
}

/// "John 3:16,18; 4:2; 1 Corinthians 13:4-7".
pub fn title_of(passages: &[Reference], language: &str) -> String {
    let mut title = String::new();
    let mut before: Option<&Reference> = None;
    for passage in passages {
        let Reference { book, chapter, verses } = passage;
        let verses = verses.map(|(first, last)| match first == last {
            true => first.to_string(),
            false => format!("{first}-{last}"),
        });
        let same_book = before.is_some_and(|before| before.book == *book);
        let same_chapter = same_book && before.is_some_and(|before| before.chapter == *chapter);
        if let (true, Some(verses)) = (same_chapter, &verses) {
            title += &format!(",{verses}");
        } else {
            title += if before.is_some() { "; " } else { "" };
            if !same_book {
                title += &format!("{} ", book_name(*book, language));
            }
            title += &chapter.to_string();
            title += &verses.map(|verses| format!(":{verses}")).unwrap_or_default();
        }
        before = Some(passage);
    }
    title
}

/// The book a file calls by this name. Stricter than what the operator may
/// type: a name in some other language must not turn into the wrong book.
pub fn book_from_name(name: &str) -> Option<u8> {
    let name = name.trim();
    // "I Samuel" and "1st Samuel" are "1 Samuel".
    let (first, rest) = name.split_once([' ', '.']).unwrap_or(("", name));
    let number = match first.to_lowercase().as_str() {
        "i" | "1st" | "first" => "1",
        "ii" | "2nd" | "second" => "2",
        "iii" | "3rd" | "third" => "3",
        _ => first,
    };
    let name = squash(&format!("{number}{rest}"));
    let name = match name.as_str() {
        "psalm" => "psalms",
        "songofsongs" | "canticles" => "songofsolomon",
        "actsoftheapostles" => "acts",
        "revelationofjohn" | "apocalypse" => "revelation",
        "wahyuyohanes" | "wahyukepadayohanes" => "wahyu",
        name => name,
    };
    exact_book(name)
}

fn exact_book(name: &str) -> Option<u8> {
    let index = BOOKS.iter().position(|(code, english, indonesian, short)| {
        squash(code) == name
            || squash(english) == name
            || squash(indonesian) == name
            || short.split(' ').any(|s| s == name)
    })?;
    Some(index as u8 + 1)
}

fn squash(name: &str) -> String {
    name.chars().filter(|c| c.is_alphanumeric()).collect::<String>().to_lowercase()
}

fn find_book(name: &str) -> Option<u8> {
    // A bare number such as the "3" of "3:16" would otherwise match "3 John".
    if !name.contains(char::is_alphabetic) {
        return None;
    }
    exact_book(name).or_else(|| {
        let index = BOOKS.iter().position(|(_, english, indonesian, _)| {
            squash(english).starts_with(name) || squash(indonesian).starts_with(name)
        })?;
        Some(index as u8 + 1)
    })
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

impl Bible {
    /// Whether this is the one that comes with the app.
    pub fn is_bundled(&self) -> bool {
        self.abbreviation == "KJV" && self.license == "Public domain"
    }
}

/// "TB", or "TB 2" and so on if that is taken.
pub fn free_abbreviation<'a>(wanted: &str, taken: impl Iterator<Item = &'a str>) -> String {
    let taken: Vec<String> = taken.map(str::to_lowercase).collect();
    let numbered = (2..).map(|number| format!("{wanted} {number}"));
    let mut names = std::iter::once(wanted.to_owned()).chain(numbered);
    names.find(|name| !taken.contains(&name.to_lowercase())).expect("numbers never run out")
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
        // The old copy goes last: the search index takes much longer to add
        // verses right after removing others.
        let old: Option<i64> = tx
            .query_row(
                "SELECT id FROM bible WHERE abbreviation=?1 COLLATE NOCASE",
                [&bible.abbreviation],
                |row| row.get(0),
            )
            .optional()?;
        tx.execute("UPDATE bible SET abbreviation='replaced ' || id WHERE id=?1", [old])?;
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
        tx.execute("DELETE FROM verse WHERE bible_id=?1", [old])?;
        tx.execute("DELETE FROM bible WHERE id=?1", [old])?;
        tx.commit()?;
        Ok(id)
    }

    /// Changes what a Bible is called, not its text.
    pub fn rename_bible(&self, bible: &Bible) -> Result<()> {
        let taken: i64 = self.conn.query_row(
            "SELECT count(*) FROM bible WHERE abbreviation=?1 COLLATE NOCASE AND id<>?2",
            params![bible.abbreviation, bible.id],
            |row| row.get(0),
        )?;
        anyhow::ensure!(taken == 0, "another Bible is called {} already", bible.abbreviation);
        self.conn.execute(
            "UPDATE bible SET abbreviation=?2, name=?3, language=?4, license=?5, attribution=?6
             WHERE id=?1",
            params![
                bible.id,
                bible.abbreviation,
                bible.name,
                bible.language,
                bible.license,
                bible.attribution
            ],
        )?;
        Ok(())
    }

    pub fn delete_bible(&mut self, id: i64) -> Result<()> {
        let tx = self.conn.transaction()?;
        tx.execute("DELETE FROM verse WHERE bible_id=?1", [id])?;
        tx.execute("DELETE FROM bible WHERE id=?1", [id])?;
        Ok(tx.commit()?)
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

    fn titled(input: &str) -> String {
        let Passages { known, unknown } = parse_passages(input);
        assert_eq!(unknown, None, "{input}");
        title_of(&known, "eng")
    }

    #[test]
    fn several_passages_are_typed_in_one_line() {
        assert_eq!(titled("yoh 3:16"), "John 3:16");
        assert_eq!(
            titled("yoh 3:16; 1 kor 13:4-7; mzm 23:1"),
            "John 3:16; 1 Corinthians 13:4-7; Psalms 23:1"
        );
        assert_eq!(titled("yoh 3:16,18-20, 30"), "John 3:16,18-20,30");
        assert_eq!(titled("yoh 3:16; 4:2; 5"), "John 3:16; 4:2; 5");
        assert_eq!(titled("yoh 3:16, 4:2, mat 5:3"), "John 3:16; 4:2; Matthew 5:3");
        assert_eq!(titled("mzm 23; mzm 24;"), "Psalms 23; 24");
        // As it was before there could be several.
        assert_eq!(titled("yoh 3,16"), "John 3:16");
        assert_eq!(titled("yoh 3,16-18"), "John 3:16-18");
    }

    #[test]
    fn a_passage_nobody_knows_is_named() {
        let typed = parse_passages("yoh 3:16; xyz 4; mzm 23");
        assert_eq!((typed.known.len(), typed.unknown.as_deref()), (1, Some("xyz 4")));
        // These are words to search for.
        for words in ["grace", "faith, hope", "love; yoh 3:16", "3:16", ""] {
            assert!(parse_passages(words).known.is_empty(), "{words}");
        }
    }

    #[test]
    fn neighbouring_verses_make_one_passage() {
        let verse = |chapter, verse| Verse { book: 43, chapter, verse, text: String::new() };
        let picked = [verse(3, 16), verse(3, 17), verse(3, 18), verse(3, 1), verse(4, 2)];
        assert_eq!(title_of(&passages_of(&picked), "ind"), "Yohanes 3:16-18,1; 4:2");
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

    #[test]
    fn a_second_copy_gets_a_name_of_its_own() {
        let free = |taken: &[&str]| free_abbreviation("TB", taken.iter().copied());
        assert_eq!(free(&["TB2", "KJV"]), "TB");
        assert_eq!(free(&["tb", "TB 2"]), "TB 3");
    }

    #[test]
    fn a_bible_can_be_saved_beside_an_open_library() {
        let path = std::env::temp_dir().join(format!("openshow-beside-{}.db", std::process::id()));
        let database = Database::open(&path).unwrap();
        assert_eq!(database.path().as_deref(), Some(path.as_path()));
        assert_eq!(Database::in_memory().unwrap().path(), None);
        let bible = Bible { abbreviation: "AAA".into(), ..Bible::default() };
        let verse = ImportedVerse { book: 1, chapter: 1, verse: 1, text: "words".into() };
        Database::open_beside(&path).unwrap().save_bible(&bible, &[verse]).unwrap();
        // The first connection sees it at once.
        let id = database.bibles().unwrap()[0].id;
        assert_eq!(database.search_verses(id, "words", 9).unwrap().len(), 1);
        // While it is being written, the usage report does not wait.
        let writer = Database::open_beside(&path).unwrap();
        writer.conn.execute_batch("BEGIN IMMEDIATE").unwrap();
        assert!(!database.log_usage(None, "Song", "").unwrap());
        writer.conn.execute_batch("ROLLBACK").unwrap();
        assert!(database.log_usage(None, "Song", "").unwrap());
        drop((database, writer));
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn bibles_can_be_renamed_and_removed() {
        let mut db = Database::in_memory().unwrap();
        let verse = |text: &str| {
            vec![ImportedVerse { book: 43, chapter: 3, verse: 16, text: text.into() }]
        };
        for name in ["AAA", "BBB"] {
            let bible = Bible { abbreviation: name.into(), ..Bible::default() };
            db.save_bible(&bible, &verse("same words")).unwrap();
        }
        let mut first = db.bibles().unwrap().remove(0);
        first.abbreviation = "bbb".into();
        assert!(db.rename_bible(&first).unwrap_err().to_string().contains("bbb"));
        (first.abbreviation, first.name) = ("CCC".into(), "New name".into());
        db.rename_bible(&first).unwrap();
        // The words stay with it, and the other one keeps its own.
        assert_eq!(db.search_verses(first.id, "words", 9).unwrap().len(), 1);
        db.delete_bible(first.id).unwrap();
        let left = db.bibles().unwrap();
        assert_eq!((left.len(), left[0].abbreviation.as_str()), (1, "BBB"));
        assert!(db.search_verses(first.id, "words", 9).unwrap().is_empty());
        assert_eq!(db.search_verses(left[0].id, "words", 9).unwrap().len(), 1);
        // Replacing does not mind how the letters are written.
        let bible = Bible { abbreviation: "bbb".into(), ..Bible::default() };
        db.save_bible(&bible, &verse("other")).unwrap();
        assert_eq!(db.bibles().unwrap().len(), 1);
    }
}
