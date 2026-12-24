//! Song files a church already has: OpenLyrics, OpenSong, RTF, and plain text
//! including the lyric files SongSelect subscribers can download. A ZIP can
//! hold any number of them.

use super::{ImportedSong, rtf};
use anyhow::{Context as _, Result, ensure};
use quick_xml::{Reader, events::Event};
use std::{
    io::{Cursor, Read},
    path::Path,
};
use zip::ZipArchive;

/// No song comes near this size.
const SIZE_LIMIT: u64 = 4 << 20;

/// The songs in a file, and what went wrong with those that could not be read.
pub fn read(path: &Path) -> Result<(Vec<ImportedSong>, Vec<String>)> {
    let bytes = std::fs::read(path)?;
    let (mut songs, mut problems) = (Vec::new(), Vec::new());
    if !bytes.starts_with(b"PK\x03\x04") {
        songs.push(parse(&stem(path), &bytes)?);
        return Ok((songs, problems));
    }
    let mut archive = ZipArchive::new(Cursor::new(bytes))?;
    for index in 0..archive.len() {
        let entry = archive.by_index(index)?;
        let name = entry.name().to_owned();
        let own = Path::new(&name);
        // Skips what macOS adds, and pictures or notes among the songs.
        let extension = own.extension().unwrap_or_default().to_string_lossy().to_lowercase();
        let wanted = matches!(extension.as_str(), "xml" | "txt" | "rtf" | "usr" | "");
        if entry.is_dir() || !wanted || name.contains("__MACOSX") || stem(own).starts_with('.') {
            continue;
        }
        let mut bytes = Vec::new();
        let song = match entry.take(SIZE_LIMIT).read_to_end(&mut bytes) {
            Ok(_) => parse(&stem(own), &bytes),
            Err(error) => Err(error.into()),
        };
        match song {
            Ok(song) => songs.push(song),
            Err(error) => problems.push(format!("{name}: {error:#}")),
        }
    }
    ensure!(!songs.is_empty(), "there are no songs in this file");
    Ok((songs, problems))
}

fn stem(path: &Path) -> String {
    path.file_stem().unwrap_or_default().to_string_lossy().into_owned()
}

/// Files from older Windows programs are not in UTF-8.
pub(super) fn decode(bytes: &[u8]) -> String {
    let units = |bytes: &[u8], order: fn([u8; 2]) -> u16| {
        let units: Vec<u16> = bytes.as_chunks().0.iter().map(|pair| order(*pair)).collect();
        String::from_utf16_lossy(&units)
    };
    match bytes {
        [0xff, 0xfe, rest @ ..] => units(rest, u16::from_le_bytes),
        [0xfe, 0xff, rest @ ..] => units(rest, u16::from_be_bytes),
        _ => match std::str::from_utf8(bytes) {
            Ok(text) => text.trim_start_matches('\u{feff}').to_owned(),
            Err(_) => bytes.iter().map(|byte| rtf::windows_1252(*byte)).collect(),
        },
    }
}

pub fn parse(name: &str, bytes: &[u8]) -> Result<ImportedSong> {
    let wide = bytes.starts_with(b"\xff\xfe") || bytes.starts_with(b"\xfe\xff");
    ensure!(wide || !bytes.contains(&0), "this is not a song file");
    let mut text = decode(bytes).replace("\r\n", "\n");
    if text.starts_with("{\\rtf") {
        let paragraphs = rtf::paragraphs(&text);
        let lines: Vec<String> = paragraphs.into_iter().map(|paragraph| paragraph.text).collect();
        text = lines.join("\n");
    }
    let head: String = text.chars().take(1000).collect();
    let mut song = if head.contains("openlyrics") {
        openlyrics(&text)?
    } else if head.contains("<song") {
        opensong(&text)?
    } else {
        plain(&text)
    };
    if song.title.is_empty() {
        song.title = name.to_owned();
    }
    song.sections.retain(|(_, words)| !words.trim().is_empty());
    ensure!(!song.sections.is_empty(), "no lyrics found in {name}");
    song.source = "Imported file".into();
    Ok(song)
}

