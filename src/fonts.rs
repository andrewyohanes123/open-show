//! The fonts of this computer: the weights they have and the files they are in.

mod instance;

use crate::text::model::{BOLD, REGULAR};
use fontdb::{Database, FaceInfo, Source, Stretch, Style};
use gpui_kit::{Font, FontStyle, SharedString, TextSystem};
use std::{
    borrow::Cow,
    collections::{BTreeSet, HashMap, HashSet},
    path::{Path, PathBuf},
    sync::{Arc, LazyLock, Mutex, MutexGuard, OnceLock, PoisonError, RwLock},
};

/// For slides, so a schedule looks the same on every computer. Liberation
/// Sans has the measurements of Arial, and Inter every weight.
pub static SLIDE_FONTS: [&[u8]; 6] = [
    include_bytes!("../assets/fonts/LiberationSans-Regular.ttf"),
    include_bytes!("../assets/fonts/LiberationSans-Bold.ttf"),
    include_bytes!("../assets/fonts/LiberationSans-Italic.ttf"),
    include_bytes!("../assets/fonts/LiberationSans-BoldItalic.ttf"),
    include_bytes!("../assets/fonts/Inter.ttf"),
    include_bytes!("../assets/fonts/Inter-Italic.ttf"),
];

pub const WEIGHTS: [(u16, &str); 9] = [
    (100, "Thin"),
    (200, "Extra light"),
    (300, "Light"),
    (REGULAR, "Regular"),
    (500, "Medium"),
    (600, "Semibold"),
    (BOLD, "Bold"),
    (800, "Extra bold"),
    (900, "Black"),
];

/// What a weight is called. Some fonts have weights in between.
pub fn weight_name(weight: u16) -> SharedString {
    let near = WEIGHTS.iter().min_by_key(|(step, _)| step.abs_diff(weight));
    match near {
        Some((step, name)) if *step == weight => (*name).into(),
        Some((_, name)) => format!("{name} ({weight})").into(),
        None => weight.to_string().into(),
    }
}

/// The one of these weights that is drawn for another one.
pub fn nearest(weights: &[u16], weight: u16) -> u16 {
    weights.iter().copied().min_by_key(|it| it.abs_diff(weight)).unwrap_or(weight)
}

/// A font as words on a slide use it.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Used {
    pub family: String,
    pub weight: u16,
    pub italic: bool,
}

/// The files a schedule needs to look the same on another computer.
#[derive(Debug, Default)]
pub struct Files {
    pub paths: Vec<PathBuf>,
    /// Fonts that cannot be sent along, each with the reason.
    pub left_out: Vec<String>,
}

/// Larger fonts stay where they are.
pub const MOST_BYTES: u64 = 48 << 20;

struct Fonts {
    database: Database,
    /// By family.
    weights: HashMap<SharedString, Arc<[u16]>>,
}

/// Where fonts are kept that came with a schedule. They are for OpenShow
/// alone; nothing is installed.
static FOLDER: OnceLock<PathBuf> = OnceLock::new();

/// Finding all fonts takes a moment, so [`load`] does it beforehand.
static FONTS: LazyLock<Mutex<Fonts>> = LazyLock::new(|| {
    let mut database = Database::new();
    SLIDE_FONTS.iter().for_each(|font| {
        database.load_font_source(Source::Binary(Arc::new(*font)));
    });
    database.load_system_fonts();
    if let Some(folder) = FOLDER.get() {
        database.load_fonts_dir(folder);
    }
    Mutex::new(Fonts { database, weights: HashMap::new() })
});

/// What [`prepare`] has seen to: family, weight, and whether it is italic.
static READY: LazyLock<RwLock<HashSet<(SharedString, u16, bool)>>> = LazyLock::new(RwLock::default);

fn lock() -> MutexGuard<'static, Fonts> {
    FONTS.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Makes the fonts available that came with schedules, and looks for all
/// others in the background.
pub fn load(folder: Option<PathBuf>, system: &TextSystem) {
    if let Some(folder) = folder {
        let entries = |folder: &Path| std::fs::read_dir(folder).into_iter().flatten().flatten();
        let files = entries(&folder).flat_map(|entry| entries(&entry.path()));
        let fonts = files.map(|file| file.path()).filter(|path| is_font_file(path));
        show(fonts, system);
        let _ = FOLDER.set(folder);
    }
    std::thread::spawn(|| drop(lock()));
}

