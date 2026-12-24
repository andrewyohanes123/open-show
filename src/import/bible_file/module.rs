//! Bible modules of the Android apps MyBible (`.SQLite3`) and MySword
//! (`.bbl.mybible`). Both are databases, with their own marks in the text.

use super::{BibleFile, tidy};
use crate::import::{ImportedVerse, easyworship};
use anyhow::{Context as _, Result, bail, ensure};
use rusqlite::{Connection, types::ValueRef};

/// How MyBible numbers the books of the canon. The numbers between them
/// belong to books outside of it, and Paul's letters come after James.
const MYBIBLE: [i64; 66] = [
    10, 20, 30, 40, 50, 60, 70, 80, 90, 100, 110, 120, 130, 140, 150, 160, 190, 220, 230, 240, 250,
    260, 290, 300, 310, 330, 340, 350, 360, 370, 380, 390, 400, 410, 420, 430, 440, 450, 460, 470,
    480, 490, 500, 510, 520, 530, 540, 550, 560, 570, 580, 590, 600, 610, 620, 630, 640, 650, 660,
    670, 680, 690, 700, 710, 720, 730,
];

const LOCKED: &str = "this module is locked, so only its own app can read it";

pub(super) fn read(bytes: Vec<u8>) -> Result<BibleFile> {
    let database = easyworship::database(bytes).context("this database is damaged")?;
    let has = |sql: &str| database.prepare(sql).is_ok();
    if has("SELECT book_number, chapter, verse, text FROM verses") {
        mybible(&database)
    } else if has("SELECT Book, Chapter, Verse, Scripture FROM Bible") {
        mysword(&database)
    } else {
        bail!("this database is not a MyBible or MySword Bible")
    }
}

fn mybible(database: &Connection) -> Result<BibleFile> {
    let info = |key: &str| -> String {
        let sql = "SELECT value FROM info WHERE name=?1";
        database.query_row(sql, [key], |row| row.get(0)).unwrap_or_default()
    };
    // The rights are somewhere in a page about the module.
    let about = info("detailed_info").replace("<br", "\n<br").replace("<p", "\n<p");
    let rights = about.lines().map(plain_html);
    let rights = rights.into_iter().find(|line| {
        line.contains('©') || line.to_lowercase().contains("copyright")
    });
    let book = |number| MYBIBLE.iter().position(|known| *known == number).map(|at| at as u8 + 1);
    let sql = "SELECT book_number, chapter, verse, text FROM verses";
    Ok(BibleFile {
        format: "MyBible",
        name: tidy(&plain_html(&info("description"))),
        language: info("language"),
        copyright: rights.unwrap_or_default(),
        verses: verses(database, sql, book, |text| {
            let hidden = |tag: &str| match tag {
                // Numbers of Greek and Hebrew words, notes and headings.
                "S" => Some("/S"),
                "m" => Some("/m"),
                "f" => Some("/f"),
                "h" => Some("/h"),
                "x" => Some("/x"),
                "sup" => Some("/sup"),
                _ => None,
            };
            plain(text, hidden, |tag| matches!(tag, "br" | "pb" | "p" | "t" | "/t"))
        })?,
        ..BibleFile::default()
    })
}

fn mysword(database: &Connection) -> Result<BibleFile> {
    // Which fields there are depends on who made the module.
    let detail = |field: &str| -> String {
        let read = |row: &rusqlite::Row| {
            Ok(match row.get_ref(0)? {
                ValueRef::Text(text) => String::from_utf8_lossy(text).into_owned(),
                ValueRef::Integer(number) => number.to_string(),
                _ => String::new(),
            })
        };
        let sql = format!("SELECT \"{field}\" FROM Details");
        let value = database.query_row(&sql, [], read).unwrap_or_default();
        // SQLite takes a quoted name it does not know for a piece of text.
        if value == field { String::new() } else { tidy(&plain_html(&value)) }
    };
    ensure!(matches!(detail("encryption").as_str(), "" | "0"), LOCKED);
    let first = |fields: &[&str]| {
        fields.iter().map(|field| detail(field)).find(|it| !it.is_empty()).unwrap_or_default()
    };
    let book = |number: i64| u8::try_from(number).ok().filter(|book| (1..=66).contains(book));
    let sql = "SELECT Book, Chapter, Verse, Scripture FROM Bible";
    let verses = verses(database, sql, book, |text| {
        let hidden = |tag: &str| match tag {
            _ if tag.starts_with("RF") => Some("Rf"),
            _ if tag.starts_with("TS") => Some("Ts"),
            // Original words and their sound, in Bibles between the lines.
            "X" => Some("x"),
            "H" => Some("h"),
            "G" => Some("g"),
            "sup" => Some("/sup"),
            _ => None,
        };
        plain(text, hidden, |tag| {
            matches!(tag, "br" | "p" | "CM" | "CI" | "E" | "T")
                || tag.starts_with("PF")
                || tag.starts_with("PI")
        })
    })?;
    // The PC program e-Sword has the same tables, but its text is RTF.
    let rtf = verses.iter().take(50).any(|verse| verse.text.contains("\\cf"));
    ensure!(!rtf, "e-Sword modules cannot be read");
    Ok(BibleFile {
        format: "MySword",
        name: first(&["Title", "Description"]),
        abbreviation: detail("Abbreviation"),
        language: detail("Language"),
        copyright: first(&["Copyright", "Publisher"]),
        verses,
        ..BibleFile::default()
    })
}