/// Turns codes such as `v1`, `C` or `p2` into readable labels.
fn label(code: &str) -> String {
    let code = code.trim();
    let split = code.find(|c: char| !c.is_alphabetic()).unwrap_or(code.len());
    let (letters, number) = code.split_at(split);
    let name = match letters.to_lowercase().as_str() {
        "v" => "Verse",
        "c" => "Chorus",
        "b" => "Bridge",
        "p" => "Pre-chorus",
        "t" => "Tag",
        "e" => "Ending",
        "i" => "Intro",
        _ => return code.to_owned(),
    };
    let number: String = number.chars().take_while(char::is_ascii_digit).collect();
    if number.is_empty() { name.to_owned() } else { format!("{name} {number}") }
}

fn tidy_lines(text: &str) -> String {
    let lines: Vec<String> = text
        .lines()
        .map(|line| line.split_whitespace().collect::<Vec<_>>().join(" "))
        .collect();
    lines.join("\n").trim().to_owned()
}

/// Reads an XML file, reporting each element's name, its text and its `name`
/// attribute once it closes. `<br/>` becomes a newline.
fn elements(xml: &str, mut visit: impl FnMut(&str, &str, Option<&str>)) -> Result<()> {
    let mut reader = Reader::from_str(xml);
    let mut open: Vec<(String, String, Option<String>)> = Vec::new();
    loop {
        match reader.read_event().context("invalid XML")? {
            Event::Eof => return Ok(()),
            Event::Start(tag) => {
                let name = String::from_utf8_lossy(tag.local_name().as_ref()).into_owned();
                let attribute = tag
                    .try_get_attribute("name")?
                    .map(|a| String::from_utf8_lossy(&a.value).into_owned());
                open.push((name, String::new(), attribute));
            }
            // The hymn number is an attribute, so it stands in for the text.
            Event::Empty(tag) if tag.local_name().as_ref() == b"songbook" => {
                let value = |name: &str| -> Result<String> {
                    let attribute = tag.try_get_attribute(name)?;
                    Ok(attribute.map(|a| a.unescape_value()).transpose()?.unwrap_or_default().into())
                };
                visit("songbook", &value("entry")?, Some(&value("name")?));
            }
            Event::Empty(tag) if tag.local_name().as_ref() == b"br" => {
                if let Some((_, text, _)) = open.last_mut() {
                    text.push('\n');
                }
            }
            Event::Text(text) => {
                if let Some((_, own, _)) = open.last_mut() {
                    own.push_str(&text.decode()?);
                }
            }
            Event::GeneralRef(entity) => {
                if let Some((_, own, _)) = open.last_mut() {
                    let name = entity.decode()?;
                    if let Some(c) = entity.resolve_char_ref()? {
                        own.push(c);
                    } else if let Some(text) = quick_xml::escape::resolve_predefined_entity(&name) {
                        own.push_str(text);
                    }
                }
            }
            Event::End(_) => {
                let Some((name, text, attribute)) = open.pop() else { continue };
                visit(&name, &text, attribute.as_deref());
                // Lines and inline tags belong to the verse around them.
                if let Some((_, outer, _)) = open.last_mut()
                    && matches!(name.as_str(), "lines" | "tag" | "chord")
                {
                    outer.push_str(&text);
                    if name == "lines" {
                        outer.push('\n');
                    }
                }
            }
            _ => {}
        }
    }
}

fn openlyrics(xml: &str) -> Result<ImportedSong> {
    let mut song = ImportedSong::default();
    let mut authors = Vec::new();
    elements(xml, |name, text, attribute| match name {
        "title" if song.title.is_empty() => song.title = text.trim().to_owned(),
        "author" => authors.push(text.trim().to_owned()),
        "copyright" => song.copyright = text.trim().to_owned(),
        "ccliNo" => song.ccli = text.trim().to_owned(),
        "songbook" if song.songbook.is_empty() => {
            song.songbook = attribute.unwrap_or_default().trim().to_owned();
            song.number = text.trim().to_owned();
        }
        "verse" => {
            // Source line breaks are formatting; only `<br/>` ends a line, and
            // those arrive as newlines without indentation after them.
            song.sections.push((label(attribute.unwrap_or("v")), tidy_lines(text)));
        }
        _ => {}
    })?;
    song.author = authors.join(", ");
    Ok(song)
}

