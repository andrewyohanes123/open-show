//! Makes what a screen shows brighter or darker, for weak projectors and
//! glaring walls of lamps. GPUI cannot do that to a picture it paints, so the
//! pixels themselves are changed.

use super::{
    adjust::{Adjust, Order},
    proxy,
};
use gpui_kit::{App, Asset, Global, ImgResourceLoader, RenderImage, Resource, Window};
use image::{Frame, RgbaImage};
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, HashSet},
    hash::{Hash, Hasher},
    path::{Path, PathBuf},
    sync::Arc,
};

/// How bright a screen shows everything, in percent.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Brightness(u16);

impl Default for Brightness {
    fn default() -> Self {
        Self(100)
    }
}

impl Brightness {
    const STEP: u16 = 25;
    const LEAST: u16 = 50;
    const MOST: u16 = 300;

    pub fn percent(self) -> u16 {
        self.0
    }

    /// One step more or less.
    pub fn step(self, brighter: bool) -> Self {
        let steps = self.0 / Self::STEP;
        let steps = if brighter { steps + 1 } else { steps.saturating_sub(1) };
        Self((steps * Self::STEP).clamp(Self::LEAST, Self::MOST))
    }

    /// Strength of the black veil over a screen that is too bright.
    pub fn veil(self) -> f32 {
        1.0 - f32::from(self.0.clamp(Self::LEAST, 100)) / 100.0
    }

    /// How much light a channel gives, from 0 to 1. Dark tones gain the most,
    /// while black stays black and nothing becomes brighter than white.
    fn lift(self, value: f32) -> f32 {
        let strength = f32::from(self.0.clamp(100, Self::MOST)) / 100.0;
        1.0 - (1.0 - value).powf(strength)
    }

    /// A colour as this screen shows it.
    pub fn of(self, color: u32) -> u32 {
        if self.0 <= 100 {
            return color;
        }
        let channel = |shift: u32| {
            let value = ((color >> shift) & 0xff) as f32 / 255.0;
            ((self.lift(value) * 255.0).round() as u32) << shift
        };
        channel(16) | channel(8) | channel(0)
    }

    /// The colour of words. Dark ones stay dark, or they would sink into the
    /// brighter background.
    pub fn of_words(self, color: u32) -> u32 {
        if luminance(color) > 0.5 { self.of(color) } else { color }
    }
}

/// Roughly how bright a colour is, from 0 to 1.
pub fn luminance(color: u32) -> f32 {
    let channel = |shift: u32| ((color >> shift) & 0xff) as f32 / 255.0;
    0.3 * channel(16) + 0.59 * channel(8) + 0.11 * channel(0)
}

/// What has to be done to the pixels of a picture: first the adjustment that
/// was chosen for it, then what the screen needs. The veil of a theme is part
/// of that, as the picture has to be brighter after it and not before.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Tone {
    brightness: Brightness,
    /// In percent, white or else black.
    veil: u8,
    white: bool,
    adjust: Adjust,
}

impl Tone {
    pub fn new(brightness: Brightness, veil: f32, white: bool) -> Self {
        if brightness.0 <= 100 {
            return Self::default();
        }
        let veil = (veil.clamp(0.0, 1.0) * 100.0).round() as u8;
        Self { brightness, veil, white, ..Self::default() }
    }

    /// The same for a picture that is adjusted.
    pub fn with(self, adjust: Adjust) -> Self {
        Self { adjust, ..self }
    }

    /// Whether the veil of the theme is in the picture already.
    pub fn has_veil(self) -> bool {
        self.brightness.0 > 100
    }

    /// Whether the picture can be painted as it is.
    pub fn is_plain(self) -> bool {
        self == Self::default()
    }

    /// Changes pixels of four bytes, the last of which is their opacity.
    pub fn apply(self, pixels: &mut [u8]) {
        if self.is_plain() {
            return;
        }
        let (veil, over) = (f32::from(self.veil) / 100.0, f32::from(u8::from(self.white)));
        self.adjust.apply(pixels, Order::Bgra, |value| {
            self.brightness.lift(value + (over - value) * veil)
        });
    }

    fn of_picture(self, picture: &RenderImage) -> Option<RenderImage> {
        let frames = (0..picture.frame_count()).map(|index| {
            let mut pixels = picture.as_bytes(index)?.to_vec();
            self.apply(&mut pixels);
            let size = picture.size(index);
            let pixels = RgbaImage::from_raw(size.width.0 as u32, size.height.0 as u32, pixels)?;
            Some(Frame::from_parts(pixels, 0, 0, picture.delay(index)))
        });
        Some(RenderImage::new(frames.collect::<Option<Vec<_>>>()?))
    }
}

/// A picture that was already loaded, in another tone.
enum Toned {}

/// Counts as the same by its place and tone.
#[derive(Clone)]
struct Source {
    picture: Arc<RenderImage>,
    path: PathBuf,
    tone: Tone,
}

impl Hash for Source {
    fn hash<H: Hasher>(&self, state: &mut H) {
        (&self.path, self.tone).hash(state);
    }
}

impl Asset for Toned {
    type Source = Source;
    type Output = Option<Arc<RenderImage>>;

    fn load(source: Source, _: &mut App) -> impl Future<Output = Self::Output> + Send + 'static {
        let Source { picture, tone, .. } = source;
        async move { tone.of_picture(&picture).map(Arc::new) }
    }
}

/// The pictures there are in other tones, to let go of them again.
#[derive(Default)]
struct Kept(HashMap<(PathBuf, Tone), Source>);

impl Global for Kept {}

