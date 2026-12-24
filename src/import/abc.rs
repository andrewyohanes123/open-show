//! Lyrics from ABC notation files, as published by the Open Hymnal Project.

use super::ImportedSong;

/// True only when the header puts the whole work in the public domain. Files
/// that are merely "freely reproducible" still carry a copyright.
pub fn is_public_domain(source: &str) -> bool {
    let credits = credits(source).to_lowercase();
    let credits = credits.split_whitespace().collect::<Vec<_>>().join(" ");
    let dated_claim = credits.match_indices("copyright").any(|(at, word)| {
        credits[at + word.len()..]
            .trim_start_matches([' ', ':', '(', ')', 'c', '©'])
            .starts_with(|c: char| c.is_ascii_digit())
    });
    credits.contains("copyright: public domain")
        && !dated_claim
        && !credits.contains("rights reserved")
        && !credits.contains("may be freely")
}

fn credits(source: &str) -> String {
    let lines: Vec<&str> =
        source.lines().filter_map(|line| line.strip_prefix("C:")).map(str::trim).collect();
    lines.join(" ")
}

pub fn parse(source: &str) -> Option<ImportedSong> {
    let title = source.lines().find_map(|line| line.strip_prefix("T:"))?.trim().to_owned();
    let author = source
        .lines()
        .filter_map(|line| line.strip_prefix("C:"))
        .map(str::trim)
        .find(|line| line.to_lowercase().starts_with("words"))
        .and_then(|line| line.split_once(':'))
        .map(|(_, names)| {
            // Some files credit the tune on the same line.
            let end = ["Music:", "Music and Setting:"].iter().filter_map(|tune| names.find(tune)).min();
            let names = names[..end.unwrap_or(names.len())].split_whitespace().collect::<Vec<_>>();
            names.join(" ").trim_end_matches('.').to_owned()
        })
        .unwrap_or_default();

    let mut verses: Vec<Vec<String>> = Vec::new();
    let mut refrain: Vec<String> = Vec::new();
    let mut group: Vec<&str> = Vec::new();
    let mut extra = String::new();
    for line in source.lines().chain(std::iter::once("")) {
        if let Some(words) = line.strip_prefix("w:") {
            group.push(words);
            continue;
        }
        if !group.is_empty() {
            place_group(&group, &mut verses, &mut refrain);
            group.clear();
        }
        if let Some(words) = line.strip_prefix("W:") {
            extra.push_str(words.trim());
            extra.push('\n');
        }
    }

    let metre = metre(source);
    let mut rest = metre.as_slice();
    let mut sections: Vec<(String, String)> = verses
        .into_iter()
        .enumerate()
        .map(|(index, lines)| {
            let text = lines.join(" ");
            let words = match poem_lines(&text, &metre) {
                Some((lines, used)) => {
                    rest = metre.get(used..).unwrap_or_default();
                    lines
                }
                None => phrases(&text),
            };
            (format!("Verse {}", index + 1), words)
        })
        .collect();
    for block in extra.split("\n\n").map(str::trim).filter(|block| !block.is_empty()) {
        let (_, text) = strip_number(block);
        sections.push((format!("Verse {}", sections.len() + 1), text.to_owned()));
    }
    if !refrain.is_empty() {
        let at = sections.len().min(1);
        let text = refrain.join(" ");
        // The metre covers verse and refrain together.
        let lines = poem_lines(&text, rest).or_else(|| poem_lines(&text, &metre));
        sections.insert(at, ("Chorus".into(), lines.map_or_else(|| phrases(&text), |l| l.0)));
    }
    for (_, text) in &mut sections {
        *text = tidy(text);
    }
    sections.retain(|(_, text)| !text.is_empty());
    (!sections.is_empty()).then(|| ImportedSong {
        title,
        author,
        copyright: "Public domain".into(),
        songbook: "Open Hymnal".into(),
        source: "Open Hymnal Project".into(),
        sections,
        ..ImportedSong::default()
    })
}

/// Consecutive `w:` lines are parallel verses under one line of music; a
/// single line below multi-verse music is sung by everyone, so it is a refrain.
fn place_group(group: &[&str], verses: &mut Vec<Vec<String>>, refrain: &mut Vec<String>) {
    let lines: Vec<String> = group.iter().map(|line| join_syllables(line)).collect();
    if let [only] = lines.as_slice()
        && verses.len() > 1
        && strip_number(only).0.is_none()
    {
        refrain.push(only.clone());
        return;
    }
    for (index, line) in lines.iter().enumerate() {
        let (number, text) = strip_number(line);
        let slot = number.map_or(index, |n| n - 1);
        if slot >= 40 {
            continue;
        }
        if verses.len() <= slot {
            verses.resize(slot + 1, Vec::new());
        }
        verses[slot].push(text.to_owned());
    }
}

