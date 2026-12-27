//! Places that scroll, with a thin bar that is there as long as something is
//! out of sight.

use super::palette::palette;
use gpui_kit::{
    component::scroll::{Scrollbar, ScrollbarHandle, ScrollbarMode},
    prelude::*,
    *,
};
pub use gpui_kit::component::scroll::ScrollbarAxis;

/// Width of the bar, and of the bar under the pointer.
const THIN: f32 = 6.0;
const WIDE: f32 = 8.0;
/// Between the bar and the edge.
const GAP: f32 = 2.0;
/// What a bar takes from the area beside it.
pub const ROOM: f32 = WIDE + 2.0 * GAP;

/// Only the bars, over whatever they are placed in. That has to be positioned.
#[track_caller]
pub fn scrollbars<H: ScrollbarHandle + Clone>(handle: &H, axis: ScrollbarAxis) -> Div {
    let ink = Hsla::from(rgb(palette().muted));
    div().absolute().inset_0().child(
        Scrollbar::new(handle).axis(axis).mode(ScrollbarMode::Always).viewport_from_layout().styles(
            |styles| {
                styles
                    .track(|track| track.width(px(ROOM)).bg(transparent_black()))
                    .thumb(|thumb| {
                        thumb.width(px(THIN)).inset(px(GAP)).radius(px(WIDE)).bg(ink.opacity(0.55))
                    })
                    .thumb_hover(|thumb| thumb.width(px(WIDE)).inset(px(GAP)).bg(ink.opacity(0.85)))
                    .thumb_active(|thumb| thumb.width(px(WIDE)).inset(px(GAP)).bg(ink))
            },
        ),
    )
}

/// An area that scrolls. Its place in the layout is the one its content was
/// given; everything else, such as padding, scrolls with it.
#[derive(IntoElement)]
pub struct Scrolling {
    area: Stateful<Div>,
    axis: ScrollbarAxis,
    handle: Option<ScrollHandle>,
}

impl Scrolling {
    /// Lets others see and change where it is.
    pub fn follow(mut self, handle: &ScrollHandle) -> Self {
        self.handle = Some(handle.clone());
        self
    }
}

/// Comes last, after everything else about an area.
pub trait Scrolls {
    fn scrolls_down(self) -> Scrolling;
    fn scrolls_across(self) -> Scrolling;
}

impl Scrolls for Stateful<Div> {
    fn scrolls_down(self) -> Scrolling {
        Scrolling { area: self, axis: ScrollbarAxis::Vertical, handle: None }
    }

    fn scrolls_across(self) -> Scrolling {
        Scrolling { area: self, axis: ScrollbarAxis::Horizontal, handle: None }
    }
}

impl RenderOnce for Scrolling {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let Self { mut area, axis, handle } = self;
        let id = area.interactivity().element_id.clone().expect("a scrolling area has an id");
        let around = ElementId::from((id, "around"));
        let handle = handle.unwrap_or_else(|| {
            let kept = window.use_keyed_state(around.clone(), cx, |_, _| ScrollHandle::new());
            kept.read(cx).clone()
        });
        let style = area.style();
        let place = StyleRefinement {
            size: std::mem::take(&mut style.size),
            min_size: std::mem::take(&mut style.min_size),
            max_size: std::mem::take(&mut style.max_size),
            flex_grow: style.flex_grow.take(),
            flex_shrink: style.flex_shrink.take(),
            flex_basis: style.flex_basis.take(),
            align_self: style.align_self.take(),
            ..StyleRefinement::default()
        };
        let area = area.size_full().track_scroll(&handle);
        let mut outer = div().id(around).relative().flex().overflow_hidden();
        outer.style().refine(&place);
        let down = axis == ScrollbarAxis::Vertical;
        let area = if down { area.overflow_y_scroll() } else { area.overflow_x_scroll() };
        // Along the direction it scrolls, or it would be as long as its content.
        outer.when(down, |outer| outer.flex_col()).child(area).child(scrollbars(&handle, axis))
    }
}
