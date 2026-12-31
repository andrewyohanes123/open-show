//! The canvas: showing the slide at any zoom, and moving things on it.

use super::*;
use crate::{
    object::{Handle, snap},
    slide::{Moment, slide_at},
    text::{paint::layout_text, ruler},
    ui::scroll,
};
use gpui_kit::component::scroll::ScrollbarHandle;
use std::{cell::Cell, rc::Rc};

/// Half the size of a handle, and how close to a border still grabs it.
const HANDLE: f32 = 4.0;
const REACH: f32 = 7.0;

/// What a press of the mouse is doing until it is released.
pub(super) enum Drag {
    Pan {
        last: Point<Pixels>,
    },
    /// Moves the selected element or, with a handle, resizes it.
    Frame {
        handle: Option<Handle>,
        from: Point<Pixels>,
        frame: Frame,
        /// Whether the pointer went far enough to mean it.
        moved: bool,
    },
}

/// Connects the scrollbars with the view, which is not at hand when one of
/// them is moved.
#[derive(Clone, Default)]
pub(super) struct Bars(Rc<Cell<Scrolled>>);

#[derive(Clone, Copy, Default)]
struct Scrolled {
    bounds: Bounds<Pixels>,
    offset: Point<Pixels>,
    content: Size<Pixels>,
    /// A bar was moved, and the view does not know yet.
    moved: bool,
}

impl Bars {
    fn show(&self, view: &Viewport, bounds: Bounds<Pixels>) {
        let ((x, y), (width, height)) = view.scrolled();
        let (offset, content) = (point(px(x), px(y)), size(px(width), px(height)));
        self.0.set(Scrolled { bounds, offset, content, moved: false });
    }

    /// Where a bar was moved to since the last time.
    pub(super) fn moved(&self) -> Option<Point<Pixels>> {
        let state = self.0.get();
        self.0.set(Scrolled { moved: false, ..state });
        state.moved.then_some(state.offset)
    }

    /// Whether a bar is at this place, so nothing else takes the press.
    fn cover(&self, position: Point<Pixels>) -> bool {
        let Scrolled { bounds, content, .. } = self.0.get();
        let from_corner = bounds.bottom_right() - position;
        let width = px(scroll::ROOM);
        bounds.contains(&position)
            && ((content.height > bounds.size.height && from_corner.x <= width)
                || (content.width > bounds.size.width && from_corner.y <= width))
    }
}

impl ScrollbarHandle for Bars {
    fn viewport_bounds(&self) -> Bounds<Pixels> {
        self.0.get().bounds
    }

    fn offset(&self) -> Point<Pixels> {
        self.0.get().offset
    }

    fn set_offset(&self, offset: Point<Pixels>) {
        self.0.set(Scrolled { offset, moved: true, ..self.0.get() });
    }

    fn content_size(&self) -> Size<Pixels> {
        self.0.get().content
    }
}

/// What is under the pointer.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Spot {
    Handle(Handle),
    /// The border of the selected element, which moves it.
    Border,
    Element(Element),
    Nothing,
}

impl SongEditor {
    fn local(&self, position: Point<Pixels>) -> (f32, f32) {
        let local = position - self.bounds.origin;
        (f32::from(local.x), f32::from(local.y))
    }

    fn spot(&self, position: Point<Pixels>, window: &Window, cx: &App) -> Spot {
        let (x, y) = self.local(position);
        let (x, y) = self.view.to_page(x, y);
        let reach = REACH / self.view.zoom;
        if let Some(element) = self.selected.filter(|_| self.deck) {
            let frame = self.frame(element, window, cx);
            let near = |handle: &Handle| {
                let (left, top) = frame.at(*handle);
                (left - x).abs() <= reach && (top - y).abs() <= reach
            };
            if let Some(handle) = Handle::ALL.into_iter().find(near) {
                return Spot::Handle(handle);
            }
            let around = |by: f32| Frame {
                x: frame.x - by,
                y: frame.y - by,
                width: frame.width + 2.0 * by,
                height: frame.height + 2.0 * by,
            };
            if around(reach).contains(x, y) && !around(-reach / 3.0).contains(x, y) {
                return Spot::Border;
            }
        }
        let hit = self.slide().elements().rev().find(|element| match element {
            Element::Words => self.words_frame(window, cx).contains(x, y),
            Element::Object(index) => self.slide().objects[*index].frame.contains(x, y),
        });
        hit.map_or(Spot::Nothing, Spot::Element)
    }

