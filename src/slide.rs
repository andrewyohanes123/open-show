//! Slides, themes and the renderer every screen shares.

use crate::media::{
    Media, MediaKind,
    adjust::Adjust,
    look::Look,
    tone::{self, Brightness, Tone, luminance},
};
use crate::motion::Motion;
use crate::object::{Content, Frame, Object};
use crate::text::{
    model::{BOLD, Document, Paragraph, Position, REGULAR, SEMIBOLD, Vertical},
    paint::{Placement, SLIDE_WIDTH, TextArea, TextDefaults, layout_text, paint_layout},
};
use gpui_kit::{prelude::*, *};
use serde::{Deserialize, Serialize};
use std::{path::PathBuf, sync::Arc};

/// The proportions of a slide or of the screen that shows it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Ratio {
    #[default]
    #[serde(rename = "16:9")]
    Wide,
    /// Older projectors. Their slides are as wide as others, and higher.
    #[serde(rename = "4:3")]
    Standard,
}

impl Ratio {
    pub const ALL: [Self; 2] = [Self::Wide, Self::Standard];

    /// The one that leaves less of a screen empty. Laptops of 3:2 count as
    /// wide, because the projectors they are connected to mostly are.
    pub fn of(size: Size<Pixels>) -> Self {
        if size.width < size.height * 1.45 { Self::Standard } else { Self::Wide }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Wide => "16:9",
            Self::Standard => "4:3",
        }
    }

    /// Height of a slide in slide points.
    pub fn height(self) -> f32 {
        match self {
            Self::Wide => 540.0,
            Self::Standard => 720.0,
        }
    }

    /// Width of a slide that is `height` high.
    pub fn width_at(self, height: f32) -> f32 {
        height * SLIDE_WIDTH / self.height()
    }

    /// The whole slide.
    pub fn page(self) -> Frame {
        Frame::new(0.0, 0.0, SLIDE_WIDTH, self.height())
    }

    /// How much larger than chosen words may get. A slide of 4:3 looks smaller
    /// on a screen of the same height, and has room below and above its words.
    fn growth(self) -> f32 {
        match self {
            Self::Wide => 1.0,
            Self::Standard => 1.5,
        }
    }

    /// Size of the small print at the bottom, and the room kept for it.
    fn caption(self) -> (f32, f32) {
        match self {
            Self::Wide => (18.0, 34.0),
            Self::Standard => (24.0, 46.0),
        }
    }

    fn is_wide(&self) -> bool {
        *self == Self::Wide
    }
}

/// A line around something. Without a width there is none.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Border {
    /// In slide points.
    pub width: f32,
    /// `None` takes one that suits the colour of the text.
    #[serde(default)]
    pub color: Option<u32>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Theme {
    pub name: String,
    /// Top and bottom colours of the background.
    pub background: (u32, u32),
    pub family: String,
    pub size: f32,
    pub color: u32,
    pub bold: bool,
    /// More exact than `bold`, which versions up to 0.5.0 go by.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub weight: Option<u16>,
    pub shadow: bool,
    pub margin: f32,
    /// Picture or looping video behind the text.
    #[serde(default)]
    pub media: Option<Media>,
    /// Drawn movement, used while there is no `media`.
    #[serde(default)]
    pub motion: Option<Motion>,
    /// Strength of the veil over `media`, black under light text and white
    /// under dark text.
    #[serde(default)]
    pub dim: f32,
    /// Around the letters, so they stand out from any background.
    #[serde(default)]
    pub outline: Border,
    /// Around the slide, along its edge.
    #[serde(default)]
    pub border: Border,
}

impl Theme {
    pub fn text(&self) -> TextDefaults {
        TextDefaults {
            family: self.family.clone().into(),
            size: self.size,
            color: self.color,
            weight: self.text_weight(),
        }
    }

    pub fn text_weight(&self) -> u16 {
        self.weight.unwrap_or(if self.bold { BOLD } else { REGULAR })
    }

    pub fn set_weight(&mut self, weight: u16) {
        (self.bold, self.weight) = (weight >= SEMIBOLD, Some(weight));
    }

    pub fn set_bold(&mut self, on: bool) {
        (self.bold, self.weight) = (on, None);
    }

    /// The other end of the scale from the text, unless one was chosen.
    pub fn outline_color(&self) -> u32 {
        let opposite = if luminance(self.color) > 0.5 { 0x000000 } else { 0xffffff };
        self.outline.color.unwrap_or(opposite)
    }

    pub fn border_color(&self) -> u32 {
        self.border.color.unwrap_or(self.color)
    }

