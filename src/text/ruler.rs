//! The horizontal ruler above the editor: indents and tab stops for the
//! selected paragraphs.

use super::{editor::RichEditor, model::ParagraphStyle};
use gpui_kit::{prelude::*, *};

pub const HEIGHT: f32 = 30.0;
/// Room on both sides so markers at the very edge can still be grabbed.
pub const GUTTER: f32 = 10.0;
/// Text must keep at least this much room between the indents.
const MIN_TEXT: f32 = 48.0;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Unit {
    #[default]
    Centimetres,
    Inches,
}

impl Unit {
    /// Slide points per unit; a slide is ten inches wide.
    pub fn points(self) -> f32 {
        match self {
            Unit::Centimetres => 96.0 / 2.54,
            Unit::Inches => 96.0,
        }
    }

    fn divisions(self) -> usize {
        match self {
            Unit::Centimetres => 4,
            Unit::Inches => 8,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Unit::Centimetres => "cm",
            Unit::Inches => "in",
        }
    }

    fn snap(self, value: f32) -> f32 {
        let step = self.points() / self.divisions() as f32;
        (value / step).round() * step
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Marker {
    FirstLine,
    /// Moves the first line along, keeping its offset.
    Left,
    /// Moves the body only, so the first line stays put.
    Hanging,
    Right,
    /// Carries the stop's current position.
    Tab(f32),
}

/// Finds the marker under a point. `x` and `reach` are in slide points and
/// `y` runs from 0 at the top of the ruler to 1 at the bottom.
pub fn marker_at(style: &ParagraphStyle, width: f32, x: f32, y: f32, reach: f32) -> Option<Marker> {
    let first = style.indent_left + style.first_line;
    let candidates: &[(Marker, f32)] = if y < 0.4 {
        &[(Marker::FirstLine, first)]
    } else if y < 0.75 {
        &[(Marker::Hanging, style.indent_left), (Marker::Right, width - style.indent_right)]
    } else {
        &[(Marker::Left, style.indent_left), (Marker::Right, width - style.indent_right)]
    };
    let nearest = |items: &mut dyn Iterator<Item = (Marker, f32)>| {
        items
            .map(|(marker, at)| (marker, (at - x).abs()))
            .filter(|(_, distance)| *distance <= reach)
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(marker, _)| marker)
    };
    nearest(&mut candidates.iter().copied())
        .or_else(|| nearest(&mut style.tab_stops.iter().map(|&stop| (Marker::Tab(stop), stop))))
}

/// Applies a drag to one paragraph and returns the marker to keep dragging.
pub fn drag(style: &mut ParagraphStyle, marker: Marker, x: f32, width: f32, unit: Unit) -> Marker {
    let x = unit.snap(x.clamp(0.0, width));
    let limit = (width - style.indent_right - MIN_TEXT).max(0.0);
    match marker {
        Marker::FirstLine => style.first_line = x.min(limit) - style.indent_left,
        Marker::Left => {
            // The first line may hang left of the body but not off the slide.
            style.indent_left = x.min(limit).max(-style.first_line.min(0.0));
        }
        Marker::Hanging => {
            let first = style.indent_left + style.first_line;
            style.indent_left = x.min(limit);
            style.first_line = first - style.indent_left;
        }
        Marker::Right => {
            let furthest = style.indent_left.max(style.indent_left + style.first_line);
            style.indent_right = (width - x).clamp(0.0, (width - furthest - MIN_TEXT).max(0.0));
        }
        Marker::Tab(from) => {
            style.tab_stops.retain(|stop| (stop - from).abs() > 0.5 && (stop - x).abs() > 0.5);
            style.tab_stops.push(x);
            style.tab_stops.sort_by(f32::total_cmp);
            return Marker::Tab(x);
        }
    }
    marker
}

pub struct Ruler {
    editor: Entity<RichEditor>,
    pub unit: Unit,
    dragging: Option<Marker>,
    bounds: Bounds<Pixels>,
    _observer: Subscription,
}

impl Ruler {
    pub fn new(editor: Entity<RichEditor>, cx: &mut Context<Self>) -> Self {
        let observer = cx.observe(&editor, |_, _, cx| cx.notify());
        Self {
            editor,
            unit: Unit::default(),
            dragging: None,
            bounds: Bounds::default(),
            _observer: observer,
        }
    }

