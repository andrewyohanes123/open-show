//! Slides, themes and the renderer every screen shares.

use crate::media::{Media, MediaKind};
use crate::motion::Motion;
use crate::text::{
    model::{Document, Paragraph, Position},
    paint::{Placement, SLIDE_HEIGHT, SLIDE_WIDTH, TextDefaults, layout_to_fit, paint_layout},
};
use gpui_kit::{prelude::*, *};
use serde::{Deserialize, Serialize};
use std::{path::Path, sync::Arc};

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
}

impl Slide {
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
}

impl Default for Moment {
    fn default() -> Self {
        // A point where every drawn background already has something to show.
        Self { video: None, time: 8.0 }
    }
}

pub fn slide_at(slide: Option<Slide>, theme: Theme, moment: Moment) -> impl IntoElement {
    let Moment { video, time } = moment;
    let own = slide.as_ref().and_then(|slide| slide.media.clone());
    // Backgrounds may be cropped; a picture shown for itself may not.
    let fit = if own.is_some() { ObjectFit::Contain } else { ObjectFit::Cover };
    let covered = own.is_some() || theme.media.is_some();
    let media = own.or_else(|| theme.media.clone());
    canvas(
        move |_, window, cx| {
            video.or_else(|| load(&media.as_ref()?.still()?, window, cx))
        },
        move |bounds, picture, window, cx| {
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
            }
            let Some(slide) = &slide else { return };
            let defaults = theme.text();
            let reserved = if slide.caption.is_empty() { 0.0 } else { 34.0 };
            let (width, height) = (
                SLIDE_WIDTH - 2.0 * theme.margin,
                SLIDE_HEIGHT - theme.margin - reserved - 24.0,
            );
            let (layout, shrink) =
                layout_to_fit(&slide.document, width, height, &defaults, window);
            let top = theme.margin / 2.0 + ((height - layout.height) / 2.0).max(0.0);
            let origin = frame.origin + point(px(theme.margin * zoom), px(top * zoom));
            let placement = Placement { origin, zoom, shrink, shadow: theme.shadow };
            window.with_content_mask(Some(ContentMask { bounds: frame }), |window| {
                paint_layout(&slide.document, &layout, &defaults, placement, window, cx);
                if !slide.caption.is_empty() {
                    let defaults = TextDefaults { size: 18.0, bold: false, ..defaults };
                    let caption = Document::from_plain(&slide.caption);
                    let (layout, shrink) = layout_to_fit(&caption, width, 24.0, &defaults, window);
                    let y = SLIDE_HEIGHT - 40.0;
                    let origin = frame.origin + point(px(theme.margin * zoom), px(y * zoom));
                    let placement = Placement { origin, zoom, shrink, shadow: false };
                    paint_layout(&caption, &layout, &defaults, placement, window, cx);
                }
            });
        },
    )
    .size_full()
}

#[cfg(test)]
mod tests {
    use super::Slide;

    #[test]
    fn a_countdown_keeps_its_look_as_time_passes() {
        let slide = Slide::countdown(300);
        assert_eq!(slide.document.to_plain(), "5:00");
        let later = slide.at_clock(9);
        assert_eq!(later.document.to_plain(), "0:09");
        assert_eq!(later.document.paragraphs[0].style_at(0).size, Some(170.0));
    }
}
