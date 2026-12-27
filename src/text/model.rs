//! Paragraph-based rich text. Lengths are in points on a 960 pt wide slide, so
//! a document looks the same in the editor, a thumbnail and on the projector.

use serde::{Deserialize, Serialize};
use std::ops::Range;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Align {
    Left,
    #[default]
    Center,
    Right,
    Justify,
}

/// Where text sits in a box that is taller than it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Vertical {
    #[default]
    Top,
    Middle,
    Bottom,
}

/// Weights as fonts count them, from 100 to 900.
pub const REGULAR: u16 = 400;
/// From here on letters are bold.
pub const SEMIBOLD: u16 = 600;
pub const BOLD: u16 = 700;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SpanStyle {
    /// `None` follows the slide theme, which may be bold itself.
    pub bold: Option<bool>,
    /// More exact than `bold`, which versions up to 0.5.0 go by.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub weight: Option<u16>,
    pub italic: bool,
    pub underline: bool,
    /// `None` inherits from the slide theme.
    pub size: Option<f32>,
    pub color: Option<u32>,
    pub family: Option<String>,
}

impl SpanStyle {
    /// How heavy the letters are on a theme of this weight.
    pub fn weight_on(&self, theme: u16) -> u16 {
        match (self.weight, self.bold) {
            (Some(weight), _) => weight,
            (None, Some(true)) => theme.max(BOLD),
            (None, Some(false)) if theme >= SEMIBOLD => REGULAR,
            _ => theme,
        }
    }

    pub fn set_weight(&mut self, weight: u16) {
        (self.bold, self.weight) = (Some(weight >= SEMIBOLD), Some(weight));
    }