/// Gives font files to the system that draws the words.
fn show(files: impl Iterator<Item = PathBuf>, system: &TextSystem) {
    let fonts: Vec<_> = files.filter_map(|file| std::fs::read(file).ok()).map(Cow::Owned).collect();
    if !fonts.is_empty()
        && let Err(error) = system.add_fonts(fonts)
    {
        eprintln!("fonts from schedules are not available: {error:#}");
    }
}

/// Makes fonts available that a schedule brought.
pub fn add(files: &[PathBuf], system: &TextSystem) {
    if files.is_empty() {
        return;
    }
    show(files.iter().cloned(), system);
    let mut fonts = lock();
    for file in files {
        if let Err(error) = fonts.database.load_font_file(file) {
            eprintln!("{} is not available: {error}", file.display());
        }
    }
    fonts.weights.clear();
    // Some may have been looked for already, but not found.
    READY.write().unwrap_or_else(PoisonError::into_inner).clear();
}

pub fn is_font_file(path: &Path) -> bool {
    let ending = path.extension().map(|ending| ending.to_ascii_lowercase());
    ending.is_some_and(|ending| ["ttf", "otf", "ttc", "otc"].iter().any(|it| ending == *it))
}

/// The files of these fonts, as far as they may be passed on.
pub fn files_of(used: &BTreeSet<Used>) -> Files {
    lock().files_of(used)
}

/// Fonts that are not on this computer, so others are drawn instead.
pub fn unknown(used: &BTreeSet<Used>) -> Vec<String> {
    let fonts = lock();
    let families: BTreeSet<&String> = used.iter().map(|used| &used.family).collect();
    let known = |family: &str| fonts.faces(family).next().is_some();
    families.into_iter().filter(|family| !known(family)).cloned().collect()
}

/// Whether a font file has a family in it.
pub fn has_family(file: &Path, family: &str) -> bool {
    let mut database = Database::new();
    let _ = database.load_font_file(file);
    database.faces().any(|face| face.families.iter().any(|it| it.0 == family))
}

/// Whether everything in a font file is on this computer already.
pub fn is_known(data: Vec<u8>) -> bool {
    let mut other = Fonts { database: Database::new(), weights: HashMap::new() };
    other.database.load_font_data(data);
    let fonts = lock();
    other.database.faces().all(|face| {
        let family = face.families.first().map_or("", |family| family.0.as_str());
        let mut same = fonts.faces(family).filter(|own| own.style == face.style);
        let range = other.range(face);
        same.any(|own| match (range, fonts.range(own)) {
            (None, None) => own.weight == face.weight,
            (range, own) => range == own,
        })
    })
}

/// Whether a file from elsewhere really is a font that can be drawn.
pub fn is_sound(data: &[u8]) -> bool {
    let count = match data.get(..4) {
        Some([0, 1, 0, 0] | b"OTTO" | b"true") => 1,
        // Collections say how many fonts there are.
        Some(b"ttcf") => match data.get(8..12) {
            Some(count) => u32::from_be_bytes([count[0], count[1], count[2], count[3]]),
            None => 0,
        },
        _ => 0,
    };
    (1..=64).contains(&count) && (0..count).all(|index| instance::is_sound(data, index))
}

/// Makes this computer one without a font.
#[cfg(test)]
pub fn forget(family: &str) {
    let mut fonts = lock();
    let ids: Vec<_> = fonts.faces(family).map(|face| face.id).collect();
    ids.into_iter().for_each(|id| fonts.database.remove_face(id));
}

/// The weights a font has, light ones first.
pub fn weights_of(family: &SharedString) -> Arc<[u16]> {
    let mut fonts = lock();
    if let Some(weights) = fonts.weights.get(family) {
        return weights.clone();
    }
    let weights: Arc<[u16]> = fonts.weights_of(family).into();
    fonts.weights.insert(family.clone(), weights.clone());
    weights
}

/// Must run before a font is used, so it can be drawn in its weight.
pub fn prepare(font: &Font, system: &TextSystem) {
    // Windows draws every weight of a variable font by itself.
    if cfg!(windows) {
        return;
    }
    let (weight, italic) = (font.weight.0 as u16, font.style != FontStyle::Normal);
    let key = (font.family.clone(), weight, italic);
    if READY.read().unwrap_or_else(PoisonError::into_inner).contains(&key) {
        return;
    }
    READY.write().unwrap_or_else(PoisonError::into_inner).insert(key);
    let made = lock().instance(&font.family, weight, italic);
    if let Some(made) = made
        && let Err(error) = system.add_fonts(vec![Cow::Owned(made)])
    {
        eprintln!("{} is not available in {}: {error:#}", font.family, weight_name(weight));
    }
}

