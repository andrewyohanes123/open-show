//! USFX Bibles, the XML format eBible.org distributes.

use super::ImportedVerse;
use crate::db::bibles::book_from_code;
use anyhow::{Context as _, Result};
use quick_xml::{Reader, events::Event};

/// Elements whose text is not part of the verse.
const SKIPPED: [&[u8]; 6] = [b"f", b"x", b"id", b"h", b"toc", b"rem"];

pub fn parse(xml: &str) -> Result<Vec<ImportedVerse>> {
    let mut reader = Reader::from_str(xml.trim_start_matches('\u{feff}'));
    let mut verses: Vec<ImportedVerse> = Vec::new();
    let (mut book, mut chapter) = (None, 0u16);
    let mut current: Option<ImportedVerse> = None;
    let mut skip_depth = 0usize;

    loop {
        let event = reader.read_event().context("invalid USFX")?;
        let empty = matches!(event, Event::Empty(_));
        match event {
            Event::Eof => break,
            Event::Start(tag) | Event::Empty(tag) => {
                let name = tag.local_name();
                let attribute = |key: &str| -> Result<Option<String>> {
                    Ok(tag
                        .try_get_attribute(key)?
                        .map(|a| String::from_utf8_lossy(&a.value).into_owned()))
                };
                if skip_depth > 0 || SKIPPED.contains(&name.as_ref()) {
                    skip_depth += usize::from(!empty);
                    continue;
                }
                match name.as_ref() {
                    b"book" => {
                        finish(&mut current, &mut verses);
                        book = attribute("id")?.and_then(|code| book_from_code(&code));
                        chapter = 0;
                    }
                    b"c" => {
                        finish(&mut current, &mut verses);
                        chapter = attribute("id")?.and_then(|id| id.parse().ok()).unwrap_or(0);
                    }
                    b"v" => {
                        finish(&mut current, &mut verses);
                        // A merged verse such as "3-4" is stored under its first number.
                        let number = attribute("id")?.and_then(|id| {
                            let digits: String =
                                id.chars().take_while(char::is_ascii_digit).collect();
                            digits.parse().ok()
                        });
                        if let (Some(book), Some(verse)) = (book, number) {
                            current =
                                Some(ImportedVerse { book, chapter, verse, text: String::new() });
                        }
                    }
                    b"ve" => finish(&mut current, &mut verses),
                    _ => {}
                }
            }
            Event::End(_) => skip_depth = skip_depth.saturating_sub(1),
            Event::Text(text) if skip_depth == 0 => {
                if let Some(verse) = &mut current {
                    verse.text.push_str(&text.decode()?);
                }
            }
            Event::GeneralRef(entity) if skip_depth == 0 => {
                if let Some(verse) = &mut current {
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
    finish(&mut current, &mut verses);
    Ok(verses)
}

fn finish(current: &mut Option<ImportedVerse>, verses: &mut Vec<ImportedVerse>) {
    if let Some(mut verse) = current.take() {
        let words: Vec<&str> =
            verse.text.split_whitespace().filter(|word| *word != "¶").collect();
        verse.text = words.join(" ").replace('¶', "");
        if !verse.text.is_empty() {
            verses.push(verse);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_verses_without_notes_or_headings() {
        let xml = r#"<usfx><book id="GEN"><id id="GEN">Genesis</id><h>Genesis</h><c id="1"/>
            <p><v id="1"/>First <w s="H1">words</w>,<f caller="+">a <i>note</i></f> here.<ve/>
            <v id="2"/>Salt &amp; light<ve/></p></book>
            <book id="TOB"><c id="1"/><v id="1"/>Not in the canon<ve/></book></usfx>"#;
        let verses = parse(xml).unwrap();
        assert_eq!(verses.len(), 2);
        assert_eq!(verses[0].text, "First words, here.");
        assert_eq!((verses[1].verse, verses[1].text.as_str()), (2, "Salt & light"));
    }
}