    /// Width and colour of the line around letters, if there is one.
    pub fn letters(&self) -> Option<(f32, u32)> {
        (self.outline.width > 0.0).then(|| (self.outline.width, self.outline_color()))
    }

    /// This theme with the text and borders of another one, but its own name
    /// and background. Without `colors` it keeps those of its own as well,
    /// which were chosen for that background.
    pub fn styled_like(&self, other: &Theme, colors: bool) -> Theme {
        let border = |own: Border, other: Border| Border {
            width: other.width,
            color: if colors { other.color } else { own.color },
        };
        Theme {
            family: other.family.clone(),
            size: other.size,
            color: if colors { other.color } else { self.color },
            bold: other.bold,
            weight: other.weight,
            shadow: other.shadow,
            margin: other.margin,
            outline: border(self.outline, other.outline),
            border: border(self.border, other.border),
            ..self.clone()
        }
    }

    /// This theme with a picture or video behind its text.
    pub fn behind(&self, media: Media, look: Look) -> Theme {
        let Look { color, dim } = look;
        // Dark words need no shadow; it only smudges them.
        let shadow = luminance(color) > 0.5;
        Theme { media: Some(media), motion: None, color, dim, shadow, ..self.clone() }
    }

    fn veil(&self) -> Hsla {
        let color = if luminance(self.color) > 0.5 { black() } else { white() };
        color.opacity(self.dim.clamp(0.0, 1.0))
    }

    /// What a screen of this brightness does to the picture behind the text.
    fn tone(&self, brightness: Brightness) -> Tone {
        let adjust = self.media.as_ref().map(|media| media.adjust).unwrap_or_default();
        Tone::new(brightness, self.dim, luminance(self.color) <= 0.5).with(adjust)
    }

    pub fn presets() -> Vec<Theme> {
        let theme = |name: &str, background, color, bold, shadow, motion| Theme {
            name: name.into(),
            background,
            family: if cfg!(windows) { "Segoe UI" } else { "Noto Sans" }.into(),
            size: 46.0,
            color,
            bold,
            weight: None,
            shadow,
            margin: 64.0,
            media: None,
            motion,
            dim: 0.0,
            outline: Border::default(),
            border: Border::default(),
        };
        vec![
            theme("Dusk", (0x2b1f3d, 0x0e0a17), 0xffffff, true, true, None),
            theme("Lagoon", (0x0f4a52, 0x07181f), 0xf4fffb, true, true, None),
            theme("Ember", (0x5a2418, 0x170908), 0xfff4e6, true, true, None),
            theme("Paper", (0xf7f1e6, 0xe6dcc8), 0x2b2420, false, false, None),
            theme("Plain black", (0x000000, 0x000000), 0xffffff, false, false, None),
            theme("Evening drift", (0x1c2a52, 0x0a0d1f), 0xffffff, true, true, Some(Motion::Drift)),
            theme("Rising embers", (0x3a1a12, 0x120706), 0xfff4e6, true, true, Some(Motion::Embers)),
            theme("Quiet waves", (0x0c3b46, 0x061a24), 0xf4fffb, true, true, Some(Motion::Waves)),
        ]
    }
}

impl Default for Theme {
    fn default() -> Self {
        Self::presets().remove(0)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Slide {
    pub label: String,
    pub document: Document,
    /// Small print: a Bible reference or a copyright line.
    pub caption: String,
    /// Fills the slide on its own, unlike a theme's background.
    #[serde(default)]
    pub media: Option<Media>,
    /// Seconds to count down from once the slide is live.
    #[serde(default)]
    pub countdown: Option<u32>,
    /// From back to front.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub objects: Vec<Object>,
    /// How many of the objects lie behind the slide's own words.
    #[serde(default)]
    pub behind: usize,
    /// Where the words go instead of the place the theme gives them.
    #[serde(default)]
    pub area: Option<Frame>,
    /// The proportions things were placed for. Words alone follow the screen.
    #[serde(default, skip_serializing_if = "Ratio::is_wide")]
    pub ratio: Ratio,
}

/// Something on a slide that can be edited by itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Element {
    /// The slide's own text.
    Words,
    /// Index into [`Slide::objects`].
    Object(usize),
}

impl Slide {
    /// All texts, those in text boxes included.
    pub fn documents(&self) -> impl Iterator<Item = &Document> {
        self.objects.iter().filter_map(Object::document).chain([&self.document])
    }

    pub fn documents_mut(&mut self) -> impl Iterator<Item = &mut Document> {
        let boxes = self.objects.iter_mut().filter_map(|object| match &mut object.content {
            Content::Text { document, .. } => Some(document),
            _ => None,
        });
        boxes.chain([&mut self.document])
    }

