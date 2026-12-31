//! The editor for songs and presentations: slide thumbnails, tools, the ruler
//! and a canvas that zooms.

mod canvas;
mod menus;
mod toolbar;

use super::{
    adjust_editor::{AdjustEditor, AdjustEvent},
    colors::to_rgb,
    commands::{Command, Run, Scope},
    files,
    font_picker::{FontEvent, Fonts, fonts},
    palette::palette,
    viewport::{LEAST, MOST, Viewport},
    widgets::*,
};
use crate::{
    db::songs::{Section, Song},
    import::song_file,
    media::{self, Media, MediaKind},
    object::{Content, Frame, Object, Shape},
    slide::{Element, Ratio, Slide, Theme, slide_view, words_in},
    text::{
        editor::{Caret, EditorEvent, RichEditor},
        model::{Align, Document, Vertical},
        paint::{SLIDE_WIDTH, TextArea},
        ruler::Ruler,
    },
};
use canvas::{Bars, Drag};
use gpui_kit::{
    component::{
        TitleBar,
        color_picker::{ColorPickerEvent, ColorPickerState},
        input::{Input, InputEvent, InputState, Textarea, TextareaState},
        menu::ContextMenuExt,
        slider::{SliderEvent, SliderState, ValueMapping},
    },
    prelude::*,
    *,
};
use std::path::PathBuf;

/// What an edit applies to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    Library,
    Schedule(usize),
    /// A presentation in the library, or a new one.
    Presentation(Option<i64>),
}

pub enum SongEditorEvent {
    /// The song with its parts, or the slides of a presentation of that name.
    Save { song: Box<Song>, slides: Vec<Slide>, theme: Box<Theme>, target: Target },
    Cancel,
    CloseWindow,
}

/// A state undo can return to.
struct Snapshot {
    slides: Vec<Slide>,
    theme: Theme,
    current: usize,
    selected: Option<Element>,
    editing: bool,
    caret: Caret,
}

/// How the slides look, and how they could.
pub struct Looks {
    pub theme: Theme,
    /// Those to choose from, if there is a choice.
    pub themes: Vec<Theme>,
    /// The proportions that new slides are made for.
    pub screen: Ratio,
}

pub struct SongEditor {
    /// Title and credits. The words are in `slides` until it is saved.
    song: Song,
    /// The parts of a song, or free slides.
    slides: Vec<Slide>,
    target: Target,
    /// Edits free slides rather than the parts of a song.
    deck: bool,
    theme: Theme,
    /// See [`Looks`].
    themes: Vec<Theme>,
    /// That of the screens. Slides of a presentation have their own.
    screen: Ratio,
    current: usize,
    selected: Option<Element>,
    /// The selected element's text is in `editor` and takes the keyboard.
    editing: bool,
    editor: Entity<RichEditor>,
    ruler: Entity<Ruler>,
    fields: [Entity<InputState>; 4],
    label: Entity<InputState>,
    font: Entity<Fonts>,
    /// See [`Paint`].
    pickers: [Entity<ColorPickerState>; 3],
    /// The one that is open, and whether undo has a step for it already.
    picking: Option<(Paint, bool)>,
    zoom: Entity<SliderState>,
    /// All lyrics as text, while the Words view is open.
    words: Option<Entity<TextareaState>>,
    view: Viewport,
    /// Where the canvas is in the window.
    bounds: Bounds<Pixels>,
    canvas: FocusHandle,
    cursor: CursorStyle,
    drag: Option<Drag>,
    /// Lines an element is snapped to: across at x, or down at y.
    guides: (Option<f32>, Option<f32>),
    /// The space bar is held to move the slide around.
    panning: bool,
    copied: Option<Object>,
    /// The dialog for the selected picture.
    adjusting: Option<(Entity<AdjustEditor>, Subscription)>,
    slide_scroll: ScrollHandle,
    bars: Bars,
    undo: Vec<Snapshot>,
    redo: Vec<Snapshot>,
    status: Option<SharedString>,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<SongEditorEvent> for SongEditor {}

/// What a colour is chosen for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Paint {
    Words,
    Fill,
    Outline,
}

impl Paint {
    const ALL: [Self; 3] = [Self::Words, Self::Fill, Self::Outline];
}

/// Ends the name of a verse that goes on from the slide before.
const CONTINUED: &str = " (cont.)";
const UNDO_LIMIT: usize = 200;

