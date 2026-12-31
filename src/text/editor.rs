//! A rich text editor for one slide's worth of lyrics.

use super::{
    layout::Layout,
    model::{
        Align, Document, Paragraph, ParagraphStyle, Position, SEMIBOLD, SpanStyle, Vertical,
    },
    paint::{Placement, TextArea, TextDefaults, WindowMeasure, layout_text, paint_layout},
};
use crate::media::tone::Brightness;
use gpui_kit::{prelude::*, *};
use std::ops::Range;

actions!(
    rich_editor,
    [
        Backspace, Delete, Newline, InsertTab, Left, Right, Up, Down, Home, End, WordLeft,
        WordRight, SelectLeft, SelectRight, SelectUp, SelectDown, SelectHome, SelectEnd,
        SelectWordLeft, SelectWordRight, SelectAll, Copy, Cut, Paste, ToggleBold, ToggleItalic,
        ToggleUnderline, AlignLeft, AlignCenter, AlignRight, AlignJustify, Indent,
        Outdent, SplitSlide
    ]
);

pub const CONTEXT: &str = "RichEditor";
/// How far one press of Tab moves a line.
const INDENT: f32 = 48.0;

/// Binds the keys every text editor has. The others can be chosen by the
/// operator, see `ui::commands`.
pub fn init(cx: &mut App) {
    let context = Some(CONTEXT);
    cx.bind_keys([
        KeyBinding::new("backspace", Backspace, context),
        KeyBinding::new("delete", Delete, context),
        KeyBinding::new("enter", Newline, context),
        KeyBinding::new("left", Left, context),
        KeyBinding::new("right", Right, context),
        KeyBinding::new("up", Up, context),
        KeyBinding::new("down", Down, context),
        KeyBinding::new("home", Home, context),
        KeyBinding::new("end", End, context),
        KeyBinding::new("shift-left", SelectLeft, context),
        KeyBinding::new("shift-right", SelectRight, context),
        KeyBinding::new("shift-up", SelectUp, context),
        KeyBinding::new("shift-down", SelectDown, context),
        KeyBinding::new("shift-home", SelectHome, context),
        KeyBinding::new("shift-end", SelectEnd, context),
        KeyBinding::new("ctrl-left", WordLeft, context),
        KeyBinding::new("ctrl-right", WordRight, context),
        KeyBinding::new("ctrl-shift-left", SelectWordLeft, context),
        KeyBinding::new("ctrl-shift-right", SelectWordRight, context),
        KeyBinding::new("ctrl-a", SelectAll, context),
        KeyBinding::new("ctrl-c", Copy, context),
        KeyBinding::new("ctrl-x", Cut, context),
        KeyBinding::new("ctrl-v", Paste, context),
    ]);
}

/// The cursor and the other end of the selection.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Caret {
    pub anchor: Position,
    pub head: Position,
}

pub enum EditorEvent {
    /// A change follows that undo should lead back from. The owner keeps the
    /// history, because it can change more than this text.
    Step(Caret),
    Changed,
    /// Everything from the cursor on belongs on a slide of its own.
    Split,
    /// The line at the cursor becomes the name of a new slide, which gets the
    /// lines after it.
    NameSlide,
}

pub struct RichEditor {
    document: Document,
    anchor: Position,
    head: Position,
    /// Column kept while moving up and down through shorter lines.
    goal_x: Option<f32>,
    marked: Option<Range<Position>>,
    /// Style for the next typed text, set by toggling with nothing selected.
    typing_style: Option<SpanStyle>,
    grouping: bool,
    /// True while consecutive typing should share one undo step.
    typing: bool,
    pub defaults: TextDefaults,
    /// Matches how the slide shows this text.
    area: TextArea,
    pub shadow: bool,
    pub outline: Option<(f32, u32)>,
    zoom: f32,
    layout: Layout,
    shrink: f32,
    bounds: Bounds<Pixels>,
    selecting: bool,
    focus_handle: FocusHandle,
}

impl EventEmitter<EditorEvent> for RichEditor {}

