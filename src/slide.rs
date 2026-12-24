//! Slides, themes and the renderer every screen shares.

use crate::media::{Media, MediaKind, look::Look};
use crate::motion::Motion;
use crate::object::{Content, Frame, Object};
use crate::text::{
    model::{Document, Paragraph, Position, Vertical},
    paint::{
        Placement, SLIDE_HEIGHT, SLIDE_WIDTH, TextArea, TextDefaults, layout_text, paint_layout,
    },
};
use gpui_kit::{prelude::*, *};
use serde::{Deserialize, Serialize};
use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Theme {
    pub name: String,
    /// Top and bottom colours of the background.
    pub background: (u32, u32),
    pub family: String,
    pub size: f32,
    pub color: u32,
    pub bold: bool,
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
}

impl Theme {
    pub fn text(&self) -> TextDefaults {
        TextDefaults {
            family: self.family.clone().into(),
            size: self.size,
            color: self.color,
            bold: self.bold,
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

    pub fn presets() -> Vec<Theme> {
        let theme = |name: &str, background, color, bold, shadow, motion| Theme {
            name: name.into(),
            background,
            family: if cfg!(windows) { "Segoe UI" } else { "Noto Sans" }.into(),
            size: 46.0,
            color,
            bold,
            shadow,
            margin: 64.0,
            media: None,
            motion,
            dim: 0.0,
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

/// Roughly how bright a colour is, from 0 to 1.
fn luminance(color: u32) -> f32 {
    let color = rgb(color);
    0.3 * color.r + 0.59 * color.g + 0.11 * color.b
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
    /// Everything on the slide, from back to front.
    pub fn elements(&self) -> impl DoubleEndedIterator<Item = Element> + use<> {
        let (behind, count) = (self.behind.min(self.objects.len()), self.objects.len());
        (0..=count).map(move |index| match index.cmp(&behind) {
            std::cmp::Ordering::Less => Element::Object(index),
            std::cmp::Ordering::Equal => Element::Words,
            std::cmp::Ordering::Greater => Element::Object(index - 1),
        })
    }

    /// Where the slide's own words go.
    pub fn words_area(&self, theme: &Theme) -> Frame {
        self.area.unwrap_or_else(|| {
            let reserved = if self.caption.is_empty() { 0.0 } else { 34.0 };
            Frame {
                x: theme.margin,
                y: theme.margin / 2.0,
                width: SLIDE_WIDTH - 2.0 * theme.margin,
                height: SLIDE_HEIGHT - theme.margin - reserved - 24.0,
            }
        })
    }

    pub fn frame(&self, element: Element, theme: &Theme) -> Frame {
        match element {
            Element::Words => self.words_area(theme),
            Element::Object(index) => self.objects[index].frame,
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

fn load(path: &Path, window: &mut Window, cx: &mut App) -> Option<Arc<RenderImage>> {
    window.use_asset::<ImgResourceLoader>(&Resource::Path(path.into()), cx)?.ok()
}

/// The largest 16:9 area centred in `bounds`.
pub fn frame(bounds: Bounds<Pixels>) -> (Bounds<Pixels>, f32) {
    let zoom = (f32::from(bounds.size.width) / SLIDE_WIDTH)
        .min(f32::from(bounds.size.height) / SLIDE_HEIGHT)
        .max(0.0);
    let size = size(px(SLIDE_WIDTH * zoom), px(SLIDE_HEIGHT * zoom));
    let gap = bounds.size - size;
    let origin = bounds.origin + point(gap.width / 2.0, gap.height / 2.0);
    (Bounds::new(origin, size), zoom)
}

/// Paints a slide as large as its container allows. Without a slide only the
/// background shows, which is what "clear text" needs.
pub fn slide_view(slide: Option<Slide>, theme: Theme) -> impl IntoElement {
    slide_at(slide, theme, Moment::default())
}

/// What moving parts of a slide look like right now.
pub struct Moment {
    /// Current video frame; without one the poster shows.
    pub video: Option<Arc<RenderImage>>,
    /// Seconds into a drawn background.
    pub time: f32,
    /// Left out because an editor shows it.
    pub without: Option<Element>,
}

impl Default for Moment {
    fn default() -> Self {
        // A point where every drawn background already has something to show.
        Self { video: None, time: 8.0, without: None }
    }
}

pub fn slide_at(slide: Option<Slide>, theme: Theme, moment: Moment) -> impl IntoElement {
    let Moment { video, time, without } = moment;
    let own = slide.as_ref().and_then(|slide| slide.media.clone());
    // Backgrounds may be cropped; a picture shown for itself may not.
    let fit = if own.is_some() { ObjectFit::Contain } else { ObjectFit::Cover };
    let veiled = own.is_none() && theme.dim > 0.0;
    let covered = own.is_some() || theme.media.is_some();
    let media = own.or_else(|| theme.media.clone());
    let pictures: Vec<Option<PathBuf>> = slide.iter().flat_map(|slide| &slide.objects)
        .map(|object| match &object.content {
            Content::Picture { path } => Some(path.clone()),
            _ => None,
        })
        .collect();
    canvas(
        move |_, window, cx| {
            let background = video.or_else(|| load(&media.as_ref()?.still()?, window, cx));
            let pictures: Vec<_> =
                pictures.iter().map(|path| load(path.as_ref()?, window, cx)).collect();
            (background, pictures)
        },
        move |bounds, (picture, pictures), window, cx| {
            let (frame, zoom) = frame(bounds);
            let (top, bottom) = theme.background;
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
            if let Some(picture) = picture {
                let area = fit.get_bounds(frame, picture.size(0));
                let _ = window.paint_image(frame, area, Corners::default(), picture, 0, false);
                if veiled {
                    window.paint_quad(fill(frame, theme.veil()));
                }
            }
            let Some(slide) = &slide else { return };
            let defaults = theme.text();
            let placement =
                Placement { origin: frame.origin, zoom, shrink: 1.0, shadow: theme.shadow };
            window.with_content_mask(Some(ContentMask { bounds: frame }), |window| {
                for element in slide.elements().filter(|element| Some(*element) != without) {
                    match element {
                        Element::Object(index) => {
                            let picture = pictures[index].clone();
                            slide.objects[index].paint(picture, &defaults, placement, window, cx);
                        }
                        Element::Words => {
                            let place = slide.words_area(&theme);
                            paint_text(&slide.document, place, &defaults, placement, window, cx);
                        }
                    }
                }
                if !slide.caption.is_empty() {
                    let defaults = TextDefaults { size: 18.0, bold: false, ..defaults };
                    let caption = Document::from_plain(&slide.caption);
                    let place = Frame {
                        x: theme.margin,
                        y: SLIDE_HEIGHT - 40.0,
                        width: SLIDE_WIDTH - 2.0 * theme.margin,
                        height: 24.0,
                    };
                    let placement = Placement { shadow: false, ..placement };
                    paint_text(&caption, place, &defaults, placement, window, cx);
                }
            });
        },
    )
    .size_full()
}

/// Paints text in the middle of its place on a slide at `placement`.
fn paint_text(
    document: &Document,
    place: Frame,
    defaults: &TextDefaults,
    placement: Placement,
    window: &mut Window,
    cx: &mut App,
) {
    let area = words_in(place);
    let (layout, shrink) = layout_text(document, area, defaults, window);
    let offset = point(px(place.x), px(place.y + area.top(&layout))) * placement.zoom;
    let placement = Placement { origin: placement.origin + offset, shrink, ..placement };
    paint_layout(document, &layout, defaults, placement, window, cx);
}

/// How a slide's own words are laid out in their place.
pub fn words_in(place: Frame) -> TextArea {
    let Frame { width, height, .. } = place;
    TextArea { width, height, vertical: Vertical::Middle, keep_lines: true }
}

#[cfg(test)]
mod tests {
    // Named imports: GPUI's glob would shadow the built-in `#[test]`.
    use super::{Element, Slide, Theme};
    use crate::object::{Content, Frame, Object, Shape};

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
        assert_eq!(slide.words_area(&Theme::default()), Frame::new(64.0, 32.0, 832.0, 452.0));
        let mut slide = slide;
        slide.add(shape(3.0));
        let text = serde_json::to_string(&slide).unwrap();
        assert_eq!(serde_json::from_str::<Slide>(&text).unwrap(), slide);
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