    /// Whether some words have a colour of their own, which no theme changes.
    pub fn has_own_colors(&self) -> bool {
        self.documents().any(Document::has_own_colors)
    }

    /// Lets all words have the colour of the theme.
    pub fn use_theme_colors(&mut self) {
        for document in self.documents_mut() {
            document.restyle(|style| style.color = None);
        }
    }

    /// Lets words set in the font of the theme until now follow the next one.
    /// Any other font was chosen for them on purpose.
    pub fn forget_font(&mut self, family: &str) {
        for document in self.documents_mut() {
            document.restyle(|style| {
                if style.family.as_deref() == Some(family) {
                    style.family = None;
                }
            });
        }
    }

    /// Everything on the slide, from back to front.
    pub fn elements(&self) -> impl DoubleEndedIterator<Item = Element> + use<> {
        let (behind, count) = (self.behind.min(self.objects.len()), self.objects.len());
        (0..=count).map(move |index| match index.cmp(&behind) {
            std::cmp::Ordering::Less => Element::Object(index),
            std::cmp::Ordering::Equal => Element::Words,
            std::cmp::Ordering::Greater => Element::Object(index - 1),
        })
    }

    /// Where the slide's own words go on a slide of this ratio. A place chosen
    /// for them on another one is as much of this slide as it was of that.
    pub fn words_area(&self, theme: &Theme, ratio: Ratio) -> Frame {
        let stretch = ratio.height() / self.ratio.height();
        let chosen = self.area.map(|area| Frame {
            y: area.y * stretch,
            height: area.height * stretch,
            ..area
        });
        chosen.unwrap_or_else(|| {
            let reserved = if self.caption.is_empty() { 0.0 } else { ratio.caption().1 };
            // Never under the border, however small the margin.
            let border = theme.border.width;
            let (x, y) = (theme.margin.max(border), (theme.margin / 2.0).max(border));
            Frame {
                x,
                y,
                width: SLIDE_WIDTH - 2.0 * x,
                height: ratio.height() - 2.0 * y - reserved - 24.0,
            }
        })
    }

    pub fn frame(&self, element: Element, theme: &Theme, ratio: Ratio) -> Frame {
        match element {
            Element::Words => self.words_area(theme, ratio),
            Element::Object(index) => self.objects[index].frame,
        }
    }

    /// Whether there are things on it that belong in one place together. Words
    /// alone may go wherever there is room.
    fn is_arranged(&self) -> bool {
        !self.objects.is_empty() || (self.area.is_some() && self.media.is_some())
    }

    /// How a slide goes on a screen of other proportions than it was made for:
    /// the ratio its parts are laid out in, and where that page then lies on
    /// the one of the screen. What was placed by hand moves and grows together
    /// as far as there is room; `picture` is the size of the slide's own.
    fn arranged(&self, theme: &Theme, screen: Ratio, picture: Option<Size<f32>>) -> (Ratio, Fit) {
        if self.ratio == screen || !self.is_arranged() {
            return (screen, Fit::default());
        }
        let (from, to) = (self.ratio.page(), screen.page());
        let words = !self.document.to_plain().trim().is_empty();
        let words = words.then(|| self.words_area(theme, self.ratio));
        let picture = self.media.as_ref().map(|_| {
            picture.map_or(from, |size| Frame::centred(size.width, size.height, from))
        });
        let placed = self.objects.iter().map(|object| object.frame).chain(words);
        // The largest scale at which something still fits. What hangs over the
        // edge is meant to be cut off there; anything else keeps a distance.
        let fits = |from: f32, to: f32, start: f32, length: f32, distance: f32| {
            let reach = (from / 2.0 - start).max(start + length - from / 2.0).min(from / 2.0);
            let distance = distance.min(from / 2.0 - reach);
            let reach = reach.max(1.0);
            ((to / 2.0 - distance) / reach).max((to / 2.0 / reach).min(1.0))
        };
        // On a picture that fills the slide things have to stay in place.
        let distance = if picture.is_some() { 0.0 } else { EDGE };
        let all = placed.map(|frame| (frame, distance)).chain(picture.map(|frame| (frame, 0.0)));
        let change = to.height / from.height;
        let scale = all.fold(change.max(1.0), |scale, (Frame { x, y, width, height }, distance)| {
            scale
                .min(fits(from.width, to.width, x, width, distance))
                .min(fits(from.height, to.height, y, height, distance))
        });
        let scale = scale.max(change.min(1.0));
        let x = (to.width - from.width * scale) / 2.0;
        (self.ratio, Fit { x, y: (to.height - from.height * scale) / 2.0, scale })
    }