impl Focusable for RichEditor {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl RichEditor {
    pub fn new(
        document: Document,
        defaults: TextDefaults,
        area: TextArea,
        cx: &mut Context<Self>,
    ) -> Self {
        Self {
            document,
            anchor: Position::default(),
            head: Position::default(),
            goal_x: None,
            marked: None,
            typing_style: None,
            grouping: false,
            typing: false,
            defaults,
            area,
            shadow: false,
            outline: None,
            zoom: 1.0,
            layout: Layout::default(),
            shrink: 1.0,
            bounds: Bounds::default(),
            selecting: false,
            focus_handle: cx.focus_handle(),
        }
    }

    pub fn document(&self) -> &Document {
        &self.document
    }

    /// Loads another text, with the cursor at its start.
    pub fn set_document(&mut self, document: Document, cx: &mut Context<Self>) {
        self.document = document;
        self.anchor = Position::default();
        self.head = Position::default();
        self.marked = None;
        self.typing_style = None;
        self.typing = false;
        cx.notify();
    }

    /// Whether anything but spaces was written.
    pub fn is_blank(&self) -> bool {
        self.document.paragraphs.iter().all(|paragraph| paragraph.text.trim().is_empty())
    }

    pub fn caret(&self) -> Caret {
        Caret { anchor: self.anchor, head: self.head }
    }

    /// Puts the cursor back, as far as the text still reaches.
    pub fn set_caret(&mut self, caret: Caret, cx: &mut Context<Self>) {
        let inside = |at: Position| {
            let text = &self.document.paragraphs.get(at.paragraph)?.text;
            text.is_char_boundary(at.offset).then_some(at)
        };
        let end = self.document.end();
        self.anchor = inside(caret.anchor).unwrap_or(end);
        self.head = inside(caret.head).unwrap_or(end);
        cx.notify();
    }

    pub fn set_area(&mut self, area: TextArea, cx: &mut Context<Self>) {
        if self.area != area {
            self.area = area;
            cx.notify();
        }
    }

    /// Height of the text at the size chosen for it.
    pub fn natural_height(&self, window: &Window) -> f32 {
        let area = TextArea { height: f32::INFINITY, most: 1.0, ..self.area };
        layout_text(&self.document, area, &self.defaults, window).0.height
    }

    pub fn zoom(&self) -> f32 {
        self.zoom
    }

    pub fn set_zoom(&mut self, zoom: f32, cx: &mut Context<Self>) {
        if self.zoom != zoom {
            self.zoom = zoom;
            cx.notify();
        }
    }

    pub fn text_width(&self) -> f32 {
        self.area.width
    }

    pub fn paragraph_style(&self) -> ParagraphStyle {
        self.document.paragraphs[self.selection().start.paragraph].style.clone()
    }

    /// The style shown in the toolbar and used for typing.
    pub fn current_style(&self) -> SpanStyle {
        self.typing_style.clone().unwrap_or_else(|| {
            let range = self.selection();
            let paragraph = &self.document.paragraphs[range.start.paragraph];
            let inside = usize::from(range.start != range.end);
            paragraph.style_at((range.start.offset + inside).min(paragraph.text.len()))
        })
    }

    fn selection(&self) -> Range<Position> {
        self.anchor.min(self.head)..self.anchor.max(self.head)
    }

    fn record(&mut self, cx: &mut Context<Self>) {
        if !self.grouping {
            cx.emit(EditorEvent::Step(self.caret()));
        }
    }

    /// Makes everything until [`Self::end_group`] a single undo step.
    pub fn begin_group(&mut self, cx: &mut Context<Self>) {
        self.typing = false;
        self.record(cx);
        self.grouping = true;
    }

    pub fn end_group(&mut self, cx: &mut Context<Self>) {
        self.grouping = false;
        cx.notify();
    }

    fn changed(&mut self, cx: &mut Context<Self>) {
        cx.emit(EditorEvent::Changed);
        cx.notify();
    }

    fn insert(&mut self, range: Range<Position>, text: &str, cx: &mut Context<Self>) {
        let single = range.start == range.end && text.chars().count() == 1 && text != "\n";
        if !(single && self.typing) {
            self.record(cx);
        }
        self.typing = single;
        let style = self.current_style();
        self.head = self.document.replace(range, text, &style);
        self.anchor = self.head;
        self.goal_x = None;
        self.typing_style = None;
        self.changed(cx);
    }

    pub fn update_paragraphs(&mut self, cx: &mut Context<Self>, change: impl Fn(&mut ParagraphStyle)) {
        self.typing = false;
        self.record(cx);
        let range = self.selection();
        self.document.update_paragraphs(range.start.paragraph..range.end.paragraph + 1, change);
        self.changed(cx);
    }

