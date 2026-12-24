//! How large the operator's windows are drawn. On a small screen, or one that
//! enlarges everything already, a little less leaves more room for the slides.

use super::{
    palette::{self, Appearance},
    screens::Screen,
};
use crate::app::WindowSize;
use gpui_kit::{App, Pixels, Size, Window, px, size};
use std::sync::atomic::{AtomicBool, Ordering};

const SMALLER: f32 = 0.875;

/// All windows share it, like the palette.
static COMPACT: AtomicBool = AtomicBool::new(false);

pub fn scale() -> f32 {
    if COMPACT.load(Ordering::Relaxed) { SMALLER } else { 1.0 }
}

/// A length given for the normal size. Those in rems follow by themselves.
pub fn sized(length: f32) -> Pixels {
    px(length * scale())
}

/// Whether a screen of this many real pixels, enlarged by `factor`, needs the
/// smaller size.
fn is_small(pixels: Size<f32>, factor: f32) -> bool {
    pixels.width.min(pixels.height) <= 1080.0 || is_fractional(factor)
}

fn is_fractional(factor: f32) -> bool {
    (factor - factor.round()).abs() > 0.01
}

/// By how much the size GPUI reports for a display has to be multiplied to get
/// its real pixels. Wayland knows only whole factors for a display, and tells
/// the real one to its windows.
fn reported(factor: f32) -> f32 {
    if on_wayland() { factor.ceil() } else { factor }
}

pub fn on_wayland() -> bool {
    cfg!(target_os = "linux") && std::env::var_os("WAYLAND_DISPLAY").is_some()
}

/// Chooses the size for the screen the window is on.
pub fn follow(window: &Window, cx: &mut App) {
    let Some(display) = window.display(cx) else { return };
    let factor = window.scale_factor();
    let pixels = display.bounds().size.map(|side| f32::from(side) * reported(factor));
    let small = is_small(pixels, factor);
    if COMPACT.swap(small, Ordering::Relaxed) != small {
        let chosen = cx.try_global::<Appearance>().copied().unwrap_or_default();
        palette::apply(chosen, window.appearance(), cx);
    }
}

/// Before there is a window. The largest screen is most likely the one the
/// operator works on; [`follow`] corrects this if it is not.
pub fn guess(screens: &[Screen]) {
    let area = |screen: &Screen| f32::from(screen.size.width) * f32::from(screen.size.height);
    let largest = screens.iter().max_by(|a, b| area(a).total_cmp(&area(b)));
    let small = largest.is_some_and(|screen| {
        is_small(screen.size.map(|side| f32::from(side) * screen.factor), screen.factor)
    });
    COMPACT.store(small, Ordering::Relaxed);
}

/// The size for the window: that of the last time, as far as there still is a
/// screen for it. It may open on any of them, so the largest one counts.
pub fn window_size(last: Option<WindowSize>, screens: &[Screen]) -> Size<Pixels> {
    let largest = screens.iter().map(|screen| screen.size).reduce(|a, b| a.max(&b));
    let largest = largest.unwrap_or(size(px(1600.0), px(1000.0)));
    // Leaves room for the title bar and the taskbar on small screens.
    let fitting = size(px(1440.0).min(largest.width * 0.9), px(900.0).min(largest.height * 0.85));
    last.map_or(fitting, |last| {
        size(px(last.width.max(640.0)), px(last.height.max(480.0))).min(&largest)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn small_and_fractionally_enlarged_screens_get_the_smaller_size() {
        for (width, height, factor, small) in [
            (1920.0, 1080.0, 1.0, true),
            (1366.0, 768.0, 1.0, true),
            (1080.0, 1920.0, 1.0, true),
            (2560.0, 1440.0, 1.0, false),
            (1920.0, 1200.0, 1.0, false),
            (2560.0, 1440.0, 1.25, true),
            (3840.0, 2160.0, 1.5, true),
            (3840.0, 2160.0, 2.0, false),
        ] {
            assert_eq!(is_small(size(width, height), factor), small, "{width} × {height} at {factor}");
        }
    }

    #[test]
    fn the_window_fits_the_largest_screen() {
        let of = |width: f32, height: f32| size(px(width), px(height));
        let window = |last, sizes: &[Size<Pixels>]| {
            let screens = sizes.iter().map(|size| Screen { size: *size, factor: 1.0 });
            window_size(last, &screens.collect::<Vec<_>>())
        };
        let projector = of(1024.0, 768.0);
        assert_eq!(window(None, &[projector, of(2560.0, 1440.0)]), of(1440.0, 900.0));
        assert_eq!(window(None, &[of(1000.0, 600.0)]), of(900.0, 510.0));
        assert_eq!(window(None, &[]), of(1440.0, 850.0));
        let last = Some(WindowSize { width: 1500.0, height: 800.0, maximized: false });
        assert_eq!(window(last, &[projector, of(1536.0, 864.0)]), of(1500.0, 800.0));
        assert_eq!(window(last, &[projector]), projector);
    }
}