fn opensong(xml: &str) -> Result<ImportedSong> {
    let mut song = ImportedSong::default();
    let mut lyrics = String::new();
    elements(xml, |name, text, _| {
        let value = text.trim().to_owned();
        match name {
            "title" => song.title = value,
            "author" => song.author = value,
            "copyright" => song.copyright = value,
            "ccli" => song.ccli = value,
            "hymn_number" => song.number = value,
            "lyrics" => lyrics = text.to_owned(),
            _ => {}
        }
    })?;
    let mut current: Option<(String, String)> = None;
    for line in lyrics.lines() {
        if let Some(code) = line.trim().strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            song.sections.extend(current.take());
            current = Some((label(code), String::new()));
        } else if !line.starts_with(['.', ';']) {
            // Lines starting with a dot are chords and with a semicolon notes.
            let (_, words) = current.get_or_insert_with(|| ("Verse 1".into(), String::new()));
            let text = line.replace(['_', '|'], "");
            words.push_str(text.split_whitespace().collect::<Vec<_>>().join(" ").as_str());
            words.push('\n');
        }
    }
    song.sections.extend(current);
    for (_, words) in &mut song.sections {
        *words = words.trim().to_owned();
    }
    Ok(song)
}

/// Recognises headings in English and Indonesian, such as "Verse 2", "Bait 1",
/// "Reff:" or "[Chorus]".
pub(super) fn heading(line: &str) -> Option<String> {
    let line = line.trim().trim_matches(['[', ']', '(', ')', ':']).trim();
    let mut words = line.split_whitespace();
    let name = match words.next()?.to_lowercase().trim_end_matches(':') {
        "verse" | "bait" | "ayat" => "Verse",
        "chorus" | "reff" | "ref" | "refrein" | "refrain" | "koor" => "Chorus",
        "bridge" => "Bridge",
        "pre-chorus" | "prechorus" => "Pre-chorus",
        "intro" => "Intro",
        "ending" | "outro" => "Ending",
        "tag" => "Tag",
        _ => return None,
    };
    match words.next() {
        None => Some(name.to_owned()),
        // "Verse by verse" is a lyric, not a heading.
        Some(number) if words.next().is_none() && number.parse::<u8>().is_ok() => {
            Some(format!("{name} {number}"))
        }
        Some(_) => None,
    }
}

/// Splits lyrics written as text into labelled sections. A line such as
/// `[Verse 1]` or `Chorus` starts a section and so does an empty line.
pub fn sections(text: &str) -> Vec<(String, String)> {
    let mut sections: Vec<(String, String)> = Vec::new();
    let mut open = false;
    for line in text.lines().map(str::trim_end) {
        let bracketed = line.trim().strip_prefix('[').and_then(|line| line.strip_suffix(']'));
        if let Some(label) = bracketed.map(str::to_owned).or_else(|| heading(line)) {
            sections.push((label, String::new()));
            open = true;
        } else if line.trim().is_empty() {
            // An empty line right after a heading does not end its section.
            open = open && sections.last().is_some_and(|(_, words)| words.is_empty());
        } else {
            if !open {
                let verses = sections.iter().filter(|(label, _)| label.starts_with("Verse"));
                sections.push((format!("Verse {}", verses.count() + 1), String::new()));
                open = true;
            }
            if let Some((_, words)) = sections.last_mut() {
                if !words.is_empty() {
                    words.push('\n');
                }
                words.push_str(line);
            }
        }
    }
    sections
}