    pub fn set_align(&mut self, align: Align, cx: &mut Context<Self>) {
        self.update_paragraphs(cx, |style| style.align = align);
    }

    /// Moves the selected lines by one step to the right.
    fn indent(&mut self, cx: &mut Context<Self>) {
        let limit = (self.text_width() / 2.0).max(0.0);
        self.update_paragraphs(cx, |style| {
            style.indent_left = (style.indent_left + INDENT).min(limit);
        });
    }

    fn outdent(&mut self, cx: &mut Context<Self>) {
        let range = self.selection();
        let mut lines = range.start.paragraph..=range.end.paragraph;
        let indented = |line: usize| self.document.paragraphs[line].style.indent_left > 0.0;
        if lines.any(indented) {
            self.update_paragraphs(cx, |style| {
                // A hanging first line must stay on the slide.
                let least = (-style.first_line).max(0.0);
                style.indent_left = (style.indent_left - INDENT).max(least);
            });
        } else {
            cx.emit(EditorEvent::NameSlide);
        }
    }

    /// Takes everything after the selection out of the document. What is
    /// selected is removed.
    pub fn split_off(&mut self, cx: &mut Context<Self>) -> Document {
        let range = self.selection();
        let rest = self.document.split_off(range.end);
        self.document.split_off(range.start);
        self.move_to(self.document.end(), false, cx);
        rest
    }

    /// Takes the line at the cursor and all after it out of the document.
    /// Returns its text and the lines after it.
    pub fn take_line(&mut self, cx: &mut Context<Self>) -> (String, Document) {
        let line = self.head.paragraph;
        let mut taken = self.document.paragraphs.split_off(line);
        let name = taken.remove(0).text.trim().to_owned();
        if self.document.paragraphs.is_empty() {
            self.document = Document::default();
        }
        self.move_to(self.document.end(), false, cx);
        let rest = if taken.is_empty() { Document::default() } else { Document { paragraphs: taken } };
        (name, rest)
    }

    pub fn update_style(&mut self, cx: &mut Context<Self>, change: impl Fn(&mut SpanStyle)) {
        let range = self.selection();
        if range.start == range.end {
            let mut style = self.current_style();
            change(&mut style);
            self.typing_style = Some(style);
            cx.notify();
            return;
        }
        self.typing = false;
        self.record(cx);
        self.document.update_spans(range, change);
        self.changed(cx);
    }

    fn move_to(&mut self, position: Position, select: bool, cx: &mut Context<Self>) {
        self.head = position;
        if !select {
            self.anchor = position;
        }
        self.goal_x = None;
        self.typing = false;
        self.typing_style = None;
        cx.notify();
    }

    fn previous(&self, at: Position) -> Position {
        let text = &self.document.paragraphs[at.paragraph].text;
        match text[..at.offset].char_indices().next_back() {
            Some((offset, _)) => Position { offset, ..at },
            None if at.paragraph > 0 => {
                let paragraph = at.paragraph - 1;
                Position { paragraph, offset: self.document.paragraphs[paragraph].text.len() }
            }
            None => at,
        }
    }

    fn next(&self, at: Position) -> Position {
        let text = &self.document.paragraphs[at.paragraph].text;
        match text[at.offset..].chars().next() {
            Some(c) => Position { offset: at.offset + c.len_utf8(), ..at },
            None if at.paragraph + 1 < self.document.paragraphs.len() => {
                Position { paragraph: at.paragraph + 1, offset: 0 }
            }
            None => at,
        }
    }

    fn previous_word(&self, at: Position) -> Position {
        let before = &self.document.paragraphs[at.paragraph].text[..at.offset];
        let trimmed = before.trim_end();
        if trimmed.is_empty() {
            return self.previous(Position { offset: 0, ..at });
        }
        let offset = trimmed
            .char_indices()
            .rfind(|(_, c)| c.is_whitespace())
            .map_or(0, |(i, c)| i + c.len_utf8());
        Position { offset, ..at }
    }

    fn next_word(&self, at: Position) -> Position {
        let after = &self.document.paragraphs[at.paragraph].text[at.offset..];
        if after.is_empty() {
            return self.next(at);
        }
        let word = after.find(char::is_whitespace).unwrap_or(after.len());
        let gap = after[word..].len() - after[word..].trim_start().len();
        Position { offset: at.offset + word + gap, ..at }
    }

