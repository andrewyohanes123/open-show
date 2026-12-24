//! The song editor: section thumbnails, a formatting bar, the ruler and an
//! editable slide.

use super::{
    commands::{Command, Run, Scope},
    font_picker::{FontEvent, Fonts, font_picker, fonts},
    palette::palette,
    widgets::*,
};
use crate::{
    db::songs::{Section, Song},
    import::song_file,
    slide::{Slide, Theme, slide_view},
    text::{
        editor::{EditorEvent, RichEditor},
        model::{Align, Document, SpanStyle},
        paint::{SLIDE_HEIGHT, SLIDE_WIDTH},
        ruler::{Ruler, Unit},
    },
};
use gpui_kit::{
    component::input::{Input, InputEvent, InputState, Textarea, TextareaState},
    prelude::*,
    *,
};

/// What an edit applies to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    Library,
    Schedule(usize),
    /// A presentation in the library, or a new one.
    Presentation(Option<i64>),
}

pub enum SongEditorEvent {
    Save(Box<Song>, Target),
    Cancel,
}

pub struct SongEditor {
    song: Song,
    target: Target,
    /// Edits free slides rather than the parts of a song.
    deck: bool,
    theme: Theme,
    section: usize,
    editor: Entity<RichEditor>,
    ruler: Entity<Ruler>,
    fields: [Entity<InputState>; 4],
    label: Entity<InputState>,
    font: Entity<Fonts>,
    /// All lyrics as text, while the Words view is open.
    words: Option<Entity<TextareaState>>,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<SongEditorEvent> for SongEditor {}

/// Ends the name of a verse that goes on from the slide before.
const CONTINUED: &str = " (cont.)";

const COLORS: [u32; 6] = [0xffffff, 0xffe08a, 0xffb199, 0x9be7d8, 0xa9c8ff, 0x1c1a1f];

impl SongEditor {
    pub fn new(
        mut song: Song,
        target: Target,
        deck: bool,
        theme: Theme,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        if song.sections.is_empty() {
            let label = if deck { "Slide 1" } else { "Verse 1" };
            song.sections.push(Section { label: label.into(), document: Document::default() });
        }
        let document = song.sections[0].document.clone();
        let editor = cx.new(|cx| RichEditor::new(document, theme.text(), theme.margin, cx));
        let ruler = cx.new(|cx| Ruler::new(editor.clone(), cx));
        let mut input = |placeholder: &'static str, value: &str| {
            let value = value.to_owned();
            cx.new(|cx| InputState::new(window, cx).placeholder(placeholder).default_value(value))
        };
        let fields = [
            input("Title", &song.title),
            input("Author", &song.author),
            input("Copyright", &song.copyright),
            input("CCLI number", &song.ccli),
        ];
        let label = input("Section name", &song.sections[0].label);
        let font = fonts(&theme.family, window, cx);
        let subscriptions = vec![
            cx.subscribe_in(&editor, window, |this, editor, event: &EditorEvent, window, cx| {
                match event {
                    EditorEvent::Changed => this.keep_document(cx),
                    EditorEvent::Split => {
                        let rest = editor.update(cx, |editor, cx| editor.split_off(cx));
                        this.keep_document(cx);
                        let label = this.free_label(rest.to_plain().trim().is_empty());
                        this.insert_section(Section { label, document: rest }, window, cx);
                    }
                    EditorEvent::NameSlide => {
                        let (label, rest) = editor.update(cx, |editor, cx| editor.take_line(cx));
                        this.keep_document(cx);
                        let label = if label.is_empty() { this.free_label(true) } else { label };
                        this.insert_section(Section { label, document: rest }, window, cx);
                    }
                }
            }),
            cx.subscribe(&label, |this, label, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    this.song.sections[this.section].label = label.read(cx).value().to_string();
                    cx.notify();
                }
            }),
            cx.subscribe_in(&font, window, |this, _, event: &FontEvent, window, cx| {
                let FontEvent::Confirm(family) = event;
                let family = family.as_ref().map(|family| family.to_string());
                this.editor.update(cx, |editor, cx| {
                    editor.update_style(cx, |style| style.family = family.clone())
                });
                window.focus(&this.editor.focus_handle(cx), cx);
            }),
            // The toolbar mirrors the style under the caret.
            cx.observe_in(&editor, window, |this, editor, window, cx| {
                let family = editor.read(cx).current_style().family;
                let family = SharedString::from(family.unwrap_or(this.theme.family.clone()));
                if this.font.read(cx).selected_value() != Some(&family) {
                    this.font.update(cx, |font, cx| font.set_selected_value(&family, window, cx));
                }
                cx.notify();
            }),
        ];
        window.focus(&editor.focus_handle(cx), cx);
        Self {
            song,
            target,
            deck,
            theme,
            section: 0,
            editor,
            ruler,
            fields,
            label,
            font,
            words: None,
            _subscriptions: subscriptions,
        }
    }

    fn open_section(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.section = index;
        let section = self.song.sections[index].clone();
        self.editor.update(cx, |editor, cx| editor.set_document(section.document, cx));
        self.label.update(cx, |label, cx| label.set_value(section.label, window, cx));
        window.focus(&self.editor.focus_handle(cx), cx);
        cx.notify();
    }

    fn keep_document(&mut self, cx: &mut Context<Self>) {
        self.song.sections[self.section].document = self.editor.read(cx).document().clone();
        cx.notify();
    }

    /// A name for a new section. The second half of a verse stays that verse.
    fn free_label(&self, empty: bool) -> String {
        let current = &self.song.sections[self.section].label;
        if !self.deck && !empty && !current.is_empty() {
            return match current.strip_suffix(CONTINUED) {
                Some(_) => current.clone(),
                None => format!("{current}{CONTINUED}"),
            };
        }
        let name = if self.deck { "Slide" } else { "Verse" };
        let taken = |label: &String| self.song.sections.iter().any(|s| s.label == *label);
        (1..).map(|number| format!("{name} {number}")).find(|label| !taken(label)).unwrap()
    }

    fn insert_section(&mut self, section: Section, window: &mut Window, cx: &mut Context<Self>) {
        self.song.sections.insert(self.section + 1, section);
        self.open_section(self.section + 1, window, cx);
    }

    fn add_section(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // New sections start with the look of the one being edited.
        let mut document = Document::default();
        document.paragraphs[0].style = self.editor.read(cx).paragraph_style();
        let label = self.free_label(true);
        self.insert_section(Section { label, document }, window, cx);
    }

    fn remove_section(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.song.sections.len() > 1 {
            self.song.sections.remove(self.section);
            self.open_section(self.section.min(self.song.sections.len() - 1), window, cx);
        }
    }

    fn lyrics(&self) -> String {
        let sections = self.song.sections.iter();
        let sections: Vec<String> = sections
            .map(|section| format!("[{}]\n{}", section.label, section.document.to_plain()))
            .collect();
        sections.join("\n\n")
    }

    fn open_words(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.words.is_none() {
            let lyrics = self.lyrics();
            let words = cx.new(|cx| {
                let mut state = TextareaState::new(window, cx);
                state.set_value(lyrics, window, cx);
                state
            });
            words.update(cx, |words, cx| words.focus(window, cx));
            self.words = Some(words);
            cx.notify();
        }
    }

    /// Takes over what was typed in the Words view, keeping the formatting of
    /// every line that is still there.
    fn close_words(&mut self, cx: &App) {
        let Some(words) = self.words.take() else { return };
        let text = words.read(cx).value().to_string();
        // Only looking at the words must not rearrange anything.
        if text.trim_end() == self.lyrics().trim_end() {
            return;
        }
        let mut old: Vec<Option<Section>> = self.song.sections.drain(..).map(Some).collect();
        let model = old.first().cloned().flatten().map(|section| section.document);
        let model = model.unwrap_or_default();
        self.song.sections = song_file::sections(&text)
            .into_iter()
            .map(|(label, words)| {
                let same = old.iter_mut().find(|section| {
                    section.as_ref().is_some_and(|section| section.label == label)
                });
                let document = match same.and_then(Option::take) {
                    Some(section) => section.document.with_words(&words),
                    None => model.with_words(&words),
                };
                Section { label, document }
            })
            .collect();
        if self.song.sections.is_empty() {
            let section = Section { label: "Verse 1".into(), document: Document::default() };
            self.song.sections.push(section);
        }
    }

    fn open_slides(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.words.is_some() {
            self.close_words(cx);
            self.open_section(self.section.min(self.song.sections.len() - 1), window, cx);
        }
    }

    fn save(&mut self, cx: &mut Context<Self>) {
        self.close_words(cx);
        let value = |index: usize| self.fields[index].read(cx).value().trim().to_owned();
        let title = value(0);
        let untitled = if self.deck { "Untitled presentation" } else { "Untitled song" };
        self.song.title = if title.is_empty() { untitled.into() } else { title };
        (self.song.author, self.song.copyright, self.song.ccli) = (value(1), value(2), value(3));
        cx.emit(SongEditorEvent::Save(Box::new(self.song.clone()), self.target));
    }

    fn run(&mut self, command: Command, _: &mut Window, cx: &mut Context<Self>) {
        if command == Command::SaveEdit {
            self.save(cx);
        }
    }

    fn toolbar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let editor = self.editor.read(cx);
        let (style, align) = (editor.current_style(), editor.paragraph_style().align);
        let size = style.size.unwrap_or(editor.defaults.size);
        let bold = style.bold.unwrap_or(editor.defaults.bold);
        let divider = || div().w_px().h_5().mx_1().bg(rgb(palette().line));
        let aligned = |id: &'static str, glyph, tip, value: Align| {
            let editor = self.editor.clone();
            icon_button(id, glyph, tip, align == value)
                .on_click(move |_, _, cx| editor.update(cx, |e, cx| e.set_align(value, cx)))
        };
        let styled = |id: &'static str, glyph, tip, on: bool, change: fn(&mut _, bool)| {
            let editor = self.editor.clone();
            icon_button(id, glyph, tip, on).on_click(move |_, _, cx| {
                editor.update(cx, |e, cx| e.update_style(cx, |style| change(style, !on)))
            })
        };
        let resize = |id: &'static str, label, delta: f32| {
            let editor = self.editor.clone();
            button(id, None, label, false).on_click(move |_, _, cx| {
                let next = (size + delta).clamp(12.0, 160.0);
                editor.update(cx, |e, cx| e.update_style(cx, |style| style.size = Some(next)))
            })
        };
        let unit = self.ruler.read(cx).unit;
        let formatting = div()
            // Formatting must not take the keyboard away from the editor.
            .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
            .flex()
            .flex_none()
            .items_center()
            .gap_1()
            .child(icon_button("undo", "undo-2", "Undo (Ctrl+Z)", false).on_click(cx.listener(
                |this, _, _, cx| this.editor.update(cx, |editor, cx| editor.undo(cx)),
            )))
            .child(icon_button("redo", "redo-2", "Redo (Ctrl+Y)", false).on_click(cx.listener(
                |this, _, _, cx| this.editor.update(cx, |editor, cx| editor.redo(cx)),
            )))
            .child(divider())
            .child(styled("bold", "bold", "Bold (Ctrl+B)", bold, |s: &mut SpanStyle, on| s.bold = Some(on)))
            .child(styled("italic", "italic", "Italic (Ctrl+I)", style.italic, |s, on| s.italic = on))
            .child(styled("underline", "underline", "Underline (Ctrl+U)", style.underline, |s, on| s.underline = on))
            .child(divider())
            .child(resize("smaller", "A−", -2.0))
            .child(div().w_8().text_center().text_sm().child(format!("{size:.0}")))
            .child(resize("larger", "A+", 2.0))
            .child(divider())
            .children(COLORS.into_iter().enumerate().map(|(index, color)| {
                let editor = self.editor.clone();
                let current = style.color == Some(color);
                div()
                    .id(("color", index))
                    .size_5()
                    .rounded_full()
                    .cursor_pointer()
                    .bg(rgb(color))
                    .border_2()
                    .border_color(rgb(if current { palette().accent } else { palette().line }))
                    .on_click(move |_, _, cx| {
                        editor.update(cx, |e, cx| e.update_style(cx, |s| s.color = Some(color)))
                    })
            }))
            .child(divider())
            .child(aligned("align-left", "text-align-start", "Align left (Ctrl+L)", Align::Left))
            .child(aligned("align-center", "text-align-center", "Centre (Ctrl+E)", Align::Center))
            .child(aligned("align-right", "text-align-end", "Align right (Ctrl+R)", Align::Right))
            .child(aligned("align-justify", "text-align-justify", "Justify (Ctrl+J)", Align::Justify))
            .child(divider())
            .child(button("unit", Some("pencil-ruler"), unit.label(), false).on_click(cx.listener(
                |this, _, _, cx| {
                    this.ruler.update(cx, |ruler, cx| {
                        ruler.unit = match ruler.unit {
                            Unit::Centimetres => Unit::Inches,
                            Unit::Inches => Unit::Centimetres,
                        };
                        cx.notify();
                    });
                    cx.notify();
                },
            )));
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap_2()
            .h_11()
            .px_3()
            .bg(rgb(palette().panel))
            .child(font_picker(&self.font))
            .child(formatting)
    }

    fn words_view(words: &Entity<TextareaState>) -> impl IntoElement {
        div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .items_center()
            .p_6()
            .gap_2()
            .child(div().text_sm().text_color(rgb(palette().muted)).child(
                "Start a section with its name, such as [Verse 1] or Chorus. \
                 An empty line also starts a new one.",
            ))
            .child(
                div()
                    .w(px(760.0))
                    .flex_1()
                    .min_h_0()
                    .child(Textarea::new(words).h(relative(1.0))),
            )
    }
}

