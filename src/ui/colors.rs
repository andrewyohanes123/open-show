//! The colours to choose from, and the picker for all others.

use super::{palette::palette, widgets::*};
use gpui_kit::{
    component::{
        Icon, Sizable,
        color_picker::{ColorPicker, ColorPickerState},
    },
    prelude::*,
    *,
};

/// Colours that are easy to read on a slide, light ones first.
pub const COLORS: [u32; 12] = [
    0xffffff, 0xffe08a, 0xffb84d, 0xffb199, 0xff6b5e, 0xf5a9d0, 0xc9b1ff, 0xa9c8ff, 0x5aa9ff,
    0x9be7d8, 0x7ed08a, 0x1c1a1f,
];

pub fn to_rgb(color: Hsla) -> u32 {
    let color = Rgba::from(color);
    let channel = |value: f32| (value.clamp(0.0, 1.0) * 255.0).round() as u32;
    channel(color.r) << 16 | channel(color.g) << 8 | channel(color.b)
}

/// A round colour to choose; without a colour it stands for "none".
pub fn swatch(id: impl Into<ElementId>, color: Option<u32>, current: bool) -> Stateful<Div> {
    div()
        .id(id)
        .flex_none()
        .size_5()
        .rounded_full()
        .cursor_pointer()
        .border_2()
        .border_color(rgb(if current { palette().accent } else { palette().line }))
        .map(|this| match color {
            Some(color) => this.bg(rgb(color)),
            None => this.tooltip(tip_of("None")).flex().items_center().justify_center().child(
                div().w_3().h(px(2.0)).bg(rgb(palette().live)),
            ),
        })
}

/// A field that shows its colour and opens all others.
pub fn color_picker(state: &Entity<ColorPickerState>) -> ColorPicker {
    let featured = COLORS.map(|color| rgb(color).into()).to_vec();
    ColorPicker::new(state).featured_colors(featured)
}

/// Opens all colours from the end of a row of swatches.
pub fn more_colors(
    id: impl Into<ElementId>,
    tip: &'static str,
    state: &Entity<ColorPickerState>,
    cx: &App,
) -> Stateful<Div> {
    let glyph = Icon::empty().path("icons/palette.svg").small();
    div()
        .id(id)
        .flex()
        .flex_none()
        .items_center()
        .h_7()
        .px_2()
        .rounded(CORNER)
        .border_1()
        .border_color(rgb(palette().line))
        .text_xs()
        .cursor_pointer()
        .hover(|style| style.bg(rgb(palette().raised)))
        // It would cover the colours.
        .when(!state.read(cx).is_open(), |this| this.tooltip(tip_of(tip)))
        .child(color_picker(state).icon(glyph).label("More colours"))
}

#[cfg(test)]
mod tests {
    // Named imports: GPUI's glob would shadow the built-in `#[test]`.
    use super::{COLORS, to_rgb};
    use gpui_kit::rgb;

    #[test]
    fn a_colour_stays_the_same_through_the_picker() {
        for color in COLORS.into_iter().chain([0x000000, 0x123456, 0xfedcba]) {
            assert_eq!(to_rgb(rgb(color).into()), color, "{color:06x}");
        }
    }
}
