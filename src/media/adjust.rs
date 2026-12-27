//! Brightness, contrast and colour of a picture or video, as the operator
//! chose them. The file itself is never changed.

use serde::{Deserialize, Serialize};

/// Each goes from -100 to 100; 0 leaves the picture as it is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(default)]
pub struct Adjust {
    pub brightness: i8,
    pub contrast: i8,
    /// From black and white to vivid.
    pub color: i8,
    /// From cool and blue to warm and orange.
    pub warmth: i8,
}

/// In which order the colours of a pixel come. Opacity is always the last.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Order {
    /// As GPUI and the player have them.
    Bgra,
    /// As in files.
    Rgba,
}

/// What becomes of each value a channel can have.
pub type Table = [u8; 256];

pub fn table(curve: impl Fn(f32) -> f32) -> Table {
    std::array::from_fn(|value| (curve(value as f32 / 255.0).clamp(0.0, 1.0) * 255.0).round() as u8)
}

fn part(value: i8) -> f32 {
    f32::from(value.clamp(-100, 100)) / 100.0
}

impl Adjust {
    pub fn is_plain(&self) -> bool {
        *self == Self::default()
    }

    /// What brightness and contrast do to a channel.
    fn curve(self, value: f32) -> f32 {
        let (brightness, contrast) = (part(self.brightness), part(self.contrast));
        let value = match brightness {
            // Never quite black, or nothing would tell where the picture is.
            ..0.0 => value * (1.0 + 0.85 * brightness),
            // Dark tones gain the most, while black and white stay.
            _ => 1.0 - (1.0 - value).powf(1.0 + 2.0 * brightness),
        };
        let strength = if contrast < 0.0 { 1.0 + 0.85 * contrast } else { 1.0 + 1.5 * contrast };
        0.5 + (value - 0.5) * strength
    }

    /// How much there is of red, green and blue in the end. Even without
    /// colour, so a grey picture can be tinted like an old photo.
    fn tint(self) -> [f32; 3] {
        let warmth = part(self.warmth);
        let tint = if warmth < 0.0 { [-0.25, 0.0, 0.2] } else { [0.1, 0.0, -0.35] };
        tint.map(|change| 1.0 + change * warmth.abs())
    }

    /// Changes pixels of four bytes. `last` is done to every channel after
    /// that, in the same go.
    pub fn apply(self, pixels: &mut [u8], order: Order, last: impl Fn(f32) -> f32) {
        let pixels = pixels.as_chunks_mut::<4>().0;
        let mut tint = self.tint();
        if order == Order::Bgra {
            tint.reverse();
        }
        let last = |value: f32, tint: f32| last((value * tint).clamp(0.0, 1.0));
        if self.color == 0 {
            let of = |tint| table(|value| last(self.curve(value).clamp(0.0, 1.0), tint));
            let tables = tint.map(of);
            for pixel in pixels {
                for (channel, table) in pixel.iter_mut().zip(&tables) {
                    *channel = table[usize::from(*channel)];
                }
            }
            return;
        }
        // Whole numbers, as this has to keep up with a video.
        let first = table(|value| self.curve(value));
        let tables = tint.map(|tint| table(|value| last(value, tint)));
        let strength = (256.0 * (1.0 + part(self.color))) as i32;
        let weights = match order {
            Order::Bgra => [29, 150, 77],
            Order::Rgba => [77, 150, 29],
        };
        for pixel in pixels {
            let [a, b, c, _] = pixel.map(|channel| i32::from(first[usize::from(channel)]));
            let grey = (a * weights[0] + b * weights[1] + c * weights[2]) >> 8;
            for ((channel, value), table) in pixel.iter_mut().zip([a, b, c]).zip(&tables) {
                let value = grey + (((value - grey) * strength) >> 8);
                *channel = table[value.clamp(0, 255) as usize];
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn adjusted(adjust: Adjust, mut pixel: [u8; 4], order: Order) -> [u8; 4] {
        adjust.apply(&mut pixel, order, |value| value);
        pixel
    }

    fn adjust(brightness: i8, contrast: i8, color: i8) -> Adjust {
        Adjust { brightness, contrast, color, warmth: 0 }
    }

    #[test]
    fn nothing_changes_without_an_adjustment() {
        for value in 0..=255 {
            let pixel = [value, 255 - value, value / 2, value];
            assert_eq!(adjusted(Adjust::default(), pixel, Order::Bgra), pixel);
        }
        assert!(Adjust::default().is_plain() && !adjust(0, 0, 1).is_plain());
    }

    #[test]
    fn each_slider_does_what_it_says() {
        let pixel = [40, 120, 200, 77];
        let grey = |pixel: [u8; 4]| pixel[0].abs_diff(pixel[2]);
        let [darker, lighter] = [-50, 50].map(|it| adjusted(adjust(it, 0, 0), pixel, Order::Bgra));
        assert!((0..3).all(|i| darker[i] < pixel[i] && pixel[i] < lighter[i]));
        let [flatter, harder] = [-50, 50].map(|it| adjusted(adjust(0, it, 0), pixel, Order::Bgra));
        assert!(grey(flatter) < grey(pixel) && grey(pixel) < grey(harder));
        let [paler, richer] = [-50, 50].map(|it| adjusted(adjust(0, 0, it), pixel, Order::Bgra));
        assert!(grey(paler) < grey(pixel) && grey(pixel) < grey(richer));
        for result in [darker, lighter, flatter, harder, paler, richer] {
            assert_eq!(result[3], 77, "the opacity stays");
        }
        let none = adjusted(adjust(0, 0, -100), pixel, Order::Bgra);
        assert!(none[0] == none[1] && none[1] == none[2]);
        // Black and white stay, however bright it gets.
        assert_eq!(adjusted(adjust(100, 0, 0), [0, 255, 0, 9], Order::Bgra), [0, 255, 0, 9]);
    }

    #[test]
    fn warmth_goes_from_blue_to_orange() {
        let of = |warmth, color, pixel| {
            adjusted(Adjust { warmth, color, ..Adjust::default() }, pixel, Order::Rgba)
        };
        for color in [0, 30, -100] {
            let [r, g, b, _] = of(80, color, [128, 128, 128, 255]);
            assert!(r > g && g > b, "warm: {r} {g} {b}");
            let [r, g, b, _] = of(-80, color, [128, 128, 128, 255]);
            assert!(r < g && g < b, "cool: {r} {g} {b}");
        }
        assert!(!Adjust { warmth: 1, ..Adjust::default() }.is_plain());
        // What was saved before there was warmth is as it was.
        let before: Adjust = serde_json::from_str(r#"{"brightness":5,"contrast":6,"color":7}"#).unwrap();
        assert_eq!(before, adjust(5, 6, 7));
    }

    #[test]
    fn files_and_the_screen_get_the_same_colours() {
        let look = Adjust { warmth: 40, ..adjust(20, -30, 60) };
        let [r, g, b, a] = [200, 90, 30, 255];
        let file = adjusted(look, [r, g, b, a], Order::Rgba);
        let screen = adjusted(look, [b, g, r, a], Order::Bgra);
        assert_eq!(file, [screen[2], screen[1], screen[0], screen[3]]);
    }

    #[test]
    fn damaged_values_stay_within_limits() {
        let look: Adjust = serde_json::from_str(r#"{"brightness":-128,"color":127}"#).unwrap();
        assert_eq!(
            adjusted(look, [10, 100, 250, 0], Order::Rgba),
            adjusted(adjust(-100, 0, 100), [10, 100, 250, 0], Order::Rgba)
        );
    }
}