    fn locate(&self, position: Point<Pixels>, cx: &App) -> (f32, f32) {
        let zoom = self.editor.read(cx).zoom();
        let local = position - self.bounds.origin;
        ((f32::from(local.x) - GUTTER) / zoom, f32::from(local.y) / HEIGHT)
    }

    fn mouse_down(&mut self, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        // Keep the keyboard in the editor, so undo works right after a drag.
        window.prevent_default();
        let (x, y) = self.locate(event.position, cx);
        let editor = self.editor.read(cx);
        let (width, reach) = (editor.text_width(), 7.0 / editor.zoom());
        let marker = marker_at(&editor.paragraph_style(), width, x, y, reach);
        // Pressing an empty spot sets a new tab stop, ready to be dragged.
        let marker = marker.unwrap_or_else(|| Marker::Tab(self.unit.snap(x)));
        self.editor.update(cx, |editor, cx| editor.begin_group(cx));
        self.dragging = Some(marker);
        self.apply(x, cx);
    }

    fn mouse_move(&mut self, event: &MouseMoveEvent, _: &mut Window, cx: &mut Context<Self>) {
        if self.dragging.is_some() && event.pressed_button == Some(MouseButton::Left) {
            let (x, _) = self.locate(event.position, cx);
            self.apply(x, cx);
        }
    }

    fn mouse_up(&mut self, event: &MouseUpEvent, _: &mut Window, cx: &mut Context<Self>) {
        let Some(marker) = self.dragging.take() else { return };
        let (_, y) = self.locate(event.position, cx);
        self.editor.update(cx, |editor, cx| {
            // Dragging a tab stop off the ruler removes it.
            if let Marker::Tab(at) = marker
                && !(-0.5..=1.5).contains(&y)
            {
                editor.update_paragraphs(cx, |style| {
                    style.tab_stops.retain(|stop| (stop - at).abs() > 0.5);
                });
            }
            editor.end_group(cx);
        });
        cx.notify();
    }

    fn apply(&mut self, x: f32, cx: &mut Context<Self>) {
        let Some(marker) = self.dragging else { return };
        let unit = self.unit;
        let mut next = marker;
        self.editor.update(cx, |editor, cx| {
            let width = editor.text_width();
            // Every selected paragraph takes the same absolute position.
            next = drag(&mut editor.paragraph_style(), marker, x, width, unit);
            editor.update_paragraphs(cx, move |style| {
                drag(style, marker, x, width, unit);
            });
        });
        self.dragging = Some(next);
        cx.notify();
    }
}

fn triangle(tip: Point<Pixels>, down: bool, color: Hsla, window: &mut Window) {
    let rise = px(if down { -7.0 } else { 7.0 });
    let mut path = PathBuilder::fill();
    path.move_to(tip);
    path.line_to(tip + point(px(6.0), rise));
    path.line_to(tip + point(px(-6.0), rise));
    path.close();
    if let Ok(path) = path.build() {
        window.paint_path(path, color);
    }
}

impl Render for Ruler {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = crate::ui::palette::palette();
        let editor = self.editor.read(cx);
        let (zoom, width, unit) = (editor.zoom(), editor.text_width(), self.unit);
        let style = editor.paragraph_style();
        let this = cx.entity();
        div()
            .id("ruler")
            .h(px(HEIGHT))
            .w(px(width * zoom + 2.0 * GUTTER))
            .bg(rgb(palette.field))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::mouse_down))
            .on_mouse_move(cx.listener(Self::mouse_move))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::mouse_up))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::mouse_up))
            .child(
                canvas(
                    move |bounds, _, cx| this.update(cx, |ruler, _| ruler.bounds = bounds),
                    move |bounds, _, window, cx| {
                        let at =
                            |x: f32, y: f32| bounds.origin + point(px(x * zoom + GUTTER), px(y));
                        let ink: Hsla = rgb(palette.muted).into();
                        let (left, right) = (style.indent_left, width - style.indent_right);
                        window.paint_quad(fill(
                            Bounds::from_corners(at(left, 9.0), at(right, 21.0)),
                            rgb(palette.raised),
                        ));
                        let step = unit.points() / unit.divisions() as f32;
                        for tick in 0..=(width / step) as usize {
                            let major = tick % unit.divisions() == 0;
                            let x = tick as f32 * step;
                            if major && tick > 0 {
                                let label = (tick / unit.divisions()).to_string();
                                let run = TextRun {
                                    len: label.len(),
                                    font: window.text_style().font(),
                                    color: ink,
                                    ..TextRun::default()
                                };
                                let line = window.text_system().shape_line(
                                    label.into(),
                                    px(9.0),
                                    &[run],
                                    None,
                                );
                                let half = line.width() / 2.0;
                                let _ = line.paint(
                                    at(x, 9.0) - point(half, px(0.0)),
                                    px(12.0),
                                    TextAlign::Left,
                                    None,
                                    window,
                                    cx,
                                );
                            } else if !major {
                                let tick = Bounds::new(at(x, 13.5), size(px(1.0), px(3.0)));
                                window.paint_quad(fill(tick, ink.opacity(0.6)));
                            }
                        }
                        let accent: Hsla = rgb(palette.accent).into();
                        triangle(at(left + style.first_line, 9.0), true, accent, window);
                        triangle(at(left, 15.0), false, accent, window);
                        let handle = at(left, 23.0) - point(px(6.0), px(0.0));
                        window.paint_quad(fill(Bounds::new(handle, size(px(12.0), px(5.0))), accent));
                        triangle(at(right, 21.0), false, accent, window);
                        for &stop in &style.tab_stops {
                            let foot = at(stop, 26.0);
                            let color: Hsla = rgb(palette.text).into();
                            window.paint_quad(fill(
                                Bounds::new(foot - point(px(0.0), px(6.0)), size(px(2.0), px(8.0))),
                                color,
                            ));
                            window.paint_quad(fill(Bounds::new(foot, size(px(7.0), px(2.0))), color));
                        }
                    },
                )
                .size_full(),
            )
    }
}

