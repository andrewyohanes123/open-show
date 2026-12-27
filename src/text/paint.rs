//! Measures and paints a laid-out document with GPUI's text system.

use super::{
    layout::{Fragment, Layout, Measure, fit_scale, layout},
    model::{Document, SpanStyle, Vertical},
};
use crate::{fonts, media::tone::Brightness};
use gpui_kit::*;

/// Slides are laid out in these units and scaled to whatever shows them. All
/// are equally wide; see [`Ratio`](crate::slide::Ratio) for how high they are.
pub const SLIDE_WIDTH: f32 = 960.0;
const LINE_SPACING: f32 = 1.28;

/// What spans inherit when they do not set a property themselves.
#[derive(Clone, Debug, PartialEq)]
pub struct TextDefaults {
    pub family: SharedString,
    pub size: f32,
    pub color: u32,
    pub weight: u16,
}

impl TextDefaults {
    fn size_of(&self, style: &SpanStyle) -> f32 {
        style.size.unwrap_or(self.size)
    }

    pub fn weight_of(&self, style: &SpanStyle) -> u16 {
        style.weight_on(self.weight)
    }

    pub fn family_of(&self, style: &SpanStyle) -> SharedString {
        style.family.clone().map_or(self.family.clone(), SharedString::from)
    }

    fn font_of(&self, style: &SpanStyle) -> Font {
        let mut font = font(self.family_of(style));
        font.weight = FontWeight(self.weight_of(style).into());
        if style.italic {
            font.style = FontStyle::Italic;
        }
        font
    }

    fn color_of(&self, style: &SpanStyle) -> u32 {
        style.color.unwrap_or(self.color)
    }
}

/// Measures in slide points. `shrink` is the auto-fit factor.
pub struct WindowMeasure<'a> {
    pub window: &'a Window,
    pub defaults: &'a TextDefaults,
    pub shrink: f32,
}

fn shape(
    window: &Window,
    text: &str,
    size: f32,
    font: Font,
    color: Hsla,
    underline: bool,
) -> ShapedLine {
    fonts::prepare(&font, window.text_system());
    let run = TextRun {
        len: text.len(),
        font,
        color,
        background_color: None,
        underline: underline.then(|| UnderlineStyle {
            color: Some(color),
            thickness: px((size / 16.0).max(1.0)),
            wavy: false,
        }),
        strikethrough: None,
    };
    window.text_system().shape_line(text.to_owned().into(), px(size), &[run], None)
}

impl Measure for WindowMeasure<'_> {
    fn width(&mut self, text: &str, style: &SpanStyle) -> f32 {
        if text.is_empty() {
            return 0.0;
        }
        let size = self.defaults.size_of(style) * self.shrink;
        let font = self.defaults.font_of(style);
        f32::from(shape(self.window, text, size, font, black(), false).width())
    }

    fn line_height(&mut self, style: &SpanStyle) -> f32 {
        self.defaults.size_of(style) * self.shrink * LINE_SPACING
    }
}

pub fn layout_in_window(
    document: &Document,
    width: f32,
    defaults: &TextDefaults,
    shrink: f32,
    window: &Window,
) -> Layout {
    layout(document, width, &mut WindowMeasure { window, defaults, shrink })
}

/// A place for text, in slide points.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TextArea {
    pub width: f32,
    pub height: f32,
    pub vertical: Vertical,
    /// Song lines rather shrink a little than wrap.
    pub keep_lines: bool,
    /// How much larger than chosen the text may get to fill the area.
    pub most: f32,
}

impl TextArea {
    /// How far below the top of the area its text starts.
    pub fn top(&self, layout: &Layout) -> f32 {
        let spare = (self.height - layout.height).max(0.0);
        match self.vertical {
            Vertical::Top => 0.0,
            Vertical::Middle => spare / 2.0,
            Vertical::Bottom => spare,
        }
    }
}

/// Lays the document out at the largest size that fits the area. Returns the
/// layout and its size compared to the chosen one.
pub fn layout_text(
    document: &Document,
    area: TextArea,
    defaults: &TextDefaults,
    window: &Window,
) -> (Layout, f32) {
    let TextArea { width, height, keep_lines, most, .. } = area;
    let shrink = fit_scale(document, (width, height), most, keep_lines, |shrink, document, width| {
        layout_in_window(document, width, defaults, shrink, window)
    });
    (layout_in_window(document, width, defaults, shrink, window), shrink)
}

/// Where and how large to paint a layout.
#[derive(Clone, Copy)]
pub struct Placement {
    pub origin: Point<Pixels>,
    /// Screen pixels per slide point.
    pub zoom: f32,
    pub shrink: f32,
    pub shadow: bool,
    /// Width in slide points and colour of a line around the letters.
    pub outline: Option<(f32, u32)>,
    pub brightness: Brightness,
}