    /// The part of their place the slide's words really cover, so that things
    /// around them can be reached.
    fn words_frame(&self, window: &Window, cx: &App) -> Frame {
        let place = self.frame(Element::Words, window, cx);
        let document = &self.slide().document;
        if document.to_plain().trim().is_empty() {
            return Frame::default();
        }
        let area = words_in(place, self.ratio());
        let (layout, _) = layout_text(document, area, &self.theme.text(), window);
        Frame { y: place.y + area.top(&layout), height: layout.height, ..place }
    }

    fn pressed(&mut self, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.bars.cover(event.position) {
            return;
        }
        let pan = event.button == MouseButton::Middle || self.panning;
        if pan {
            self.drag = Some(Drag::Pan { last: event.position });
            self.set_cursor(CursorStyle::ClosedHand, cx);
            window.prevent_default();
            cx.stop_propagation();
            return;
        }
        if event.button == MouseButton::Right {
            let spot = match self.spot(event.position, window, cx) {
                Spot::Handle(_) | Spot::Border => self.selected,
                Spot::Element(element) => Some(element),
                Spot::Nothing => None,
            };
            return self.point_at(spot, window, cx);
        }
        if event.button != MouseButton::Left {
            return;
        }
        let spot = self.spot(event.position, window, cx);
        let start = |this: &mut Self, handle, window: &mut Window, cx: &mut Context<Self>| {
            let Some(element) = this.selected else { return };
            let frame = this.frame(element, window, cx);
            this.drag = Some(Drag::Frame { handle, from: event.position, frame, moved: false });
        };
        match spot {
            Spot::Handle(handle) => start(self, Some(handle), window, cx),
            Spot::Border => start(self, None, window, cx),
            // The text editor itself takes the press.
            Spot::Element(element) if self.editing && self.selected == Some(element) => return,
            Spot::Element(element) if self.slide().document(element).is_some() => {
                self.write_at(element, event, window, cx);
            }
            Spot::Element(element) => {
                self.select(Some(element), false, window, cx);
                start(self, None, window, cx);
            }
            Spot::Nothing => {
                let (x, y) = self.local(event.position);
                let (x, y) = self.view.to_page(x, y);
                let place = self.frame(Element::Words, window, cx);
                let slide = self.slide();
                // The middle of an imported picture is no invitation to write.
                let open = slide.media.is_none() || !slide.document.to_plain().trim().is_empty();
                if !self.deck || (open && place.contains(x, y)) {
                    if self.editing && self.selected == Some(Element::Words) {
                        return;
                    }
                    self.write_at(Element::Words, event, window, cx);
                } else {
                    self.select(None, false, window, cx);
                }
            }
        }
        window.prevent_default();
        cx.stop_propagation();
    }

    /// Starts editing a text with the cursor where the mouse was pressed.
    fn write_at(
        &mut self,
        element: Element,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.select(Some(element), true, window, cx);
        // Selecting may have renumbered it.
        let Some(element) = self.selected else { return };
        let frame = self.frame(element, window, cx);
        let origin = self.bounds.origin + point(px(self.view.x), px(self.view.y));
        let bounds = frame.on_screen(origin, self.view.zoom);
        self.editor.update(cx, |editor, cx| editor.press_in(bounds, event, window, cx));
    }

    pub(super) fn pointer_moved(
        &mut self,
        event: &MouseMoveEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.words.is_some() {
            return;
        }
        if self.drag.is_some() && event.pressed_button.is_none() {
            // It was released outside the window.
            self.stop_drag(cx);
        }
        let zoom = self.view.zoom;
        match &mut self.drag {
            None => {
                let style = match self.spot(event.position, window, cx) {
                    _ if self.panning => CursorStyle::OpenHand,
                    Spot::Handle(handle) => handle.cursor(),
                    Spot::Border => CursorStyle::OpenHand,
                    Spot::Element(it) if self.slide().document(it).is_some() => CursorStyle::IBeam,
                    Spot::Element(_) => CursorStyle::OpenHand,
                    Spot::Nothing => CursorStyle::Arrow,
                };
                self.set_cursor(style, cx);
            }
            Some(Drag::Pan { last }) => {
                let moved = event.position - *last;
                *last = event.position;
                self.view.pan(moved.x.into(), moved.y.into());
                cx.notify();
            }
            Some(Drag::Frame { handle, from, frame, moved }) => {
                let distance = event.position - *from;
                let (dx, dy) = (f32::from(distance.x) / zoom, f32::from(distance.y) / zoom);
                if !*moved && distance.x.abs() < px(3.0) && distance.y.abs() < px(3.0) {
                    return;
                }
                let (handle, frame, first) = (*handle, *frame, !*moved);
                *moved = true;
                if first {
                    self.remember(cx);
                }
                self.drag_frame(handle, frame, dx, dy, event.modifiers, cx);
            }
        }
    }