fn is_italic(face: &FaceInfo) -> bool {
    face.style != Style::Normal
}

impl Fonts {
    fn faces(&self, family: &str) -> impl Iterator<Item = &FaceInfo> {
        self.database.faces().filter(move |face| face.families.iter().any(|it| it.0 == family))
    }

    /// The lightest and the heaviest a face can be.
    fn range(&self, face: &FaceInfo) -> Option<(u16, u16)> {
        self.database.with_face_data(face.id, instance::range).flatten()
    }

    fn weights_of(&self, family: &str) -> Vec<u16> {
        let upright = self.faces(family).any(|face| !is_italic(face));
        let mut weights = Vec::new();
        for face in self.faces(family).filter(|face| !upright || !is_italic(face)) {
            match self.range(face) {
                Some((least, most)) => weights.extend(
                    WEIGHTS.iter().map(|step| step.0).filter(|step| (least..=most).contains(step)),
                ),
                None => weights.push(face.weight.0),
            }
        }
        if weights.is_empty() {
            weights = vec![REGULAR, BOLD];
        }
        weights.sort_unstable();
        weights.dedup();
        weights
    }

    /// The face that is drawn for these letters.
    fn face(&self, family: &str, weight: u16, italic: bool) -> Option<&FaceInfo> {
        let slanted = self.faces(family).any(|face| is_italic(face) == italic);
        let faces = self.faces(family).filter(|face| !slanted || is_italic(face) == italic);
        faces.min_by_key(|face| {
            // Only Windows looks at the width.
            let narrow = cfg!(windows) && face.stretch != Stretch::Normal;
            let (nearest, variable) = match self.range(face) {
                Some((least, most)) => (weight.clamp(least, most), true),
                None => (face.weight.0, false),
            };
            (nearest.abs_diff(weight), narrow, variable)
        })
    }

    /// A font for a weight that only a variable font has.
    fn instance(&self, family: &str, weight: u16, italic: bool) -> Option<Vec<u8>> {
        let face = self.face(family, weight, italic)?;
        self.database
            .with_face_data(face.id, |data, index| instance::instance(data, index, weight))
            .flatten()
    }

    fn files_of(&self, used: &BTreeSet<Used>) -> Files {
        let mut files = Files::default();
        for Used { family, weight, italic } in used {
            let reason = match self.face(family, *weight, *italic) {
                None => "not on this computer",
                Some(face) => match &face.source {
                    // Every OpenShow brings these.
                    Source::Binary(_) => continue,
                    Source::File(path) | Source::SharedFile(path, _) => {
                        let may = self.database.with_face_data(face.id, instance::may_be_sent);
                        let size = std::fs::metadata(path).map_or(u64::MAX, |file| file.len());
                        if may != Some(true) {
                            "its licence forbids it"
                        } else if size > MOST_BYTES {
                            "the font is too large"
                        } else {
                            if !files.paths.contains(path) {
                                files.paths.push(path.clone());
                            }
                            continue;
                        }
                    }
                },
            };
            let name = format!("{family} ({reason})");
            if !files.left_out.contains(&name) {
                files.left_out.push(name);
            }
        }
        files
    }
}

#[cfg(test)]
mod tests {
    use super::{
        Database, Fonts, HashMap, SLIDE_FONTS, Used, WEIGHTS, instance, nearest, weight_name,
    };
    use gpui_kit::{FontWeight, font, platform, px};
    use skrifa::{FontRef, MetadataProvider, instance::Size, raw::TableProvider};
    use std::sync::Arc;

    /// Made for these tests: from 300 to 900 its letters get 300 units wider.
    static VARIABLE: &[u8] = include_bytes!("../tests/fixtures/variable.ttf");

    fn fonts() -> Fonts {
        let mut database = Database::new();
        for font in SLIDE_FONTS.iter().chain([&VARIABLE]) {
            database.load_font_source(fontdb::Source::Binary(Arc::new(*font)));
        }
        Fonts { database, weights: HashMap::new() }
    }

