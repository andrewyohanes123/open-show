//! Controls for the selected theme, shown beside the list of themes.

use super::{
    font_picker::{FontEvent, Fonts, font_picker, fonts},
    palette::palette,
    widgets::*,
};
use crate::{
    backgrounds::credit,
    media::look::Look,
    motion::Motion,
    slide::{Border, Theme},
};
use gpui_kit::{
    component::{
        color_picker::{ColorPicker, ColorPickerEvent, ColorPickerState},
        input::{Input, InputEvent, InputState},
    },
    prelude::*,
    *,
};

/// The theme after a change made by the operator.
pub struct ThemeChanged(pub Theme);

pub struct ThemeEditor {
    theme: Theme,
    name: Entity<InputState>,
    font: Entity<Fonts>,
    /// See [`colors_of`].
    colors: [Entity<ColorPickerState>; 5],
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<ThemeChanged> for ThemeEditor {}

fn to_rgb(color: Hsla) -> u32 {
    let color = Rgba::from(color);
    let channel = |value: f32| (value.clamp(0.0, 1.0) * 255.0).round() as u32;
    channel(color.r) << 16 | channel(color.g) << 8 | channel(color.b)
}

/// Text, top and bottom of the background, text border and slide border.
fn colors_of(theme: &Theme) -> [u32; 5] {
    let (top, bottom) = theme.background;
    [theme.color, top, bottom, theme.outline_color(), theme.border_color()]
}

/// Choosing a colour for a border is reason enough to show it.
fn paint_border(border: &mut Border, color: u32, width: f32) {
    border.color = Some(color);
    if border.width == 0.0 {
        border.width = width;
    }
}

impl ThemeEditor {
    pub fn new(theme: Theme, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let name = cx.new(|cx| InputState::new(window, cx).default_value(theme.name.clone()));
        let font = fonts(&theme.family, window, cx);
        let colors = colors_of(&theme).map(|value| {
            cx.new(|cx| ColorPickerState::new(window, cx).default_value(rgb(value)))
        });
        let mut subscriptions = vec![
            // Renaming on every letter would leave half-typed names behind.
            cx.subscribe(&name, |this, name, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Blur | InputEvent::PressEnter { .. }) {
                    let value = name.read(cx).value().to_string();
                    if value != this.theme.name {
                        this.change(cx, |theme| theme.name = value);
                    }
                }
            }),
            cx.subscribe(&font, |this, _, event: &FontEvent, cx| {
                let FontEvent::Confirm(family) = event;
                if let Some(family) = family.clone() {
                    this.change(cx, |theme| theme.family = family.to_string());
                }
            }),
        ];
        for (index, color) in colors.iter().enumerate() {
            subscriptions.push(cx.subscribe_in(color, window, move |this, _, event, window, cx| {
                if let ColorPickerEvent::Change(Some(color)) = event {
                    let color = to_rgb(*color);
                    this.change(cx, |theme| match index {
                        0 => theme.color = color,
                        1 => theme.background.0 = color,
                        2 => theme.background.1 = color,
                        3 => paint_border(&mut theme.outline, color, 2.0),
                        _ => paint_border(&mut theme.border, color, 8.0),
                    });
                    // Borders nobody chose a colour for follow the text.
                    if index == 0 {
                        this.show_colors(3, window, cx);
                    }
                }
            }));
        }
        Self { theme, name, font, colors, _subscriptions: subscriptions }
    }

    fn change(&mut self, cx: &mut Context<Self>, change: impl FnOnce(&mut Theme)) {
        change(&mut self.theme);
        cx.emit(ThemeChanged(self.theme.clone()));
        cx.notify();
    }

    /// Shows the colours of the theme from this one on.
    fn show_colors(&self, from: usize, window: &mut Window, cx: &mut Context<Self>) {
        for (picker, value) in self.colors.iter().zip(colors_of(&self.theme)).skip(from) {
            picker.update(cx, |picker, cx| picker.set_value(rgb(value), window, cx));
        }
    }

    fn look(&mut self, look: Look, window: &mut Window, cx: &mut Context<Self>) {
        let Some(media) = self.theme.media.clone() else { return };
        let theme = self.theme.behind(media, look);
        self.set_theme(theme.clone(), window, cx);
        cx.emit(ThemeChanged(theme));
    }

    /// Follows a change made elsewhere, such as a name adjusted to stay unique.
    pub fn set_theme(&mut self, theme: Theme, window: &mut Window, cx: &mut Context<Self>) {
        if theme == self.theme {
            return;
        }
        self.name.update(cx, |name, cx| name.set_value(theme.name.clone(), window, cx));
        self.font.update(cx, |font, cx| {
            font.set_selected_value(&theme.family.clone().into(), window, cx)
        });
        self.theme = theme;
        self.show_colors(0, window, cx);
        cx.notify();
    }
}

/// One step of five percent more or less.
fn dimmer(dim: f32, step: f32) -> f32 {
    ((dim * 20.0).round() + step).clamp(0.0, 18.0) / 20.0
}