    fn vertical(&mut self, delta: isize, select: bool, window: &Window, cx: &mut Context<Self>) {
        let mut measure = WindowMeasure { window, defaults: &self.defaults, shrink: self.shrink };
        let line = self.layout.line_index(self.head);
        let x = self
            .goal_x
            .unwrap_or_else(|| self.layout.caret_x(self.head, &self.document, &mut measure));
        let target = line.checked_add_signed(delta).and_then(|line| self.layout.lines.get(line));
        let position = match target {
            Some(target) => {
                self.layout.hit_test(x, target.y + 1.0, &self.document, &mut measure)
            }
            None if delta < 0 => Position::default(),
            None => self.document.end(),
        };
        self.move_to(position, select, cx);
        self.goal_x = Some(x);
    }

    fn line_edge(&self, end: bool) -> Position {
        let Some(line) = self.layout.lines.get(self.layout.line_index(self.head)) else {
            return self.head;
        };
        let text = &self.document.paragraphs[line.paragraph].text;
        let offset = match end {
            false => line.range.start,
            // Before the space a line wrapped at, so the caret stays on it.
            true if line.range.end < text.len() => {
                line.range.start + text[line.range.clone()].trim_end().len()
            }
            true => line.range.end,
        };
        Position { paragraph: line.paragraph, offset }
    }

    fn erase(&mut self, forward: bool, cx: &mut Context<Self>) {
        let mut range = self.selection();
        if range.start == range.end {
            range = match forward {
                true => range.start..self.next(range.end),
                false => self.previous(range.start)..range.end,
            };
        }
        if range.start != range.end {
            self.insert(range, "", cx);
        }
    }

    pub fn has_selection(&self) -> bool {
        self.anchor != self.head
    }

    pub fn copy(&mut self, cx: &mut Context<Self>) {
        if self.has_selection() {
            cx.write_to_clipboard(ClipboardItem::new_string(self.selected_text()));
        }
    }

    pub fn cut(&mut self, cx: &mut Context<Self>) {
        if self.has_selection() {
            self.copy(cx);
            self.erase(true, cx);
        }
    }

    pub fn paste(&mut self, cx: &mut Context<Self>) {
        if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
            self.insert(self.selection(), &text, cx);
        }
    }

    fn selected_text(&self) -> String {
        let range = self.selection();
        let mut out = String::new();
        let (first, last) = (range.start.paragraph, range.end.paragraph);
        let paragraphs = self.document.paragraphs.iter().enumerate();
        for (index, Paragraph { text, .. }) in paragraphs.take(last + 1).skip(first) {
            let start = if index == range.start.paragraph { range.start.offset } else { 0 };
            let end = if index == range.end.paragraph { range.end.offset } else { text.len() };
            if index > range.start.paragraph {
                out.push('\n');
            }
            out.push_str(&text[start..end]);
        }
        out
    }

    fn position_at(&self, point: Point<Pixels>, window: &Window) -> Position {
        let local = point - self.bounds.origin;
        let mut measure = WindowMeasure { window, defaults: &self.defaults, shrink: self.shrink };
        self.layout.hit_test(
            f32::from(local.x) / self.zoom,
            f32::from(local.y) / self.zoom,
            &self.document,
            &mut measure,
        )
    }

    /// Starts editing at a point of the window before this text was ever
    /// painted; `bounds` is where that is going to happen.
    pub fn press_in(
        &mut self,
        bounds: Bounds<Pixels>,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        (self.layout, self.shrink) = layout_text(&self.document, self.area, &self.defaults, window);
        let top = self.area.top(&self.layout) * self.zoom;
        self.bounds = Bounds::new(bounds.origin + point(px(0.0), px(top)), bounds.size);
        self.mouse_down(event, window, cx);
    }