#[cfg(test)]
mod tests {
    // Named imports: GPUI's glob would shadow the built-in `#[test]`.
    use super::{MIN_TEXT, Marker, ParagraphStyle, Unit, drag, marker_at};

    const WIDTH: f32 = 960.0;

    #[test]
    fn hanging_marker_leaves_the_first_line_in_place() {
        let mut style = ParagraphStyle { indent_left: 96.0, ..Default::default() };
        drag(&mut style, Marker::Hanging, 192.0, WIDTH, Unit::Inches);
        assert_eq!((style.indent_left, style.first_line), (192.0, -96.0));
    }

    #[test]
    fn left_marker_carries_the_first_line_and_stays_on_the_slide() {
        let mut style =
            ParagraphStyle { indent_left: 96.0, first_line: -48.0, ..Default::default() };
        drag(&mut style, Marker::Left, 0.0, WIDTH, Unit::Inches);
        assert_eq!((style.indent_left, style.first_line), (48.0, -48.0));
    }

    #[test]
    fn indents_cannot_cross() {
        let mut style = ParagraphStyle { indent_right: 480.0, ..Default::default() };
        drag(&mut style, Marker::Left, 900.0, WIDTH, Unit::Inches);
        assert!(style.indent_left + style.indent_right + MIN_TEXT <= WIDTH);
        drag(&mut style, Marker::Right, 0.0, WIDTH, Unit::Inches);
        assert!(style.indent_left + style.indent_right + MIN_TEXT <= WIDTH);
    }

    #[test]
    fn tab_stops_move_without_duplicating() {
        let mut style = ParagraphStyle { tab_stops: vec![96.0, 192.0], ..Default::default() };
        let marker = drag(&mut style, Marker::Tab(96.0), 190.0, WIDTH, Unit::Inches);
        assert_eq!((marker, style.tab_stops), (Marker::Tab(192.0), vec![192.0]));
    }

    #[test]
    fn stacked_markers_are_picked_by_height() {
        let style = ParagraphStyle::default();
        let pick = |y| marker_at(&style, WIDTH, 1.0, y, 7.0);
        assert_eq!(pick(0.1), Some(Marker::FirstLine));
        assert_eq!(pick(0.6), Some(Marker::Hanging));
        assert_eq!(pick(0.9), Some(Marker::Left));
        assert_eq!(marker_at(&style, WIDTH, 400.0, 0.9, 7.0), None);
    }
}