impl Render for ThemeEditor {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let line = |label: &'static str| {
            div()
                .flex()
                .items_center()
                .gap_1()
                .h_9()
                .text_sm()
                .child(div().w(sized(88.0)).flex_none().text_color(rgb(palette().muted)).child(label))
        };
        let step = |id: &'static str, label, change: fn(&mut Theme)| {
            button(id, None, label, false)
                .on_click(cx.listener(move |this, _, _, cx| this.change(cx, change)))
        };
        let theme = &self.theme;
        let still = theme.motion.is_none() && theme.media.is_none();
        div()
            .id("theme-editor")
            .w(sized(372.0))
            .h_full()
            .flex_none()
            .px_3()
            .pb_3()
            .overflow_y_scroll()
            .border_l_1()
            .border_color(rgb(palette().line))
            .child(line("Name").child(div().flex_1().child(Input::new(&self.name))))
            .child(line("Font").child(font_picker(&self.font)))
            .child(
                line("Text size")
                    .child(step("size-less", "−", |t| t.size = (t.size - 2.0).max(16.0)))
                    .child(div().w_8().text_center().child(format!("{:.0}", theme.size)))
                    .child(step("size-more", "+", |t| t.size = (t.size + 2.0).min(140.0))),
            )
            .child(
                line("Margin")
                    .child(step("margin-less", "−", |t| t.margin = (t.margin - 8.0).max(0.0)))
                    .child(div().w_8().text_center().child(format!("{:.0}", theme.margin)))
                    .child(step("margin-more", "+", |t| t.margin = (t.margin + 8.0).min(240.0))),
            )
            .child(
                line("Text")
                    .child(ColorPicker::new(&self.colors[0]))
                    .child(icon_button("theme-bold", "bold", "Bold", theme.bold).on_click(
                        cx.listener(|this, _, _, cx| this.change(cx, |t| t.bold = !t.bold)),
                    ))
                    .child(button("theme-shadow", None, "Shadow", theme.shadow).on_click(
                        cx.listener(|this, _, _, cx| this.change(cx, |t| t.shadow = !t.shadow)),
                    )),
            )
            .child(
                line("Text border")
                    .child(step("outline-less", "−", |t| {
                        t.outline.width = (t.outline.width - 1.0).max(0.0)
                    }))
                    .child(div().w_8().text_center().child(format!("{:.0}", theme.outline.width)))
                    .child(step("outline-more", "+", |t| {
                        t.outline.width = (t.outline.width + 1.0).min(10.0)
                    }))
                    .child(ColorPicker::new(&self.colors[3])),
            )
            .child(
                line("Slide border")
                    .child(step("border-less", "−", |t| {
                        t.border.width = (t.border.width - 2.0).max(0.0)
                    }))
                    .child(div().w_8().text_center().child(format!("{:.0}", theme.border.width)))
                    .child(step("border-more", "+", |t| {
                        t.border.width = (t.border.width + 2.0).min(40.0)
                    }))
                    .child(ColorPicker::new(&self.colors[4])),
            )
            .children(theme.media.as_ref().map(|media| {
                let name = media.path.file_name().unwrap_or_default().to_string_lossy();
                line("Picture").child(div().flex_1().min_w_0().truncate().child(name.into_owned()))
            }))
            .children(theme.media.as_ref().map(|media| {
                let media = media.clone();
                line("Dimming")
                    .child(step("dim-less", "−", |t| t.dim = dimmer(t.dim, -1.0)))
                    .child(div().w_12().text_center().child(format!("{:.0}%", theme.dim * 100.0)))
                    .child(step("dim-more", "+", |t| t.dim = dimmer(t.dim, 1.0)))
                    .child(button("auto-look", None, "Automatic", false)
                        .tooltip(tip_of("Choose dimming and text colour from the picture"))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            let look = Look::of(&media).unwrap_or_default();
                            this.look(look, window, cx)
                        })))
            }))
            .children(theme.media.as_ref().and_then(credit).map(|credit| {
                div().pt_1().text_xs().text_color(rgb(palette().muted)).child(credit)
            }))
            .child(
                line("Background")
                    .child(ColorPicker::new(&self.colors[1]))
                    .child(ColorPicker::new(&self.colors[2])),
            )
            .child(
                line("Movement")
                    .child(button("still", None, "None", still).on_click(cx.listener(
                        |this, _, _, cx| {
                            this.change(cx, |theme| (theme.motion, theme.media) = (None, None))
                        },
                    )))
                    .children(Motion::ALL.into_iter().enumerate().map(|(index, motion)| {
                        let on = theme.media.is_none() && theme.motion == Some(motion);
                        button(("motion", index), None, motion.label(), on).on_click(cx.listener(
                            move |this, _, _, cx| {
                                this.change(cx, |theme| {
                                    (theme.motion, theme.media) = (Some(motion), None)
                                })
                            },
                        ))
                    })),
            )
    }
}
