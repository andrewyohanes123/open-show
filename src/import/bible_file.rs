//! Opens a Bible file in any supported format: USFX, USFM, OSIS or Zefania
//! XML, either plain or inside a zip archive.

use super::{ImportedVerse, usfx};
use crate::db::bibles::book_from_code;
use anyhow::{Context as _, Result, bail, ensure};
use quick_xml::{Reader, events::{BytesStart, Event}};
use std::io::{Cursor, Read};

/// Far larger than any real Bible; stops a malicious archive filling memory.
const MAX_BYTES: u64 = 200 * 1024 * 1024;

/// OSIS book names in canon order.
const OSIS: [&str; 66] = [
    "Gen", "Exod", "Lev", "Num", "Deut", "Josh", "Judg", "Ruth", "1Sam", "2Sam", "1Kgs", "2Kgs",
    "1Chr", "2Chr", "Ezra", "Neh", "Esth", "Job", "Ps", "Prov", "Eccl", "Song", "Isa", "Jer",
    "Lam", "Ezek", "Dan", "Hos", "Joel", "Amos", "Obad", "Jonah", "Mic", "Nah", "Hab", "Zeph",
    "Hag", "Zech", "Mal", "Matt", "Mark", "Luke", "John", "Acts", "Rom", "1Cor", "2Cor", "Gal",
    "Eph", "Phil", "Col", "1Thess", "2Thess", "1Tim", "2Tim", "Titus", "Phlm", "Heb", "Jas",
    "1Pet", "2Pet", "1John", "2John", "3John", "Jude", "Rev",
];

pub fn parse(bytes: &[u8]) -> Result<Vec<ImportedVerse>> {
    let verses = if bytes.starts_with(b"PK") { parse_zip(bytes)? } else { parse_text(bytes)? };
    ensure!(!verses.is_empty(), "no verses found in this file");
    Ok(verses)
}

fn parse_text(bytes: &[u8]) -> Result<Vec<ImportedVerse>> {
    let text = std::str::from_utf8(bytes).context("the file is not UTF-8 text")?;
    let head: String = text.chars().take(4000).collect::<String>().to_lowercase();
    if head.contains("<usfx") {
        usfx::parse(text)
    } else if head.contains("<xmlbible") {
        zefania(text)
    } else if head.contains("<osis") {
        osis(text)
    } else if head.contains("\\id ") {
        Ok(usfm(text))
    } else {
        bail!("this is not a USFX, USFM, OSIS or Zefania Bible")
    }
}

fn parse_zip(bytes: &[u8]) -> Result<Vec<ImportedVerse>> {
    let mut archive = zip::ZipArchive::new(Cursor::new(bytes)).context("invalid zip archive")?;
    let mut names: Vec<String> = archive.file_names().map(str::to_owned).collect();
    names.sort();
    let mut verses = Vec::new();
    let mut budget = MAX_BYTES;
    for name in names {
        let lower = name.to_lowercase();
        if ![".xml", ".usfm", ".sfm"].iter().any(|ext| lower.ends_with(ext)) {
            continue;
        }
        let mut content = Vec::new();
        archive.by_name(&name)?.take(budget).read_to_end(&mut content)?;
        budget -= content.len() as u64;
        ensure!(budget > 0, "the archive is too large to be a Bible");
        // Archives also carry metadata files, which are not Bibles.
        if let Ok(mut found) = parse_text(&content) {
            verses.append(&mut found);
        }
    }
    Ok(verses)
}

fn attribute(tag: &BytesStart, key: &str) -> Option<String> {
    let value = tag.try_get_attribute(key).ok()??.value;
    Some(String::from_utf8_lossy(&value).into_owned())
}