    /// Makes this a slide for other screens. Things move along with the middle
    /// and get smaller where they would no longer fit. They get larger only to
    /// stay in their places on the slide's own picture, of size `picture`.
    pub fn set_ratio(&mut self, theme: &Theme, ratio: Ratio, picture: Option<Size<f32>>) {
        let (_, fit) = self.arranged(theme, ratio, picture);
        let from = self.ratio.page();
        let scale = if picture.is_some() { fit.scale } else { fit.scale.min(1.0) };
        let x = (SLIDE_WIDTH - from.width * scale) / 2.0;
        let y = (ratio.height() - from.height * scale) / 2.0;
        let place = |frame: Frame| Frame {
            x: x + frame.x * scale,
            y: y + frame.y * scale,
            width: frame.width * scale,
            height: frame.height * scale,
        };
        if self.ratio != ratio {
            self.area = match self.is_arranged() {
                true => self.area.map(place),
                false => self.area.map(|_| self.words_area(theme, ratio)),
            };
            for object in &mut self.objects {
                object.frame = place(object.frame);
            }
            self.ratio = ratio;
        }
    }

    pub fn set_frame(&mut self, element: Element, frame: Frame) {
        match element {
            Element::Words => self.area = Some(frame),
            Element::Object(index) => self.objects[index].frame = frame,
        }
    }

    /// The text of an element, if it has any.
    pub fn document(&self, element: Element) -> Option<&Document> {
        match element {
            Element::Words => Some(&self.document),
            Element::Object(index) => self.objects.get(index)?.document(),
        }
    }

    pub fn set_document(&mut self, element: Element, new: Document) {
        match element {
            Element::Words => self.document = new,
            Element::Object(index) => {
                if let Some(Content::Text { document, .. }) =
                    self.objects.get_mut(index).map(|object| &mut object.content)
                {
                    *document = new;
                }
            }
        }
    }

    /// Puts an object in front of everything else.
    pub fn add(&mut self, object: Object) -> Element {
        self.objects.push(object);
        Element::Object(self.objects.len() - 1)
    }

    pub fn remove(&mut self, index: usize) -> Object {
        self.behind -= usize::from(index < self.behind);
        self.objects.remove(index)
    }

    /// Moves an element one step to the front or back. Returns what it is
    /// called from then on.
    pub fn restack(&mut self, element: Element, forward: bool) -> Element {
        let count = self.objects.len();
        match (element, forward) {
            (Element::Words, true) => self.behind = (self.behind + 1).min(count),
            (Element::Words, false) => self.behind = self.behind.saturating_sub(1),
            // Passing the words changes their place, not that of the objects.
            (Element::Object(index), true) if index + 1 == self.behind => self.behind = index,
            (Element::Object(index), false) if index == self.behind => self.behind = index + 1,
            (Element::Object(index), true) if index + 1 < count => {
                self.objects.swap(index, index + 1);
                return Element::Object(index + 1);
            }
            (Element::Object(index), false) if index > 0 => {
                self.objects.swap(index, index - 1);
                return Element::Object(index - 1);
            }
            _ => {}
        }
        element
    }

    pub fn countdown(seconds: u32) -> Self {
        let mut document = Document::from_plain("");
        document.paragraphs[0] = Paragraph::plain(clock_text(seconds));
        let all = Position::default()..document.end();
        document.update_spans(all, |style| style.size = Some(170.0));
        Self { label: "Countdown".into(), document, countdown: Some(seconds), ..Self::default() }
    }

    /// The same slide with its clock at `seconds`, keeping the chosen look.
    pub fn at_clock(&self, seconds: u32) -> Self {
        let mut slide = self.clone();
        if let Some(first) = self.document.paragraphs.first() {
            let mut document = Document::from_plain(&clock_text(seconds));
            document.paragraphs[0].style = first.style.clone();
            let (look, all) = (first.style_at(0), Position::default()..document.end());
            document.update_spans(all, |style| *style = look.clone());
            slide.document = document;
        }
        slide
    }
}

/// Minutes and seconds, as shown by a countdown.
pub fn clock_text(seconds: u32) -> String {
    format!("{}:{:02}", seconds / 60, seconds % 60)
}

/// The moving part of a slide, its own media or else the theme's, and whether
/// it repeats.
pub fn playing(slide: Option<&Slide>, theme: &Theme) -> Option<(Media, bool)> {
    let own = slide.and_then(|slide| slide.media.as_ref());
    let media = own.or(theme.media.as_ref())?;
    (media.kind != MediaKind::Image).then(|| (media.clone(), own.is_none()))
}

/// What a screen of this brightness does to the moving part of a slide.
pub fn playing_tone(slide: Option<&Slide>, theme: &Theme, brightness: Brightness) -> Tone {
    match slide.and_then(|slide| slide.media.as_ref()) {
        Some(media) => Tone::new(brightness, 0.0, false).with(media.adjust),
        None => theme.tone(brightness),
    }
}

/// What things on a slide at least keep from its edge when they get larger,
/// unless they were closer to it from the start.
const EDGE: f32 = 40.0;

/// Where one page lies on another: its top left corner and its size.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Fit {
    x: f32,
    y: f32,
    scale: f32,
}

