//! Chooses text and dimming that keep words readable on a picture.

use super::{
    Media,
    adjust::{Adjust, Order},
};
use anyhow::{Context as _, Result};
use image::{RgbImage, imageops::FilterType};
use std::path::Path;

/// How text goes on a picture.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Look {
    pub color: u32,
    /// Strength of the veil between picture and text, from 0 to 1.
    pub dim: f32,
}

impl Default for Look {
    fn default() -> Self {
        Self { color: LIGHT, dim: 0.35 }
    }
}

pub const LIGHT: u32 = 0xffffff;
pub const DARK: u32 = 0x1a1c22;

/// The greys with a contrast of 4.5 to 1 against those two, from the formula
/// of the Web Content Accessibility Guidelines.
const UNDER_LIGHT: f32 = 0.465;
const UNDER_DARK: f32 = 0.515;

/// More than this and the picture is no longer worth showing.
const MOST: f32 = 0.7;

impl Look {
    /// Reads the picture that stands for the media. Slow for large photos.
    pub fn of(media: &Media) -> Result<Self> {
        let still = media.still().context("there is no picture to look at")?;
        Self::of_file(&still, media.adjust)
    }

    fn of_file(path: &Path, adjust: Adjust) -> Result<Self> {
        let picture = image::ImageReader::open(path)?.with_guessed_format()?.decode()?;
        let mut small = picture.resize_exact(64, 36, FilterType::Triangle).to_rgba8();
        adjust.apply(&mut small, Order::Rgba, |value| value);
        Ok(Self::on(&image::DynamicImage::from(small).to_rgb8()))
    }

    /// Words fill the middle of a slide, so its edges do not count.
    fn on(small: &RgbImage) -> Self {
        let (width, height) = small.dimensions();
        let middle = |x: u32, y: u32| {
            (width / 12..width - width / 12).contains(&x)
                && (height / 10..height - height / 10).contains(&y)
        };
        let mut greys: Vec<f32> = small
            .enumerate_pixels()
            .filter(|(x, y, _)| middle(*x, *y))
            .map(|(_, _, pixel)| grey(pixel.0))
            .collect();
        greys.sort_by(f32::total_cmp);
        let at = |part: f32| greys[((greys.len() - 1) as f32 * part) as usize];
        // Black over the brightest parts, or white over the darkest.
        let darken = 1.0 - UNDER_LIGHT / at(0.95).max(UNDER_LIGHT);
        let lowest = at(0.05).min(UNDER_DARK);
        let lighten = (UNDER_DARK - lowest) / (1.0 - lowest);
        let bright = at(0.5) > 0.7 && lighten < darken;
        let (color, dim) = if bright { (DARK, lighten) } else { (LIGHT, darken) };
        // In steps of five percent, as the theme editor counts.
        Self { color, dim: ((dim * 20.0).ceil() / 20.0).min(MOST) }
    }
}

/// The grey that is as bright as a colour, both in sRGB.
fn grey(pixel: [u8; 3]) -> f32 {
    let linear = |value: u8| {
        let value = f32::from(value) / 255.0;
        if value <= 0.04045 { value / 12.92 } else { ((value + 0.055) / 1.055).powf(2.4) }
    };
    let [r, g, b] = pixel.map(linear);
    let light = 0.2126 * r + 0.7152 * g + 0.0722 * b;
    if light <= 0.003_130_8 { light * 12.92 } else { 1.055 * light.powf(1.0 / 2.4) - 0.055 }
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgb;

    fn plain(value: u8) -> RgbImage {
        RgbImage::from_pixel(64, 36, Rgb([value; 3]))
    }

    #[test]
    fn dark_pictures_stay_as_they_are() {
        assert_eq!(Look::on(&plain(20)), Look { color: LIGHT, dim: 0.0 });
    }

    #[test]
    fn bright_pictures_get_dark_words() {
        assert_eq!(Look::on(&plain(240)), Look { color: DARK, dim: 0.0 });
    }

    #[test]
    fn mixed_pictures_are_dimmed_until_white_words_stand_out() {
        let mut picture = plain(30);
        for x in 20..40 {
            for y in 0..36 {
                picture.put_pixel(x, y, Rgb([250; 3]));
            }
        }
        let look = Look::on(&picture);
        assert_eq!(look.color, LIGHT);
        assert!(250.0 / 255.0 * (1.0 - look.dim) <= UNDER_LIGHT, "{look:?}");
        assert!(look.dim < 0.6, "{look:?}");
    }

    #[test]
    fn a_bright_edge_does_not_count() {
        let mut picture = plain(30);
        for x in 0..64 {
            picture.put_pixel(x, 0, Rgb([255; 3]));
        }
        assert_eq!(Look::on(&picture).dim, 0.0);
    }

    #[test]
    fn colours_count_as_bright_as_they_look() {
        assert!(grey([0, 0, 255]) < 0.35);
        assert!(grey([255, 255, 0]) > 0.9);
        assert!((grey([128; 3]) - 128.0 / 255.0).abs() < 0.001);
    }
}