/// The picture at `path`, once it is loaded.
pub fn load(path: &Path, tone: Tone, window: &mut Window, cx: &mut App) -> Option<Arc<RenderImage>> {
    let Some(copy) = proxy::find(path, false, tone.adjust, cx) else {
        return load_file(path, tone, window, cx);
    };
    let loaded = window.use_asset::<ImgResourceLoader>(&Resource::Path(copy.clone().into()), cx);
    match loaded {
        Some(Ok(_)) => load_file(&copy, tone.with(Adjust::default()), window, cx),
        // The original was shown so far, and goes on until the copy is loaded.
        None if !cx.default_global::<Kept>().0.contains_key(&(path.to_owned(), tone)) => None,
        _ => load_file(path, tone, window, cx),
    }
}

fn load_file(
    path: &Path,
    tone: Tone,
    window: &mut Window,
    cx: &mut App,
) -> Option<Arc<RenderImage>> {
    let plain = window.use_asset::<ImgResourceLoader>(&Resource::Path(path.into()), cx)?.ok()?;
    if tone.is_plain() {
        return Some(plain);
    }
    let source = Source { picture: plain.clone(), path: path.to_owned(), tone };
    let kept = &mut cx.default_global::<Kept>().0;
    kept.entry((source.path.clone(), tone)).or_insert_with(|| source.clone());
    // It takes a moment, in which the picture as it is does better than none.
    Some(window.use_asset::<Toned>(&source, cx).flatten().unwrap_or(plain))
}

/// Lets go of pictures in a brightness that no screen has any more.
pub fn forget_except(used: &[Brightness], cx: &mut App) {
    // Previews are never brighter, but may show something adjusted.
    forget(|_, tone| tone.has_veil() && !used.contains(&tone.brightness), cx);
}

/// Lets go of pictures that are not adjusted in one of these ways any more.
pub fn forget_adjusted(used: &HashSet<(PathBuf, Adjust)>, cx: &mut App) {
    let known = |path: &PathBuf, adjust| used.contains(&(path.clone(), adjust));
    forget(|path, tone| !tone.adjust.is_plain() && !known(path, tone.adjust), cx);
}

fn forget(gone: impl Fn(&PathBuf, Tone) -> bool, cx: &mut App) {
    let kept = &mut cx.default_global::<Kept>().0;
    let gone: Vec<Source> =
        kept.extract_if(|(path, tone), _| gone(path, *tone)).map(|it| it.1).collect();
    for source in gone {
        cx.remove_asset::<Toned>(&source);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bright(percent: u16) -> Brightness {
        Brightness(percent)
    }

    #[test]
    fn brightness_goes_in_steps_within_limits() {
        let mut level = Brightness::default();
        for expected in [125, 150, 175] {
            level = level.step(true);
            assert_eq!(level.percent(), expected);
        }
        assert_eq!(bright(300).step(true), bright(300));
        assert_eq!(bright(50).step(false), bright(50));
        // Whatever a damaged library holds.
        assert_eq!(bright(0).step(false), bright(50));
        assert_eq!(bright(60_000).step(true), bright(300));
        assert_eq!((bright(0).veil(), bright(75).veil(), bright(200).veil()), (0.5, 0.25, 0.0));
    }

    #[test]
    fn dark_tones_gain_most_and_white_and_black_stay() {
        let level = bright(200);
        assert_eq!((level.of(0x000000), level.of(0xffffff)), (0x000000, 0xffffff));
        let before = 0x20;
        let after = level.of(before);
        assert!((0x3a..=0x40).contains(&after), "{after:x}");
        let mut last = 0;
        for value in 0..=255 {
            let next = level.of(value);
            assert!(next >= last && next >= value, "{value}");
            last = next;
        }
        for level in [bright(50), bright(100)] {
            assert_eq!(level.of(0x123456), 0x123456);
        }
    }

    #[test]
    fn dark_words_stay_dark() {
        assert_eq!(bright(300).of_words(0x2b2420), 0x2b2420);
        assert!(bright(300).of_words(0xc0c0c0) > 0xc0c0c0);
    }

    #[test]
    fn pictures_and_colours_get_the_same_tone() {
        let mut pixels = [0x20, 0x80, 0xf0, 0x33];
        Tone::new(bright(200), 0.0, false).apply(&mut pixels);
        let expected = bright(200).of(0x2080f0).to_be_bytes();
        assert_eq!(pixels, [expected[1], expected[2], expected[3], 0x33]);
    }

    #[test]
    fn the_veil_comes_before_the_light() {
        let toned = |veil, white| {
            let mut pixels = [0x80, 0x80, 0x80, 0xff];
            Tone::new(bright(200), veil, white).apply(&mut pixels);
            u32::from(pixels[0])
        };
        assert_eq!(toned(0.5, false), bright(200).of(0x40));
        assert_eq!(toned(1.0, true), 0xff);
        // Without more light the veil is painted over the picture instead.
        assert!(Tone::new(bright(100), 0.5, false).is_plain());
        assert!(Tone::new(bright(50), 0.5, false).is_plain());
    }

    #[test]
    fn an_adjustment_comes_before_the_light_of_the_screen() {
        let adjust = Adjust { brightness: 40, contrast: 20, color: 0, warmth: 30 };
        let before = [0x30, 0x70, 0xb0, 0xff];
        let (mut one, mut two) = (before, before);
        Tone::new(bright(200), 0.3, false).with(adjust).apply(&mut one);
        Tone::default().with(adjust).apply(&mut two);
        assert_ne!(two, before);
        Tone::new(bright(200), 0.3, false).apply(&mut two);
        // In two steps it is rounded twice.
        assert!(one.iter().zip(two).all(|(one, two)| one.abs_diff(two) <= 2), "{one:?} {two:?}");
        assert!(!Tone::default().with(adjust).has_veil());
    }
}