    fn mouse_down(&mut self, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus_handle, cx);
        let position = self.position_at(event.position, window);
        match event.click_count {
            2 => {
                let after = self.next(position);
                self.anchor = self.previous_word(after);
                let end = self.next_word(self.anchor);
                let text = &self.document.paragraphs[end.paragraph].text;
                let trimmed = text[..end.offset].trim_end().len().max(self.anchor.offset);
                self.head = Position { offset: trimmed, ..end };
                cx.notify();
            }
            3.. => {
                let end = self.document.paragraphs[position.paragraph].text.len();
                self.anchor = Position { offset: 0, ..position };
                self.head = Position { offset: end, ..position };
                cx.notify();
            }
            _ => {
                self.selecting = true;
                self.move_to(position, event.modifiers.shift, cx);
            }
        }
    }

    fn mouse_move(&mut self, event: &MouseMoveEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.selecting && event.pressed_button == Some(MouseButton::Left) {
            let position = self.position_at(event.position, window);
            self.move_to(position, true, cx);
        }
    }

    // Input methods address the document as one string in UTF-16 units, with
    // a newline between paragraphs.

    fn to_utf16(&self, at: Position) -> usize {
        let units = |text: &str| text.encode_utf16().count();
        let before: usize =
            self.document.paragraphs[..at.paragraph].iter().map(|p| units(&p.text) + 1).sum();
        before + units(&self.document.paragraphs[at.paragraph].text[..at.offset])
    }

    fn position_at_utf16(&self, mut index: usize) -> Position {
        for (paragraph, p) in self.document.paragraphs.iter().enumerate() {
            for (offset, c) in p.text.char_indices() {
                if index < c.len_utf16() {
                    return Position { paragraph, offset };
                }
                index -= c.len_utf16();
            }
            if index == 0 {
                return Position { paragraph, offset: p.text.len() };
            }
            index -= 1;
        }
        self.document.end()
    }

    fn range_at_utf16(&self, range: &Range<usize>) -> Range<Position> {
        self.position_at_utf16(range.start)..self.position_at_utf16(range.end.max(range.start))
    }
}

impl EntityInputHandler for RichEditor {
    fn text_for_range(
        &mut self,
        range: Range<usize>,
        adjusted: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        let range = self.range_at_utf16(&range);
        let actual = self.to_utf16(range.start)..self.to_utf16(range.end);
        let units: Vec<u16> = self.document.to_plain().encode_utf16().collect();
        let text = String::from_utf16_lossy(units.get(actual.clone())?);
        *adjusted = Some(actual);
        Some(text)
    }

    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        let range = self.selection();
        Some(UTF16Selection {
            range: self.to_utf16(range.start)..self.to_utf16(range.end),
            reversed: self.head < self.anchor,
        })
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        let marked = self.marked.as_ref()?;
        Some(self.to_utf16(marked.start)..self.to_utf16(marked.end))
    }

    fn unmark_text(&mut self, _: &mut Window, _: &mut Context<Self>) {
        self.marked = None;
    }

    fn replace_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let range = range
            .map(|range| self.range_at_utf16(&range))
            .or(self.marked.take())
            .unwrap_or_else(|| self.selection());
        self.insert(range, text, cx);
        self.marked = None;
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        selected: Option<Range<usize>>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let range = range
            .map(|range| self.range_at_utf16(&range))
            .or(self.marked.take())
            .unwrap_or_else(|| self.selection());
        let start = range.start;
        self.insert(range, text, cx);
        self.marked = (!text.is_empty()).then_some(start..self.head);
        if let Some(selected) = selected {
            let base = self.to_utf16(start);
            let range = self.range_at_utf16(&(base + selected.start..base + selected.end));
            (self.anchor, self.head) = (range.start, range.end);
        }
    }

    fn bounds_for_range(
        &mut self,
        range: Range<usize>,
        bounds: Bounds<Pixels>,
        window: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let at = self.position_at_utf16(range.start);
        let line = self.layout.lines.get(self.layout.line_index(at))?;
        let mut measure = WindowMeasure { window, defaults: &self.defaults, shrink: self.shrink };
        let x = self.layout.caret_x(at, &self.document, &mut measure);
        Some(Bounds::new(
            bounds.origin + point(px(x * self.zoom), px(line.y * self.zoom)),
            size(px(2.0), px(line.height * self.zoom)),
        ))
    }

    fn character_index_for_point(
        &mut self,
        point: Point<Pixels>,
        window: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        Some(self.to_utf16(self.position_at(point, window)))
    }
}

/// Lays out, then paints the selection, text and caret.
struct EditorElement(Entity<RichEditor>);