    fn drag_frame(
        &mut self,
        handle: Option<Handle>,
        frame: Frame,
        dx: f32,
        dy: f32,
        modifiers: Modifiers,
        cx: &mut Context<Self>,
    ) {
        let Some(element) = self.selected else { return };
        let picture = matches!(element, Element::Object(index)
            if matches!(self.slide().objects[index].content, Content::Picture { .. }));
        // Pictures keep their proportions, other things do so on request.
        let keep = picture != modifiers.shift;
        let (mut dx, mut dy) = (dx, dy);
        if handle.is_none() && modifiers.shift {
            // Along one direction only.
            if dx.abs() > dy.abs() { dy = 0.0 } else { dx = 0.0 }
        }
        let (columns, rows) = self.snap_lines(element);
        let place = |dx: f32, dy: f32| match handle {
            None => frame.moved(dx, dy),
            Some(handle) => frame.resized(handle, dx, dy, keep),
        };
        let mut next = place(dx, dy);
        self.guides = (None, None);
        let free = modifiers.alt || (keep && handle.is_some_and(|it| it.x != 0 && it.y != 0));
        if !free {
            // Only the edges that move can meet something.
            let moving = |edges: [f32; 3], side: Option<i8>| match side {
                None => edges.to_vec(),
                Some(0) => Vec::new(),
                Some(side) => vec![edges[if side < 0 { 0 } else { 2 }]],
            };
            let reach = 6.0 / self.view.zoom;
            let across = moving(next.columns(), handle.map(|handle| handle.x));
            let down = moving(next.rows(), handle.map(|handle| handle.y));
            let (x, y) = (snap(&across, &columns, reach), snap(&down, &rows, reach));
            next = place(dx + x.map_or(0.0, |x| x.0), dy + y.map_or(0.0, |y| y.0));
            self.guides = (x.map(|x| x.1), y.map(|y| y.1));
        }
        self.slide_mut().set_frame(element, next);
        self.set_cursor(handle.map_or(CursorStyle::ClosedHand, Handle::cursor), cx);
        cx.notify();
    }

    /// The edges and middle of the slide and of everything else on it.
    fn snap_lines(&self, element: Element) -> (Vec<f32>, Vec<f32>) {
        let slide = self.slide();
        let ratio = self.ratio();
        let page = ratio.page();
        let others = slide.elements().filter(|other| *other != element);
        let frames = others.map(|other| slide.frame(other, &self.theme, ratio)).chain([page]);
        let frames: Vec<Frame> = frames.collect();
        (
            frames.iter().flat_map(|frame| frame.columns()).collect(),
            frames.iter().flat_map(|frame| frame.rows()).collect(),
        )
    }

    pub(super) fn released(&mut self, _: &MouseUpEvent, _: &mut Window, cx: &mut Context<Self>) {
        if self.drag.is_some() {
            self.stop_drag(cx);
        }
    }

    fn stop_drag(&mut self, cx: &mut Context<Self>) {
        self.drag = None;
        self.guides = (None, None);
        self.set_cursor(if self.panning { CursorStyle::OpenHand } else { CursorStyle::Arrow }, cx);
        cx.notify();
    }

    fn set_cursor(&mut self, style: CursorStyle, cx: &mut Context<Self>) {
        if self.cursor != style {
            self.cursor = style;
            cx.notify();
        }
    }

    fn scrolled(&mut self, event: &ScrollEvent, window: &mut Window, cx: &mut Context<Self>) {
        let delta = event.delta.pixel_delta(px(40.0));
        let (mut x, mut y) = (f32::from(delta.x), f32::from(delta.y));
        if event.modifiers.control || event.modifiers.platform {
            self.zoom_around(event.position, (y / 560.0).exp(), window, cx);
        } else {
            if event.modifiers.shift && x == 0.0 {
                std::mem::swap(&mut x, &mut y);
            }
            self.view.pan(x, y);
            cx.notify();
        }
        cx.stop_propagation();
    }

