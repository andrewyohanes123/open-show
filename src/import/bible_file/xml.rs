//! Bibles in XML: Zefania, OSIS and OpenSong, and what they say about
//! themselves.

use super::{BibleFile, book_named, leading_number, tidy};
use crate::import::ImportedVerse;
use anyhow::{Context as _, Result};
use quick_xml::{
    Reader,
    events::{BytesRef, BytesStart, Event},
};

/// OSIS book names in canon order.
pub(super) const OSIS: [&str; 66] = [
    "Gen", "Exod", "Lev", "Num", "Deut", "Josh", "Judg", "Ruth", "1Sam", "2Sam", "1Kgs", "2Kgs",
    "1Chr", "2Chr", "Ezra", "Neh", "Esth", "Job", "Ps", "Prov", "Eccl", "Song", "Isa", "Jer",
    "Lam", "Ezek", "Dan", "Hos", "Joel", "Amos", "Obad", "Jonah", "Mic", "Nah", "Hab", "Zeph",
    "Hag", "Zech", "Mal", "Matt", "Mark", "Luke", "John", "Acts", "Rom", "1Cor", "2Cor", "Gal",
    "Eph", "Phil", "Col", "1Thess", "2Thess", "1Tim", "2Tim", "Titus", "Phlm", "Heb", "Jas",
    "1Pet", "2Pet", "1John", "2John", "3John", "Jude", "Rev",
];

fn attribute(tag: &BytesStart, key: &str) -> Option<String> {
    let value = tag.try_get_attribute(key).ok()??.value;
    Some(String::from_utf8_lossy(&value).into_owned())
}

fn resolved(entity: &BytesRef) -> Result<Option<String>> {
    if let Some(c) = entity.resolve_char_ref()? {
        return Ok(Some(c.into()));
    }
    Ok(quick_xml::escape::resolve_predefined_entity(&entity.decode()?).map(str::to_owned))
}

/// Walks an XML Bible. `locate` updates the position for each opening tag and
/// says whether a verse starts; `closes` recognises the end of one.
fn walk(
    xml: &str,
    skipped: &[&[u8]],
    mut locate: impl FnMut(&BytesStart) -> Option<(u8, u16, u16)>,
    closes: impl Fn(&Event) -> bool,
) -> Result<Vec<ImportedVerse>> {
    let mut reader = Reader::from_str(xml.trim_start_matches('\u{feff}'));
    let mut verses: Vec<ImportedVerse> = Vec::new();
    let mut inside = false;
    let mut skip_depth = 0usize;
    loop {
        let event = reader.read_event().context("invalid XML")?;
        let empty = matches!(event, Event::Empty(_));
        if closes(&event) {
            inside = false;
        }
        match &event {
            Event::Eof => break,
            Event::Start(tag) | Event::Empty(tag) => {
                let name = tag.local_name().as_ref().to_ascii_lowercase();
                if skip_depth > 0 || skipped.contains(&name.as_slice()) {
                    skip_depth += usize::from(!empty);
                } else if let Some((book, chapter, verse)) = locate(tag) {
                    verses.push(ImportedVerse { book, chapter, verse, text: String::new() });
                    inside = true;
                }
            }
            Event::End(_) => skip_depth = skip_depth.saturating_sub(1),
            Event::Text(text) if inside && skip_depth == 0 => {
                if let Some(verse) = verses.last_mut() {
                    verse.text.push_str(&text.decode()?);
                }
            }
            Event::GeneralRef(entity) if inside && skip_depth == 0 => {
                if let Some(verse) = verses.last_mut() {
                    verse.text.extend(resolved(entity)?);
                }
            }
            _ => {}
        }
    }
    for verse in &mut verses {
        verse.text = tidy(&verse.text);
    }
    verses.retain(|verse| !verse.text.is_empty());
    Ok(verses)
}

pub(super) fn zefania(xml: &str) -> Result<Vec<ImportedVerse>> {
    let (mut book, mut chapter) = (0u8, 0u16);
    walk(
        xml,
        &[b"note", b"xref", b"caption", b"information"],
        |tag| {
            let number = |key| attribute(tag, key).and_then(|value| leading_number(&value));
            match tag.local_name().as_ref().to_ascii_lowercase().as_slice() {
                b"biblebook" => book = number("bnumber").and_then(|n| n.try_into().ok()).unwrap_or(0),
                b"chapter" => chapter = number("cnumber").unwrap_or(0),
                b"vers" if (1..=66).contains(&book) => {
                    return number("vnumber").map(|verse| (book, chapter, verse));
                }
                _ => {}
            }
            None
        },
        |event| matches!(event, Event::End(tag) if tag.local_name().as_ref().eq_ignore_ascii_case(b"vers")),
    )
}

