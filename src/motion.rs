//! OpenShow's own moving backgrounds, drawn live in the theme's colours. They
//! need no video files or decoders and stay sharp on any screen.

use gpui_kit::*;
use serde::{Deserialize, Serialize};
use std::f32::consts::TAU;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Motion {
    /// Large soft lights wandering slowly.
    Drift,
    /// Small sparks rising from below.
    Embers,
    /// Layered swells along the lower half.
    Waves,
}

impl Motion {
    pub const ALL: [Motion; 3] = [Motion::Drift, Motion::Embers, Motion::Waves];

    pub fn label(self) -> &'static str {
        match self {
            Motion::Drift => "Drift",
            Motion::Embers => "Embers",
            Motion::Waves => "Waves",
        }
    }

    /// Paints one moment, `time` seconds in, over an already filled `frame`.
    pub fn paint(self, frame: Bounds<Pixels>, background: u32, time: f32, window: &mut Window) {
        let base: Hsla = rgb(background).into();
        // Lighter than the background, whichever colour the theme picked.
        let glow = Hsla { l: (base.l + 0.32).min(0.92), s: (base.s + 0.15).min(1.0), ..base };
        let place = |x: f32, y: f32| {
            frame.origin + point(frame.size.width * x, frame.size.height * y)
        };
        let unit = f32::from(frame.size.height);
        match self {
            Motion::Drift => {
                for index in 0..5 {
                    let seed = index as f32;
                    // Unrelated periods, so the pattern does not visibly repeat.
                    let x = 0.5 + 0.42 * (time * TAU / (37.0 + 7.0 * seed) + seed * 1.9).sin();
                    let y = 0.5 + 0.40 * (time * TAU / (29.0 + 5.0 * seed) + seed * 2.7).cos();
                    let core = px(unit * (0.10 + 0.03 * seed));
                    let shadow = BoxShadow {
                        color: Hsla { h: (glow.h + 0.035 * seed) % 1.0, ..glow }.opacity(0.30),
                        offset: Point::default(),
                        blur_radius: px(unit * 0.32),
                        spread_radius: px(unit * 0.08),
                        inset: false,
                    };
                    let bounds = Bounds::centered_at(place(x, y), size(core, core));
                    window.paint_drop_shadows(bounds, Corners::all(core / 2.0), &[shadow]);
                }
            }
            Motion::Embers => {
                for index in 0..48 {
                    let random = |salt: f32| ((index as f32 * 12.9898 + salt).sin() * 43758.547).fract().abs();
                    let life = (time / (9.0 + 9.0 * random(1.0)) + random(2.0)).fract();
                    let sway = 0.02 * (time * 0.7 + random(3.0) * TAU).sin();
                    let across = px(unit * (0.004 + 0.008 * random(4.0)));
                    let bounds = Bounds::centered_at(
                        place(random(5.0) + sway, 1.05 - 1.1 * life),
                        size(across, across),
                    );
                    // Fades in and out, so no spark pops at the edges.
                    let color = glow.opacity(0.75 * (life * TAU / 2.0).sin());
                    window.paint_quad(fill(bounds, color).corner_radii(across / 2.0));
                }
            }
            Motion::Waves => {
                for index in 0..4 {
                    let layer = index as f32;
                    let height = |x: f32| {
                        let slow = (x * TAU * (0.8 + 0.2 * layer) + time * (0.22 - 0.03 * layer)).sin();
                        let fast = (x * TAU * 1.7 - time * 0.13 + layer * 2.0).sin();
                        0.52 + 0.12 * layer + 0.05 * slow + 0.025 * fast
                    };
                    let mut path = PathBuilder::fill();
                    path.move_to(place(0.0, 1.0));
                    for step in 0..=48 {
                        let x = step as f32 / 48.0;
                        path.line_to(place(x, height(x)));
                    }
                    path.line_to(place(1.0, 1.0));
                    path.close();
                    if let Ok(path) = path.build() {
                        window.paint_path(path, glow.opacity(0.16));
                    }
                }
            }
        }
    }
}
