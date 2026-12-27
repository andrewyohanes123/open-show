//! Things placed on a slide beside its own words: text boxes, pictures and
//! shapes. All measures are in slide points.

use crate::{
    media::adjust::Adjust,
    text::{
        model::{Document, Vertical},
        paint::{Placement, TextArea, TextDefaults, layout_text, paint_layout},
    },
};
use gpui_kit::*;
use serde::{Deserialize, Serialize};
use std::{path::PathBuf, sync::Arc};

/// Nothing gets smaller than this, so it can still be found and grabbed.
const LEAST: f32 = 4.0;

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Frame {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

/// A corner or side to resize by: -1 is left or top, 1 is right or bottom.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Handle {
    pub x: i8,
    pub y: i8,
}

impl Handle {
    pub const ALL: [Self; 8] = [
        Self { x: -1, y: -1 },
        Self { x: 1, y: -1 },
        Self { x: 1, y: 1 },
        Self { x: -1, y: 1 },
        Self { x: 0, y: -1 },
        Self { x: 1, y: 0 },
        Self { x: 0, y: 1 },
        Self { x: -1, y: 0 },
    ];

    pub fn cursor(self) -> CursorStyle {
        match (self.x * self.y, self.x) {
            (1, _) => CursorStyle::ResizeUpLeftDownRight,
            (-1, _) => CursorStyle::ResizeUpRightDownLeft,
            (_, 0) => CursorStyle::ResizeUpDown,
            _ => CursorStyle::ResizeLeftRight,
        }
    }
}

impl Frame {
    pub fn new(x: f32, y: f32, width: f32, height: f32) -> Self {
        Self { x, y, width, height }
    }

    /// The largest frame of this shape in the middle of `room`.
    pub fn centred(width: f32, height: f32, room: Self) -> Self {
        let scale = (room.width / width).min(room.height / height);
        let (width, height) = (width * scale, height * scale);
        let x = room.x + (room.width - width) / 2.0;
        Self { x, y: room.y + (room.height - height) / 2.0, width, height }
    }

    pub fn contains(self, x: f32, y: f32) -> bool {
        (self.x..=self.x + self.width).contains(&x) && (self.y..=self.y + self.height).contains(&y)
    }

    pub fn moved(self, dx: f32, dy: f32) -> Self {
        Self { x: self.x + dx, y: self.y + dy, ..self }
    }

    /// Where a handle sits.
    pub fn at(self, handle: Handle) -> (f32, f32) {
        let along = |start: f32, length: f32, side: i8| start + length * (f32::from(side) + 1.0) / 2.0;
        (along(self.x, self.width, handle.x), along(self.y, self.height, handle.y))
    }

    /// Drags one handle while the opposite one stays put. `keep` holds on to
    /// the proportions when a corner is dragged.
    pub fn resized(self, handle: Handle, dx: f32, dy: f32, keep: bool) -> Self {
        let mut width = self.width + dx * f32::from(handle.x);
        let mut height = self.height + dy * f32::from(handle.y);
        if keep && handle.x != 0 && handle.y != 0 {
            let least = LEAST / self.width.min(self.height);
            let scale = (width / self.width).max(height / self.height).max(least);
            (width, height) = (self.width * scale, self.height * scale);
        }
        let (width, height) = (width.max(LEAST), height.max(LEAST));
        let x = if handle.x < 0 { self.x + self.width - width } else { self.x };
        let y = if handle.y < 0 { self.y + self.height - height } else { self.y };
        Self { x, y, width, height }
    }

    /// Left, middle and right.
    pub fn columns(self) -> [f32; 3] {
        [self.x, self.x + self.width / 2.0, self.x + self.width]
    }

    /// Top, middle and bottom.
    pub fn rows(self) -> [f32; 3] {
        [self.y, self.y + self.height / 2.0, self.y + self.height]
    }