    fn zoom_around(
        &mut self,
        position: Point<Pixels>,
        factor: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (x, y) = self.local(position);
        self.view.zoom_at(self.view.zoom * factor, x, y);
        self.zoomed(window, cx);
    }

    pub(super) fn set_zoom(&mut self, zoom: f32, window: &mut Window, cx: &mut Context<Self>) {
        self.view.zoom_to(zoom);
        self.zoomed(window, cx);
    }

    /// Lets the slider follow a zoom that was changed in another way.
    pub(super) fn zoomed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let percent = self.view.zoom * 100.0;
        self.zoom.update(cx, |zoom, cx| zoom.set_value(percent, window, cx));
        cx.notify();
    }

    fn key_down(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let key = &event.keystroke;
        let (modifiers, name) = (key.modifiers, key.key.as_str());
        let plain = !(modifiers.control || modifiers.alt || modifiers.platform);
        if name == "escape" && plain {
            // Out of the text first, then off the element.
            let keep = self.selected.filter(|_| self.deck && self.editing);
            self.select(keep, false, window, cx);
            cx.stop_propagation();
            return;
        }
        if !self.canvas.is_focused(window) {
            return;
        }
        let step = if modifiers.shift { 10.0 } else { 1.0 };
        let mut nudge = |dx: f32, dy: f32| {
            let Some(element) = self.selected.filter(|_| self.deck) else { return };
            if !event.is_held {
                self.remember(cx);
            }
            let frame = self.slide().frame(element, &self.theme, self.ratio()).moved(dx * step, dy * step);
            self.slide_mut().set_frame(element, frame);
            cx.notify();
        };
        match name {
            "left" if plain => nudge(-1.0, 0.0),
            "right" if plain => nudge(1.0, 0.0),
            "up" if plain => nudge(0.0, -1.0),
            "down" if plain => nudge(0.0, 1.0),
            "space" if plain => {
                if !self.panning {
                    self.panning = true;
                    self.set_cursor(CursorStyle::OpenHand, cx);
                }
            }
            "enter" if plain => self.select(self.selected, true, window, cx),
            "delete" | "backspace" if plain => {
                self.remove_object(window, cx);
            }
            "c" if modifiers.control => self.copy_object(),
            "x" if modifiers.control => self.cut_object(window, cx),
            "v" if modifiers.control => self.paste_object(window, cx),
            _ => return,
        }
        cx.stop_propagation();
    }

    fn key_up(&mut self, event: &KeyUpEvent, _: &mut Window, cx: &mut Context<Self>) {
        if event.keystroke.key == "space" && self.panning {
            self.panning = false;
            self.set_cursor(CursorStyle::Arrow, cx);
        }
    }

    /// A long song needs more room than a slide has.
    fn page_height(&self, window: &Window, cx: &App) -> f32 {
        let ratio = self.ratio();
        if self.deck {
            return ratio.height();
        }
        let spare = ratio.height() - self.slide().words_area(&self.theme, ratio).height;
        self.frame(Element::Words, window, cx).height + spare
    }

    /// Notes where the canvas is and how large the page has to be.
    fn measure(&mut self, bounds: Bounds<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        self.bounds = bounds;
        let page = self.page_height(window, cx);
        let (width, height) = (bounds.size.width.into(), bounds.size.height.into());
        if self.view.resize(width, height, self.ratio(), page) {
            cx.on_next_frame(window, |this, window, cx| this.zoomed(window, cx));
        }
    }

    pub(super) fn canvas(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (this, view, zoom) = (cx.entity(), self.view, self.view.zoom);
        let selected = self.selected.map(|element| (element, self.frame(element, window, cx)));
        let writing = selected.filter(|_| self.editing);
        let measure = canvas(
            move |bounds, window, cx| {
                this.update(cx, |this, cx| this.measure(bounds, window, cx));
            },
            |_, _, _, _| {},
        );
        let place = |frame: Frame| {
            div()
                .absolute()
                .left(px(view.x + frame.x * zoom))
                .top(px(view.y + frame.y * zoom))
                .w(px(frame.width * zoom))
                .h(px(frame.height * zoom))
        };
        let words = self.frame(Element::Words, window, cx);
        let (ratio, height) = (self.ratio(), self.page_height(window, cx));
        let page = place(Frame::new(0.0, 0.0, SLIDE_WIDTH, height)).shadow_md().child(
            if height > ratio.height() {
                let (top, bottom) = self.theme.background;
                let (top, bottom) = (rgb(top), rgb(bottom));
                let (top, bottom) = (linear_color_stop(top, 0.0), linear_color_stop(bottom, 1.0));
                div().size_full().bg(linear_gradient(180.0, top, bottom)).into_any_element()
            } else {
                let without = writing.map(|(element, _)| element);
                let moment = Moment { without, ..Moment::default() };
                slide_at(Some(self.slide().clone()), self.theme.clone(), ratio, moment)
                    .into_any_element()
            },
        );
        let slide = self.slide();
        let invite = self.deck
            && slide.media.is_none()
            && slide.objects.is_empty()
            && slide.document.to_plain().trim().is_empty()
            && writing.is_none();
        let frame = selected.map(|(_, frame)| frame).filter(|_| self.deck);
        let guides = self.guides;
        let marks = canvas(
            |_, _, _| {},
            move |bounds, _, window, _| {
                let origin = bounds.origin + point(px(view.x), px(view.y));
                paint_marks(origin, zoom, frame, guides, ratio, window);
            },
        );
        let ruler = div()
            .relative()
            .h(px(ruler::HEIGHT))
            .flex_none()
            .overflow_hidden()
            .bg(rgb(palette().field))
            .children(writing.map(|(_, frame)| {
                let start = view.x + frame.x * zoom - ruler::GUTTER;
                div().absolute().left(px(start)).child(self.ruler.clone())
            }));
        let slides = div()
            .id("canvas")
            .relative()
            .flex_1()
            .min_h_0()
            .overflow_hidden()
            .bg(rgb(palette().field))
            .track_focus(&self.canvas)
            .cursor(self.cursor)
            .capture_any_mouse_down(cx.listener(Self::pressed))
            .on_scroll(cx.listener(Self::scrolled))
            .on_pinch(cx.listener(|this, event: &PinchEvent, window, cx| {
                this.zoom_around(event.position, 1.0 + event.delta, window, cx)
            }))
            .on_key_down(cx.listener(Self::key_down))
            .on_key_up(cx.listener(Self::key_up))
            .child(measure.absolute().size_full())
            .when(view.is_measured(), |this| {
                this.child(page)
                    .when(invite, |this| {
                        let ink = Hsla::from(rgb(self.theme.color)).opacity(0.5);
                        this.child(
                            place(words)
                                .flex()
                                .items_center()
                                .justify_center()
                                .text_size(px(26.0 * zoom))
                                .text_color(ink)
                                .child("Click to add text"),
                        )
                    })
                    .children(writing.map(|(_, frame)| place(frame).child(self.editor.clone())))
                    .child(marks.absolute().size_full())
            })
            .context_menu(Self::canvas_menu(cx));
        self.bars.show(&view, self.bounds);
        let slides = div().relative().flex().flex_col().flex_1().min_h_0().child(slides);
        let slides = slides.child(scrollbars(&self.bars, ScrollbarAxis::Both));
        div().flex().flex_col().flex_1().min_h_0().child(ruler).child(slides)
    }
}