fn verses(
    database: &Connection,
    sql: &str,
    book: impl Fn(i64) -> Option<u8>,
    clean: impl Fn(&str) -> String,
) -> Result<Vec<ImportedVerse>> {
    let mut statement = database.prepare(sql)?;
    let mut rows = statement.query([])?;
    let mut verses = Vec::new();
    while let Some(row) = rows.next()? {
        // Damaged rows and introductions have no place.
        let (Ok(number), Ok(chapter), Ok(verse)) = (row.get(0), row.get(1), row.get(2)) else {
            continue;
        };
        let Some(book) = book(number) else { continue };
        let text = match row.get_ref(3)? {
            ValueRef::Text(text) => std::str::from_utf8(text).ok().context(LOCKED)?,
            ValueRef::Blob(_) => bail!(LOCKED),
            _ => continue,
        };
        verses.push(ImportedVerse { book, chapter, verse, text: clean(text) });
    }
    Ok(verses)
}

fn plain_html(text: &str) -> String {
    tidy(&plain(text, |_| None, |tag| matches!(tag, "br" | "p" | "/p" | "div" | "td" | "li")))
}

/// Text without its marks. `hidden` names the end of what is not to be read
/// at all, and `gap` the marks that keep words apart.
fn plain(
    mut text: &str,
    hidden: impl Fn(&str) -> Option<&'static str>,
    gap: impl Fn(&str) -> bool,
) -> String {
    let mut plain = String::with_capacity(text.len());
    let mut add = |part: &str, after_hidden: bool| {
        // "word [1], next" must not become "word , next".
        if after_hidden && part.starts_with([',', '.', ';', ':', '!', '?', ')']) {
            plain.truncate(plain.trim_end().len());
        }
        plain.push_str(part);
    };
    let mut after_hidden = false;
    while let Some(start) = text.find('<') {
        add(&text[..start], after_hidden);
        after_hidden &= start == 0;
        let Some(end) = text[start..].find('>').map(|end| start + end) else {
            text = &text[start..];
            break;
        };
        let tag = &text[start + 1..end];
        text = &text[end + 1..];
        let name = tag.trim_end_matches('/').split_whitespace().next().unwrap_or_default();
        if let Some(close) = hidden(name) {
            let close = format!("<{close}>");
            // Without an end it hides nothing.
            if let Some(at) = text.find(&close) {
                text = &text[at + close.len()..];
                after_hidden = true;
            }
        } else if gap(name) {
            add(" ", false);
        }
    }
    add(text, after_hidden);
    entities(&plain)
}

/// Resolves `&amp;` and the like; an ampersand on its own stays.
fn entities(text: &str) -> String {
    if !text.contains('&') {
        return text.to_owned();
    }
    let mut resolved = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find('&') {
        resolved.push_str(&rest[..start]);
        rest = &rest[start..];
        let end = rest.find(';').filter(|end| *end <= 8);
        let known = end.and_then(|end| {
            let name = &rest[1..end];
            let number = name.strip_prefix('#').and_then(|number| match number.strip_prefix('x') {
                Some(hex) => u32::from_str_radix(hex, 16).ok(),
                None => number.parse().ok(),
            });
            let text = match name {
                "nbsp" => Some(" ".to_owned()),
                "copy" => Some("©".to_owned()),
                "mdash" => Some("—".to_owned()),
                "ndash" => Some("–".to_owned()),
                _ => quick_xml::escape::resolve_predefined_entity(name).map(str::to_owned),
            };
            Some((text.or_else(|| char::from_u32(number?).map(String::from))?, end))
        });
        match known {
            Some((text, end)) => {
                resolved.push_str(&text);
                rest = &rest[end + 1..];
            }
            None => {
                resolved.push('&');
                rest = &rest[1..];
            }
        }
    }
    resolved + rest
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn marks_leave_only_the_verse() {
        let mybible = |text| {
            let hidden = |tag: &str| (tag == "f").then_some("/f");
            tidy(&plain(text, hidden, |tag| matches!(tag, "br" | "pb")))
        };
        assert_eq!(mybible("<pb/>In <i>the</i> beginning<f>[1]</f>, God"), "In the beginning, God");
        assert_eq!(mybible("light <f>[2]</f>. And<br/>so"), "light. And so");
        // Marks that never end, and what only looks like one.
        assert_eq!(mybible("one <f>two"), "one two");
        assert_eq!(mybible("1 < 2 &amp; 3 & 4 &#8212; &nbsp;5"), "1 < 2 & 3 & 4 — 5");
    }
}
