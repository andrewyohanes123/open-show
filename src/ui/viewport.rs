//! Which part of a page is seen, and how large: zooming and moving around.
//! Positions are in pixels from the top left corner of the view.

use crate::{slide::Ratio, text::paint::SLIDE_WIDTH};

pub const LEAST: f32 = 0.25;
pub const MOST: f32 = 4.0;
/// Room kept free around the page.
const EDGE: f32 = 28.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Viewport {
    pub zoom: f32,
    /// Where the page starts.
    pub x: f32,
    pub y: f32,
    width: f32,
    height: f32,
    ratio: Ratio,
    /// That of a slide, but a long song makes its page longer.
    page_height: f32,
    /// Follows the size of the view until a zoom is chosen.
    pub fit: bool,
}

impl Default for Viewport {
    fn default() -> Self {
        let ratio = Ratio::default();
        let page_height = ratio.height();
        Self { zoom: 1.0, x: 0.0, y: 0.0, width: 0.0, height: 0.0, ratio, page_height, fit: true }
    }
}

impl Viewport {
    pub fn is_measured(&self) -> bool {
        self.width > 0.0 && self.height > 0.0
    }

    /// Takes a new size of the view or the page. Returns whether that changed
    /// anything.
    pub fn resize(&mut self, width: f32, height: f32, ratio: Ratio, page_height: f32) -> bool {
        let before = *self;
        (self.width, self.height) = (width, height);
        (self.ratio, self.page_height) = (ratio, page_height);
        if self.fit {
            self.fit_page();
        } else {
            self.keep_in_view();
        }
        *self != before
    }

    /// Shows the whole slide.
    pub fn fit_page(&mut self) {
        self.fit = true;
        let across = (self.width - 2.0 * EDGE) / SLIDE_WIDTH;
        let down = (self.height - 2.0 * EDGE) / self.ratio.height();
        self.zoom = across.min(down).clamp(LEAST, MOST);
        self.y = EDGE;
        self.keep_in_view();
    }

    /// Changes the zoom while the point at `x`, `y` stays where it is.
    pub fn zoom_at(&mut self, zoom: f32, x: f32, y: f32) {
        let zoom = zoom.clamp(LEAST, MOST);
        let scale = zoom / self.zoom;
        (self.x, self.y) = (x - (x - self.x) * scale, y - (y - self.y) * scale);
        (self.zoom, self.fit) = (zoom, false);
        self.keep_in_view();
    }

    /// Zooms around the middle of the view.
    pub fn zoom_to(&mut self, zoom: f32) {
        self.zoom_at(zoom, self.width / 2.0, self.height / 2.0);
    }

    pub fn pan(&mut self, dx: f32, dy: f32) {
        (self.x, self.y) = (self.x + dx, self.y + dy);
        self.keep_in_view();
    }

    /// A page that fits is centred; a larger one can be moved up to its edges.
    fn keep_in_view(&mut self) {
        let place = |start: f32, page: f32, view: f32| {
            let spare = view - page;
            if spare >= 2.0 * EDGE { spare / 2.0 } else { start.clamp(spare - EDGE, EDGE) }
        };
        self.x = place(self.x, SLIDE_WIDTH * self.zoom, self.width);
        self.y = place(self.y, self.page_height * self.zoom, self.height);
    }

    /// How far a view of the page with the room around it is scrolled, and how
    /// large that is. Along a side where everything fits it is the view's own.
    pub fn scrolled(&self) -> ((f32, f32), (f32, f32)) {
        let along = |start: f32, page: f32, view: f32| {
            let whole = page + 2.0 * EDGE;
            if whole <= view { (0.0, view) } else { (start - EDGE, whole) }
        };
        let (x, width) = along(self.x, SLIDE_WIDTH * self.zoom, self.width);
        let (y, height) = along(self.y, self.page_height * self.zoom, self.height);
        ((x, y), (width, height))
    }

    /// The other way round: moves the page to where it was scrolled.
    pub fn scroll_to(&mut self, x: f32, y: f32) {
        (self.x, self.y) = (x + EDGE, y + EDGE);
        self.keep_in_view();
    }