/// Removes what only matters to a music typesetter.
fn tidy(text: &str) -> String {
    let text = text.replace("\\-", "-").replace("``", "“").replace("''", "”");
    let lines = text.lines().map(|line| line.split_whitespace().collect::<Vec<_>>().join(" "));
    lines.collect::<Vec<_>>().join("\n")
}

fn strip_number(text: &str) -> (Option<usize>, &str) {
    let digits = text.len() - text.trim_start_matches(|c: char| c.is_ascii_digit()).len();
    match text[..digits].parse::<usize>() {
        Ok(number) if number > 0 && text[digits..].starts_with('.') => {
            (Some(number), text[digits + 1..].trim_start())
        }
        _ => (None, text),
    }
}

/// Undoes ABC's syllable alignment: `-` splits a word across notes, `*` and
/// `_` skip notes, `~` is a space and `\-` a literal hyphen. Syllables stay
/// marked with soft hyphens, which [`Word`] counts and removes.
fn join_syllables(line: &str) -> String {
    let mut out = String::new();
    let mut chars = line.chars().peekable();
    let mut joining = false;
    while let Some(c) = chars.next() {
        match c {
            '\\' if chars.peek() == Some(&'-') => {
                chars.next();
                out.push('-');
                joining = false;
            }
            '-' => {
                joining = !out.is_empty();
                if joining && !out.ends_with(SYLLABLE) {
                    out.push(SYLLABLE);
                }
            }
            '*' | '_' | '|' => {}
            '~' | ' ' | '\t' => {
                if !joining && !out.is_empty() && !out.ends_with(' ') {
                    out.push(' ');
                }
            }
            c => {
                out.push(c);
                joining = false;
            }
        }
    }
    out.trim_end().to_owned()
}

const SYLLABLE: char = '\u{ad}';

/// Syllables in each line of the poem, such as 8 6 8 6. Empty when the hymn
/// has no regular metre.
fn metre(source: &str) -> Vec<usize> {
    let header = source.lines().find_map(|line| line.strip_prefix("%OHMETRICAL"));
    let counts = header.unwrap_or_default().split_whitespace().map(str::parse);
    let counts: Vec<usize> = counts.map_while(Result::ok).collect();
    if counts.contains(&0) { Vec::new() } else { counts }
}

/// Cuts a verse into the lines of the poem by counting syllables. Returns the
/// text and how many lines it took, or `None` when the words do not fit.
fn poem_lines(text: &str, metre: &[usize]) -> Option<(String, usize)> {
    // Exact counts throughout are the best evidence, as capitals also occur
    // in the middle of a line: "the Lamb upon His throne".
    cut_lines(text, metre, 0).or_else(|| cut_lines(text, metre, 1))
}

/// `slack` is how many syllables a line may be off, in which case capitals
/// have to confirm the result.
fn cut_lines(text: &str, metre: &[usize], slack: usize) -> Option<(String, usize)> {
    let words: Vec<&str> = text.split_whitespace().collect();
    let opens_line = |word: &&str| {
        word.trim_start_matches(|c: char| !c.is_alphanumeric()).starts_with(char::is_uppercase)
    };
    let mut lines: Vec<&[&str]> = Vec::new();
    let mut left = words.as_slice();
    let mut targets = metre.iter().cycle();
    while !left.is_empty() {
        let target = *targets.next()?;
        let mut count = 0;
        let mut best: Option<(usize, usize)> = None;
        for (index, word) in left.iter().enumerate() {
            count += 1 + word.matches(SYLLABLE).count();
            if count > target + slack {
                break;
            }
            let miss = count.abs_diff(target);
            // Poets stretch a line by a syllable now and then, but nearly
            // always begin the next one with a capital.
            let cost = miss + if left.get(index + 1).is_none_or(opens_line) { 0 } else { 2 };
            if miss <= slack && best.is_none_or(|(least, _)| cost < least) {
                best = Some((cost, index + 1));
            }
        }
        let (line, next) = left.split_at(best?.1);
        lines.push(line);
        left = next;
    }
    let capitals = lines.iter().filter(|line| opens_line(&line[0])).count();
    let fits = !lines.is_empty() && (slack == 0 || capitals * 5 >= lines.len() * 4);
    fits.then(|| {
        let text: Vec<String> = lines.iter().map(|line| line.join(" ")).collect();
        (text.join("\n").replace(SYLLABLE, ""), lines.len())
    })
}

