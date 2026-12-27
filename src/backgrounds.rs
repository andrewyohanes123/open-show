//! The moving backgrounds that come with OpenShow. They travel inside the
//! program and are written beside the library, where GStreamer can open them.

use crate::{
    media::{
        Media, MediaKind,
        look::{DARK, LIGHT, Look},
    },
    slide::Theme,
};
use anyhow::{Context as _, Result};
use std::path::Path;

pub struct Clip {
    /// Also the name of the theme made from it.
    pub name: &'static str,
    /// File name without its ending; settings remember clips by it.
    pub file: &'static str,
    /// Shown with the theme, as the licences ask for.
    pub credit: &'static str,
    /// Colours behind the still picture, for as long as that takes to load.
    colors: (u32, u32),
    /// Colour of the words and the dimming behind them. Birds, stars and waves
    /// wander, so one frame cannot tell what is needed.
    look: (u32, f32),
    video: &'static [u8],
    still: &'static [u8],
}

macro_rules! clip {
    ($file:literal, $name:literal, $colors:expr, $look:expr, $credit:literal) => {
        Clip {
            name: $name,
            file: $file,
            credit: $credit,
            colors: $colors,
            look: $look,
            video: include_bytes!(concat!("../assets/backgrounds/", $file, ".webm")),
            still: include_bytes!(concat!("../assets/backgrounds/", $file, ".jpg")),
        }
    };
}

pub static CLIPS: [Clip; 11] = [
    clip!(
        "doves-blue",
        "Doves, blue",
        (0x0c1a3d, 0x040814),
        (LIGHT, 0.4),
        "Birds: Nesnad, Wikimedia Commons, CC BY-SA 4.0, recoloured"
    ),
    clip!(
        "doves-gold",
        "Doves, gold",
        (0x4a2a10, 0x140a05),
        (LIGHT, 0.4),
        "Birds: Nesnad, Wikimedia Commons, CC BY-SA 4.0, recoloured"
    ),
    clip!(
        "bethlehem-dusk",
        "Bethlehem at dusk",
        (0x101a30, 0x05080f),
        (LIGHT, 0.25),
        "Sky: ESO/P. Horálek, CC BY 4.0, recoloured; star and town added"
    ),
    clip!(
        "bethlehem-night",
        "Bethlehem by night",
        (0x0d1220, 0x05080f),
        (LIGHT, 0.25),
        "Sky: ESO/B.Tafreshi, CC BY 4.0, recoloured; star and town added"
    ),
    clip!(
        "eagle-flying",
        "Flying eagle",
        (0x7caaf5, 0x7eb7fc),
        (LIGHT, 0.35),
        "Eagle: U.S. Fish and Wildlife Service, public domain"
    ),
    clip!(
        "redwood-waves",
        "Sea waves",
        (0xc8c6bd, 0x463b2e),
        (LIGHT, 0.5),
        "Film: National Park Service, Greg Litten, public domain"
    ),
    clip!(
        "rocky-sunset",
        "Clouds at sunset",
        (0x2b374b, 0x413425),
        (LIGHT, 0.2),
        "Film: National Park Service, public domain"
    ),
    clip!(
        "la-silla-stars",
        "Starry sky",
        (0x213c72, 0x25405e),
        (LIGHT, 0.15),
        "Sky: ESO/B. Tafreshi (twanight.org), CC BY 4.0, cropped and looped"
    ),
    clip!(
        "yellowstone-falls",
        "Waterfall",
        (0x56565c, 0x68615e),
        (LIGHT, 0.5),
        "Film: National Park Service, Jacob W. Frank, public domain"
    ),
    clip!(
        "valles-field",
        "Field in the wind",
        (0x7b96b6, 0x6e6c3b),
        (LIGHT, 0.5),
        "Film: National Park Service, L. Ray, public domain"
    ),
    clip!(
        "yellowstone-snow",
        "Falling snow",
        (0xa7a7b0, 0xcdcfda),
        (DARK, 0.3),
        "Film: National Park Service, Neal Herbert, public domain"
    ),
];

impl Clip {
    /// Writes the files where they are missing or from another version.
    pub fn install(&self, dir: &Path) -> Result<Media> {
        std::fs::create_dir_all(dir)?;
        let place = |ending: &str, bytes: &[u8]| {
            let path = dir.join(format!("{}.{ending}", self.file));
            let size = std::fs::metadata(&path).map(|file| file.len());
            if size.is_ok_and(|size| size == bytes.len() as u64) {
                return Ok(path);
            }
            let partial = path.with_extension("partial");
            std::fs::write(&partial, bytes)
                .and_then(|()| std::fs::rename(&partial, &path))
                .with_context(|| format!("cannot write {}", path.display()))?;
            anyhow::Ok(path)
        };
        let still = place("jpg", self.still)?;
        let video = place("webm", self.video)?;
        Ok(Media { poster: Some(still), ..Media::new(video, MediaKind::Video) })
    }

    pub fn theme(&self, media: Media) -> Theme {
        let theme = Theme { background: self.colors, ..Theme::default() };
        let (color, dim) = self.look;
        let look = Look { color, dim };
        Theme { name: self.name.into(), ..theme.behind(media, look) }
    }
}

/// Whether a file is one of these, going by its name.
pub fn is_clip(path: &Path) -> bool {
    let ending = path.extension().is_some_and(|ending| ending == "webm" || ending == "jpg");
    ending && path.file_stem().is_some_and(|name| CLIPS.iter().any(|clip| name == clip.file))
}

/// Who made the clip a theme shows, if it is one of these.
pub fn credit(media: &Media) -> Option<&'static str> {
    let name = media.path.file_stem()?;
    let ours = media.path.parent()?.file_name()? == "backgrounds";
    CLIPS.iter().find(|clip| ours && name == clip.file).map(|clip| clip.credit)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clips_are_written_once_and_repaired() {
        let dir = std::env::temp_dir().join(format!("openshow-{}", std::process::id()));
        let dir = dir.join("backgrounds");
        for clip in &CLIPS {
            let media = clip.install(&dir).unwrap();
            assert_eq!(credit(&media), Some(clip.credit));
            let theme = clip.theme(media.clone());
            assert_eq!((theme.name.as_str(), theme.color), (clip.name, clip.look.0));
            std::fs::write(&media.path, "cut short").unwrap();
            assert_eq!(clip.install(&dir).unwrap(), media);
            assert_eq!(std::fs::read(&media.path).unwrap(), clip.video);
        }
        std::fs::remove_dir_all(dir.parent().unwrap()).unwrap();
    }
}