impl SongEditor {
    /// Edits `slides` of a presentation or, without them, the parts of a song.
    pub fn new(
        song: Song,
        slides: Option<Vec<Slide>>,
        target: Target,
        Looks { theme, themes, screen }: Looks,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let deck = slides.is_some();
        let part = |Section { label, document }: &Section| Slide {
            label: label.clone(),
            document: document.clone(),
            ..Slide::default()
        };
        let mut slides = slides.unwrap_or_else(|| song.sections.iter().map(part).collect());
        if slides.is_empty() {
            let label = if deck { "Slide 1" } else { "Verse 1" };
            let ratio = if deck { screen } else { Ratio::default() };
            slides.push(Slide { label: label.into(), ratio, ..Slide::default() });
        }
        let ratio = if deck { slides[0].ratio } else { screen };
        let area = words_in(slides[0].words_area(&theme, ratio), ratio);
        let editor = cx.new(|cx| {
            let mut editor = RichEditor::new(Document::default(), theme.text(), area, cx);
            (editor.shadow, editor.outline) = (theme.shadow, theme.letters());
            editor
        });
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
        let label = input(if deck { "Slide name" } else { "Section name" }, "");
        let font = fonts(&theme.family, window, cx);
        let pickers = Paint::ALL.map(|_| cx.new(|cx| ColorPickerState::new(window, cx)));
        let zoom = cx.new(|_| {
            SliderState::new()
                .max(MOST * 100.0)
                .min(LEAST * 100.0)
                .mapping(ValueMapping::Logarithmic)
                .default_value(100.0)
        });
        let mut subscriptions = vec![
            cx.subscribe_in(&editor, window, Self::text_event),
            cx.subscribe(&label, |this, label, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    this.slides[this.current].label = label.read(cx).value().to_string();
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
            cx.subscribe(&zoom, |this, _, event: &SliderEvent, cx| {
                if let SliderEvent::Change(value) = event {
                    this.view.zoom_to(value.end() / 100.0);
                    cx.notify();
                }
            }),
        ];
        for (picker, paint) in pickers.iter().zip(Paint::ALL) {
            subscriptions.push(cx.subscribe(picker, move |this, _, event, cx| {
                if let ColorPickerEvent::Change(Some(color)) = event {
                    this.pick(paint, to_rgb(*color), cx);
                }
            }));
            subscriptions.push(cx.observe_in(picker, window, move |this, _, window, cx| {
                this.picker_moved(paint, window, cx)
            }));
        }
        let mut this = Self {
            song,
            slides,
            target,
            deck,
            theme,
            themes,
            screen,
            current: 0,
            selected: None,
            editing: false,
            editor,
            ruler,
            fields,
            label,
            font,
            pickers,
            picking: None,
            zoom,
            words: None,
            view: Viewport::default(),
            bounds: Bounds::default(),
            canvas: cx.focus_handle(),
            cursor: CursorStyle::Arrow,
            drag: None,
            guides: (None, None),
            panning: false,
            copied: None,
            adjusting: None,
            slide_scroll: ScrollHandle::new(),
            bars: Bars::default(),
            undo: Vec::new(),
            redo: Vec::new(),
            status: None,
            _subscriptions: subscriptions,
        };
        this.open_slide(0, window, cx);
        // A menu gives the keyboard back to the window once it has closed.
        cx.on_next_frame(window, |this, window, cx| this.take_focus(window, cx));
        this
    }

    /// Gives the keyboard to whatever is being edited.
    pub fn take_focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.editing {
            window.focus(&self.editor.focus_handle(cx), cx);
        } else {
            window.focus(&self.canvas, cx);
        }
    }

    fn slide(&self) -> &Slide {
        &self.slides[self.current]
    }

    /// The proportions of the slide on the canvas.
    fn ratio(&self) -> Ratio {
        self.ratio_of(self.slide())
    }

    fn ratio_of(&self, slide: &Slide) -> Ratio {
        if self.deck { slide.ratio } else { self.screen }
    }

    /// Changes the whole presentation to other proportions.
    fn set_ratio(&mut self, ratio: Ratio, window: &mut Window, cx: &mut Context<Self>) {
        if self.slides.iter().all(|slide| slide.ratio == ratio) {
            return;
        }
        self.remember(cx);
        for slide in &mut self.slides {
            let picture = slide.media.as_ref().and_then(|media| media.still());
            let picture = picture.and_then(|path| image::image_dimensions(path).ok());
            let picture = picture.map(|(width, height)| size(width as f32, height as f32));
            slide.set_ratio(&self.theme, ratio, picture);
        }
        self.view.fit_page();
        self.zoomed(window, cx);
    }