impl Default for Fit {
    fn default() -> Self {
        Self { x: 0.0, y: 0.0, scale: 1.0 }
    }
}

/// The largest area of this ratio centred in `bounds`.
fn frame(bounds: Bounds<Pixels>, ratio: Ratio) -> (Bounds<Pixels>, f32) {
    let zoom = (f32::from(bounds.size.width) / SLIDE_WIDTH)
        .min(f32::from(bounds.size.height) / ratio.height())
        .max(0.0);
    let size = size(px(SLIDE_WIDTH * zoom), px(ratio.height() * zoom));
    let gap = bounds.size - size;
    let origin = bounds.origin + point(gap.width / 2.0, gap.height / 2.0);
    (Bounds::new(origin, size), zoom)
}

/// Paints a slide as large as its container allows. Without a slide only the
/// background shows, which is what "clear text" needs.
pub fn slide_view(slide: Option<Slide>, theme: Theme, ratio: Ratio) -> impl IntoElement {
    slide_at(slide, theme, ratio, Moment::default())
}

/// What a slide looks like right now, and on this screen.
pub struct Moment {
    /// Current video frame, already as bright as it has to be; without one the
    /// poster shows.
    pub video: Option<Arc<RenderImage>>,
    /// Seconds into a drawn background.
    pub time: f32,
    /// Left out because an editor shows it.
    pub without: Option<Element>,
    pub brightness: Brightness,
}

impl Default for Moment {
    fn default() -> Self {
        // A point where every drawn background already has something to show.
        Self { video: None, time: 8.0, without: None, brightness: Brightness::default() }
    }
}