impl Element for EditorElement {
    type RequestLayoutState = (Layout, f32);
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, (Layout, f32)) {
        let editor = self.0.read(cx);
        let (layout, shrink) =
            layout_text(&editor.document, editor.area, &editor.defaults, window);
        let mut style = Style::default();
        style.size.width = px(editor.area.width * editor.zoom).into();
        style.size.height = px(layout.height * editor.zoom).into();
        style.flex_shrink = 0.0;
        (window.request_layout(style, [], cx), (layout, shrink))
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        (layout, shrink): &mut (Layout, f32),
        _: &mut Window,
        cx: &mut App,
    ) {
        self.0.update(cx, |editor, _| {
            editor.layout = layout.clone();
            editor.shrink = *shrink;
            editor.bounds = bounds;
        });
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        (layout, shrink): &mut (Layout, f32),
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        let shrink = *shrink;
        let focus = self.0.read(cx).focus_handle.clone();
        window.handle_input(&focus, ElementInputHandler::new(bounds, self.0.clone()), cx);

        let editor = self.0.read(cx);
        let (document, defaults) = (editor.document.clone(), editor.defaults.clone());
        let (zoom, shadow, outline) = (editor.zoom, editor.shadow, editor.outline);
        let (range, head, marked) = (editor.selection(), editor.head, editor.marked.clone());
        let accent = rgb(crate::ui::palette::DARK.accent);
        let rect = |x0: f32, x1: f32, y: f32, height: f32| {
            Bounds::new(
                bounds.origin + point(px(x0 * zoom), px(y * zoom)),
                size(px((x1 - x0) * zoom), px(height * zoom)),
            )
        };
        let highlight = |range: &Range<Position>, window: &Window| {
            let mut measure = WindowMeasure { window, defaults: &defaults, shrink };
            let (first, last) = (layout.line_index(range.start), layout.line_index(range.end));
            let mut out = Vec::new();
            for index in first..=last {
                let line = &layout.lines[index];
                let from = match index == first {
                    true => layout.caret_x(range.start, &document, &mut measure),
                    false => line.fragments.first().map_or(line.start_x, |f| f.x),
                };
                let to = match index == last {
                    true => layout.caret_x(range.end, &document, &mut measure),
                    // A sliver past the text shows that the line break is selected.
                    false => line.fragments.last().map_or(line.start_x, |f| f.x + f.width) + 8.0,
                };
                out.push((from, to.max(from), line.y, line.height));
            }
            out
        };
        if range.start != range.end {
            let color = Hsla::from(accent).opacity(0.38);
            for (from, to, y, height) in highlight(&range, window) {
                window.paint_quad(fill(rect(from, to, y, height), color));
            }
        }
        let brightness = Brightness::default();
        let placement = Placement { origin: bounds.origin, zoom, shrink, shadow, outline, brightness };
        paint_layout(&document, layout, &defaults, placement, window, cx);
        if let Some(marked) = marked {
            for (from, to, y, height) in highlight(&marked, window) {
                let underline = rect(from, to, y + height - 2.0, 2.0);
                window.paint_quad(fill(underline, accent));
            }
        }
        if focus.is_focused(window) {
            let mut measure = WindowMeasure { window, defaults: &defaults, shrink };
            let x = layout.caret_x(head, &document, &mut measure);
            let line = &layout.lines[layout.line_index(head)];
            let mut caret = rect(x, x, line.y, line.height);
            caret.size.width = px(2.0);
            // Any theme keeps its own text readable, so the caret borrows its colour.
            window.paint_quad(fill(caret, rgb(defaults.color)));
        }
    }
}

