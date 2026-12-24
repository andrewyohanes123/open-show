//! Line breaking, alignment and justification.
//!
//! GPUI has no justified alignment, so lines are placed here as separate
//! fragments (words and tabs), each with its own x offset. Measuring goes
//! through [`Measure`], which keeps this independent of a window.

use super::model::{Align, Document, Paragraph, Position, SpanStyle};
use std::ops::Range;

/// Distance between default tab stops, in slide points.
pub const DEFAULT_TAB: f32 = 48.0;
const MIN_COLUMN: f32 = 24.0;

pub trait Measure {
    fn width(&mut self, text: &str, style: &SpanStyle) -> f32;
    fn line_height(&mut self, style: &SpanStyle) -> f32;
}

/// A run of text in one style, placed on a line.
#[derive(Clone, Debug, PartialEq)]
pub struct Fragment {
    pub range: Range<usize>,
    pub style: SpanStyle,
    pub x: f32,
    pub width: f32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    pub paragraph: usize,
    /// Bytes of the paragraph on this line, including trailing spaces.
    pub range: Range<usize>,
    pub y: f32,
    pub height: f32,
    /// Where the caret sits on an empty line.
    pub start_x: f32,
    pub fragments: Vec<Fragment>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Layout {
    pub lines: Vec<Line>,
    pub height: f32,
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Word,
    Space,
    Tab,
}

struct Token {
    kind: Kind,
    range: Range<usize>,
    pieces: Vec<(Range<usize>, SpanStyle, f32)>,
    width: f32,
}

pub fn layout(document: &Document, width: f32, measure: &mut impl Measure) -> Layout {
    let mut out = Layout::default();
    for (index, paragraph) in document.paragraphs.iter().enumerate() {
        layout_paragraph(index, paragraph, width, measure, &mut out);
    }
    out
}

/// How much smaller text may get to spare a line of poetry from wrapping.
const KEEP_LINES: f32 = 0.82;

/// The largest scale between `low` and `high` at which the layout is good.
fn largest_scale(low: f32, high: f32, mut good: impl FnMut(f32) -> bool) -> Option<f32> {
    if good(high) {
        return Some(high);
    }
    let (mut low, mut high, mut found) = (low, high, None);
    for _ in 0..8 {
        let middle = (low + high) / 2.0;
        if good(middle) {
            (low, found) = (middle, Some(middle));
        } else {
            high = middle;
        }
    }
    found
}

/// The largest scale, up to `most`, at which the document fits the box. With
/// `keep_lines`, song lines that would wrap by a word or two make the text a
/// little smaller instead, unless someone chose its size.
pub fn fit_scale(
    document: &Document,
    (width, height): (f32, f32),
    most: f32,
    keep_lines: bool,
    mut measure_at: impl FnMut(f32, &Document, f32) -> Layout,
) -> f32 {
    /// Smaller than this nobody could read it anyway.
    const LEAST: f32 = 0.2;
    let mut scale =
        largest_scale(LEAST, 1.0, |scale| measure_at(scale, document, width).height <= height)
            .unwrap_or(LEAST);
    if scale == 1.0 && most > 1.0 {
        // Growing may wrap a line, but never tear a word apart.
        let good = |scale| {
            let layout = measure_at(scale, document, width);
            layout.height <= height && !layout.breaks_words(document)
        };
        scale = largest_scale(1.0, most, good).unwrap_or(1.0);
    }
    let lines = document.paragraphs.len();
    let mut spans = document.paragraphs.iter().flat_map(|paragraph| &paragraph.spans);
    if !keep_lines || lines < 2 || spans.any(|span| span.style.size.is_some()) {
        return scale;
    }
    let whole = |scale| measure_at(scale, document, width).lines.len() == lines;
    largest_scale(scale * KEEP_LINES, scale, whole).unwrap_or(scale)
}

fn tokenize(paragraph: &Paragraph, measure: &mut impl Measure) -> Vec<Token> {
    let text = &paragraph.text;
    let mut bounds: Vec<(Kind, Range<usize>)> = Vec::new();
    for (at, c) in text.char_indices() {
        let kind = match c {
            '\t' => Kind::Tab,
            ' ' => Kind::Space,
            _ => Kind::Word,
        };
        let end = at + c.len_utf8();
        match bounds.last_mut() {
            Some((last, range)) if *last == kind && kind != Kind::Tab => range.end = end,
            _ => bounds.push((kind, at..end)),
        }
    }
    let spans = paragraph.full_spans();
    bounds
        .into_iter()
        .map(|(kind, range)| {
            let mut pieces = Vec::new();
            let mut start = 0;
            for span in &spans {
                let piece = start.max(range.start)..(start + span.len).min(range.end);
                start += span.len;
                if piece.start < piece.end {
                    let width = match kind {
                        Kind::Tab => 0.0,
                        _ => measure.width(&text[piece.clone()], &span.style),
                    };
                    pieces.push((piece, span.style.clone(), width));
                }
            }
            let width = pieces.iter().map(|piece| piece.2).sum();
            Token { kind, range, pieces, width }
        })
        .collect()
}

fn next_tab(x: f32, stops: &[f32]) -> f32 {
    let after = stops.iter().copied().filter(|stop| *stop > x + 0.5).fold(f32::MAX, f32::min);
    if after < f32::MAX { after } else { ((x / DEFAULT_TAB).floor() + 1.0) * DEFAULT_TAB }
}

fn layout_paragraph(
    index: usize,
    paragraph: &Paragraph,
    width: f32,
    measure: &mut impl Measure,
    out: &mut Layout,
) {
    let style = &paragraph.style;
    let right = (width - style.indent_right).max(MIN_COLUMN);
    let left = style.indent_left.clamp(0.0, right - MIN_COLUMN);
    let first = (style.indent_left + style.first_line).clamp(0.0, right - MIN_COLUMN);

    let mut tokens = tokenize(paragraph, measure);
    split_long_words(paragraph, &mut tokens, right - left.max(first), measure);

    let mut start = 0;
    let mut is_first = true;
    loop {
        let origin = if is_first { first } else { left };
        let mut x = origin;
        let mut placed: Vec<(usize, f32)> = Vec::new();
        let mut end = start;
        while let Some(token) = tokens.get(end) {
            let next = match token.kind {
                Kind::Tab => next_tab(x, &style.tab_stops),
                _ => x + token.width,
            };
            // Trailing spaces may hang past the margin; anything else wraps.
            if token.kind != Kind::Space && next > right + 0.01 && end > start {
                break;
            }
            placed.push((end, x));
            x = next;
            end += 1;
        }
        let is_last = end >= tokens.len();
        let range = match (tokens.get(start), end.checked_sub(1).and_then(|i| tokens.get(i))) {
            (Some(a), Some(b)) if end > start => a.range.start..b.range.end,
            _ => paragraph.text.len()..paragraph.text.len(),
        };

        let visible = placed
            .iter()
            .rposition(|(i, _)| tokens[*i].kind != Kind::Space)
            .map_or(0, |last| last + 1);
        let used = placed[..visible]
            .last()
            .map_or(origin, |(i, at)| if tokens[*i].kind == Kind::Tab { x } else { at + tokens[*i].width });
        let free = (right - used).max(0.0);
        // Spaces before a tab belong to a fixed column and must not stretch.
        let after_tab = placed[..visible]
            .iter()
            .rposition(|(i, _)| tokens[*i].kind == Kind::Tab)
            .map_or(0, |tab| tab + 1);
        let gaps = placed[after_tab..visible]
            .iter()
            .filter(|(i, _)| tokens[*i].kind == Kind::Space)
            .count();
        let (shift, stretch) = match style.align {
            Align::Left => (0.0, 0.0),
            Align::Center => (free / 2.0, 0.0),
            Align::Right => (free, 0.0),
            Align::Justify if is_last || gaps == 0 => (0.0, 0.0),
            Align::Justify => (0.0, free / gaps as f32),
        };

        let mut fragments = Vec::new();
        let mut extra = 0.0;
        for (slot, (i, at)) in placed.iter().enumerate() {
            let token = &tokens[*i];
            let mut piece_x = at + shift + extra;
            let stretches = token.kind == Kind::Space && slot >= after_tab && slot < visible;
            let count = token.pieces.len();
            for (n, (range, style, piece_width)) in token.pieces.iter().enumerate() {
                let mut width = *piece_width;
                if token.kind == Kind::Tab {
                    width = placed.get(slot + 1).map_or(x, |(_, next)| *next) - at;
                } else if stretches && n + 1 == count {
                    width += stretch;
                }
                fragments.push(Fragment {
                    range: range.clone(),
                    style: style.clone(),
                    x: piece_x,
                    width,
                });
                piece_x += width;
            }
            if stretches {
                extra += stretch;
            }
        }

        let height = if fragments.is_empty() {
            measure.line_height(&paragraph.style_at(range.start))
        } else {
            fragments.iter().map(|f| measure.line_height(&f.style)).fold(0.0, f32::max)
        };
        out.lines.push(Line {
            paragraph: index,
            range,
            y: out.height,
            height,
            start_x: origin + shift,
            fragments,
        });
        out.height += height;
        if is_last {
            return;
        }
        start = end;
        is_first = false;
    }
}

/// Breaks any word wider than the column so it can never overflow the slide.
fn split_long_words(
    paragraph: &Paragraph,
    tokens: &mut Vec<Token>,
    column: f32,
    measure: &mut impl Measure,
) {
    if tokens.iter().all(|t| t.kind != Kind::Word || t.width <= column) {
        return;
    }
    let mut out = Vec::with_capacity(tokens.len());
    for token in tokens.drain(..) {
        if token.kind != Kind::Word || token.width <= column {
            out.push(token);
            continue;
        }
        let mut part = Token {
            kind: Kind::Word,
            range: token.range.start..token.range.start,
            pieces: Vec::new(),
            width: 0.0,
        };
        for (range, style, _) in token.pieces {
            for (offset, c) in paragraph.text[range.clone()].char_indices() {
                let at = range.start + offset;
                let char_range = at..at + c.len_utf8();
                let width = measure.width(&paragraph.text[char_range.clone()], &style);
                if part.width + width > column && part.width > 0.0 {
                    let next = Token {
                        kind: Kind::Word,
                        range: at..at,
                        pieces: Vec::new(),
                        width: 0.0,
                    };
                    out.push(std::mem::replace(&mut part, next));
                }
                part.range.end = char_range.end;
                part.width += width;
                match part.pieces.last_mut() {
                    Some((last, last_style, total)) if *last_style == style => {
                        last.end = char_range.end;
                        *total += width;
                    }
                    _ => part.pieces.push((char_range, style.clone(), width)),
                }
            }
        }
        out.push(part);
    }
    *tokens = out;
}

impl Layout {
    /// Whether a word was too long for its line and goes on in the next.
    fn breaks_words(&self, document: &Document) -> bool {
        self.lines.iter().any(|line| {
            let (before, after) = document.paragraphs[line.paragraph].text.split_at(line.range.end);
            let open = |c: Option<char>| c.is_some_and(|c| c != ' ' && c != '\t');
            open(before.chars().next_back()) && open(after.chars().next())
        })
    }