pub fn slide_at(
    slide: Option<Slide>,
    theme: Theme,
    ratio: Ratio,
    moment: Moment,
) -> impl IntoElement {
    let Moment { video, time, without, brightness } = moment;
    let own = slide.as_ref().and_then(|slide| slide.media.clone());
    // Backgrounds may be cropped; a picture shown for itself may not.
    let contain = own.is_some();
    let tone = playing_tone(slide.as_ref(), &theme, brightness);
    let veiled = !contain && theme.dim > 0.0 && !tone.has_veil();
    let covered = contain || theme.media.is_some();
    let media = own.or_else(|| theme.media.clone());
    let pictures: Vec<Option<(PathBuf, Adjust)>> = slide.iter().flat_map(|slide| &slide.objects)
        .map(|object| match &object.content {
            Content::Picture { path, adjust } => Some((path.clone(), *adjust)),
            _ => None,
        })
        .collect();
    let bare = Tone::new(brightness, 0.0, false);
    canvas(
        move |_, window, cx| {
            let still = |media: &Media| media.still();
            let background = video
                .or_else(|| tone::load(&media.as_ref().and_then(still)?, tone, window, cx));
            let mut load = |(path, adjust): &(PathBuf, Adjust)| {
                tone::load(path, bare.with(*adjust), window, cx)
            };
            let pictures: Vec<_> =
                pictures.iter().map(|picture| load(picture.as_ref()?)).collect();
            (background, pictures)
        },
        move |bounds, (picture, pictures), window, cx| {
            let (frame, zoom) = frame(bounds, ratio);
            let (top, bottom) = theme.background;
            let (top, bottom) = (brightness.of(top), brightness.of(bottom));
            window.paint_quad(fill(
                frame,
                linear_gradient(
                    180.0,
                    linear_color_stop(rgb(top), 0.0),
                    linear_color_stop(rgb(bottom), 1.0),
                ),
            ));
            if let (Some(motion), None, false) = (theme.motion, &picture, covered) {
                window.with_content_mask(Some(ContentMask { bounds: frame }), |window| {
                    motion.paint(frame, top, time, window)
                });
            }
            let picture_size = picture.as_ref().map(|picture| {
                picture.size(0).map(|pixels| i32::from(pixels).max(1) as f32)
            });
            let (made_for, fit) = match &slide {
                Some(slide) => slide.arranged(&theme, ratio, picture_size),
                None => (ratio, Fit::default()),
            };
            // The page as it was made, which may be smaller or larger.
            let corner = frame.origin + point(px(fit.x * zoom), px(fit.y * zoom));
            let page_zoom = zoom * fit.scale;
            if let Some(picture) = picture {
                let area = match contain {
                    true => ObjectFit::Contain
                        .get_bounds(made_for.page().on_screen(corner, page_zoom), picture.size(0)),
                    false => ObjectFit::Cover.get_bounds(frame, picture.size(0)),
                };
                let _ = window.paint_image(frame, area, Corners::default(), picture, 0, false);
                if veiled {
                    window.paint_quad(fill(frame, theme.veil()));
                }
            }
            // A picture shown for itself is no background, and gets no border.
            if theme.border.width > 0.0 && !contain {
                let color = rgb(brightness.of(theme.border_color()));
                window.paint_quad(quad(
                    frame,
                    px(0.0),
                    transparent_black(),
                    px((theme.border.width * zoom).max(1.0)),
                    color,
                    BorderStyle::Solid,
                ));
            }
            let Some(slide) = &slide else { return };
            let defaults = theme.text();
            let placement = Placement {
                origin: corner,
                zoom: page_zoom,
                shrink: 1.0,
                shadow: theme.shadow,
                outline: theme.letters(),
                brightness,
            };
            window.with_content_mask(Some(ContentMask { bounds: frame }), |window| {
                for element in slide.elements().filter(|element| Some(*element) != without) {
                    match element {
                        Element::Object(index) => {
                            let picture = pictures[index].clone();
                            slide.objects[index].paint(picture, &defaults, placement, window, cx);
                        }
                        Element::Words => {
                            let place = slide.words_area(&theme, made_for);
                            let at = (place, words_in(place, made_for));
                            paint_text(&slide.document, at, &defaults, placement, window, cx);
                        }
                    }
                }
                if !slide.caption.is_empty() {
                    let (size, room) = ratio.caption();
                    let defaults = TextDefaults { size, weight: defaults.weight.min(REGULAR), ..defaults };
                    let caption = Document::from_plain(&slide.caption);
                    let border = if contain { 0.0 } else { theme.border.width };
                    let x = theme.margin.max(border);
                    let place = Frame {
                        x,
                        y: ratio.height() - room - 6.0 - (border - 10.0).max(0.0),
                        width: SLIDE_WIDTH - 2.0 * x,
                        height: room - 10.0,
                    };
                    // Small letters would drown in the border of large ones.
                    let outline = placement.outline;
                    let outline = outline.map(|(width, color)| (width * size / theme.size, color));
                    let shadow = false;
                    let placement =
                        Placement { origin: frame.origin, zoom, shadow, outline, ..placement };
                    let at = (place, words_in(place, Ratio::Wide));
                    paint_text(&caption, at, &defaults, placement, window, cx);
                }
            });
        },
    )
    .size_full()
}

/// Paints text in its place on a slide at `placement`.
fn paint_text(
    document: &Document,
    (place, area): (Frame, TextArea),
    defaults: &TextDefaults,
    placement: Placement,
    window: &mut Window,
    cx: &mut App,
) {
    let (layout, shrink) = layout_text(document, area, defaults, window);
    let offset = point(px(place.x), px(place.y + area.top(&layout))) * placement.zoom;
    let placement = Placement { origin: placement.origin + offset, shrink, ..placement };
    paint_layout(document, &layout, defaults, placement, window, cx);
}

/// How a slide's own words are laid out in their place.
pub fn words_in(place: Frame, ratio: Ratio) -> TextArea {
    let Frame { width, height, .. } = place;
    let most = ratio.growth();
    TextArea { width, height, vertical: Vertical::Middle, keep_lines: true, most }
}

#[cfg(test)]
mod tests {
    // Named imports: GPUI's glob would shadow the built-in `#[test]`.
    use super::{Border, Element, Fit, Ratio, Slide, Theme, words_in};
    use crate::{
        media::{Media, MediaKind},
        object::{Content, Frame, Object, Shape},
        text::model::Document,
    };
    use gpui_kit::{px, size};

    fn shape(x: f32) -> Object {
        let content = Content::Shape { shape: Shape::Ellipse, fill: Some(0xff0000), line: None };
        Object::new(Frame::new(x, 0.0, 10.0, 10.0), content)
    }