impl Render for RichEditor {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        macro_rules! motion {
            ($select:literal, $this:ident => $target:expr) => {
                cx.listener(|$this, _: &_, _, cx| {
                    let target = $target;
                    $this.move_to(target, $select, cx)
                })
            };
        }
        div()
            .id("rich-editor")
            .key_context(CONTEXT)
            .track_focus(&self.focus_handle)
            .size_full()
            .flex()
            .flex_col()
            .map(|this| match self.area.vertical {
                Vertical::Top => this.justify_start(),
                Vertical::Middle => this.justify_center(),
                Vertical::Bottom => this.justify_end(),
            })
            .cursor(CursorStyle::IBeam)
            .on_mouse_down(MouseButton::Left, cx.listener(Self::mouse_down))
            .on_mouse_move(cx.listener(Self::mouse_move))
            .on_mouse_up(MouseButton::Left, cx.listener(|this, _, _, _| this.selecting = false))
            .on_mouse_up_out(MouseButton::Left, cx.listener(|this, _, _, _| this.selecting = false))
            .on_action::<Left>(cx.listener(|this, _, _, cx| {
                let range = this.selection();
                let collapsed = range.start == range.end;
                let target = if collapsed { this.previous(this.head) } else { range.start };
                this.move_to(target, false, cx)
            }))
            .on_action::<Right>(cx.listener(|this, _, _, cx| {
                let range = this.selection();
                let collapsed = range.start == range.end;
                let target = if collapsed { this.next(this.head) } else { range.end };
                this.move_to(target, false, cx)
            }))
            .on_action::<SelectLeft>(motion!(true, this => this.previous(this.head)))
            .on_action::<SelectRight>(motion!(true, this => this.next(this.head)))
            .on_action::<WordLeft>(motion!(false, this => this.previous_word(this.head)))
            .on_action::<WordRight>(motion!(false, this => this.next_word(this.head)))
            .on_action::<SelectWordLeft>(motion!(true, this => this.previous_word(this.head)))
            .on_action::<SelectWordRight>(motion!(true, this => this.next_word(this.head)))
            .on_action::<Home>(motion!(false, this => this.line_edge(false)))
            .on_action::<End>(motion!(false, this => this.line_edge(true)))
            .on_action::<SelectHome>(motion!(true, this => this.line_edge(false)))
            .on_action::<SelectEnd>(motion!(true, this => this.line_edge(true)))
            .on_action::<Up>(cx.listener(|this, _, window, cx| this.vertical(-1, false, window, cx)))
            .on_action::<Down>(cx.listener(|this, _, window, cx| this.vertical(1, false, window, cx)))
            .on_action::<SelectUp>(cx.listener(|this, _, window, cx| this.vertical(-1, true, window, cx)))
            .on_action::<SelectDown>(cx.listener(|this, _, window, cx| this.vertical(1, true, window, cx)))
            .on_action::<SelectAll>(cx.listener(|this, _, _, cx| {
                this.anchor = Position::default();
                this.move_to(this.document.end(), true, cx)
            }))
            .on_action::<Backspace>(cx.listener(|this, _, _, cx| this.erase(false, cx)))
            .on_action::<Delete>(cx.listener(|this, _, _, cx| this.erase(true, cx)))
            .on_action::<Newline>(cx.listener(|this, _, _, cx| this.insert(this.selection(), "\n", cx)))
            .on_action::<InsertTab>(cx.listener(|this, _, _, cx| this.insert(this.selection(), "\t", cx)))
            .on_action::<Indent>(cx.listener(|this, _, _, cx| this.indent(cx)))
            .on_action::<Outdent>(cx.listener(|this, _, _, cx| this.outdent(cx)))
            .on_action::<SplitSlide>(cx.listener(|_, _, _, cx| cx.emit(EditorEvent::Split)))
            .on_action::<Copy>(cx.listener(|this, _, _, cx| this.copy(cx)))
            .on_action::<Cut>(cx.listener(|this, _, _, cx| this.cut(cx)))
            .on_action::<Paste>(cx.listener(|this, _, _, cx| this.paste(cx)))
            .on_action::<ToggleBold>(cx.listener(|this, _, _, cx| {
                let on = this.defaults.weight_of(&this.current_style()) < SEMIBOLD;
                this.update_style(cx, |style| style.set_bold(on))
            }))
            .on_action::<ToggleItalic>(cx.listener(|this, _, _, cx| {
                let on = !this.current_style().italic;
                this.update_style(cx, |style| style.italic = on)
            }))
            .on_action::<ToggleUnderline>(cx.listener(|this, _, _, cx| {
                let on = !this.current_style().underline;
                this.update_style(cx, |style| style.underline = on)
            }))
            .on_action::<AlignLeft>(cx.listener(|this, _, _, cx| this.set_align(Align::Left, cx)))
            .on_action::<AlignCenter>(cx.listener(|this, _, _, cx| this.set_align(Align::Center, cx)))
            .on_action::<AlignRight>(cx.listener(|this, _, _, cx| this.set_align(Align::Right, cx)))
            .on_action::<AlignJustify>(cx.listener(|this, _, _, cx| this.set_align(Align::Justify, cx)))
            .child(EditorElement(cx.entity()))
    }
}