/// Steps from a letter to its copies that together make a line around it.
/// GPUI has no such line of its own.
fn around(radius: f32) -> impl Iterator<Item = Point<Pixels>> {
    // A multiple of four, for the same width on every side.
    let steps = (std::f32::consts::TAU * radius / 1.5).ceil() as usize;
    let steps = steps.clamp(8, 32).next_multiple_of(4);
    // Thin strokes would leave a gap inside a wide line.
    let rings = if radius > 3.0 { 2 } else { 1 };
    (1..=rings).flat_map(move |ring| {
        let reach = radius * ring as f32 / rings as f32;
        (0..steps).map(move |step| {
            let angle = std::f32::consts::TAU * step as f32 / steps as f32;
            point(px(angle.cos() * reach), px(angle.sin() * reach))
        })
    })
}

pub fn paint_layout(
    document: &Document,
    layout: &Layout,
    defaults: &TextDefaults,
    placement: Placement,
    window: &mut Window,
    cx: &mut App,
) {
    let Placement { origin, zoom, shrink, shadow, outline, brightness } = placement;
    // Everything under the letters comes first, or it would cover the letters
    // before it.
    let passes = if shadow || outline.is_some() { &[true, false][..] } else { &[false] };
    for &under in passes {
        for line in &layout.lines {
            let text = &document.paragraphs[line.paragraph].text;
            // Spaces at the end of a line hang outside it and stay invisible.
            let words = |fragment: &Fragment| !text[fragment.range.clone()].trim().is_empty();
            let shown = line.fragments.iter().rposition(words).map_or(0, |last| last + 1);
            for fragment in &line.fragments[..shown] {
                let piece = &text[fragment.range.clone()];
                let blank = piece.trim().is_empty();
                if blank && (under || !fragment.style.underline) {
                    continue;
                }
                let size = defaults.size_of(&fragment.style) * shrink * zoom;
                let height = size * LINE_SPACING;
                let at = origin
                    + point(
                        px(fragment.x * zoom),
                        // Mixed sizes on one line share its bottom edge.
                        px((line.y + line.height) * zoom - height),
                    );
                let color = rgb(brightness.of_words(defaults.color_of(&fragment.style))).into();
                if blank {
                    // Justified gaps are wider than the spaces inside them.
                    let thickness = px((size / 16.0).max(1.0));
                    let bounds = Bounds::new(
                        at + point(px(0.0), px(height * 0.86)),
                        size_of(fragment.width * zoom, thickness),
                    );
                    window.paint_quad(fill(bounds, color));
                    continue;
                }
                let piece = piece.trim_end_matches('\t');
                let font = defaults.font_of(&fragment.style);
                let mut paint = |line: &ShapedLine, at: Point<Pixels>, window: &mut Window| {
                    let _ = line.paint(at, px(height), TextAlign::Left, None, window, cx);
                };
                if !under {
                    let shaped = shape(window, piece, size, font, color, fragment.style.underline);
                    paint(&shaped, at, window);
                    continue;
                }
                let radius = outline.map_or(0.0, |(width, _)| (width * shrink * zoom).max(0.5));
                if shadow {
                    let offset = px((size * 0.045).max(0.5) + radius);
                    let under =
                        shape(window, piece, size, font.clone(), black().opacity(0.6), false);
                    paint(&under, at + point(offset, offset), window);
                }
                if let Some((_, color)) = outline {
                    let color = rgb(brightness.of_words(color)).into();
                    let line = shape(window, piece, size, font, color, fragment.style.underline);
                    for step in around(radius) {
                        paint(&line, at + step, window);
                    }
                }
            }
        }
    }
}

fn size_of(width: f32, height: Pixels) -> Size<Pixels> {
    size(px(width), height)
}

#[cfg(test)]
mod tests {
    // Named imports: GPUI's glob would shadow the built-in `#[test]`.
    use super::around;

    #[test]
    fn a_line_around_letters_is_closed_at_any_width() {
        for radius in [0.5_f32, 2.0, 6.0, 16.0] {
            let steps: Vec<(f32, f32)> =
                around(radius).map(|step| (step.x.into(), step.y.into())).collect();
            let far = |(x, y): &(f32, f32)| x.hypot(*y);
            assert!(steps.iter().all(|step| far(step) <= radius + 0.01), "{radius}");
            let outer: Vec<_> = steps.iter().filter(|step| far(step) > radius - 0.01).collect();
            assert!((8..=32).contains(&outer.len()), "{radius}");
            // No side is left out.
            for side in [(1.0, 0.0), (-1.0, 0.0), (0.0, 1.0), (0.0, -1.0)] {
                let reach = |(x, y): &&(f32, f32)| x * side.0 + y * side.1;
                let most = outer.iter().map(reach).fold(0.0, f32::max);
                assert!(most > radius * 0.97, "{radius} {side:?}");
            }
        }
    }
}
