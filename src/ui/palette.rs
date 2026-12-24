//! The colours of the operator's windows, in the manner of Windows 11: neutral
//! layers, one accent for anything chosen or being prepared, and red reserved
//! for what the congregation is seeing. Slides bring their own colours.

use super::scale::scale;
use gpui_kit::{
    App, Global, TextSystem, WindowAppearance,
    component::{Theme, ThemeConfig, ThemeMode},
};
use serde::{Deserialize, Serialize};
use std::{
    rc::Rc,
    sync::atomic::{AtomicBool, Ordering},
};

pub struct Palette {
    /// Behind the panels.
    pub base: u32,
    pub panel: u32,
    /// Hovered and selected rows.
    pub raised: u32,
    /// Around a slide, and behind the ruler.
    pub field: u32,
    pub line: u32,
    pub text: u32,
    pub muted: u32,
    pub accent: u32,
    /// Text and icons on top of the accent.
    pub on_accent: u32,
    pub live: u32,
    pub on_live: u32,
}

pub const DARK: Palette = Palette {
    base: 0x202020,
    panel: 0x2b2b2b,
    raised: 0x383838,
    field: 0x1b1b1b,
    line: 0x404040,
    text: 0xf6f6f6,
    muted: 0xb0b0b0,
    accent: 0x60cdff,
    on_accent: 0x00202e,
    live: 0xff7a6b,
    on_live: 0x2d0500,
};

pub const LIGHT: Palette = Palette {
    base: 0xf0f0f0,
    panel: 0xfbfbfb,
    raised: 0xe8e8e8,
    field: 0xe3e3e3,
    line: 0xd6d6d6,
    text: 0x1b1b1b,
    muted: 0x5c5c5c,
    accent: 0x005fb8,
    on_accent: 0xffffff,
    live: 0xb9271a,
    on_live: 0xffffff,
};

/// Which palette the windows are drawn with. All of them share one, and many
/// small helpers need it, so it is not passed around.
static LIGHT_MODE: AtomicBool = AtomicBool::new(false);

pub fn palette() -> &'static Palette {
    if LIGHT_MODE.load(Ordering::Relaxed) { &LIGHT } else { &DARK }
}

/// What the operator chose.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Appearance {
    /// Follows the computer's own setting.
    #[default]
    System,
    Light,
    Dark,
}

impl Global for Appearance {}

impl Appearance {
    pub const ALL: [Self; 3] = [Self::System, Self::Light, Self::Dark];

    pub fn label(self) -> &'static str {
        match self {
            Self::System => "Same as the computer",
            Self::Light => "Light",
            Self::Dark => "Dark",
        }
    }

    pub fn glyph(self) -> &'static str {
        match self {
            Self::System => "sun-moon",
            Self::Light => "sun",
            Self::Dark => "moon",
        }
    }

    fn mode(self, system: WindowAppearance) -> ThemeMode {
        match self {
            Self::System => system.into(),
            Self::Light => ThemeMode::Light,
            Self::Dark => ThemeMode::Dark,
        }
    }
}

/// Selawik has the measurements of Segoe UI and may be passed on, so other
/// systems get the same proportions.
pub const FONT: &str = if cfg!(windows) { "Segoe UI" } else { "Selawik" };

/// The kit's controls in OpenShow's colours.
fn controls(palette: &Palette, mode: ThemeMode) -> Rc<ThemeConfig> {
    let hex = |color: u32| format!("#{color:06x}");
    let config = serde_json::json!({
        "name": format!("OpenShow {}", mode.name()),
        "mode": mode,
        "font.family": FONT,
        "font.size": 16.0 * scale(),
        "radius": 4,
        "radius.lg": 8,
        "window.radius": 8,
        "colors": {
            "background": hex(palette.panel),
            "foreground": hex(palette.text),
            "border": hex(palette.line),
            "input.border": hex(palette.line),
            "caret": hex(palette.text),
            "ring": hex(palette.accent),
            "primary.background": hex(palette.accent),
            "primary.foreground": hex(palette.on_accent),
            "secondary.background": hex(palette.panel),
            "secondary.hover.background": hex(palette.raised),
            "secondary.active.background": hex(palette.raised),
            "secondary.foreground": hex(palette.text),
            "accent.background": hex(palette.raised),
            "accent.foreground": hex(palette.text),
            "muted.background": hex(palette.raised),
            "muted.foreground": hex(palette.muted),
            "popover.background": hex(palette.panel),
            "popover.foreground": hex(palette.text),
            "list.background": hex(palette.panel),
            "list.hover.background": hex(palette.raised),
            "list.active.background": hex(palette.raised),
            "list.active.border": hex(palette.accent),
            "slider.background": hex(palette.accent),
            "slider.thumb.background": hex(palette.accent),
            "title_bar.background": hex(palette.base),
            "title_bar.border": hex(palette.base),
            "status_bar.background": hex(palette.base),
            "status_bar.border": hex(palette.base),
        },
    });
    Rc::new(serde_json::from_value(config).expect("the colours are valid"))
}