    #[test]
    fn elements_can_pass_each_other_and_the_words() {
        let mut slide = Slide::default();
        let first = slide.add(shape(1.0));
        slide.add(shape(2.0));
        let order = |slide: &Slide| {
            let name = |element| match element {
                Element::Words => 0.0,
                Element::Object(index) => slide.objects[index].frame.x,
            };
            slide.elements().map(name).collect::<Vec<f32>>()
        };
        assert_eq!(order(&slide), [0.0, 1.0, 2.0]);
        let first = slide.restack(first, false);
        assert_eq!(order(&slide), [1.0, 0.0, 2.0]);
        let first = slide.restack(first, false);
        assert_eq!(order(&slide), [1.0, 0.0, 2.0]);
        let first = slide.restack(first, true);
        let first = slide.restack(first, true);
        assert_eq!((order(&slide), first), (vec![0.0, 2.0, 1.0], Element::Object(1)));
        slide.restack(Element::Words, true);
        assert_eq!(order(&slide), [2.0, 0.0, 1.0]);
        slide.remove(0);
        assert_eq!(order(&slide), [0.0, 1.0]);
    }

    #[test]
    fn slides_from_before_there_were_objects_still_open() {
        let old = r#"{"label":"Verse 1","document":{"paragraphs":[{"text":"Hi"}]},"caption":""}"#;
        let slide: Slide = serde_json::from_str(old).unwrap();
        assert_eq!((slide.document.to_plain().as_str(), slide.objects.len()), ("Hi", 0));
        assert_eq!(slide.words_area(&Theme::default(), Ratio::Wide), Frame::new(64.0, 32.0, 832.0, 452.0));
        let mut slide = slide;
        slide.add(shape(3.0));
        let text = serde_json::to_string(&slide).unwrap();
        assert_eq!(serde_json::from_str::<Slide>(&text).unwrap(), slide);
    }

    #[test]
    fn themes_from_before_there_were_borders_still_open() {
        let mut old = serde_json::to_value(Theme::default()).unwrap();
        for name in ["outline", "border"] {
            assert!(old.as_object_mut().unwrap().remove(name).is_some());
        }
        assert_eq!(serde_json::from_value::<Theme>(old).unwrap(), Theme::default());
    }

    #[test]
    fn words_stay_inside_the_border() {
        let slide = Slide::default();
        let border = Border { width: 40.0, color: None };
        let theme = Theme { margin: 0.0, border, ..Theme::default() };
        for ratio in Ratio::ALL {
            let area = slide.words_area(&theme, ratio);
            assert_eq!((area.x, area.y, area.width), (40.0, 40.0, 880.0));
            assert!(area.y + area.height <= ratio.height() - 40.0);
            // Where the margin is wider, nothing changes.
            let roomy = Theme { margin: 90.0, border: Border::default(), ..theme.clone() };
            let framed = Theme { border, ..roomy.clone() };
            assert_eq!(slide.words_area(&framed, ratio), slide.words_area(&roomy, ratio));
        }
    }

    #[test]
    fn each_screen_gets_the_ratio_that_suits_it() {
        let of = |width: f32, height: f32| Ratio::of(size(px(width), px(height)));
        for (width, height) in [(1024.0, 768.0), (800.0, 600.0), (1400.0, 1050.0), (1280.0, 1024.0)] {
            assert_eq!(of(width, height), Ratio::Standard, "{width} × {height}");
        }
        for (width, height) in [(1920.0, 1080.0), (1366.0, 768.0), (1280.0, 800.0), (2256.0, 1504.0)] {
            assert_eq!(of(width, height), Ratio::Wide, "{width} × {height}");
        }
    }

    #[test]
    fn words_alone_use_the_whole_slide_of_any_screen() {
        let theme = Theme::default();
        let slide = Slide { document: Document::from_plain("words"), ..Slide::default() };
        assert_eq!(slide.arranged(&theme, Ratio::Standard, None), (Ratio::Standard, Fit::default()));
        let wide = slide.words_area(&theme, Ratio::Wide);
        let high = slide.words_area(&theme, Ratio::Standard);
        assert_eq!((high.width, high.height), (wide.width, wide.height + 180.0));
        assert_eq!((words_in(wide, Ratio::Wide).most, words_in(high, Ratio::Standard).most), (1.0, 1.5));
    }

    #[test]
    fn words_alone_keep_their_share_of_the_slide() {
        let theme = Theme::default();
        let area = Frame::new(60.0, 30.0, 840.0, 480.0);
        let document = Document::from_plain("words");
        let mut slide = Slide { document, area: Some(area), ..Slide::default() };
        let (made_for, fit) = slide.arranged(&theme, Ratio::Standard, None);
        assert_eq!((made_for, fit), (Ratio::Standard, Fit::default()));
        let high = Frame::new(60.0, 40.0, 840.0, 640.0);
        assert_eq!(slide.words_area(&theme, Ratio::Standard), high);
        assert_eq!(slide.words_area(&theme, Ratio::Wide), area);
        slide.set_ratio(&theme, Ratio::Standard, None);
        assert_eq!((slide.area, slide.ratio), (Some(high), Ratio::Standard));
        assert_eq!(slide.words_area(&theme, Ratio::Standard), high);
    }