    /// Shows the slides in another theme.
    fn choose_theme(&mut self, theme: Theme, window: &mut Window, cx: &mut Context<Self>) {
        if theme == self.theme {
            return;
        }
        self.remember(cx);
        if theme.family != self.theme.family {
            self.slides.iter_mut().for_each(|slide| slide.forget_font(&self.theme.family));
        }
        let caret = self.editor.read(cx).caret();
        self.wear(theme, cx);
        self.select(self.selected, self.editing, window, cx);
        self.editor.update(cx, |editor, cx| editor.set_caret(caret, cx));
    }

    /// Lets the text editor show words the way this theme does.
    fn wear(&mut self, theme: Theme, cx: &mut Context<Self>) {
        self.editor.update(cx, |editor, cx| {
            editor.defaults = theme.text();
            (editor.shadow, editor.outline) = (theme.shadow, theme.letters());
            cx.notify();
        });
        self.theme = theme;
    }

    fn slide_mut(&mut self) -> &mut Slide {
        &mut self.slides[self.current]
    }

    fn text_event(
        &mut self,
        editor: &Entity<RichEditor>,
        event: &EditorEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            // The slides do not have the change yet, so they are the state to
            // return to.
            EditorEvent::Step(caret) => self.remember_at(*caret),
            EditorEvent::Changed => self.keep_text(window, cx),
            EditorEvent::Split => {
                self.remember(cx);
                let mut rest = Document::default();
                if self.selected == Some(Element::Words) {
                    rest = editor.update(cx, |editor, cx| editor.split_off(cx));
                    self.keep_text(window, cx);
                }
                let label = self.free_label(rest.to_plain().trim().is_empty());
                self.insert_slide(self.new_slide(label, rest), window, cx);
            }
            EditorEvent::NameSlide if self.selected == Some(Element::Words) => {
                self.remember(cx);
                let (label, rest) = editor.update(cx, |editor, cx| editor.take_line(cx));
                self.keep_text(window, cx);
                let label = if label.is_empty() { self.free_label(true) } else { label };
                self.insert_slide(self.new_slide(label, rest), window, cx);
            }
            EditorEvent::NameSlide => {}
        }
    }

    /// Takes over what was typed.
    fn keep_text(&mut self, window: &Window, cx: &mut Context<Self>) {
        let (true, Some(element)) = (self.editing, self.selected) else { return };
        let editor = self.editor.read(cx);
        let (document, height) = (editor.document().clone(), editor.natural_height(window));
        let bottom = self.ratio().height();
        let slide = &mut self.slides[self.current];
        slide.set_document(element, document);
        // A text box grows with its text as long as there is room below it.
        if let Element::Object(index) = element {
            let frame = &mut slide.objects[index].frame;
            frame.height = frame.height.max(height.min(bottom - frame.y));
        }
        cx.notify();
    }

    fn open_slide(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.drop_blank_box();
        self.current = index;
        self.slide_scroll.scroll_to_item(index);
        self.selected = None;
        let slide = self.slide();
        // An imported slide is a picture, so its words are rarely wanted.
        let write = slide.media.is_none() && slide.objects.is_empty();
        let label = slide.label.clone();
        self.label.update(cx, |field, cx| field.set_value(label, window, cx));
        self.select(write.then_some(Element::Words), true, window, cx);
    }

    /// Selects an element, or nothing. With `write` its text is edited.
    fn select(
        &mut self,
        element: Option<Element>,
        write: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let removed = if element == self.selected { None } else { self.drop_blank_box() };
        let element = element.map(|element| match (element, removed) {
            (Element::Object(index), Some(gone)) if index > gone => Element::Object(index - 1),
            _ => element,
        });
        self.selected = element;
        let document = element.filter(|_| write).and_then(|it| self.slide().document(it)).cloned();
        self.editing = document.is_some();
        match document {
            Some(document) => {
                self.editor.update(cx, |editor, cx| editor.set_document(document, cx));
                self.place_editor(window, cx);
                window.focus(&self.editor.focus_handle(cx), cx);
            }
            None => window.focus(&self.canvas, cx),
        }
        self.status = None;
        cx.notify();
    }

    /// Removes the selected text box if nothing was written in it, because
    /// nobody could find it again. Returns its index.
    fn drop_blank_box(&mut self) -> Option<usize> {
        let Some(Element::Object(index)) = self.selected else { return None };
        let slide = self.slides.get_mut(self.current)?;
        let blank = slide.objects.get(index)?.document()?.to_plain().trim().is_empty();
        blank.then(|| {
            slide.remove(index);
            index
        })
    }

    /// Where an element is on the page. The words of a song may need more room
    /// than a slide has; they are spread over several slides later.
    fn frame(&self, element: Element, window: &Window, cx: &App) -> Frame {
        let mut frame = self.slide().frame(element, &self.theme, self.ratio());
        if !self.deck && self.editing {
            frame.height = frame.height.max(self.editor.read(cx).natural_height(window));
        }
        frame
    }

    fn text_area(&self, element: Element, frame: Frame) -> TextArea {
        match element {
            Element::Words => words_in(frame, self.ratio()),
            Element::Object(index) => self.slide().objects[index].text_area(),
        }
    }

    /// Gives the text editor the size and zoom of the element it stands for.
    fn place_editor(&mut self, window: &Window, cx: &mut Context<Self>) {
        let (true, Some(element)) = (self.editing, self.selected) else { return };
        let area = self.text_area(element, self.frame(element, window, cx));
        self.editor.update(cx, |editor, cx| {
            editor.set_area(area, cx);
            editor.set_zoom(self.view.zoom, cx);
        });
    }

    fn snapshot(&self, caret: Caret) -> Snapshot {
        let (slides, theme) = (self.slides.clone(), self.theme.clone());
        let (current, selected, editing) = (self.current, self.selected, self.editing);
        Snapshot { slides, theme, current, selected, editing, caret }
    }

    fn remember_at(&mut self, caret: Caret) {
        self.undo.push(self.snapshot(caret));
        if self.undo.len() > UNDO_LIMIT {
            self.undo.remove(0);
        }
        self.redo.clear();
    }

    /// Makes the present state one that undo returns to.
    fn remember(&mut self, cx: &App) {
        self.remember_at(self.editor.read(cx).caret());
    }

    fn travel(&mut self, back: bool, window: &mut Window, cx: &mut Context<Self>) {
        let now = self.snapshot(self.editor.read(cx).caret());
        let (from, to) = match back {
            true => (&mut self.undo, &mut self.redo),
            false => (&mut self.redo, &mut self.undo),
        };
        // A press that changed nothing is no step.
        let goal = loop {
            match from.pop() {
                Some(state) if (&state.slides, &state.theme) == (&now.slides, &now.theme) => {}
                Some(state) => break state,
                None => return,
            }
        };
        to.push(now);
        self.slides = goal.slides;
        self.wear(goal.theme, cx);
        self.current = goal.current;
        self.selected = goal.selected;
        let label = self.slide().label.clone();
        self.label.update(cx, |field, cx| field.set_value(label, window, cx));
        self.select(goal.selected, goal.editing, window, cx);
        self.editor.update(cx, |editor, cx| editor.set_caret(goal.caret, cx));
    }

    /// A name for a new slide. The second half of a verse stays that verse.
    fn free_label(&self, empty: bool) -> String {
        let current = &self.slide().label;
        if !self.deck && !empty && !current.is_empty() {
            return match current.strip_suffix(CONTINUED) {
                Some(_) => current.clone(),
                None => format!("{current}{CONTINUED}"),
            };
        }
        let name = if self.deck { "Slide" } else { "Verse" };
        let taken = |label: &String| self.slides.iter().any(|slide| slide.label == *label);
        (1..).map(|number| format!("{name} {number}")).find(|label| !taken(label)).unwrap()
    }

    /// Another slide of the same proportions.
    fn new_slide(&self, label: String, document: Document) -> Slide {
        Slide { label, document, ratio: self.slide().ratio, ..Slide::default() }
    }

    fn insert_slide(&mut self, slide: Slide, window: &mut Window, cx: &mut Context<Self>) {
        self.slides.insert(self.current + 1, slide);
        self.open_slide(self.current + 1, window, cx);
    }

    fn add_slide(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.remember(cx);
        // New slides start with the look of the one being edited.
        let mut document = Document::default();
        document.paragraphs[0].style = self.slide().document.paragraphs[0].style.clone();
        let label = self.free_label(true);
        self.insert_slide(self.new_slide(label, document), window, cx);
    }

    fn remove_slide(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.slides.len() > 1 {
            self.remember(cx);
            self.slides.remove(self.current);
            self.selected = None;
            self.open_slide(self.current.min(self.slides.len() - 1), window, cx);
        }
    }

    fn move_slide(&mut self, down: bool, window: &mut Window, cx: &mut Context<Self>) {
        let target = self.current.checked_add_signed(if down { 1 } else { -1 });
        if let Some(target) = target.filter(|target| *target < self.slides.len()) {
            self.remember(cx);
            self.slides.swap(self.current, target);
            self.open_slide(target, window, cx);
        }
    }

    /// Adds an object in front of the others and selects it.
    fn add_object(&mut self, object: Object, window: &mut Window, cx: &mut Context<Self>) {
        self.remember(cx);
        let element = self.slide_mut().add(object);
        self.select(Some(element), true, window, cx);
    }

    fn add_text_box(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mut document = Document::default();
        document.paragraphs[0].style.align = Align::Left;
        // Below the words of the slide, which are in its middle.
        let blank = self.slide().document.to_plain().trim().is_empty();
        let middle = self.ratio().height() * if blank { 0.5 } else { 0.78 };
        let frame = Frame::new(SLIDE_WIDTH / 2.0 - 210.0, middle - 36.0, 420.0, 72.0);
        let content = Content::Text { document, vertical: Vertical::Top };
        self.add_object(Object::new(frame, content), window, cx);
    }

    fn add_shape(&mut self, shape: Shape, window: &mut Window, cx: &mut Context<Self>) {
        let middle = self.ratio().height() / 2.0;
        let frame = Frame::new(SLIDE_WIDTH / 2.0 - 120.0, middle - 80.0, 240.0, 160.0);
        let content = Content::Shape { shape, fill: Some(0xa9c8ff), line: None };
        self.add_object(Object::new(frame, content), window, cx);
    }

    fn add_pictures(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let picked = files::choose(true, window, cx);
        cx.spawn_in(window, async move |this, cx| {
            let paths = match picked.await {
                Ok(paths) => paths,
                Err(error) => {
                    let _ = this.update(cx, |this, cx| {
                        this.status = Some(format!("{error:#}").into());
                        cx.notify();
                    });
                    return;
                }
            };
            let Some(first) = paths.first() else { return };
            let _ = cx.update(|_, cx| files::used(first, cx));
            let read = |path: PathBuf| {
                let media = media::import(&path).ok().filter(|it| it.kind == MediaKind::Image);
                let size = media.and_then(|it| Some((image::image_dimensions(&it.path).ok()?, it.path)));
                size.ok_or(path)
            };
            let task = cx.background_executor();
            let pictures = task.spawn(async move { paths.into_iter().map(read).collect::<Vec<_>>() });
            let pictures = pictures.await;
            let _ = this.update_in(cx, |this, window, cx| {
                for picture in pictures {
                    match picture {
                        Ok(((width, height), path)) => {
                            // Half the slide: large enough to see, small enough to move.
                            let Frame { width: across, height: down, .. } = this.ratio().page();
                            let room =
                                Frame::new(across / 4.0, down / 4.0, across / 2.0, down / 2.0);
                            let frame = Frame::centred(width as f32, height as f32, room);
                            this.add_object(Object::picture(frame, path), window, cx);
                        }
                        Err(path) => {
                            let name = path.file_name().unwrap_or_default().to_string_lossy();
                            this.status = Some(format!("{name} is not a picture").into());
                            cx.notify();
                        }
                    }
                }
            });
        })
        .detach();
    }

    /// Changes the selected object as one step of undo.
    fn change_object(&mut self, cx: &mut Context<Self>, change: impl FnOnce(&mut Object)) {
        if let Some(Element::Object(_)) = self.selected {
            self.remember(cx);
            self.alter_object(cx, change);
        }
    }

    /// Opens the dialog for the selected picture.
    fn adjust_picture(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Element::Object(index)) = self.selected else { return };
        let Content::Picture { path, adjust } = &self.slide().objects[index].content else { return };
        let media = Media::new(path.clone(), MediaKind::Image);
        let media = Media { adjust: *adjust, ..media };
        let dialog = cx.new(|cx| AdjustEditor::new(&media, cx));
        let events = cx.subscribe_in(&dialog, window, |this, _, event, window, cx| {
            this.adjusting = None;
            if let AdjustEvent::Done(new) = *event {
                this.change_object(cx, |object| {
                    if let Content::Picture { adjust, .. } = &mut object.content {
                        *adjust = new;
                    }
                });
            }
            this.take_focus(window, cx);
            cx.notify();
        });
        dialog.update(cx, |dialog, cx| dialog.focus(window, cx));
        self.adjusting = Some((dialog, events));
        cx.notify();
    }

    fn alter_object(&mut self, cx: &mut Context<Self>, change: impl FnOnce(&mut Object)) {
        if let Some(Element::Object(index)) = self.selected {
            change(&mut self.slide_mut().objects[index]);
            cx.notify();
        }
    }

    /// The colour something has now, that of the theme included.
    fn color_of(&self, paint: Paint, cx: &App) -> Option<u32> {
        if paint == Paint::Words {
            let editor = self.editor.read(cx);
            return Some(editor.current_style().color.unwrap_or(editor.defaults.color));
        }
        let Some(Element::Object(index)) = self.selected else { return None };
        match self.slide().objects.get(index)?.content {
            Content::Shape { fill, .. } if paint == Paint::Fill => fill,
            Content::Shape { line, .. } => line,
            _ => None,
        }
    }

    /// Paints the selected words or shape; without a colour, words follow the
    /// theme and a shape has no such part.
    fn paint(&mut self, paint: Paint, color: Option<u32>, cx: &mut Context<Self>) {
        if paint == Paint::Words {
            self.editor.update(cx, |editor, cx| {
                editor.update_style(cx, |style| style.color = color);
            });
            return;
        }
        // The picker is open and has made its step.
        if self.picking != Some((paint, true)) {
            self.remember(cx);
        }
        self.alter_object(cx, |object| {
            if let Content::Shape { fill, line, .. } = &mut object.content {
                *(if paint == Paint::Fill { fill } else { line }) = color;
            }
        });
    }

    /// Takes a colour from the picker. Its sliders send many of them, which
    /// are one step of undo as long as it stays open.
    fn pick(&mut self, paint: Paint, color: u32, cx: &mut Context<Self>) {
        let first = self.picking == Some((paint, false));
        if first && paint == Paint::Words {
            self.editor.update(cx, |editor, cx| editor.begin_group(cx));
        }
        self.paint(paint, Some(color), cx);
        if first {
            self.picking = Some((paint, true));
        }
    }

    /// Follows a picker that opens or closes.
    fn picker_moved(&mut self, paint: Paint, window: &mut Window, cx: &mut Context<Self>) {
        let picker = &self.pickers[paint as usize];
        let open = picker.read(cx).is_open();
        let known = self.picking.is_some_and(|(open, _)| open == paint);
        if open && !known {
            self.picking = Some((paint, false));
            if let Some(color) = self.color_of(paint, cx) {
                picker.update(cx, |picker, cx| picker.set_value(rgb(color), window, cx));
            }
        } else if !open && known {
            self.picking = None;
            if paint == Paint::Words {
                self.editor.update(cx, |editor, cx| editor.end_group(cx));
            }
            cx.on_next_frame(window, |this, window, cx| this.take_focus(window, cx));
        }
    }

    fn has_own_colors(&self) -> bool {
        self.slides.iter().any(Slide::has_own_colors)
    }

    /// Lets all words of all slides have the colour of the theme.
    fn use_theme_colors(&mut self, cx: &mut Context<Self>) {
        self.remember(cx);
        self.slides.iter_mut().for_each(Slide::use_theme_colors);
        let element = self.selected.filter(|_| self.editing);
        if let Some(document) = element.and_then(|it| self.slide().document(it)).cloned() {
            self.editor.update(cx, |editor, cx| {
                let caret = editor.caret();
                editor.set_document(document, cx);
                editor.set_caret(caret, cx);
            });
        }
        cx.notify();
    }

    fn remove_object(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<Object> {
        let Some(Element::Object(index)) = self.selected else { return None };
        self.remember(cx);
        let object = self.slide_mut().remove(index);
        self.selected = None;
        self.select(None, false, window, cx);
        Some(object)
    }

    fn duplicate(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.selected {
            Some(Element::Object(index)) => {
                let object = self.slide().objects[index].clone();
                self.add_copy(object, window, cx);
            }
            _ => {
                self.remember(cx);
                let slide = Slide { label: self.free_label(true), ..self.slide().clone() };
                self.insert_slide(slide, window, cx);
            }
        }
    }

    /// Adds a copy beside the original, so both can be seen.
    fn add_copy(&mut self, mut object: Object, window: &mut Window, cx: &mut Context<Self>) {
        if self.slide().objects.iter().any(|other| other.frame == object.frame) {
            object.frame = object.frame.moved(20.0, 20.0);
        }
        self.add_object(object, window, cx);
        self.select(self.selected, false, window, cx);
    }

    fn restack(&mut self, forward: bool, cx: &mut Context<Self>) {
        if let Some(element) = self.selected.filter(|_| self.deck) {
            self.remember(cx);
            self.selected = Some(self.slide_mut().restack(element, forward));
            cx.notify();
        }
    }

    fn lyrics(&self) -> String {
        let slides = self.slides.iter();
        let slides: Vec<String> =
            slides.map(|slide| format!("[{}]\n{}", slide.label, slide.document.to_plain())).collect();
        slides.join("\n\n")
    }

    /// Whether the Words view can show everything there is to edit.
    fn only_words(&self) -> bool {
        self.slides.iter().all(|slide| slide.media.is_none() && slide.objects.is_empty())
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
        self.remember(cx);
        let ratio = self.slide().ratio;
        let mut old: Vec<Option<Slide>> = self.slides.drain(..).map(Some).collect();
        let model = old.first().cloned().flatten().map(|slide| slide.document);
        let model = model.unwrap_or_default();
        self.slides = song_file::sections(&text)
            .into_iter()
            .map(|(label, words)| {
                let same =
                    old.iter_mut().find(|slide| slide.as_ref().is_some_and(|it| it.label == label));
                match same.and_then(Option::take) {
                    Some(slide) => Slide { document: slide.document.with_words(&words), ..slide },
                    None => {
                        let document = model.with_words(&words);
                        Slide { label, document, ratio, ..Slide::default() }
                    }
                }
            })
            .collect();
        if self.slides.is_empty() {
            self.slides.push(Slide { label: "Verse 1".into(), ratio, ..Slide::default() });
        }
        self.current = self.current.min(self.slides.len() - 1);
        self.selected = None;
    }

    fn open_slides(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.words.is_some() {
            self.close_words(cx);
            self.open_slide(self.current, window, cx);
        }
    }

    fn save(&mut self, cx: &mut Context<Self>) {
        self.close_words(cx);
        self.drop_blank_box();
        let value = |index: usize| self.fields[index].read(cx).value().trim().to_owned();
        let title = value(0);
        let untitled = if self.deck { "Untitled presentation" } else { "Untitled song" };
        self.song.title = if title.is_empty() { untitled.into() } else { title };
        (self.song.author, self.song.copyright, self.song.ccli) = (value(1), value(2), value(3));
        let slides = std::mem::take(&mut self.slides);
        if !self.deck {
            let part = |slide: &Slide| Section {
                label: slide.label.clone(),
                document: slide.document.clone(),
            };
            self.song.sections = slides.iter().map(part).collect();
        }
        // The window shows this editor once more before it closes.
        self.slides = slides.clone();
        let (song, theme) = (Box::new(self.song.clone()), Box::new(self.theme.clone()));
        cx.emit(SongEditorEvent::Save { song, slides, theme, target: self.target });
    }

    fn run(&mut self, command: Command, window: &mut Window, cx: &mut Context<Self>) {
        let step = 1.25;
        // The dialog in front comes first.
        if self.adjusting.is_some() {
            return;
        }
        match command {
            Command::SaveEdit => self.save(cx),
            // The rest needs the slides to be in view.
            _ if self.words.is_some() => {}
            Command::ZoomIn => self.set_zoom(self.view.zoom * step, window, cx),
            Command::ZoomOut => self.set_zoom(self.view.zoom / step, window, cx),
            Command::ZoomFull => self.set_zoom(1.0, window, cx),
            Command::ZoomFit => {
                self.view.fit_page();
                self.zoomed(window, cx);
            }
            Command::Undo => self.travel(true, window, cx),
            Command::Redo => self.travel(false, window, cx),
            Command::Duplicate => self.duplicate(window, cx),
            Command::BringForward => self.restack(true, cx),
            Command::SendBackward => self.restack(false, cx),
            Command::AddTextBox if self.deck => self.add_text_box(window, cx),
            Command::AddPicture if self.deck => self.add_pictures(window, cx),
            Command::AddShape if self.deck => self.add_shape(Shape::Rectangle, window, cx),
            _ => {}
        }
    }

    /// Runs a command when something is clicked.
    fn runs(
        command: Command,
        cx: &Context<Self>,
    ) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
        cx.listener(move |this, _, window, cx| this.run(command, window, cx))
    }

    fn slide_list(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let tiles = self.slides.iter().enumerate().map(|(index, slide)| {
            let current = index == self.current;
            let ratio = self.ratio_of(slide);
            div()
                .id(("section", index))
                .flex_none()
                .cursor_pointer()
                .child(div().pb_1().text_xs().truncate().child(slide.label.clone()))
                .child(
                    div()
                        .h(sized(108.0))
                        .border_2()
                        .border_color(rgb(if current { palette().accent } else { palette().line }))
                        .child(slide_view(Some(slide.clone()), self.theme.clone(), ratio)),
                )
                .on_click(cx.listener(move |this, _, window, cx| {
                    if index != this.current {
                        this.open_slide(index, window, cx)
                    }
                }))
                .context_menu(Self::slide_menu(index, cx))
        });
        let (noun, copy) = match self.deck {
            true => ("Slide", "Duplicate this slide"),
            false => ("Section", "Duplicate this section"),
        };
        let shift = |id: &'static str, glyph, tip, down: bool| {
            icon_button(id, glyph, tip, false)
                .on_click(cx.listener(move |this, _, window, cx| this.move_slide(down, window, cx)))
        };
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(div().flex_none().p_2().child(Input::new(&self.label)))
            .child(
                div()
                    .id("sections")
                    .flex_1()
                    .min_h_0()
                    .px_3()
                    .pb_3()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .children(tiles)
                    .scrolls_down()
                    .follow(&self.slide_scroll),
            )
            .child(
                div()
                    .flex()
                    .flex_none()
                    .gap_0p5()
                    .p_1()
                    .border_t_1()
                    .border_color(rgb(palette().line))
                    .child(button("add", Some("plus"), noun, false).on_click(
                        cx.listener(|this, _, window, cx| this.add_slide(window, cx)),
                    ))
                    .child(div().flex_1())
                    .child(shift("up", "arrow-up", "Move up", false))
                    .child(shift("down", "arrow-down", "Move down", true))
                    .child(icon_button("copy-slide", "copy", copy, false).on_click(cx.listener(
                        |this, _, window, cx| {
                            this.select(None, false, window, cx);
                            this.duplicate(window, cx)
                        },
                    )))
                    .child(icon_button("remove", "trash", "Delete", false).on_click(
                        cx.listener(|this, _, window, cx| this.remove_slide(window, cx)),
                    )),
            )
    }

    fn words_view(words: &Entity<TextareaState>) -> impl IntoElement {
        div()
            .size_full()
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
                    .w(sized(760.0))
                    .max_w_full()
                    .flex_1()
                    .min_h_0()
                    .child(Textarea::new(words).h(relative(1.0))),
            )
    }
}