fn plain(text: &str) -> ImportedSong {
    let mut song = ImportedSong::default();
    let lines: Vec<&str> = text.lines().map(str::trim).collect();
    let mut blocks: Vec<&[&str]> =
        lines.split(|line| line.is_empty()).filter(|block| !block.is_empty()).collect();

    // SongSelect puts the credits in a block of their own at the end, with the
    // authors named either before or after the song number.
    let credit = |line: &str| {
        let line = line.to_lowercase();
        line.starts_with("ccli") || line.starts_with('©') || line.starts_with("copyright")
    };
    blocks.retain(|block| {
        if !block.iter().any(|line| credit(line)) {
            return true;
        }
        for line in block.iter() {
            let lower = line.to_lowercase();
            if lower.starts_with("ccli song") {
                song.ccli = line.chars().filter(char::is_ascii_digit).collect();
            } else if credit(line) && !lower.starts_with("ccli") {
                if song.copyright.is_empty() {
                    song.copyright = (*line).to_owned();
                }
            } else if !lower.contains("ccli")
                && !lower.contains("songselect")
                && song.author.is_empty()
                && song.copyright.is_empty()
            {
                song.author = line.replace(" | ", ", ");
            }
            // The subscriber's own licence details are not part of the song.
        }
        false
    });

    // A title stands apart from the lyrics; without a gap or a heading after
    // it, the first line is already part of the song.
    if let Some(first) = blocks.first_mut()
        && heading(first[0]).is_none()
        && first.get(1).is_none_or(|next| heading(next).is_some())
    {
        song.title = first[0].to_owned();
        *first = &first[1..];
    }
    let words: Vec<String> = blocks.iter().map(|block| block.join("\n")).collect();
    song.sections = sections(&words.join("\n\n"));
    song
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sections(song: &ImportedSong) -> Vec<(&str, &str)> {
        song.sections.iter().map(|(label, text)| (label.as_str(), text.as_str())).collect()
    }

    #[test]
    fn reads_older_text_files_and_rtf() {
        let utf16: Vec<u8> = [0xfeff_u16].into_iter().chain("Suci\n\nVerse 1\nKasih’Mu".encode_utf16())
            .flat_map(u16::to_le_bytes).collect();
        assert_eq!(sections(&parse("a", &utf16).unwrap()), [("Verse 1", "Kasih’Mu")]);
        let windows = parse("a", b"Suci\n\nVerse 1\nKasih\x92Mu").unwrap();
        assert_eq!(sections(&windows), [("Verse 1", "Kasih’Mu")]);
        let rtf = br"{\rtf1\ansi Suci\par\par Chorus\par Haleluya\par}";
        let song = parse("a", rtf).unwrap();
        assert_eq!((song.title.as_str(), sections(&song)), ("Suci", vec![("Chorus", "Haleluya")]));
        assert!(parse("a", b"\x89PNG\0\0").is_err());
    }

    #[test]
    fn a_zip_holds_many_songs() {
        use std::io::Write as _;
        let path = std::env::temp_dir().join(format!("openshow-songs-{}.zip", std::process::id()));
        let mut archive = zip::ZipWriter::new(std::fs::File::create(&path).unwrap());
        let song = r#"<song xmlns="http://openlyrics.info/namespace/2009/song"><properties><titles><title>Suci</title></titles><songbooks><songbook name="Kidung &amp; Pujian" entry="KP 2"/></songbooks></properties><lyrics><verse name="v1"><lines>satu<br/>dua</lines></verse></lyrics></song>"#;
        for (name, text) in [("a/KP 2.xml", song), ("b.txt", "Judul\n\nBait 1\nkata"), ("c.xml", "<song>"),
            ("__MACOSX/._b.txt", "x"), ("foto.jpg", "x")] {
            archive.start_file(name, zip::write::SimpleFileOptions::default()).unwrap();
            archive.write_all(text.as_bytes()).unwrap();
        }
        archive.finish().unwrap();
        let (songs, problems) = read(&path).unwrap();
        std::fs::remove_file(&path).unwrap();
        assert_eq!(songs.len(), 2);
        assert_eq!((songs[0].songbook.as_str(), songs[0].number.as_str()), ("Kidung & Pujian", "KP 2"));
        assert_eq!(sections(&songs[0]), [("Verse 1", "satu\ndua")]);
        assert_eq!(problems.len(), 1, "{problems:?}");
    }

    #[test]
    fn reads_openlyrics() {
        let xml = r#"<song xmlns="http://openlyrics.info/namespace/2009/song"><properties>
            <titles><title>Sample</title></titles><authors><author>A</author><author>B</author></authors>
            <ccliNo>123</ccliNo></properties><lyrics>
            <verse name="v1"><lines>one &amp; two<br/>three</lines></verse>
            <verse name="c"><lines>four</lines></verse></lyrics></song>"#;
        let song = parse("file", xml.as_bytes()).unwrap();
        assert_eq!((song.title.as_str(), song.author.as_str(), song.ccli.as_str()), ("Sample", "A, B", "123"));
        assert_eq!(sections(&song), [("Verse 1", "one & two\nthree"), ("Chorus", "four")]);
    }

    #[test]
    fn reads_opensong_without_chords() {
        let xml = "<?xml version=\"1.0\"?><song><title>Sample</title><hymn_number>7</hymn_number><lyrics>[V1]\n.G  C\n one two_\n;note\n three\n[C]\n four\n</lyrics></song>";
        let song = parse("file", xml.as_bytes()).unwrap();
        assert_eq!(song.number, "7");
        assert_eq!(sections(&song), [("Verse 1", "one two\nthree"), ("Chorus", "four")]);
    }

    #[test]
    fn reads_plain_text_with_indonesian_headings_and_a_ccli_footer() {
        let text = "Sample Title\n\nBait 1\nsatu dua\ntiga\n\nReff:\nempat\n\nVerse by verse\n\nCCLI Song # 12345\n© 2001 Someone\nCCLI License # 999\n";
        let song = parse("file", text.as_bytes()).unwrap();
        assert_eq!((song.title.as_str(), song.ccli.as_str()), ("Sample Title", "12345"));
        assert_eq!(song.copyright, "© 2001 Someone");
        assert_eq!(
            sections(&song),
            [("Verse 1", "satu dua\ntiga"), ("Chorus", "empat"), ("Verse 2", "Verse by verse")]
        );
    }

    #[test]
    fn untitled_text_uses_the_file_name() {
        let song = parse("My Song", b"one\ntwo\n\nthree\nfour").unwrap();
        assert_eq!(song.title, "My Song");
        assert_eq!(sections(&song), [("Verse 1", "one\ntwo"), ("Verse 2", "three\nfour")]);
        assert!(parse("empty", b"\n\n").is_err());
    }

    #[test]
    fn typed_lyrics_become_sections() {
        let text = "One\nTwo\n\nThree\n\n[Refrein 1/2]\n\nSing\n\nVerse 9\nLast";
        let expected = [
            ("Verse 1", "One\nTwo"),
            ("Verse 2", "Three"),
            ("Refrein 1/2", "Sing"),
            ("Verse 9", "Last"),
        ];
        let sections = super::sections(text);
        let sections: Vec<_> = sections.iter().map(|(a, b)| (a.as_str(), b.as_str())).collect();
        assert_eq!(sections, expected);
    }

    #[test]
    fn credits_are_not_sung() {
        let lyrics = "Title\n\nVerse 1\nOne\n\nChorus\nTwo\n\n";
        let before = "Ann Writer | Bo Composer\nCCLI Song # 123\n© 2020 House\nFor use solely with \
                      the SongSelect® Terms of Use\nCCLI License # 9";
        let after = "CCLI Song # 123\nAnn Writer | Bo Composer\n© 2020 House\nCCLI License # 9";
        for credits in [before, after] {
            let song = parse("x", format!("{lyrics}{credits}").as_bytes()).unwrap();
            assert_eq!(song.author, "Ann Writer, Bo Composer");
            assert_eq!((song.ccli.as_str(), song.copyright.as_str()), ("123", "© 2020 House"));
            let labels: Vec<_> = song.sections.iter().map(|(label, _)| label.as_str()).collect();
            assert_eq!(labels, ["Verse 1", "Chorus"]);
        }
    }
}
