//! Plain text from the RTF in which EasyWorship keeps lyrics.

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Paragraph {
    pub text: String,
    /// EasyWorship 6 and later: a section name that is not shown.
    pub label: bool,
    /// EasyWorship 6 and later: an empty paragraph between two slides.
    pub slide_break: bool,
}

/// Groups that hold settings rather than words.
const HIDDEN: [&str; 12] = [
    "fonttbl", "colortbl", "stylesheet", "info", "pict", "object", "header", "footer", "pntext",
    "listtable", "generator", "themedata",
];

#[derive(Clone, Copy)]
struct Group {
    hidden: bool,
    /// How many plain characters stand in for one written as `\u`.
    fallback: usize,
}

/// Reads as much as it can: EasyWorship itself writes files whose last group
/// is never closed.
pub fn paragraphs(rtf: &str) -> Vec<Paragraph> {
    let mut out = Vec::new();
    let mut current = Paragraph::default();
    let mut groups: Vec<Group> = Vec::new();
    let mut group = Group { hidden: false, fallback: 1 };
    let mut skip = 0;
    let mut surrogate: Option<u16> = None;
    let mut rest = rtf;
    while let Some(c) = rest.chars().next() {
        rest = &rest[c.len_utf8()..];
        match c {
            '{' => {
                groups.push(group);
                skip = 0;
            }
            '}' => {
                group = groups.pop().unwrap_or(group);
                skip = 0;
            }
            '\r' | '\n' => {}
            '\\' => {
                let Some(next) = rest.chars().next() else { break };
                if !next.is_ascii_alphabetic() {
                    rest = &rest[next.len_utf8()..];
                    let text = match next {
                        '*' => {
                            group.hidden = true;
                            continue;
                        }
                        '\'' => {
                            let code = rest.get(..2).and_then(|hex| u8::from_str_radix(hex, 16).ok());
                            let Some(code) = code else { continue };
                            rest = &rest[2..];
                            windows_1252(code)
                        }
                        '~' => ' ',
                        '_' => '-',
                        '-' | '|' | ':' => continue,
                        '\r' | '\n' => '\n',
                        other => other,
                    };
                    if skip > 0 {
                        skip -= 1;
                    } else if !group.hidden {
                        current.text.push(text);
                    }
                    continue;
                }
                let length = rest.find(|c: char| !c.is_ascii_alphabetic()).unwrap_or(rest.len());
                let (word, after) = rest.split_at(length);
                let sign = usize::from(after.starts_with('-'));
                let digits = after[sign..].find(|c: char| !c.is_ascii_digit());
                let end = match digits.unwrap_or(after.len() - sign) {
                    0 => 0,
                    count => sign + count,
                };
                let value: Option<i32> = after[..end].parse().ok();
                rest = after[end..].strip_prefix(' ').unwrap_or(&after[end..]);
                if HIDDEN.contains(&word) {
                    group.hidden = true;
                }
                if group.hidden {
                    continue;
                }
                match word {
                    "par" => out.push(std::mem::take(&mut current)),
                    "line" => current.text.push('\n'),
                    "tab" => current.text.push(' '),
                    "sdslidemarker" => current.slide_break = true,
                    "sdparawysiwghidden" => current.label = true,
                    "uc" => group.fallback = value.unwrap_or(1).max(0) as usize,
                    "u" => {
                        // Written as a signed 16-bit number, in UTF-16.
                        let unit = value.unwrap_or(0) as u16;
                        let units = surrogate.take().into_iter().chain([unit]);
                        match char::decode_utf16(units).last() {
                            Some(Ok(c)) => current.text.push(c),
                            _ => surrogate = Some(unit),
                        }
                        skip = group.fallback;
                    }
                    "emdash" => current.text.push('—'),
                    "endash" => current.text.push('–'),
                    "lquote" => current.text.push('‘'),
                    "rquote" => current.text.push('’'),
                    "ldblquote" => current.text.push('“'),
                    "rdblquote" => current.text.push('”'),
                    "bullet" => current.text.push('•'),
                    _ => {}
                }
            }
            _ if skip > 0 => skip -= 1,
            _ if !group.hidden => current.text.push(c),
            _ => {}
        }
    }
    if current != Paragraph::default() {
        out.push(current);
    }
    for paragraph in &mut out {
        let lines = paragraph.text.split('\n');
        let lines: Vec<String> =
            lines.map(|line| line.split_whitespace().collect::<Vec<_>>().join(" ")).collect();
        paragraph.text = lines.join("\n");
    }
    out
}

/// The part of the Windows character set that differs from Unicode.
pub(super) fn windows_1252(code: u8) -> char {
    const HIGH: [char; 32] = [
        '€', ' ', '‚', 'ƒ', '„', '…', '†', '‡', 'ˆ', '‰', 'Š', '‹', 'Œ', ' ', 'Ž', ' ', ' ', '‘',
        '’', '“', '”', '•', '–', '—', '˜', '™', 'š', '›', 'œ', ' ', 'ž', 'Ÿ',
    ];
    match code {
        0x80..=0x9f => HIGH[usize::from(code - 0x80)],
        _ => char::from(code),
    }
}

/// Writes text so that any RTF reader accepts it.
pub fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '\\' | '{' | '}' => out.extend(['\\', c]),
            ' '..='~' => out.push(c),
            _ => {
                let mut units = [0; 2];
                for unit in c.encode_utf16(&mut units) {
                    out.push_str(&format!("\\u{}?", *unit as i16));
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texts(rtf: &str) -> Vec<String> {
        paragraphs(rtf).into_iter().map(|paragraph| paragraph.text).collect()
    }

    #[test]
    fn settings_are_left_out_and_characters_decoded() {
        let rtf = r"{\rtf1\ansi{\fonttbl{\f0 Arial;}}{\colortbl;\red1;}{\*\pnseclvl1{\pntxta .}}\pard\f0\fs20 Kasih\'92Mu \u8212? \{setia\}\par\par b\emdash c\line d}";
        assert_eq!(texts(rtf), ["Kasih’Mu — {setia}", "", "b—c\nd"]);
    }

    #[test]
    fn survives_unclosed_groups_and_odd_input() {
        assert_eq!(texts(r"{\rtf1 {\pard a\par}{\pard b"), ["a", "b"]);
        assert_eq!(texts(r"{\rtf1 a\'zz\"), ["azz"]);
        assert_eq!(texts(r"}}}é\u"), ["é\0"]);
        assert!(paragraphs("").is_empty());
    }

    #[test]
    fn escaped_text_reads_back() {
        let text = r"Ha\le{lu}ya — Kasih’Mu 𝄞 é";
        assert_eq!(texts(&format!("{{\\rtf1 {}\\par}}", escape(text))), [text]);
    }
}