impl Render for SongEditor {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if let Some(offset) = self.bars.moved() {
            self.view.scroll_to(offset.x.into(), offset.y.into());
        }
        self.place_editor(window, cx);
        let kind = if self.deck { "Presentation" } else { "Song" };
        let title = self.fields[0].read(cx).value();
        let title = if title.trim().is_empty() { "Untitled".into() } else { title };
        let body = match &self.words {
            Some(words) => {
                div().flex_1().min_w_0().child(card(Self::words_view(words))).into_any_element()
            }
            None => div()
                .flex()
                .flex_1()
                .min_w_0()
                .child(div().w(sized(232.0)).flex_none().child(card(self.slide_list(cx))))
                .child(
                    div().flex_1().min_w_0().child(card(
                        div()
                            .size_full()
                            .flex()
                            .flex_col()
                            .child(self.format_bar(cx))
                            .child(self.canvas(window, cx))
                            .child(self.zoom_bar(cx)),
                    )),
                )
                .into_any_element(),
        };
        div()
            .size_full()
            .flex()
            .flex_col()
            .key_context(Scope::EDITOR)
            .on_action(cx.listener(|this, command: &Run, window, cx| {
                this.run(command.0, window, cx)
            }))
            .on_mouse_move(cx.listener(Self::pointer_moved))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::released))
            .on_mouse_up(MouseButton::Middle, cx.listener(Self::released))
            .bg(rgb(palette().base))
            .text_color(rgb(palette().text))
            .child(
                TitleBar::new()
                    .h(sized(TITLE_BAR))
                    .on_close_window(cx.listener(|_, _, _, cx| {
                        cx.emit(SongEditorEvent::CloseWindow)
                    }))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .h_full()
                            .child(icon("church").text_color(rgb(palette().accent)))
                            .child(div().text_sm().child(kind)),
                    )
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_xs()
                            .text_color(rgb(palette().muted))
                            .child(format!("{title} – OpenShow")),
                    )
                    .child(div().w(sized(80.0)).min_w_0()),
            )
            .child(self.command_bar(window, cx))
            .child(
                div().flex().flex_none().gap_2().px_2().pb_2().children(
                    self.fields
                        .iter()
                        .take(if self.deck { 1 } else { 4 })
                        .map(|field| div().flex_1().min_w_0().child(Input::new(field))),
                ),
            )
            .child(div().flex().flex_1().min_h_0().px(px(5.0)).pb(px(5.0)).child(body))
            .children(self.adjusting.as_ref().map(|(dialog, _)| dialog.clone()))
    }
}