    pub fn on_screen(self, origin: Point<Pixels>, zoom: f32) -> Bounds<Pixels> {
        Bounds::new(
            origin + point(px(self.x * zoom), px(self.y * zoom)),
            size(px(self.width * zoom), px(self.height * zoom)),
        )
    }
}

/// How far to move so that one of `edges` meets one of `targets`, and which
/// target that is. Only within `reach`.
pub fn snap(edges: &[f32], targets: &[f32], reach: f32) -> Option<(f32, f32)> {
    edges
        .iter()
        .flat_map(|edge| targets.iter().map(move |target| (target - edge, *target)))
        .filter(|(shift, _)| shift.abs() <= reach)
        .min_by(|a, b| a.0.abs().total_cmp(&b.0.abs()))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Shape {
    Rectangle,
    Rounded,
    Ellipse,
    Triangle,
    Arrow,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Content {
    Text {
        document: Document,
        #[serde(default)]
        vertical: Vertical,
    },
    Picture {
        path: PathBuf,
        #[serde(default, skip_serializing_if = "Adjust::is_plain")]
        adjust: Adjust,
    },
    Shape {
        shape: Shape,
        /// Colours; without one that part is left out.
        fill: Option<u32>,
        line: Option<u32>,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Object {
    pub frame: Frame,
    pub content: Content,
    /// How much a shape covers what is under it, up to 1.
    #[serde(default = "solid")]
    pub opacity: f32,
}

fn solid() -> f32 {
    1.0
}

impl Object {
    pub fn new(frame: Frame, content: Content) -> Self {
        Self { frame, content, opacity: 1.0 }
    }

    pub fn picture(frame: Frame, path: PathBuf) -> Self {
        Self::new(frame, Content::Picture { path, adjust: Adjust::default() })
    }

    pub fn document(&self) -> Option<&Document> {
        match &self.content {
            Content::Text { document, .. } => Some(document),
            _ => None,
        }
    }

    pub fn text_area(&self) -> TextArea {
        let vertical = match self.content {
            Content::Text { vertical, .. } => vertical,
            _ => Vertical::default(),
        };
        let Frame { width, height, .. } = self.frame;
        TextArea { width, height, vertical, keep_lines: false, most: 1.0 }
    }

    /// Paints into a slide whose top left corner is at `origin`.
    pub fn paint(
        &self,
        picture: Option<Arc<RenderImage>>,
        defaults: &TextDefaults,
        placement: Placement,
        window: &mut Window,
        cx: &mut App,
    ) {
        let zoom = placement.zoom;
        let bounds = self.frame.on_screen(placement.origin, zoom);
        match &self.content {
            Content::Text { document, .. } => {
                let area = self.text_area();
                let (layout, shrink) = layout_text(document, area, defaults, window);
                let origin = bounds.origin + point(px(0.0), px(area.top(&layout) * zoom));
                let placement = Placement { origin, shrink, ..placement };
                paint_layout(document, &layout, defaults, placement, window, cx);
            }
            Content::Picture { .. } => {
                if let Some(picture) = picture {
                    let _ =
                        window.paint_image(bounds, bounds, Corners::default(), picture, 0, false);
                }
            }
            Content::Shape { shape, fill, line } => {
                let ink = |color: u32| {
                    Hsla::from(rgb(placement.brightness.of(color))).opacity(self.opacity)
                };
                paint_shape(*shape, bounds, zoom, fill.map(ink), line.map(ink), window);
            }
        }
    }
}

fn paint_shape(
    shape: Shape,
    bounds: Bounds<Pixels>,
    zoom: f32,
    fill_color: Option<Hsla>,
    line_color: Option<Hsla>,
    window: &mut Window,
) {
    let thickness = px((3.0 * zoom).max(1.0));
    let (width, height) = (bounds.size.width, bounds.size.height);
    let at = |x: f32, y: f32| bounds.origin + point(width * x, height * y);
    let outline = |mut path: PathBuilder| {
        match shape {
            Shape::Ellipse => {
                let radii = point(width / 2.0, height / 2.0);
                path.move_to(at(0.0, 0.5));
                path.arc_to(radii, px(0.0), false, true, at(1.0, 0.5));
                path.arc_to(radii, px(0.0), false, true, at(0.0, 0.5));
                path.close();
            }
            Shape::Triangle => {
                path.add_polygon(&[at(0.5, 0.0), at(1.0, 1.0), at(0.0, 1.0)], true);
            }
            _ => {
                // The head keeps its shape however long the arrow gets.
                let neck = 1.0 - (height / width).min(1.0) * 0.6;
                let points = [
                    at(0.0, 0.3),
                    at(neck, 0.3),
                    at(neck, 0.0),
                    at(1.0, 0.5),
                    at(neck, 1.0),
                    at(neck, 0.7),
                    at(0.0, 0.7),
                ];
                path.add_polygon(&points, true);
            }
        }
        path.build().ok()
    };
    if matches!(shape, Shape::Rectangle | Shape::Rounded) {
        let round = if shape == Shape::Rounded { width.min(height) * 0.16 } else { px(0.0) };
        window.paint_quad(quad(
            bounds,
            round,
            fill_color.unwrap_or(transparent_black()),
            if line_color.is_some() { thickness } else { px(0.0) },
            line_color.unwrap_or(transparent_black()),
            BorderStyle::Solid,
        ));
        return;
    }
    for (path, color) in
        [(PathBuilder::fill(), fill_color), (PathBuilder::stroke(thickness), line_color)]
    {
        if let Some(color) = color
            && let Some(path) = outline(path)
        {
            window.paint_path(path, color);
        }
    }
}

#[cfg(test)]
mod tests {
    // Named imports: GPUI's glob would shadow the built-in `#[test]`.
    use super::{Frame, Handle, LEAST, snap};

    const BOX: Frame = Frame { x: 100.0, y: 50.0, width: 200.0, height: 100.0 };

    #[test]
    fn dragging_a_handle_leaves_the_opposite_side_alone() {
        let left = BOX.resized(Handle { x: -1, y: 0 }, -20.0, 99.0, false);
        assert_eq!(left, Frame::new(80.0, 50.0, 220.0, 100.0));
        let corner = BOX.resized(Handle { x: 1, y: 1 }, 10.0, 20.0, false);
        assert_eq!(corner, Frame::new(100.0, 50.0, 210.0, 120.0));
    }

    #[test]
    fn a_frame_never_turns_inside_out() {
        let small = BOX.resized(Handle { x: -1, y: -1 }, 900.0, 900.0, false);
        assert_eq!(small, Frame::new(300.0 - LEAST, 150.0 - LEAST, LEAST, LEAST));
        let kept = BOX.resized(Handle { x: 1, y: 1 }, -900.0, -900.0, true);
        assert_eq!((kept.width, kept.height), (2.0 * LEAST, LEAST));
    }

    #[test]
    fn corners_can_keep_the_proportions() {
        let larger = BOX.resized(Handle { x: -1, y: -1 }, -100.0, 0.0, true);
        assert_eq!(larger, Frame::new(0.0, 0.0, 300.0, 150.0));
    }

    #[test]
    fn a_picture_is_centred_without_being_stretched() {
        let room = Frame::new(0.0, 0.0, 960.0, 540.0);
        assert_eq!(Frame::centred(400.0, 400.0, room), Frame::new(210.0, 0.0, 540.0, 540.0));
    }

    #[test]
    fn edges_snap_to_the_nearest_line_within_reach() {
        assert_eq!(snap(&BOX.columns(), &[0.0, 206.0, 480.0], 8.0), Some((6.0, 206.0)));
        assert_eq!(snap(&[10.0, 20.0], &[13.0, 21.0], 8.0), Some((1.0, 21.0)));
        assert_eq!(snap(&BOX.columns(), &[0.0, 480.0], 8.0), None);
    }
}
