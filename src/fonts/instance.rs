//! Turns a variable font into an ordinary one of a single weight.
//!
//! GPUI draws a variable font on Linux only as it is by default, however heavy
//! the letters should be. With a font of its own every weight looks right.

use skrifa::{
    FontRef, GlyphId, MetadataProvider, Tag,
    instance::{LocationRef, Size},
    outline::{DrawSettings, OutlinePen},
    raw::TableProvider,
};

pub const WEIGHT: Tag = Tag::new(b"wght");

/// Larger fonts, mostly Chinese, Japanese and Korean ones, would take seconds.
const MOST_GLYPHS: u16 = 6000;

/// These describe how the font varies, or belong to outlines that are
/// written anew here.
const LEFT_OUT: [&[u8; 4]; 23] = [
    b"fvar", b"gvar", b"avar", b"cvar", b"HVAR", b"VVAR", b"MVAR", b"STAT", b"VARC", b"CFF ",
    b"CFF2", b"VORG", b"glyf", b"loca", b"hmtx", b"maxp", b"cvt ", b"fpgm", b"prep", b"hdmx",
    b"LTSH", b"VDMX", b"DSIG",
];

/// The lightest and the heaviest a font can be, if it varies and
/// [`instance`] can deal with it.
pub fn range(data: &[u8], index: u32) -> Option<(u16, u16)> {
    let font = FontRef::from_index(data, index).ok()?;
    let axis = font.axes().get_by_tag(WEIGHT)?;
    let small = cfg!(windows) || font.maxp().ok()?.num_glyphs() <= MOST_GLYPHS;
    small.then(|| (axis.min_value() as u16, axis.max_value() as u16))
}

/// Whether the maker of the font lets it be enclosed in a file that others can
/// edit. Every font says so in a number called `fsType`.
pub fn may_be_sent(data: &[u8], index: u32) -> bool {
    const EDITABLE: u16 = 0x8;
    const ONLY_BITMAPS: u16 = 0x200;
    let font = FontRef::from_index(data, index);
    font.and_then(|font| font.os2()).is_ok_and(|table| {
        let terms = table.fs_type();
        (terms & 0xf == 0 || terms & EDITABLE != 0) && terms & ONLY_BITMAPS == 0
    })
}

/// Whether the parts of a font that are needed to draw it can be read.
pub fn is_sound(data: &[u8], index: u32) -> bool {
    let Ok(font) = FontRef::from_index(data, index) else { return false };
    let tables = font.head().is_ok() && font.hhea().is_ok() && font.hmtx().is_ok();
    let names = font.name().is_ok() && font.os2().is_ok() && font.cmap().is_ok();
    let Ok(count) = font.maxp().map(|table| table.num_glyphs()) else { return false };
    let outlines = font.outline_glyphs();
    // A part of the largest fonts tells enough.
    let drawn = (0..count.min(MOST_GLYPHS)).all(|id| match outlines.get(GlyphId::new(id.into())) {
        Some(outline) => {
            let settings = DrawSettings::unhinted(Size::unscaled(), LocationRef::default());
            outline.draw(settings, &mut Shape::default()).is_ok()
        }
        None => true,
    });
    tables && names && count > 0 && drawn
}

/// The font in one weight, or in the nearest it has.
pub fn instance(data: &[u8], index: u32, weight: u16) -> Option<Vec<u8>> {
    let (lightest, heaviest) = range(data, index)?;
    let weight = weight.clamp(lightest, heaviest);
    let font = FontRef::from_index(data, index).ok()?;
    let location = font.axes().location([(WEIGHT, f32::from(weight))]);
    let outlines = font.outline_glyphs();
    let metrics = font.glyph_metrics(Size::unscaled(), &location);
    let count = font.maxp().ok()?.num_glyphs();

    let (mut glyphs, mut places, mut widths) = (Vec::new(), vec![0; 4], Vec::new());
    let (mut widest, mut most_points, mut most_contours) = (0, 0, 0);
    for id in (0..count).map(|id| GlyphId::new(id.into())) {
        let mut shape = Shape::default();
        if let Some(outline) = outlines.get(id) {
            outline.draw(DrawSettings::unhinted(Size::unscaled(), &location), &mut shape).ok()?;
        }
        let width = metrics.advance_width(id).unwrap_or(0.0).round() as u16;
        widest = widest.max(width);
        most_points = most_points.max(shape.points.len() as u16);
        most_contours = most_contours.max(shape.ends.len() as u16);
        widths.extend(width.to_be_bytes());
        widths.extend(shape.left().to_be_bytes());
        shape.write(&mut glyphs);
        places.extend((glyphs.len() as u32).to_be_bytes());
    }

    let mut limits = Vec::from(0x0001_0000_u32.to_be_bytes());
    for value in [count, most_points, most_contours, 0, 0, 2, 0, 0, 0, 0, 0, 0, 0, 0] {
        limits.extend(value.to_be_bytes());
    }
    let mut tables = vec![
        (Tag::new(b"glyf"), glyphs),
        (Tag::new(b"loca"), places),
        (Tag::new(b"hmtx"), widths),
        (Tag::new(b"maxp"), limits),
    ];
    for record in font.table_directory().table_records() {
        let tag = record.tag();
        if LEFT_OUT.iter().any(|left_out| tag == Tag::new(left_out)) {
            continue;
        }
        let mut table = font.table_data(tag)?.as_bytes().to_vec();
        match &tag.to_be_bytes() {
            // Long offsets, and a checksum nobody looks at.
            b"head" => {
                put(&mut table, 8, 0)?;
                put(&mut table, 10, 0)?;
                put(&mut table, 50, 1)?;
            }
            b"hhea" => {
                put(&mut table, 10, widest)?;
                put(&mut table, 34, count)?;
            }
            b"OS/2" => put(&mut table, 4, weight)?,
            _ => {}
        }
        tables.push((tag, table));
    }
    Some(font_file(tables))
}