pub(super) fn osis(xml: &str) -> Result<Vec<ImportedVerse>> {
    walk(
        xml,
        &[b"note", b"title", b"header"],
        |tag| {
            if tag.local_name().as_ref() != b"verse" {
                return None;
            }
            // A verse is a container or a pair of sID/eID milestones.
            let id = attribute(tag, "osisID")?;
            let mut parts = id.split_whitespace().next()?.split('.');
            let name = parts.next()?;
            let book = OSIS.iter().position(|code| *code == name)? as u8 + 1;
            Some((book, parts.next()?.parse().ok()?, parts.next()?.parse().ok()?))
        },
        |event| match event {
            Event::End(tag) => tag.local_name().as_ref() == b"verse",
            Event::Empty(tag) => tag.local_name().as_ref() == b"verse" && attribute(tag, "eID").is_some(),
            _ => false,
        },
    )
}

/// OpenSong names its books, in whatever language the Bible is in.
pub(super) fn opensong(xml: &str) -> Result<(Vec<ImportedVerse>, Vec<String>)> {
    let (mut books, mut chapter) = (Vec::<String>::new(), 0u16);
    // Until the names are looked up, a verse has the place of its book.
    let mut verses = walk(
        xml,
        &[],
        |tag| {
            let name = || attribute(tag, "n").unwrap_or_default();
            match tag.local_name().as_ref() {
                b"b" => books.push(unescaped(&name())),
                b"c" => chapter = leading_number(&name()).unwrap_or(0),
                b"v" => {
                    let book = u8::try_from(books.len()).ok()?;
                    return Some((book, chapter, leading_number(&name())?));
                }
                _ => {}
            }
            None
        },
        |event| matches!(event, Event::End(tag) if tag.local_name().as_ref() == b"v"),
    )?;
    let named: Vec<Option<u8>> = books.iter().map(|name| book_named(name)).collect();
    // In another language only the order tells which book it is, as long as
    // the names that are known are where they belong.
    let in_order = named.len() == 66
        && named.iter().enumerate().all(|(at, book)| book.is_none_or(|b| usize::from(b) == at + 1));
    let place = |at: usize| if in_order { Some(at as u8 + 1) } else { named[at] };
    let unknown = (0..books.len()).filter(|at| place(*at).is_none());
    let unknown = unknown.map(|at| books[at].clone()).collect();
    verses.retain_mut(|verse| {
        let book = usize::from(verse.book).checked_sub(1).and_then(place);
        verse.book = book.unwrap_or(0);
        book.is_some()
    });
    Ok((verses, unknown))
}

fn unescaped(value: &str) -> String {
    quick_xml::escape::unescape(value).map_or_else(|_| value.to_owned(), |it| it.into_owned())
}

/// Title, abbreviation, language and rights, which stand before the text.
pub(super) fn describe(xml: &str, bible: &mut BibleFile) {
    let mut reader = Reader::from_str(xml.trim_start_matches('\u{feff}'));
    let mut words = String::new();
    let fill = |field: &mut String, value: &str| {
        if field.is_empty() {
            *field = tidy(value);
        }
    };
    while let Ok(event) = reader.read_event() {
        match event {
            Event::Start(tag) | Event::Empty(tag) => {
                words.clear();
                let value = |key| attribute(&tag, key).map(|it| unescaped(&it)).unwrap_or_default();
                match tag.local_name().as_ref().to_ascii_lowercase().as_slice() {
                    b"xmlbible" => fill(&mut bible.name, &value("biblename")),
                    b"osistext" => {
                        fill(&mut bible.abbreviation, &value("osisIDWork"));
                        fill(&mut bible.language, &value("xml:lang"));
                    }
                    // The text starts here.
                    b"biblebook" | b"book" | b"b" | b"div" | b"verse" => break,
                    _ => {}
                }
            }
            Event::Text(text) => words.push_str(&text.decode().unwrap_or_default()),
            Event::GeneralRef(entity) => {
                words.extend(resolved(&entity).ok().flatten());
            }
            Event::End(tag) => {
                match tag.local_name().as_ref().to_ascii_lowercase().as_slice() {
                    b"title" => fill(&mut bible.name, &words),
                    b"identifier" => {
                        let short = words.trim().trim_start_matches("Bible.");
                        if short.len() <= 10 && !short.contains([' ', '/', ':']) {
                            fill(&mut bible.abbreviation, short);
                        }
                    }
                    b"language" | b"languagecode" => fill(&mut bible.language, &words),
                    b"rights" => fill(&mut bible.copyright, &words),
                    b"header" | b"information" => break,
                    _ => {}
                }
                words.clear();
            }
            Event::Eof => break,
            _ => {}
        }
    }
}
