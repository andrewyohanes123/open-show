//! USFM, the format translators write in: usually one file per book.

use super::tidy;
use crate::{db::bibles::book_from_code, import::ImportedVerse};

pub(super) fn read(text: &str) -> Vec<ImportedVerse> {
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