    pub fn set_bold(&mut self, on: bool) {
        (self.bold, self.weight) = (Some(on), None);
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Span {
    pub len: usize,
    #[serde(flatten)]
    pub style: SpanStyle,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ParagraphStyle {
    pub align: Align,
    pub indent_left: f32,
    pub indent_right: f32,
    /// Relative to `indent_left`; negative makes a hanging indent.
    pub first_line: f32,
    pub tab_stops: Vec<f32>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Paragraph {
    pub text: String,
    pub style: ParagraphStyle,
    pub spans: Vec<Span>,
}

/// A caret position: paragraph index and byte offset into its text.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct Position {
    pub paragraph: usize,
    pub offset: usize,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Document {
    pub paragraphs: Vec<Paragraph>,
}

impl Default for Document {
    fn default() -> Self {
        Self { paragraphs: vec![Paragraph::default()] }
    }
}

impl Paragraph {
    pub fn plain(text: impl Into<String>) -> Self {
        Self { text: text.into(), ..Self::default() }
    }

    /// Spans covering the whole text, filling gaps with the default style.
    pub fn full_spans(&self) -> Vec<Span> {
        let mut out = Vec::new();
        let mut used = 0;
        for span in &self.spans {
            let len = span.len.min(self.text.len() - used);
            if len > 0 {
                out.push(Span { len, style: span.style.clone() });
                used += len;
            }
        }
        if used < self.text.len() {
            out.push(Span { len: self.text.len() - used, style: SpanStyle::default() });
        }
        out
    }

    pub fn style_at(&self, offset: usize) -> SpanStyle {
        let mut end = 0;
        for span in self.full_spans() {
            end += span.len;
            if offset <= end {
                return span.style;
            }
        }
        SpanStyle::default()
    }

    fn slice_spans(&self, range: Range<usize>) -> Vec<Span> {
        let mut out = Vec::new();
        let mut start = 0;
        for span in self.full_spans() {
            let end = start + span.len;
            let len = end.min(range.end).saturating_sub(start.max(range.start));
            if len > 0 {
                out.push(Span { len, style: span.style });
            }
            start = end;
        }
        out
    }

    fn set_spans(&mut self, spans: Vec<Span>) {
        let mut merged: Vec<Span> = Vec::with_capacity(spans.len());
        for span in spans.into_iter().filter(|span| span.len > 0) {
            match merged.last_mut() {
                Some(last) if last.style == span.style => last.len += span.len,
                _ => merged.push(span),
            }
        }
        if merged.iter().all(|span| span.style == SpanStyle::default()) {
            merged.clear();
        }
        self.spans = merged;
    }
}

impl Document {
    pub fn from_plain(text: &str) -> Self {
        let paragraphs: Vec<_> = text.lines().map(Paragraph::plain).collect();
        if paragraphs.is_empty() { Self::default() } else { Self { paragraphs } }
    }

    /// Puts new words in, keeping the formatting of lines that stay and giving
    /// new lines the look of the line they replace.
    pub fn with_words(&self, text: &str) -> Self {
        let mut old: Vec<Option<&Paragraph>> = self.paragraphs.iter().map(Some).collect();
        let last = self.paragraphs.len().saturating_sub(1);
        let paragraphs: Vec<Paragraph> = text
            .lines()
            .enumerate()
            .map(|(index, line)| {
                let same = old.iter_mut().find(|old| old.is_some_and(|old| old.text == line));
                if let Some(same) = same.and_then(Option::take) {
                    return same.clone();
                }
                let mut new = Paragraph::plain(line);
                if let Some(model) = self.paragraphs.get(index.min(last)) {
                    new.style = model.style.clone();
                    new.set_spans(vec![Span { len: line.len(), style: model.style_at(0) }]);
                }
                new
            })
            .collect();
        if paragraphs.is_empty() { Self::default() } else { Self { paragraphs } }
    }

    pub fn to_plain(&self) -> String {
        let lines: Vec<&str> = self.paragraphs.iter().map(|p| p.text.as_str()).collect();
        lines.join("\n")
    }

    pub fn end(&self) -> Position {
        let paragraph = self.paragraphs.len() - 1;
        Position { paragraph, offset: self.paragraphs[paragraph].text.len() }
    }

    /// Whether some words have a colour of their own, which no theme changes.
    pub fn has_own_colors(&self) -> bool {
        let mut spans = self.paragraphs.iter().flat_map(|paragraph| &paragraph.spans);
        spans.any(|span| span.style.color.is_some())
    }

    /// Changes the look of all words.
    pub fn restyle(&mut self, change: impl Fn(&mut SpanStyle)) {
        self.update_spans(Position::default()..self.end(), change);
    }

    /// Replaces a range with text and returns the caret after it. New
    /// paragraphs inherit the alignment and indents of the one they split.
    pub fn replace(&mut self, range: Range<Position>, text: &str, style: &SpanStyle) -> Position {
        let head = &self.paragraphs[range.start.paragraph];
        let tail = &self.paragraphs[range.end.paragraph];
        let paragraph_style = head.style.clone();
        let head_text = head.text[..range.start.offset].to_owned();
        let head_spans = head.slice_spans(0..range.start.offset);
        let tail_text = tail.text[range.end.offset..].to_owned();
        let tail_spans = tail.slice_spans(range.end.offset..tail.text.len());

        let normalized = text.replace("\r\n", "\n").replace('\r', "\n");
        let pieces: Vec<&str> = normalized.split('\n').collect();
        let last = pieces.len() - 1;
        let mut caret = range.start;
        let mut inserted = Vec::with_capacity(pieces.len());
        for (index, piece) in pieces.iter().enumerate() {
            let mut text = String::new();
            let mut spans = Vec::new();
            if index == 0 {
                text.push_str(&head_text);
                spans.extend(head_spans.iter().cloned());
            }
            text.push_str(piece);
            spans.push(Span { len: piece.len(), style: style.clone() });
            if index == last {
                caret = Position {
                    paragraph: range.start.paragraph + index,
                    offset: text.len(),
                };
                text.push_str(&tail_text);
                spans.extend(tail_spans.iter().cloned());
            }
            let mut paragraph =
                Paragraph { text, style: paragraph_style.clone(), spans: Vec::new() };
            paragraph.set_spans(spans);
            inserted.push(paragraph);
        }
        self.paragraphs.splice(range.start.paragraph..=range.end.paragraph, inserted);
        caret
    }

    /// Removes everything after a position and returns it. A break between two
    /// lines leaves no empty line on either side.
    pub fn split_off(&mut self, at: Position) -> Self {
        let line = &self.paragraphs[at.paragraph];
        let (text, style) = (line.text[at.offset..].to_owned(), line.style.clone());
        let (head, tail) =
            (line.slice_spans(0..at.offset), line.slice_spans(at.offset..line.text.len()));
        let mut rest = self.paragraphs.split_off(at.paragraph + 1);
        if !text.is_empty() || rest.is_empty() {
            let mut first = Paragraph { text, style, spans: Vec::new() };
            first.set_spans(tail);
            rest.insert(0, first);
        }
        if at.offset == 0 && at.paragraph > 0 {
            self.paragraphs.pop();
        } else {
            let line = &mut self.paragraphs[at.paragraph];
            line.text.truncate(at.offset);
            line.set_spans(head);
        }
        Self { paragraphs: rest }
    }

    pub fn update_spans(&mut self, range: Range<Position>, change: impl Fn(&mut SpanStyle)) {
        let (first, last) = (range.start.paragraph, range.end.paragraph);
        let paragraphs = self.paragraphs.iter_mut().enumerate();
        for (index, paragraph) in paragraphs.take(last + 1).skip(first) {
            let len = paragraph.text.len();
            let start = if index == range.start.paragraph { range.start.offset } else { 0 };
            let end = if index == range.end.paragraph { range.end.offset } else { len };
            let mut spans = paragraph.slice_spans(0..start);
            spans.extend(paragraph.slice_spans(start..end).into_iter().map(|mut span| {
                change(&mut span.style);
                span
            }));
            spans.extend(paragraph.slice_spans(end..len));
            paragraph.set_spans(spans);
        }
    }

    pub fn update_paragraphs(
        &mut self,
        range: Range<usize>,
        change: impl Fn(&mut ParagraphStyle),
    ) {
        for paragraph in &mut self.paragraphs[range] {
            change(&mut paragraph.style);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(paragraph: usize, offset: usize) -> Position {
        Position { paragraph, offset }
    }

    #[test]
    fn weights_are_kept_and_older_versions_see_bold() {
        let mut style = SpanStyle::default();
        style.set_weight(800);
        let saved = serde_json::to_value(&style).unwrap();
        assert_eq!((&saved["bold"], &saved["weight"]), (&true.into(), &800.into()));
        assert_eq!(serde_json::from_value::<SpanStyle>(saved).unwrap(), style);
        style.set_weight(300);
        assert_eq!(serde_json::to_value(&style).unwrap()["bold"], false);
        // As older versions wrote it, and still do for whatever has no weight.
        let old: SpanStyle = serde_json::from_str(r#"{"bold":true}"#).unwrap();
        assert_eq!((old.weight, old.weight_on(REGULAR)), (None, BOLD));
        assert!(serde_json::to_value(&old).unwrap().get("weight").is_none());
    }

    #[test]
    fn bold_goes_with_the_weight_of_the_theme() {
        let bold = |bold| SpanStyle { bold, ..SpanStyle::default() };
        assert_eq!([REGULAR, 300, 900].map(|theme| bold(None).weight_on(theme)), [400, 300, 900]);
        assert_eq!([REGULAR, 300, 900].map(|theme| bold(Some(true)).weight_on(theme)), [700, 700, 900]);
        assert_eq!([BOLD, 300, 900].map(|theme| bold(Some(false)).weight_on(theme)), [400, 300, 400]);
        let mut style = SpanStyle::default();
        style.set_weight(800);
        style.set_bold(false);
        assert_eq!(style.weight_on(REGULAR), REGULAR, "Ctrl+B takes the weight back");
    }

    #[test]
    fn a_document_splits_between_and_within_lines() {
        let text = "one\ntwo words\nthree";
        let split = |paragraph, offset| {
            let mut head = Document::from_plain(text);
            let tail = head.split_off(at(paragraph, offset));
            (head.to_plain(), tail.to_plain())
        };
        let parts = |head: &str, tail: &str| (head.to_owned(), tail.to_owned());
        assert_eq!(split(1, 4), parts("one\ntwo ", "words\nthree"));
        assert_eq!(split(0, 3), parts("one", "two words\nthree"));
        assert_eq!(split(1, 0), parts("one", "two words\nthree"));
        assert_eq!(split(0, 0), parts("", text));
        assert_eq!(split(2, 5), parts(text, ""));
    }

    #[test]
    fn split_keeps_paragraph_format() {
        let mut doc = Document::from_plain("alpha beta");
        doc.update_paragraphs(0..1, |style| {
            style.align = Align::Justify;
            style.indent_left = 36.0;
            style.first_line = -18.0;
        });
        let caret = doc.replace(at(0, 5)..at(0, 6), "\n", &SpanStyle::default());
        assert_eq!(caret, at(1, 0));
        assert_eq!(doc.to_plain(), "alpha\nbeta");
        assert_eq!(doc.paragraphs[0].style, doc.paragraphs[1].style);
    }

    #[test]
    fn delete_across_paragraphs_joins_them() {
        let mut doc = Document::from_plain("one\ntwo\nthree");
        let caret = doc.replace(at(0, 2)..at(2, 2), "", &SpanStyle::default());
        assert_eq!((caret, doc.to_plain().as_str()), (at(0, 2), "onree"));
    }

    #[test]
    fn bold_applies_only_to_selection_and_round_trips() {
        let mut doc = Document::from_plain("one two\nthree");
        doc.update_spans(at(0, 4)..at(1, 2), |style| style.bold = Some(true));
        assert_eq!(doc.paragraphs[0].style_at(2).bold, None);
        assert_eq!(doc.paragraphs[0].style_at(6).bold, Some(true));
        assert_eq!(doc.paragraphs[1].style_at(1).bold, Some(true));
        assert_eq!(doc.paragraphs[1].style_at(4).bold, None);
        let json = serde_json::to_string(&doc).unwrap();
        assert_eq!(serde_json::from_str::<Document>(&json).unwrap(), doc);
    }

    #[test]
    fn words_go_back_to_the_colour_of_the_theme() {
        let mut document = Document::from_plain("one two\nthree");
        let plain = document.clone();
        document.update_spans(at(0, 4)..at(1, 2), |style| style.color = Some(0xff0000));
        assert!(document.has_own_colors());
        document.restyle(|style| style.color = None);
        assert!(!document.has_own_colors());
        assert_eq!(document, plain);
    }

    #[test]
    fn new_words_keep_the_look_of_the_old() {
        let mut document = Document::from_plain("First\nSecond\nThird");
        document.update_paragraphs(1..2, |style| style.align = Align::Right);
        let second = Position { paragraph: 1, offset: 0 }..Position { paragraph: 1, offset: 6 };
        document.update_spans(second, |style| style.bold = Some(true));
        // A line inserted above must not shift formatting onto the wrong line.
        let changed = document.with_words("New\nFirst\nSecond\nThird");
        assert_eq!(changed.paragraphs[2], document.paragraphs[1]);
        assert_eq!(changed.to_plain(), "New\nFirst\nSecond\nThird");
        let corrected = document.with_words("First\nSeconds\nThird");
        assert_eq!(corrected.paragraphs[1].style.align, Align::Right);
        assert_eq!(corrected.paragraphs[1].style_at(7).bold, Some(true));
        assert_eq!(document.with_words(""), Document::default());
    }
}