/// For the window itself, where Segoe UI is missing.
static WINDOW_FONTS: [&[u8]; 3] = [
    include_bytes!("../../assets/fonts/selawk.ttf"),
    include_bytes!("../../assets/fonts/selawksb.ttf"),
    include_bytes!("../../assets/fonts/selawkb.ttf"),
];

/// For slides, so a schedule looks the same on every computer. Liberation
/// Sans has the measurements of Arial.
static SLIDE_FONTS: [&[u8]; 4] = [
    include_bytes!("../../assets/fonts/LiberationSans-Regular.ttf"),
    include_bytes!("../../assets/fonts/LiberationSans-Bold.ttf"),
    include_bytes!("../../assets/fonts/LiberationSans-Italic.ttf"),
    include_bytes!("../../assets/fonts/LiberationSans-BoldItalic.ttf"),
];

fn add_fonts(system: &TextSystem) -> anyhow::Result<()> {
    let window = WINDOW_FONTS.iter().filter(|_| !cfg!(windows));
    system.add_fonts(SLIDE_FONTS.iter().chain(window).map(|font| (*font).into()).collect())
}

/// Makes the fonts available. Must run before [`apply`].
pub fn init(cx: &mut App) {
    if let Err(error) = add_fonts(cx.text_system()) {
        eprintln!("using the system's fonts: {error:#}");
    }
}

/// Switches every window to the chosen appearance.
pub fn apply(appearance: Appearance, system: WindowAppearance, cx: &mut App) {
    let mode = appearance.mode(system);
    cx.set_global(appearance);
    LIGHT_MODE.store(!mode.is_dark(), Ordering::Relaxed);
    let theme = Theme::global_mut(cx);
    theme.light_theme = controls(&LIGHT, ThemeMode::Light);
    theme.dark_theme = controls(&DARK, ThemeMode::Dark);
    Theme::change(mode, None, cx);
    cx.refresh_windows();
}

#[cfg(test)]
mod tests {
    use super::{DARK, LIGHT, Palette, ThemeMode, add_fonts, controls};
    use gpui_kit::{FontStyle, FontWeight, font, platform};

    #[test]
    fn slides_have_liberation_sans_on_every_computer() {
        // Without a screen, only Linux has real fonts.
        let app = if cfg!(windows) { platform::application() } else { platform::headless() };
        let system = app.text_system();
        add_fonts(&system).unwrap();
        assert!(system.all_font_names().iter().any(|name| name == "Liberation Sans"));
        let mut styles = Vec::new();
        for weight in [FontWeight::NORMAL, FontWeight::BOLD] {
            for style in [FontStyle::Normal, FontStyle::Italic] {
                let mut font = font("Liberation Sans");
                (font.weight, font.style) = (weight, style);
                let id = system.resolve_font(&font);
                assert!(!styles.contains(&id), "{weight:?} {style:?} has no font of its own");
                styles.push(id);
            }
        }
    }

    /// Contrast between two colours as WCAG defines it.
    fn contrast(a: u32, b: u32) -> f64 {
        let light = |color: u32| {
            let channel = |shift: u32| {
                let value = f64::from((color >> shift) & 0xff) / 255.0;
                if value <= 0.04045 { value / 12.92 } else { ((value + 0.055) / 1.055).powf(2.4) }
            };
            0.2126 * channel(16) + 0.7152 * channel(8) + 0.0722 * channel(0)
        };
        let (a, b) = (light(a), light(b));
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    #[test]
    fn text_is_readable_on_every_surface() {
        let check = |name: &str, palette: &Palette| {
            for surface in [palette.base, palette.panel, palette.raised, palette.field] {
                for ink in [palette.text, palette.muted, palette.accent, palette.live] {
                    let contrast = contrast(ink, surface);
                    assert!(contrast >= 4.5, "{name}: {ink:06x} on {surface:06x} is {contrast:.2}");
                }
            }
            assert!(contrast(palette.on_accent, palette.accent) >= 4.5);
            assert!(contrast(palette.on_live, palette.live) >= 4.5);
        };
        check("dark", &DARK);
        check("light", &LIGHT);
    }

    #[test]
    fn the_controls_accept_the_colours() {
        assert_eq!(controls(&LIGHT, ThemeMode::Light).colors.primary.as_deref(), Some("#005fb8"));
        assert!(controls(&DARK, ThemeMode::Dark).mode.is_dark());
    }
}
