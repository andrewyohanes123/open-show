//! Small building blocks with OpenShow's look.

use super::palette::PALETTE;
use gpui_kit::{component::tooltip::Tooltip, prelude::*, *};

pub fn icon(name: &'static str) -> Svg {
    svg().path(format!("icons/{name}.svg")).size_4().flex_none()
}

/// A flat button. `on` marks an active toggle.
pub fn button(
    id: impl Into<ElementId>,
    glyph: Option<&'static str>,
    label: &'static str,
    on: bool,
) -> Stateful<Div> {
    let ink = if on { PALETTE.base } else { PALETTE.text };
    div()
        .id(id)
        .flex()
        .flex_none()
        .items_center()
        .gap_1p5()
        .h_7()
        .px_2()
        .rounded_md()
        .text_sm()
        .cursor_pointer()
        .text_color(rgb(ink))
        .when(on, |this| this.bg(rgb(PALETTE.accent)))
        .when(!on, |this| this.hover(|style| style.bg(rgb(PALETTE.raised))))
        .children(glyph.map(|name| icon(name).text_color(rgb(ink))))
        .when(!label.is_empty(), |this| this.child(label))
}

/// A button without words, explained when the pointer rests on it.
pub fn icon_button(
    id: impl Into<ElementId>,
    glyph: &'static str,
    tip: &'static str,
    on: bool,
) -> Stateful<Div> {
    button(id, Some(glyph), "", on).tooltip(move |window, cx| Tooltip::new(tip).build(window, cx))
}

pub fn heading(title: &'static str, color: u32) -> Div {
    div()
        .flex()
        .items_center()
        .gap_2()
        .h_9()
        .px_3()
        .flex_none()
        .border_b_1()
        .border_color(rgb(PALETTE.line))
        .text_sm()
        .font_weight(FontWeight::SEMIBOLD)
        .child(div().size_2().rounded_full().bg(rgb(color)))
        .child(title)
}

pub fn hint(text: impl Into<SharedString>) -> Div {
    div().p_4().text_sm().text_color(rgb(PALETTE.muted)).child(text.into())
}