fn tidy(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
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
                    let name = entity.decode()?;
                    if let Some(c) = entity.resolve_char_ref()? {
                        verse.text.push(c);
                    } else if let Some(text) = quick_xml::escape::resolve_predefined_entity(&name) {
                        verse.text.push_str(text);
                    }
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

fn zefania(xml: &str) -> Result<Vec<ImportedVerse>> {
    let (mut book, mut chapter) = (0u8, 0u16);
    walk(
        xml,
        &[b"note", b"xref", b"caption", b"information"],
        |tag| {
            let number = |key| attribute(tag, key).and_then(|v| v.trim().parse::<u16>().ok());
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

fn osis(xml: &str) -> Result<Vec<ImportedVerse>> {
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

fn usfm(text: &str) -> Vec<ImportedVerse> {
    let mut verses: Vec<ImportedVerse> = Vec::new();
    let (mut book, mut chapter) = (None, 0u16);
    // Collects text only while inside a verse and outside notes and headings.
    let mut inside = false;
    let mut note: Option<String> = None;
    let mut pieces = text.split('\\');
    pieces.next();
    for piece in pieces {
        let end = piece
            .find(|c: char| c.is_whitespace() || c == '*')
            .unwrap_or(piece.len());
        let closing = piece[end..].starts_with('*');
        let marker = piece[..end].trim_start_matches('+');
        let rest = piece[end..].trim_start_matches('*');
        if let Some(open) = &note {
            if closing && marker == open {
                note = None;
                if let Some(verse) = verses.last_mut().filter(|_| inside) {
                    verse.text.push_str(rest);
                }
            }
            continue;
        }
        let number = || {
            let digits: String =
                rest.trim_start().chars().take_while(char::is_ascii_digit).collect();
            digits.parse::<u16>().ok()
        };
        match marker {
            "id" => {
                book = rest.split_whitespace().next().and_then(book_from_code);
                inside = false;
            }
            "c" => {
                chapter = number().unwrap_or(0);
                inside = false;
            }
            "v" => {
                inside = false;
                if let (Some(book), Some(verse)) = (book, number()) {
                    let text = rest.trim_start().split_once(char::is_whitespace);
                    let text = text.map_or("", |(_, text)| text).to_owned();
                    verses.push(ImportedVerse { book, chapter, verse, text });
                    inside = true;
                }
            }
            "f" | "x" | "fe" if !closing => note = Some(marker.to_owned()),
            _ => {
                let heading = ["s", "ms", "mt", "r", "d", "h", "toc", "cl", "sp", "rem"]
                    .contains(&marker.trim_end_matches(|c: char| c.is_ascii_digit()));
                if let Some(verse) = verses.last_mut().filter(|_| inside && !heading) {
                    // Word attributes follow a bar: `\w grace|strong="G5485"\w*`.
                    let shown = if closing { rest } else { rest.split('|').next().unwrap_or(rest) };
                    let gap = if closing || shown.starts_with(char::is_whitespace) { "" } else { " " };
                    verse.text.push_str(gap);
                    // The space after an opening marker is syntax, not text.
                    let inline = piece.len() > end && !closing && !rest.starts_with('\n');
                    verse.text.push_str(if inline { rest_after_marker(shown) } else { shown });
                }
            }
        }
    }
    for verse in &mut verses {
        verse.text = tidy(&verse.text);
    }
    verses.retain(|verse| !verse.text.is_empty());
    verses
}

fn rest_after_marker(text: &str) -> &str {
    text.strip_prefix(' ').unwrap_or(text)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn check(verses: &[ImportedVerse]) {
        let found: Vec<_> =
            verses.iter().map(|v| (v.book, v.chapter, v.verse, v.text.as_str())).collect();
        assert_eq!(found, [(43, 3, 16, "Alpha beta, gamma."), (43, 3, 17, "Delta & more")]);
    }

    const USFM: &str = "\\id JHN Test\n\\h John\n\\c 3\n\\s1 A heading\n\\p\n\\v 16 Alpha \\w beta|strong=\"G1\"\\w*,\\f + \\ft a note\\f* gamma.\n\\v 17 Delta\n\\q1 & more\n";

    #[test]
    fn every_format_reads_the_same_verses() {
        check(&parse(USFM.as_bytes()).unwrap());
        check(&parse(br#"<?xml version="1.0"?><XMLBIBLE><INFORMATION><title>T</title></INFORMATION>
            <BIBLEBOOK bnumber="43"><CHAPTER cnumber="3"><CAPTION>Heading</CAPTION>
            <VERS vnumber="16">Alpha beta,<NOTE>a note</NOTE> gamma.</VERS>
            <VERS vnumber="17">Delta &amp; more</VERS></CHAPTER></BIBLEBOOK></XMLBIBLE>"#).unwrap());
        check(&parse(br#"<osis><osisText><div><title>Heading</title>
            <verse osisID="John.3.16">Alpha beta,<note>a note</note> gamma.</verse>
            <verse sID="a" osisID="John.3.17"/>Delta &amp; more<verse eID="a"/> stray
            </div></osisText></osis>"#).unwrap());
    }

    #[test]
    fn archives_skip_files_that_are_not_bibles() {
        let mut archive = zip::ZipWriter::new(Cursor::new(Vec::new()));
        let options = zip::write::SimpleFileOptions::default();
        for (name, content) in [("meta.xml", "<metadata/>"), ("44-JHN.usfm", USFM)] {
            archive.start_file(name, options).unwrap();
            archive.write_all(content.as_bytes()).unwrap();
        }
        check(&parse(archive.finish().unwrap().get_ref()).unwrap());
    }

    #[test]
    fn unknown_files_are_refused() {
        assert!(parse(b"just some text").is_err());
        assert!(parse(b"<XMLBIBLE></XMLBIBLE>").is_err());
    }
}
