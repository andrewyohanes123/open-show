//! Bibles as tables: one verse per row, with its book, chapter and number.

use super::book_named;
use crate::import::ImportedVerse;
use anyhow::{Context as _, Result, ensure};
use std::collections::BTreeMap;

/// Names of books by the number a table of verses refers to them with.
pub(super) type Books = BTreeMap<String, String>;

const BOOK: &[&str] = &["b", "book", "bookid", "booknumber", "bookname", "kitab", "buku"];
const CHAPTER: &[&str] = &["c", "chapter", "chapternumber", "pasal"];
const VERSE: &[&str] = &["v", "verse", "versenumber", "versenum", "ayat"];
const TEXT: &[&str] = &["t", "text", "versetext", "scripture", "content", "teks", "firman"];

/// Rows of fields; quotes may hold separators and line breaks.
fn rows(text: &str) -> Vec<Vec<String>> {
    let text = text.trim_start_matches('\u{feff}');
    let first = text.lines().next().unwrap_or_default();
    let count = |separator: char| first.matches(separator).count();
    let separator = [',', ';', '\t', '|'].into_iter().rev().max_by_key(|it| count(*it)).unwrap();
    let (mut rows, mut row, mut field) = (Vec::new(), Vec::new(), String::new());
    let mut quoted = false;
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '"' if quoted && chars.peek() == Some(&'"') => {
                chars.next();
                field.push('"');
            }
            '"' if quoted => quoted = false,
            '"' if field.trim().is_empty() => {
                field.clear();
                quoted = true;
            }
            c if quoted => field.push(c),
            c if c == separator => row.push(std::mem::take(&mut field)),
            '\n' => {
                row.push(std::mem::take(&mut field));
                rows.push(std::mem::take(&mut row));
            }
            '\r' => {}
            c => field.push(c),
        }
    }
    if !field.is_empty() || !row.is_empty() {
        row.push(field);
        rows.push(row);
    }
    rows.retain(|row| row.iter().any(|field| !field.trim().is_empty()));
    rows
}

/// A list of books, which some programs keep in a file of their own:
/// number, testament, name and abbreviation.
pub(super) fn books(text: &str) -> Option<Books> {
    let rows = rows(text);
    let number = |field: &String| field.trim().parse::<u32>().is_ok();
    let listed = |row: &Vec<String>| row.len() == 4 && number(&row[0]) && !number(&row[2]);
    let books: Books = rows
        .iter()
        .filter(|row| listed(row))
        .map(|row| (row[0].trim().to_owned(), row[2].trim().to_owned()))
        .collect();
    // All rows but perhaps a heading must look like that.
    (books.len() > 1 && books.len() + 1 >= rows.len() && rows.len() <= 100).then_some(books)
}

/// The verses, and the names of books that are not known.
pub(super) fn read(text: &str, books: &Books) -> Result<(Vec<ImportedVerse>, Vec<String>)> {
    let rows = rows(text);
    let heading = rows.first().context("the table is empty")?;
    let simple = |field: &str| -> String {
        field.chars().filter(|c| c.is_alphanumeric()).collect::<String>().to_lowercase()
    };
    let named = |names: &[&str]| {
        heading.iter().position(|field| names.contains(&simple(field).as_str()))
    };
    let columns = match (named(BOOK), named(CHAPTER), named(VERSE), named(TEXT)) {
        (Some(book), Some(chapter), Some(verse), Some(text)) => [book, chapter, verse, text],
        // Without headings, the last four columns; some start with a number of their own.
        _ => {
            let count = rows.iter().take(50).map(Vec::len).max().unwrap_or(0);
            ensure!(count >= 4, "a table of verses needs book, chapter, verse and text");
            [count - 4, count - 3, count - 2, count - 1]
        }
    };
    let mut verses = Vec::new();
    let mut unknown: Vec<String> = Vec::new();
    for row in &rows {
        let [Some(book), Some(chapter), Some(verse), Some(text)] = columns.map(|at| row.get(at))
        else {
            continue;
        };
        let (Ok(chapter), Ok(verse)) = (chapter.trim().parse(), verse.trim().parse()) else {
            continue;
        };
        let book = books.get(book.trim()).map_or(book.trim(), String::as_str);
        match book_named(book) {
            Some(book) => verses.push(ImportedVerse { book, chapter, verse, text: text.clone() }),
            None if !unknown.iter().any(|name| name == book) => unknown.push(book.to_owned()),
            None => {}
        }
    }
    Ok((verses, unknown))
}