/// Shows what is selected, and the lines it is snapped to.
fn paint_marks(
    origin: Point<Pixels>,
    zoom: f32,
    frame: Option<Frame>,
    guides: (Option<f32>, Option<f32>),
    ratio: Ratio,
    window: &mut Window,
) {
    let accent = Hsla::from(rgb(palette().accent));
    let guide = rgb(palette().live);
    if let Some(x) = guides.0 {
        let line = Frame::new(x, 0.0, 0.0, ratio.height()).on_screen(origin, zoom);
        window.paint_quad(fill(Bounds::new(line.origin, size(px(1.0), line.size.height)), guide));
    }
    if let Some(y) = guides.1 {
        let line = Frame::new(0.0, y, SLIDE_WIDTH, 0.0).on_screen(origin, zoom);
        window.paint_quad(fill(Bounds::new(line.origin, size(line.size.width, px(1.0))), guide));
    }
    let Some(frame) = frame else { return };
    let border = frame.on_screen(origin, zoom);
    window.paint_quad(outline(border, accent, BorderStyle::Solid));
    for handle in Handle::ALL {
        let (x, y) = frame.at(handle);
        let middle = origin + point(px(x * zoom), px(y * zoom));
        let corner = middle - point(px(HANDLE), px(HANDLE));
        let bounds = Bounds::new(corner, size(px(2.0 * HANDLE), px(2.0 * HANDLE)));
        window.paint_quad(quad(bounds, px(2.0), white(), px(1.5), accent, BorderStyle::Solid));
    }
}