/// Music lines rarely match the poem's lines, so break after punctuation once
/// a line is long enough to stand on its own.
fn phrases(text: &str) -> String {
    let text = text.replace(SYLLABLE, "");
    let mut out = String::new();
    let mut length = 0;
    for word in text.split_whitespace() {
        if length > 0 {
            out.push(' ');
        }
        out.push_str(word);
        length += word.chars().count() + 1;
        let ends_phrase = word.trim_end_matches(['"', '\'']).ends_with([',', '.', ';', ':', '!', '?']);
        if (ends_phrase && length >= 18) || length >= 48 {
            out.push('\n');
            length = 0;
        }
    }
    out.trim_end().to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typesetting_marks_are_removed() {
        assert_eq!(tidy("said'st ``No,''  and\\-so\non"), "said'st “No,” and-so\non");
    }

    const SAMPLE: &str = "X: 1\nT: Test Tune\nC: Words: A. Writer, 1850.  Music: B. Composer.\nC: copyright: public domain.  This score is a test.\nCDEF|\nw: 1.~Morn- ing light * is break- ing, \nw: 2.~Eve- ning comes_ so soft- ly, \nGABc|\nw: ev- er\\-new it shines. \nw: rest is com- ing near. \ncBAG|\nw: Sing to- geth- er! \nW: 3.Third verse line,\nW: second line.\n";

    #[test]
    fn reads_verses_refrain_and_trailing_verses() {
        let song = parse(SAMPLE).unwrap();
        assert_eq!(song.title, "Test Tune");
        assert_eq!(song.author, "A. Writer, 1850");
        let labels: Vec<_> = song.sections.iter().map(|(label, _)| label.as_str()).collect();
        assert_eq!(labels, ["Verse 1", "Chorus", "Verse 2", "Verse 3"]);
        assert_eq!(song.sections[0].1, "Morning light is breaking,\never-new it shines.");
        assert_eq!(song.sections[1].1, "Sing together!");
        assert_eq!(song.sections[3].1, "Third verse line,\nsecond line.");
    }

    #[test]
    fn verses_are_cut_by_metre_rather_than_by_music_line() {
        let source = "T: Grace\nC: copyright: public domain.\n%OHMETRICAL 8 6 8 6\nCDEF|\n\
                      w: 1.~A- maz- ing * grace! How sweet the sound That \nGABc|\n\
                      w: saved a * wretch like me! * I once * was * lost, but\ncBAG|\n\
                      w: now am found; Was blind, but now I see.\n";
        let song = parse(source).unwrap();
        let expected = "Amazing grace! How sweet the sound\nThat saved a wretch like me!\n\
                        I once was lost, but now am found;\nWas blind, but now I see.";
        assert_eq!(song.sections[0].1, expected);
        let crown = "Crown Him with man\u{ad}y crowns, the Lamb up\u{ad}on His throne.";
        let lines = "Crown Him with many crowns,\nthe Lamb upon His throne.";
        assert_eq!(poem_lines(crown, &[6, 6]), Some((lines.to_owned(), 2)));
        // Words that do not fit the metre fall back to their punctuation.
        assert_eq!(poem_lines("one two three", &[8, 6]), None);
        assert_eq!(poem_lines("one two three", &[]), None);
    }

    #[test]
    fn the_author_is_not_mixed_with_the_tune() {
        let source = "T: Peace\nC: Words: Horatio G. Spafford, 1873.  Music and Setting: 'Tune' \
                      P. Bliss, 1876.\nC: copyright: public domain.\nw: When peace\n";
        assert_eq!(parse(source).unwrap().author, "Horatio G. Spafford, 1873");
    }

    #[test]
    fn rejects_anything_still_under_copyright() {
        assert!(is_public_domain(SAMPLE));
        for claim in [
            "copyright: Words: Copyright 2009, Someone. These lyrics may be freely reproduced",
            "copyright: public domain. Setting: Copyright (c) 2011 Someone",
            "Music copyright: public domain. All other rights reserved.",
            "Words: Anonymous",
        ] {
            assert!(!is_public_domain(&format!("T: X\nC: {claim}\n")), "{claim}");
        }
    }
}