    #[test]
    fn things_on_a_slide_stay_together_on_other_screens() {
        let theme = Theme::default();
        let boxed = |ratio, frame| {
            let mut slide = Slide { ratio, ..Slide::default() };
            slide.add(Object { frame, ..shape(0.0) });
            slide
        };
        // Something small in the middle grows with the height of the screen.
        let small = boxed(Ratio::Wide, Frame::new(380.0, 220.0, 200.0, 100.0));
        let (made_for, fit) = small.arranged(&theme, Ratio::Standard, None);
        assert_eq!((made_for, fit.scale), (Ratio::Wide, 720.0 / 540.0));
        // A slide filled to its sides cannot, and lies in the middle.
        let full = boxed(Ratio::Wide, Frame::new(-20.0, 0.0, 1200.0, 540.0));
        let (_, fit) = full.arranged(&theme, Ratio::Standard, None);
        assert_eq!(fit, Fit { x: 0.0, y: 90.0, scale: 1.0 });
        // In between, things do not grow right to the edge.
        let wide = boxed(Ratio::Wide, Frame::new(80.0, 200.0, 800.0, 100.0));
        let (_, fit) = wide.arranged(&theme, Ratio::Standard, None);
        assert_eq!(fit.scale, 440.0 / 400.0);
        // The other way round everything has to fit the height.
        let high = boxed(Ratio::Standard, Frame::new(0.0, 0.0, 960.0, 720.0));
        let (_, fit) = high.arranged(&theme, Ratio::Wide, None);
        assert_eq!(fit, Fit { x: 120.0, y: 0.0, scale: 0.75 });
        assert_eq!(high.arranged(&theme, Ratio::Standard, None), (Ratio::Standard, Fit::default()));
    }

    #[test]
    fn notes_stay_on_an_imported_picture() {
        let theme = Theme::default();
        let picture = Media::new("/tmp/slide.png".into(), MediaKind::Image);
        let mut slide = Slide { media: Some(picture), ..Slide::default() };
        slide.add(Object { frame: Frame::new(120.0, 0.0, 100.0, 50.0), ..shape(0.0) });
        // A picture of 4:3 has bars beside it on a wide slide, and none here.
        let old = Some(size(1024.0, 768.0));
        let (_, fit) = slide.arranged(&theme, Ratio::Standard, old);
        assert_eq!(fit, Fit { x: -160.0, y: 0.0, scale: 4.0 / 3.0 });
        let (_, fit) = slide.arranged(&theme, Ratio::Standard, Some(size(1920.0, 1080.0)));
        assert_eq!(fit, Fit { x: 0.0, y: 90.0, scale: 1.0 });
        slide.set_ratio(&theme, Ratio::Standard, old);
        let frame = slide.objects[0].frame;
        assert!(frame.x.abs() < 0.01 && (frame.width - 133.33).abs() < 0.01, "{frame:?}");
    }

    #[test]
    fn a_slide_can_be_changed_to_another_ratio_and_back() {
        let theme = Theme::default();
        let mut slide = Slide { area: Some(Frame::new(100.0, 40.0, 700.0, 200.0)), ..Slide::default() };
        slide.add(shape(20.0));
        let before = slide.clone();
        slide.set_ratio(&theme, Ratio::Standard, None);
        assert_eq!(slide.area, Some(Frame::new(100.0, 130.0, 700.0, 200.0)));
        assert_eq!(slide.objects[0].frame, Frame::new(20.0, 90.0, 10.0, 10.0));
        slide.set_ratio(&theme, Ratio::Wide, None);
        assert_eq!(slide.ratio, Ratio::Wide);
        for (new, old) in [(slide.area, before.area), (Some(slide.objects[0].frame), Some(before.objects[0].frame))] {
            let (new, old) = (new.unwrap(), old.unwrap());
            // Nothing had to shrink, as there still was room for everything.
            assert!((new.width - old.width).abs() < 0.01 && (new.y - old.y).abs() < 0.01, "{new:?}");
        }
    }

    #[test]
    fn a_countdown_keeps_its_look_as_time_passes() {
        let slide = Slide::countdown(300);
        assert_eq!(slide.document.to_plain(), "5:00");
        let later = slide.at_clock(9);
        assert_eq!(later.document.to_plain(), "0:09");
        assert_eq!(later.document.paragraphs[0].style_at(0).size, Some(170.0));
    }
}