    pub fn line_index(&self, position: Position) -> usize {
        // The end of a wrapped line and the start of the next share an offset;
        // the caret belongs to the later line.
        self.lines
            .iter()
            .rposition(|line| {
                line.paragraph == position.paragraph && line.range.start <= position.offset
            })
            .unwrap_or(0)
    }

    pub fn caret_x(
        &self,
        position: Position,
        document: &Document,
        measure: &mut impl Measure,
    ) -> f32 {
        let line = &self.lines[self.line_index(position)];
        let text = &document.paragraphs[position.paragraph].text;
        for fragment in &line.fragments {
            if position.offset < fragment.range.end {
                let before = fragment.range.start..position.offset.max(fragment.range.start);
                let natural = measure.width(&text[fragment.range.clone()], &fragment.style);
                let partial = measure.width(&text[before], &fragment.style);
                let ratio = if natural > 0.0 { partial / natural } else { 0.0 };
                return fragment.x + fragment.width * ratio;
            }
        }
        line.fragments.last().map_or(line.start_x, |last| last.x + last.width)
    }

    /// The caret position nearest to a point.
    pub fn hit_test(
        &self,
        x: f32,
        y: f32,
        document: &Document,
        measure: &mut impl Measure,
    ) -> Position {
        let index = self
            .lines
            .iter()
            .position(|line| y < line.y + line.height)
            .unwrap_or(self.lines.len().saturating_sub(1));
        let Some(line) = self.lines.get(index) else { return Position::default() };
        let text = &document.paragraphs[line.paragraph].text;
        let wraps = self.lines.get(index + 1).is_some_and(|next| next.paragraph == line.paragraph);
        let mut best = (f32::MAX, line.range.start);
        for offset in text[line.range.clone()]
            .char_indices()
            .map(|(at, _)| line.range.start + at)
            .chain((!wraps).then_some(line.range.end))
        {
            let caret = Position { paragraph: line.paragraph, offset };
            let distance = (self.caret_x(caret, document, measure) - x).abs();
            if distance < best.0 {
                best = (distance, offset);
            }
        }
        Position { paragraph: line.paragraph, offset: best.1 }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every character is 10 wide (20 in bold) and lines are 20 high.
    struct Fixed;
    impl Measure for Fixed {
        fn width(&mut self, text: &str, style: &SpanStyle) -> f32 {
            text.chars().count() as f32 * if style.bold == Some(true) { 20.0 } else { 10.0 }
        }
        fn line_height(&mut self, style: &SpanStyle) -> f32 {
            style.size.unwrap_or(20.0)
        }
    }

    fn doc(text: &str, align: Align) -> Document {
        let mut doc = Document::from_plain(text);
        let count = doc.paragraphs.len();
        doc.update_paragraphs(0..count, |style| style.align = align);
        doc
    }

    fn edges(document: &Document, line: &Line) -> (f32, f32) {
        let text = &document.paragraphs[line.paragraph].text;
        let words: Vec<_> =
            line.fragments.iter().filter(|f| !text[f.range.clone()].trim().is_empty()).collect();
        let last = words.last().unwrap();
        (words[0].x, last.x + last.width)
    }

    /// Lays out as if every character were `scale` times as wide.
    fn scaled(scale: f32, document: &Document, width: f32) -> Layout {
        let mut out = layout(document, width / scale, &mut Fixed);
        out.height *= scale;
        out
    }

    #[test]
    fn song_lines_shrink_a_little_rather_than_wrap() {
        let mut song = doc("aaa bbb ccc\nddd", Align::Center);
        let scale = fit_scale(&song, (100.0, 500.0), 1.0, true, scaled);
        assert!((0.88..=100.0 / 110.0).contains(&scale), "{scale}");
        // Too long to rescue, a chosen size, and prose all stay as they are.
        assert_eq!(fit_scale(&song, (70.0, 500.0), 1.0, true, scaled), 1.0);
        let prose = doc("aaa bbb ccc", Align::Center);
        assert_eq!(fit_scale(&prose, (100.0, 500.0), 1.0, true, scaled), 1.0);
        let style = SpanStyle { size: Some(20.0), ..SpanStyle::default() };
        song.paragraphs[0].spans = vec![crate::text::model::Span { len: 11, style }];
        assert_eq!(fit_scale(&song, (100.0, 500.0), 1.0, true, scaled), 1.0);
    }

    #[test]
    fn text_grows_into_a_larger_box_without_tearing_words() {
        let fit = |text: &str, height: f32| {
            fit_scale(&doc(text, Align::Center), (100.0, height), 1.5, true, scaled)
        };
        assert_eq!(fit("aaa\nbbb", 500.0), 1.5);
        // Two lines of 20 points each, then the box is full.
        assert!((1.24..=1.25).contains(&fit("aaa\nbbb", 50.0)));
        // Eight letters of ten points can only grow to the width of the box.
        assert!((1.24..=1.25).contains(&fit("abcdefgh\nb", 500.0)));
        // Lines stay whole at a small price, but not at a large one.
        assert!((1.41..=1.43).contains(&fit("aaa bbb\nccc", 500.0)));
        assert_eq!(fit("aaa bbb ccc\nddd", 500.0), 1.5);
        assert_eq!(fit("aaaaaaaaaaaa", 500.0), 1.0);
        assert!(fit("aaa\nbbb", 20.0) <= 0.5);
    }

    #[test]
    fn justified_lines_fill_the_column_except_the_last() {
        let doc = doc("aaa bbb ccc ddd eee", Align::Justify);
        let layout = layout(&doc, 125.0, &mut Fixed);
        assert_eq!(layout.lines.len(), 2);
        let (left, right) = edges(&doc, &layout.lines[0]);
        assert!((left, right) == (0.0, 125.0), "{left} {right}");
        assert_eq!(edges(&doc, &layout.lines[1]), (0.0, 70.0));
    }

    #[test]
    fn alignment_respects_both_indents() {
        for (align, expected) in [
            (Align::Left, (20.0, 60.0)),
            (Align::Center, (75.0, 115.0)),
            (Align::Right, (130.0, 170.0)),
        ] {
            let mut doc = doc("abcd", align);
            doc.update_paragraphs(0..1, |style| {
                style.indent_left = 20.0;
                style.indent_right = 30.0;
            });
            let layout = layout(&doc, 200.0, &mut Fixed);
            assert_eq!(edges(&doc, &layout.lines[0]), expected, "{align:?}");
        }
    }

    #[test]
    fn hanging_indent_moves_only_the_first_line() {
        let mut doc = doc("aaa bbb ccc ddd", Align::Left);
        doc.update_paragraphs(0..1, |style| {
            style.indent_left = 40.0;
            style.first_line = -40.0;
        });
        let layout = layout(&doc, 120.0, &mut Fixed);
        let starts: Vec<f32> = layout.lines.iter().map(|line| line.fragments[0].x).collect();
        assert_eq!(starts, [0.0, 40.0]);
    }

    #[test]
    fn tabs_use_custom_stops_then_defaults() {
        let mut doc = doc("a\tb\tc", Align::Left);
        doc.update_paragraphs(0..1, |style| style.tab_stops = vec![70.0]);
        let layout = layout(&doc, 400.0, &mut Fixed);
        let xs: Vec<f32> = layout.lines[0].fragments.iter().map(|f| f.x).collect();
        assert_eq!(xs, [0.0, 10.0, 70.0, 80.0, 96.0]);
    }

    #[test]
    fn long_words_break_instead_of_overflowing() {
        let doc = doc("abcdefghijkl", Align::Left);
        let layout = layout(&doc, 50.0, &mut Fixed);
        assert_eq!(layout.lines.len(), 3);
        assert!(layout.lines.iter().all(|line| edges(&doc, line).1 <= 50.0));
    }

    #[test]
    fn hit_testing_is_the_inverse_of_caret_placement() {
        let mut doc = doc("aaa bbb ccc ddd\n\nlast é line", Align::Justify);
        doc.update_spans(
            Position { paragraph: 0, offset: 5 }..Position { paragraph: 0, offset: 9 },
            |style| style.bold = Some(true),
        );
        let layout = layout(&doc, 130.0, &mut Fixed);
        for (paragraph, p) in doc.paragraphs.iter().enumerate() {
            for offset in p.text.char_indices().map(|(at, _)| at).chain([p.text.len()]) {
                let position = Position { paragraph, offset };
                let line = &layout.lines[layout.line_index(position)];
                let x = layout.caret_x(position, &doc, &mut Fixed);
                assert_eq!(layout.hit_test(x, line.y + 1.0, &doc, &mut Fixed), position);
            }
        }
    }

    #[test]
    fn oversized_text_scales_down_to_fit() {
        let doc = doc("a\nb\nc\nd", Align::Center);
        let at = |scale: f32, doc: &Document, width: f32| {
            let mut out = layout(doc, width, &mut Fixed);
            out.height *= scale;
            out
        };
        assert_eq!(fit_scale(&doc, (100.0, 80.0), 1.0, true, at), 1.0);
        let scale = fit_scale(&doc, (100.0, 40.0), 1.0, true, at);
        assert!(scale <= 0.5 && scale > 0.48, "{scale}");
    }
}