impl Render for SongEditor {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let zoom = self.editor.read(cx).zoom();
        let (top, bottom) = self.theme.background;
        let scope = match self.target {
            Target::Library | Target::Presentation(_) => "Saves to the library",
            Target::Schedule(_) => "Changes this schedule only",
        };
        let body = match &self.words {
            Some(words) => Self::words_view(words).into_any_element(),
            None => {
                div()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .child(
                        div()
                            .id("sections")
                            .w(px(220.0))
                            .flex_none()
                            .p_3()
                            .flex()
                            .flex_col()
                            .gap_3()
                            .overflow_y_scroll()
                            .bg(rgb(palette().panel))
                            .children(self.song.sections.iter().enumerate().map(|(index, section)| {
                                let slide = Slide {
                                    label: String::new(),
                                    document: section.document.clone(),
                                    ..Slide::default()
                                };
                                let current = index == self.section;
                                div()
                                    .id(("section", index))
                                    .flex_none()
                                    .cursor_pointer()
                                    .child(div().pb_1().text_xs().child(section.label.clone()))
                                    .child(
                                        div()
                                            .h(px(110.0))
                                            .border_2()
                                            .border_color(rgb(if current {
                                                palette().accent
                                            } else {
                                                palette().line
                                            }))
                                            .child(slide_view(Some(slide), self.theme.clone())),
                                    )
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.open_section(index, window, cx)
                                    }))
                            }))
                            .child(
                                div()
                                    .flex()
                                    .flex_none()
                                    .gap_1()
                                    .child(button("add", Some("plus"), "Section", false).on_click(
                                        cx.listener(|this, _, window, cx| this.add_section(window, cx)),
                                    ))
                                    .child(icon_button("remove", "trash", "Delete this section", false).on_click(
                                        cx.listener(|this, _, window, cx| this.remove_section(window, cx)),
                                    )),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_w_0()
                            .child(self.toolbar(cx))
                            .child(
                                div()
                                    .id("canvas")
                                    .flex_1()
                                    .min_h_0()
                                    .overflow_scroll()
                                    .p_6()
                                    .flex()
                                    .flex_col()
                                    .items_center()
                                    .gap_2()
                                    .child(div().w(px(240.0)).child(Input::new(&self.label)))
                                    .child(self.ruler.clone())
                                    .child(
                                        div()
                                            .flex_none()
                                            .flex()
                                            .flex_col()
                                            .justify_center()
                                            .w(px(SLIDE_WIDTH * zoom))
                                            .min_h(px(SLIDE_HEIGHT * zoom))
                                            .px(px(self.theme.margin * zoom))
                                            .bg(linear_gradient(
                                                180.0,
                                                linear_color_stop(rgb(top), 0.0),
                                                linear_color_stop(rgb(bottom), 1.0),
                                            ))
                                            .child(self.editor.clone()),
                                    ),
                            ),
                    ).into_any_element()
            }
        };
        div()
            .size_full()
            .flex()
            .flex_col()
            .key_context(Scope::EDITOR)
            .on_action(cx.listener(|this, command: &Run, window, cx| {
                this.run(command.0, window, cx)
            }))
            .bg(rgb(palette().base))
            .text_color(rgb(palette().text))
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap_2()
                    .p_3()
                    .border_b_1()
                    .border_color(rgb(palette().line))
                    .child(button("slides", Some("presentation"), "Slides", self.words.is_none())
                        .on_click(cx.listener(|this, _, window, cx| this.open_slides(window, cx))))
                    .child(button("words", Some("file-text"), "Words", self.words.is_some())
                        .on_click(cx.listener(|this, _, window, cx| this.open_words(window, cx))))
                    .children(self.fields.iter().take(if self.deck { 1 } else { 4 }).map(
                        |field| div().flex_1().child(Input::new(field)),
                    ))
                    .child(div().text_xs().text_color(rgb(palette().muted)).child(scope))
                    .child(
                        button("cancel", None, "Cancel", false)
                            .on_click(cx.listener(|_, _, _, cx| cx.emit(SongEditorEvent::Cancel))),
                    )
                    .child(
                        button("save", Some("check"), "Save", true)
                            .on_click(cx.listener(|this, _, _, cx| this.save(cx))),
                    ),
            )
            .child(body)
    }
}