    /// The point of the page, in slide points, at a position in the view.
    pub fn to_page(&self, x: f32, y: f32) -> (f32, f32) {
        ((x - self.x) / self.zoom, (y - self.y) / self.zoom)
    }
}

#[cfg(test)]
mod tests {
    use super::{EDGE, LEAST, MOST, Ratio, SLIDE_WIDTH, Viewport};

    const SLIDE_HEIGHT: f32 = 540.0;

    fn view(width: f32, height: f32) -> Viewport {
        let mut view = Viewport::default();
        view.resize(width, height, Ratio::Wide, SLIDE_HEIGHT);
        view
    }

    #[test]
    fn a_new_view_shows_the_whole_slide_and_follows_the_window() {
        let mut view = view(960.0 + 2.0 * EDGE, 2000.0);
        assert_eq!((view.zoom, view.x), (1.0, EDGE));
        assert!((view.y * 2.0 + SLIDE_HEIGHT - 2000.0).abs() < 0.01);
        assert!(view.resize(480.0 + 2.0 * EDGE, 2000.0, Ratio::Wide, SLIDE_HEIGHT));
        assert_eq!(view.zoom, 0.5);
        assert!(!view.resize(480.0 + 2.0 * EDGE, 2000.0, Ratio::Wide, SLIDE_HEIGHT));
    }

    #[test]
    fn a_higher_slide_fits_too() {
        let mut view = view(2000.0, 720.0 + 2.0 * EDGE);
        assert!(view.resize(2000.0, 720.0 + 2.0 * EDGE, Ratio::Standard, 720.0));
        assert_eq!((view.zoom, view.y), (1.0, EDGE));
    }

    #[test]
    fn zooming_keeps_the_point_under_the_pointer() {
        let mut view = view(1000.0, 700.0);
        view.zoom_to(2.0);
        let before = view.to_page(300.0, 200.0);
        view.zoom_at(3.1, 300.0, 200.0);
        let after = view.to_page(300.0, 200.0);
        assert!((before.0 - after.0).abs() < 0.01 && (before.1 - after.1).abs() < 0.01);
        assert!(!view.fit);
    }

    #[test]
    fn zoom_has_limits() {
        let mut view = view(1000.0, 700.0);
        view.zoom_to(99.0);
        assert_eq!(view.zoom, MOST);
        view.zoom_to(0.0);
        assert_eq!(view.zoom, LEAST);
    }

    #[test]
    fn scrolling_reaches_every_edge_of_a_large_slide() {
        let mut view = view(1000.0, 700.0);
        assert_eq!(view.scrolled(), ((0.0, 0.0), (1000.0, 700.0)));
        view.zoom_to(2.0);
        let ((x, y), (width, height)) = view.scrolled();
        assert_eq!((width, height), (1920.0 + 2.0 * EDGE, 1080.0 + 2.0 * EDGE));
        assert!(x < 0.0 && y < 0.0);
        let before = view;
        view.scroll_to(x, y);
        assert_eq!(view, before);
        view.scroll_to(1000.0 - width, 700.0 - height);
        assert_eq!((view.x, view.y), (1000.0 - 1920.0 - EDGE, 700.0 - 1080.0 - EDGE));
        view.scroll_to(0.0, 0.0);
        assert_eq!((view.x, view.y), (EDGE, EDGE));
    }

    #[test]
    fn the_slide_cannot_be_moved_out_of_sight() {
        let mut view = view(1000.0, 700.0);
        view.zoom_to(2.0);
        view.pan(9999.0, 9999.0);
        assert_eq!((view.x, view.y), (EDGE, EDGE));
        view.pan(-9999.0, -9999.0);
        assert_eq!(view.x, 1000.0 - 2.0 * SLIDE_WIDTH - EDGE);
        assert_eq!(view.y, 700.0 - 2.0 * SLIDE_HEIGHT - EDGE);
        // A slide smaller than the view stays in the middle.
        view.zoom_to(0.5);
        view.pan(50.0, 50.0);
        assert_eq!((view.x, view.y), (260.0, 215.0));
    }
}
