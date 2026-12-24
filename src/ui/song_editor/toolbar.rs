//! The bars around the canvas: commands, formatting and zoom.

use super::*;
use crate::{
    text::{model::SpanStyle, ruler::Unit},
    ui::font_picker::font_picker,
};
use gpui_kit::component::slider::Slider;

const COLORS: [u32; 6] = [0xffffff, 0xffe08a, 0xffb199, 0x9be7d8, 0xa9c8ff, 0x1c1a1f];

/// A round colour to choose; without a colour it stands for "none".
fn swatch(id: impl Into<ElementId>, color: Option<u32>, current: bool) -> Stateful<Div> {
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

impl SongEditor {
    pub(super) fn command_bar(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        let slides = self.words.is_none();
        let scope = match self.target {
            Target::Library | Target::Presentation(_) => "Saves to the library",
            Target::Schedule(_) => "Changes this schedule only",
        };
        let narrow = window.viewport_size().width < sized(1000.0);
        let name = |name: &'static str| if narrow { "" } else { name };
        let shape = |id: &'static str, glyph, tip, shape: Shape| {
            icon_button(id, glyph, tip, false)
                .on_click(cx.listener(move |this, _, window, cx| this.add_shape(shape, window, cx)))
        };
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap_1()
            .h_11()
            .px_2()
            .child(
                button("save", Some("check"), "Save and close", true)
                    .tooltip(command_tip(Command::SaveEdit, cx))
                    .on_click(cx.listener(|this, _, _, cx| this.save(cx))),
            )
            .child(
                button("cancel", None, "Cancel", false)
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(SongEditorEvent::Cancel))),
            )
            .when(self.deck && slides, |this| {
                this.child(divider()).child(
                    button("add-text", Some("type"), name("Text box"), false)
                        .tooltip(command_tip(Command::AddTextBox, cx))
                        .on_click(Self::runs(Command::AddTextBox, cx)),
                )
                .child(
                    button("add-picture", Some("image-plus"), name("Picture"), false)
                        .tooltip(command_tip(Command::AddPicture, cx))
                        .on_click(Self::runs(Command::AddPicture, cx)),
                )
                .child(shape("add-square", "square", "Rectangle", Shape::Rectangle))
                .child(shape("add-rounded", "squircle", "Rounded rectangle", Shape::Rounded))
                .child(shape("add-circle", "circle", "Ellipse", Shape::Ellipse))
                .child(shape("add-triangle", "triangle", "Triangle", Shape::Triangle))
                .child(shape("add-arrow", "move-right", "Arrow", Shape::Arrow))
                .child(divider())
                .children(Ratio::ALL.into_iter().enumerate().map(|(index, ratio)| {
                    button(("ratio", index), None, ratio.label(), self.ratio() == ratio)
                        .tooltip(tip_of("Proportions of the slides in this presentation"))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.set_ratio(ratio, window, cx)
                        }))
                }))
            })
            .child(div().flex_1())
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .px_2()
                    .text_xs()
                    .text_color(rgb(palette().muted))
                    .child(scope),
            )
            .when(self.only_words(), |this| {
                this.child(button("slides", Some("presentation"), "Slides", slides).on_click(
                    cx.listener(|this, _, window, cx| this.open_slides(window, cx)),
                ))
                .child(button("words", Some("file-text"), "Words", !slides).on_click(
                    cx.listener(|this, _, window, cx| this.open_words(window, cx)),
                ))
            })
    }

    /// Tools for whatever is selected.
    pub(super) fn format_bar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let object = match self.selected {
            Some(Element::Object(index)) => self.slide().objects.get(index),
            _ => None,
        };
        let tool = |command: Command, glyph: &'static str| {
            button(command.id(), Some(glyph), "", false)
                .tooltip(command_tip(command, cx))
                .on_click(Self::runs(command, cx))
        };
        let bar = div()
            .id("format")
            // Formatting must not take the keyboard away from the slide.
            .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
            .flex()
            .flex_none()
            .flex_wrap()
            .items_center()
            .gap_1()
            .min_h_11()
            .py_1()
            .px_2()
            .border_b_1()
            .border_color(rgb(palette().line))
            .child(tool(Command::Undo, "undo-2"))
            .child(tool(Command::Redo, "redo-2"));
        let bar = match (self.editing, object.map(|object| (object, &object.content))) {
            (true, _) => bar
                .child(divider())
                .child(font_picker(&self.font))
                .children(self.text_tools(cx)),
            (false, Some((object, Content::Shape { fill, line, .. }))) => {
                let tools = self.shape_tools(*fill, *line, object.opacity, cx);
                bar.child(divider()).children(tools)
            }
            (false, Some(_)) => bar,
            (false, None) => bar.child(divider()).child(
                div().px_2().text_sm().text_color(rgb(palette().muted)).child(match self.deck {
                    true => "Click a text to edit it, or anything else to move it",
                    false => "Click the words to edit them",
                }),
            ),
        };
        let vertical = object.and_then(|object| match object.content {
            Content::Text { vertical, .. } => Some(vertical),
            _ => None,
        });
        bar.children(vertical.map(|current| {
            let (glyph, tip, next) = match current {
                Vertical::Top => {
                    ("align-vertical-justify-start", "Text at the top", Vertical::Middle)
                }
                Vertical::Middle => {
                    ("align-vertical-justify-center", "Text in the middle", Vertical::Bottom)
                }
                Vertical::Bottom => {
                    ("align-vertical-justify-end", "Text at the bottom", Vertical::Top)
                }
            };
            icon_button("vertical", glyph, tip, false).on_click(cx.listener(move |this, _, _, cx| {
                this.change_object(cx, |object| {
                    if let Content::Text { vertical, .. } = &mut object.content {
                        *vertical = next;
                    }
                })
            }))
        }))
        .when(self.deck && self.selected.is_some(), |this| {
            this.child(divider())
                .child(tool(Command::BringForward, "bring-to-front"))
                .child(tool(Command::SendBackward, "send-to-back"))
        })
        .when(object.is_some(), |this| {
            this.child(tool(Command::Duplicate, "copy")).child(
                icon_button("delete-object", "trash", "Delete (Del)", false).on_click(
                    cx.listener(|this, _, window, cx| {
                        this.remove_object(window, cx);
                    }),
                ),
            )
        })
    }

    fn text_tools(&self, cx: &Context<Self>) -> Vec<AnyElement> {
        let editor = self.editor.read(cx);
        let (style, align) = (editor.current_style(), editor.paragraph_style().align);
        let size = style.size.unwrap_or(editor.defaults.size);
        let bold = style.bold.unwrap_or(editor.defaults.bold);
        let aligned = |command: Command, glyph, value: Align| {
            let editor = self.editor.clone();
            button(command.id(), Some(glyph), "", align == value)
                .tooltip(command_tip(command, cx))
                .on_click(move |_, _, cx| editor.update(cx, |e, cx| e.set_align(value, cx)))
                .into_any_element()
        };
        let styled = |command: Command, glyph, on: bool, change: fn(&mut SpanStyle, bool)| {
            let editor = self.editor.clone();
            button(command.id(), Some(glyph), "", on)
                .tooltip(command_tip(command, cx))
                .on_click(move |_, _, cx| {
                    editor.update(cx, |e, cx| e.update_style(cx, |style| change(style, !on)))
                })
                .into_any_element()
        };
        let resize = |id: &'static str, label, tip, delta: f32| {
            let editor = self.editor.clone();
            button(id, None, label, false)
                .tooltip(tip_of(tip))
                .on_click(move |_, _, cx| {
                    let next = (size + delta).clamp(12.0, 200.0);
                    editor.update(cx, |e, cx| e.update_style(cx, |style| style.size = Some(next)))
                })
                .into_any_element()
        };
        let gap = || divider().into_any_element();
        let unit = self.ruler.read(cx).unit;
        let mut tools = vec![
            styled(Command::Bold, "bold", bold, |style, on| style.bold = Some(on)),
            styled(Command::Italic, "italic", style.italic, |style, on| style.italic = on),
            styled(Command::Underline, "underline", style.underline, |s, on| s.underline = on),
            gap(),
            resize("smaller", "A−", "Smaller", -2.0),
            div().w_8().text_center().text_sm().child(format!("{size:.0}")).into_any_element(),
            resize("larger", "A+", "Larger", 2.0),
            gap(),
        ];
        tools.extend(COLORS.into_iter().enumerate().map(|(index, color)| {
            let editor = self.editor.clone();
            swatch(("color", index), Some(color), style.color == Some(color))
                .on_click(move |_, _, cx| {
                    editor.update(cx, |e, cx| e.update_style(cx, |s| s.color = Some(color)))
                })
                .into_any_element()
        }));
        tools.extend([
            gap(),
            aligned(Command::AlignLeft, "text-align-start", Align::Left),
            aligned(Command::AlignCenter, "text-align-center", Align::Center),
            aligned(Command::AlignRight, "text-align-end", Align::Right),
            aligned(Command::AlignJustify, "text-align-justify", Align::Justify),
            gap(),
            button("unit", Some("pencil-ruler"), unit.label(), false)
                .tooltip(tip_of("Unit of the ruler"))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.ruler.update(cx, |ruler, cx| {
                        ruler.unit = match ruler.unit {
                            Unit::Centimetres => Unit::Inches,
                            Unit::Inches => Unit::Centimetres,
                        };
                        cx.notify();
                    });
                    cx.notify();
                }))
                .into_any_element(),
        ]);
        tools
    }

    fn shape_tools(
        &self,
        fill: Option<u32>,
        line: Option<u32>,
        opacity: f32,
        cx: &Context<Self>,
    ) -> Vec<AnyElement> {
        let name = |name: &'static str| {
            div().px_1().text_sm().text_color(rgb(palette().muted)).child(name).into_any_element()
        };
        let choices = |id: &'static str, current: Option<u32>, outline: bool| {
            let colors = [None].into_iter().chain(COLORS.map(Some)).enumerate();
            let swatches = colors.map(move |(index, color)| {
                swatch((id, index), color, current == color)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.change_object(cx, |object| {
                            if let Content::Shape { fill, line, .. } = &mut object.content {
                                *(if outline { line } else { fill }) = color;
                            }
                        })
                    }))
                    .into_any_element()
            });
            swatches.collect::<Vec<_>>()
        };
        let fade = |id: &'static str, label, tip, by: f32| {
            button(id, None, label, false)
                .tooltip(tip_of(tip))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.change_object(cx, |object| {
                        object.opacity = (object.opacity + by).clamp(0.1, 1.0);
                    })
                }))
                .into_any_element()
        };
        let mut tools = vec![name("Fill")];
        tools.extend(choices("fill", fill, false));
        tools.extend([divider().into_any_element(), name("Outline")]);
        tools.extend(choices("line", line, true));
        tools.extend([
            divider().into_any_element(),
            name("Opacity"),
            fade("fainter", "−", "More see-through", -0.1),
            div()
                .w_10()
                .text_center()
                .text_sm()
                .child(format!("{:.0}%", opacity * 100.0))
                .into_any_element(),
            fade("stronger", "+", "Less see-through", 0.1),
        ]);
        tools
    }

    pub(super) fn zoom_bar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let place = format!("{} of {}", self.current + 1, self.slides.len());
        let hint = match &self.status {
            Some(status) => status.clone(),
            None => "Ctrl + scroll zooms, the middle mouse button moves the slide".into(),
        };
        let tool = |command: Command, glyph: &'static str| {
            button(command.id(), Some(glyph), "", false)
                .tooltip(command_tip(command, cx))
                .on_click(Self::runs(command, cx))
        };
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap_2()
            .h_9()
            .px_3()
            .border_t_1()
            .border_color(rgb(palette().line))
            .text_xs()
            .text_color(rgb(palette().muted))
            .child(div().flex_none().child(place))
            .child(div().flex_1().min_w_0().truncate().child(hint))
            .child(
                button("fit", Some("scan"), "Fit", false)
                    .h_7()
                    .when(self.view.fit, |this| this.bg(rgb(palette().raised)))
                    .tooltip(command_tip(Command::ZoomFit, cx))
                    .on_click(Self::runs(Command::ZoomFit, cx)),
            )
            .child(tool(Command::ZoomOut, "zoom-out"))
            .child(div().w(sized(150.0)).flex_none().child(Slider::new(&self.zoom)))
            .child(tool(Command::ZoomIn, "zoom-in"))
            .child(
                button("percent", None, format!("{:.0}%", self.view.zoom * 100.0), false)
                    .w(sized(58.0))
                    .h_7()
                    .tooltip(command_tip(Command::ZoomFull, cx))
                    .on_click(Self::runs(Command::ZoomFull, cx)),
            )
    }
}
