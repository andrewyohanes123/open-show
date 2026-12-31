//! Small building blocks shared by the operator's windows, with the sizes and
//! corners of Windows 11.

use super::{
    commands::{self, Command},
    palette::palette,
};
pub use super::{
    scale::sized,
    scroll::{ScrollbarAxis, Scrolls, scrollbars},
};
use gpui_kit::{
    component::{Icon, menu::PopupMenuItem, tooltip::Tooltip},
    prelude::*,
    *,
};

/// Height of the title bar.
pub const TITLE_BAR: f32 = 34.0;

/// Corners of controls; panels and dialogs use twice this.
pub const CORNER: Pixels = px(4.0);

pub fn icon(name: &'static str) -> Svg {
    svg().path(format!("icons/{name}.svg")).size_4().flex_none()
}

/// A flat button. `on` marks an active toggle, or the main thing to do.
pub fn button(
    id: impl Into<ElementId>,
    glyph: Option<&'static str>,
    label: impl Into<SharedString>,
    on: bool,
) -> Stateful<Div> {
    let label = label.into();
    let ink = if on { palette().on_accent } else { palette().text };
    div()
        .id(id)
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .gap_2()
        .h_8()
        .min_w_8()
        .px(sized(if label.is_empty() { 8.0 } else { 10.0 }))
        .rounded(CORNER)
        .text_sm()
        .whitespace_nowrap()
        .cursor_pointer()
        .text_color(rgb(ink))
        .when(on, |this| {
            this.bg(rgb(palette().accent)).hover(|style| style.opacity(0.9))
        })
        .when(!on, |this| this.hover(|style| style.bg(rgb(palette().raised))))
        .children(glyph.map(|name| icon(name).text_color(rgb(ink))))
        .when(!label.is_empty(), |this| this.child(label))
}

/// A button without words, explained when the pointer rests on it.
pub fn icon_button(
    id: impl Into<ElementId>,
    glyph: &'static str,
    tip: impl Into<SharedString>,
    on: bool,
) -> Stateful<Div> {
    button(id, Some(glyph), "", on).tooltip(tip_of(tip))
}

type BuildTip = Box<dyn Fn(&mut Window, &mut App) -> AnyView>;

pub fn tip_of(text: impl Into<SharedString>) -> BuildTip {
    let text = text.into();
    Box::new(move |window, cx| Tooltip::new(text.clone()).build(window, cx))
}

pub fn menu_icon(name: &'static str) -> Icon {
    Icon::empty().path(format!("icons/{name}.svg"))
}

/// Something to choose from a menu, done by `owner`.
pub fn choice<T: 'static>(
    owner: &Entity<T>,
    glyph: &'static str,
    label: impl Into<SharedString>,
    act: impl Fn(&mut T, &mut Window, &mut Context<T>) + 'static,
) -> PopupMenuItem {
    plain_choice(owner, label, act).icon(menu_icon(glyph))
}

/// The same without an icon.
pub fn plain_choice<T: 'static>(
    owner: &Entity<T>,
    label: impl Into<SharedString>,
    act: impl Fn(&mut T, &mut Window, &mut Context<T>) + 'static,
) -> PopupMenuItem {
    let owner = owner.clone();
    PopupMenuItem::new(label)
        .on_click(move |_, window, cx| owner.update(cx, |owner, cx| act(owner, window, cx)))
}

/// What a command does and the key for it.
pub fn command_tip(command: Command, cx: &App) -> BuildTip {
    tip_of(match commands::hint(command, cx) {
        Some(key) => format!("{} ({key})", command.label()),
        None => command.label().to_owned(),
    })
}

/// A key as printed on a keyboard.
pub fn key_cap(key: impl Into<SharedString>) -> Div {
    div()
        .flex_none()
        .px_1p5()
        .rounded(CORNER)
        .border_1()
        .border_color(rgb(palette().line))
        .bg(rgb(palette().base))
        .text_xs()
        .text_color(rgb(palette().text))
        .child(key.into())
}

/// A rounded surface that fills its place, with room to its neighbours.
pub fn card(content: impl IntoElement) -> Div {
    div().size_full().p(px(3.0)).child(
        div()
            .size_full()
            .rounded(CORNER * 2.0)
            .overflow_hidden()
            .border_1()
            .border_color(rgb(palette().line))
            .bg(rgb(palette().panel))
            .child(content),
    )
}

pub fn heading(title: impl Into<SharedString>, color: u32) -> Div {
    div()
        .flex()
        .items_center()
        .gap_2()
        .h_10()
        .px_3()
        .flex_none()
        .text_sm()
        .font_weight(FontWeight::SEMIBOLD)
        .child(div().w(px(3.0)).h_4().rounded_full().bg(rgb(color)))
        .child(title.into())
}

pub fn hint(text: impl Into<SharedString>) -> Div {
    div().p_4().text_sm().text_color(rgb(palette().muted)).child(text.into())
}

pub fn divider() -> Div {
    div().flex_none().w_px().h_5().mx_1().bg(rgb(palette().line))
}

/// A dialog in the middle of the window, over everything else. Pressing
/// outside of it does nothing, so a half-typed message is not lost.
pub fn dialog(title: impl Into<SharedString>, width: f32, content: impl IntoElement) -> Div {
    div()
        .absolute()
        .inset_0()
        .occlude()
        .bg(black().opacity(0.45))
        .flex()
        .items_center()
        .justify_center()
        .p_6()
        .child(
            div()
                .w(sized(width))
                .max_w_full()
                .max_h_full()
                .flex()
                .flex_col()
                .rounded(CORNER * 2.0)
                .overflow_hidden()
                .border_1()
                .border_color(rgb(palette().line))
                .bg(rgb(palette().panel))
                .text_color(rgb(palette().text))
                .shadow_xl()
                .child(
                    div()
                        .flex_none()
                        .px_5()
                        .pt_5()
                        .pb_2()
                        .text_lg()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(title.into()),
                )
                .child(content),
        )
}

/// The row of buttons that closes a dialog.
pub fn dialog_buttons() -> Div {
    div()
        .flex()
        .flex_none()
        .justify_end()
        .gap_2()
        .px_5()
        .py_4()
        .border_t_1()
        .border_color(rgb(palette().line))
        .bg(rgb(palette().base))
}

/// A button with an outline, for dialogs, where flat ones would look like text.
pub fn outlined(button: Stateful<Div>) -> Stateful<Div> {
    button.border_1().border_color(rgb(palette().line))
}