/// Replaces a number within a table.
fn put(table: &mut [u8], at: usize, value: u16) -> Option<()> {
    table.get_mut(at..at + 2)?.copy_from_slice(&value.to_be_bytes());
    Some(())
}

fn font_file(mut tables: Vec<(Tag, Vec<u8>)>) -> Vec<u8> {
    tables.sort_by_key(|(tag, _)| *tag);
    let count = tables.len() as u16;
    let power = count.max(1).ilog2() as u16;
    let range = 16 << power;
    let mut file = Vec::from(0x0001_0000_u32.to_be_bytes());
    for value in [count, range, power, count * 16 - range] {
        file.extend(value.to_be_bytes());
    }
    let mut place = file.len() + 16 * tables.len();
    let mut content = Vec::new();
    for (tag, mut table) in tables {
        let length = table.len();
        table.resize(length.next_multiple_of(4), 0);
        let sum = table.as_chunks().0.iter().fold(0_u32, |sum, part| {
            sum.wrapping_add(u32::from_be_bytes(*part))
        });
        file.extend(tag.to_be_bytes());
        for value in [sum, place as u32, length as u32] {
            file.extend(value.to_be_bytes());
        }
        place += table.len();
        content.append(&mut table);
    }
    file.append(&mut content);
    file
}

/// The outline of a glyph, in lines and quadratic curves.
#[derive(Default)]
struct Shape {
    /// Position, and whether the outline passes through it.
    points: Vec<(i16, i16, bool)>,
    /// The last point of every contour.
    ends: Vec<u16>,
    at: (f32, f32),
}

impl Shape {
    fn add(&mut self, x: f32, y: f32, on: bool) {
        self.points.push((x.round() as i16, y.round() as i16, on));
        if on {
            self.at = (x, y);
        }
    }

    fn left(&self) -> i16 {
        self.points.iter().map(|point| point.0).min().unwrap_or(0)
    }

    fn write(&self, out: &mut Vec<u8>) {
        if self.points.is_empty() {
            return;
        }
        let (across, down) = (self.points.iter().map(|p| p.0), self.points.iter().map(|p| p.1));
        out.extend((self.ends.len() as u16).to_be_bytes());
        for edge in [across.clone().min(), down.clone().min(), across.clone().max(), down.clone().max()] {
            out.extend(edge.unwrap_or(0).to_be_bytes());
        }
        self.ends.iter().for_each(|end| out.extend(end.to_be_bytes()));
        // No instructions.
        out.extend([0, 0]);
        // Contours of variable fonts overlap, which the first point tells.
        let overlap = |index| if index == 0 { 0x40 } else { 0 };
        out.extend(self.points.iter().enumerate().map(|(i, p)| u8::from(p.2) | overlap(i)));
        let mut steps = |values: &mut dyn Iterator<Item = i16>| {
            let mut last = 0_i16;
            for value in values {
                out.extend(value.wrapping_sub(last).to_be_bytes());
                last = value;
            }
        };
        steps(&mut across.into_iter());
        steps(&mut down.into_iter());
        out.resize(out.len().next_multiple_of(4), 0);
    }
}

impl OutlinePen for Shape {
    fn move_to(&mut self, x: f32, y: f32) {
        self.add(x, y, true);
    }

    fn line_to(&mut self, x: f32, y: f32) {
        self.add(x, y, true);
    }

    fn quad_to(&mut self, cx: f32, cy: f32, x: f32, y: f32) {
        self.add(cx, cy, false);
        self.add(x, y, true);
    }

    /// Several quadratic curves come close enough to a cubic one.
    fn curve_to(&mut self, ax: f32, ay: f32, bx: f32, by: f32, x: f32, y: f32) {
        const PIECES: usize = 4;
        let start = self.at;
        // Where the curve is at `t`, and where it is heading.
        let along = |t: f32, p: f32, a: f32, b: f32, q: f32| {
            let s = 1.0 - t;
            let place = s * s * s * p + 3.0 * s * s * t * a + 3.0 * s * t * t * b + t * t * t * q;
            let slope = 3.0 * (s * s * (a - p) + 2.0 * s * t * (b - a) + t * t * (q - b));
            (place, slope)
        };
        let step = 1.0 / PIECES as f32;
        for piece in 0..PIECES {
            let (from, to) = (piece as f32 * step, (piece + 1) as f32 * step);
            let control = |p, a, b, q| {
                let ((start, out), (end, into)) = (along(from, p, a, b, q), along(to, p, a, b, q));
                ((start + end + (out - into) * step / 2.0) / 2.0, end)
            };
            let (cx, end_x) = control(start.0, ax, bx, x);
            let (cy, end_y) = control(start.1, ay, by, y);
            self.quad_to(cx, cy, end_x, end_y);
        }
    }

    fn close(&mut self) {
        let first = self.ends.last().map_or(0, |end| usize::from(*end) + 1);
        // The way back to the start is part of every contour.
        if self.points.len() > first + 1 && self.points.last() == self.points.get(first) {
            self.points.pop();
        }
        if self.points.len() > first {
            self.ends.push(self.points.len() as u16 - 1);
        }
    }
}