    #[test]
    fn a_font_offers_only_the_weights_it_has() {
        let fonts = fonts();
        assert_eq!(fonts.weights_of("Liberation Sans"), [400, 700]);
        assert_eq!(fonts.weights_of("OpenShow Test"), [300, 400, 500, 600, 700, 800, 900]);
        assert_eq!(fonts.weights_of("Inter"), WEIGHTS.map(|(weight, _)| weight));
        assert_eq!(fonts.weights_of("Not here"), [400, 700]);
        assert_eq!([100, 500, 900].map(|weight| nearest(&[400, 700], weight)), [400, 400, 700]);
        assert_eq!(weight_name(800), "Extra bold");
        assert_eq!(weight_name(350), "Light (350)");
    }

    #[test]
    fn a_variable_font_becomes_an_ordinary_one() {
        for (weight, width) in [(300, 200.0), (600, 350.0), (900, 500.0)] {
            let made = instance::instance(VARIABLE, 0, weight).unwrap();
            let font = FontRef::new(&made).unwrap();
            assert!(font.axes().is_empty());
            assert_eq!(font.os2().unwrap().us_weight_class(), weight);
            let metrics = font.glyph_metrics(Size::unscaled(), skrifa::instance::LocationRef::default());
            for letter in ['m', 'o'] {
                let glyph = font.charmap().map(letter).unwrap();
                assert_eq!(metrics.advance_width(glyph), Some(width), "{letter} at {weight}");
                let bounds = metrics.bounds(glyph).unwrap();
                assert_eq!((bounds.x_min, bounds.x_max), (50.0, width - 50.0));
            }
        }
        assert!(instance::instance(SLIDE_FONTS[0], 0, 600).is_none());
    }

    #[test]
    fn fonts_that_forbid_it_are_not_sent() {
        let with_terms = |terms: u16| {
            let mut font = VARIABLE.to_vec();
            let table = FontRef::new(VARIABLE).unwrap().table_data(skrifa::Tag::new(b"OS/2")).unwrap();
            let start = table.as_bytes().as_ptr() as usize - VARIABLE.as_ptr() as usize;
            font[start + 8..start + 10].copy_from_slice(&terms.to_be_bytes());
            font
        };
        // Installable; editable; editable or preview, where the milder counts.
        for terms in [0x0, 0x8, 0xc, 0x108] {
            assert!(instance::may_be_sent(&with_terms(terms), 0), "{terms:x}");
        }
        // Restricted; preview and print only; only its bitmaps.
        for terms in [0x2, 0x4, 0x200, 0x208] {
            assert!(!instance::may_be_sent(&with_terms(terms), 0), "{terms:x}");
        }
        let file = std::env::temp_dir().join(format!("openshow-terms-{}.ttf", std::process::id()));
        std::fs::write(&file, with_terms(2)).unwrap();
        let mut fonts = Fonts { database: Database::new(), weights: HashMap::new() };
        fonts.database.load_font_file(&file).unwrap();
        let used = Used { family: "OpenShow Test".into(), weight: 400, italic: false };
        let files = fonts.files_of(&[used].into());
        std::fs::remove_file(&file).unwrap();
        assert!(files.paths.is_empty());
        assert_eq!(files.left_out, ["OpenShow Test (its licence forbids it)"]);
    }

    #[test]
    fn only_weights_without_a_font_of_their_own_are_made() {
        let fonts = fonts();
        assert!(fonts.instance("OpenShow Test", 800, false).is_some());
        assert!(fonts.instance("OpenShow Test", 800, true).is_some());
        assert!(fonts.instance("Liberation Sans", 700, false).is_none());
        assert!(fonts.instance("Liberation Sans", 800, false).is_none());
        assert!(fonts.instance("Not here", 700, false).is_none());
    }

    #[test]
    #[cfg(not(windows))]
    fn heavier_letters_are_drawn_heavier() {
        let app = platform::headless();
        let system = app.text_system();
        system.add_fonts(vec![VARIABLE.into()]).unwrap();
        let width = |weight: u16| {
            let mut font = font("OpenShow Test");
            font.weight = FontWeight(weight.into());
            let id = system.resolve_font(&font);
            f32::from(system.advance(id, px(100.0), 'm').unwrap().width)
        };
        assert_eq!(width(900), 20.0, "GPUI draws other weights by itself now");
        for weight in [600, 900] {
            let made = fonts().instance("OpenShow Test", weight, false).unwrap();
            system.add_fonts(vec![made.into()]).unwrap();
        }
        assert_eq!([300, 600, 900].map(width), [20.0, 35.0, 50.0]);
    }
}
