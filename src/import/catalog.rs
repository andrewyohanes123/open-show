//! Bibles the app can offer: openly licensed ones to download, and slots for
//! translations whose publisher has to grant permission first.

use super::{ImportedVerse, bible_file};
use crate::db::bibles::Bible;
use anyhow::{Context as _, Result};

const MAX_DOWNLOAD: u64 = 50 * 1024 * 1024;

pub enum Source {
    /// Free to redistribute under `license`.
    Download(&'static str),
    /// Only from a file the church is licensed to use.
    LicensedFile,
}

pub struct Offer {
    pub abbreviation: &'static str,
    pub name: &'static str,
    pub language: &'static str,
    pub license: &'static str,
    pub attribution: &'static str,
    pub source: Source,
}

pub const OFFERS: [Offer; 4] = [
    Offer {
        abbreviation: "AYT",
        name: "Alkitab Yang Terbuka",
        language: "ind",
        license: "CC BY-NC (non-commercial use only)",
        attribution: "© 2011-2024 YLSA-AYT, via eBible.org",
        source: Source::Download("https://ebible.org/Scriptures/indayt_usfx.zip"),
    },
    Offer {
        abbreviation: "TSI",
        name: "Terjemahan Sederhana Indonesia (Old Testament incomplete)",
        language: "ind",
        license: "CC BY-SA",
        attribution: "© 2021 Albata and Pioneer Bible Translators, via eBible.org",
        source: Source::Download("https://ebible.org/Scriptures/ind_usfx.zip"),
    },
    Offer {
        abbreviation: "TB",
        name: "Terjemahan Baru",
        language: "ind",
        license: "Needs permission from LAI (info@alkitab.or.id)",
        attribution: "© Lembaga Alkitab Indonesia, 1974",
        source: Source::LicensedFile,
    },
    Offer {
        abbreviation: "TB2",
        name: "Terjemahan Baru Edisi Kedua",
        language: "ind",
        license: "Needs permission from LAI (info@alkitab.or.id)",
        attribution: "© Lembaga Alkitab Indonesia, 2023",
        source: Source::LicensedFile,
    },
];

impl Offer {
    pub fn bible(&self) -> Bible {
        Bible {
            abbreviation: self.abbreviation.into(),
            name: self.name.into(),
            language: self.language.into(),
            license: match self.source {
                Source::Download(_) => self.license.into(),
                Source::LicensedFile => "Imported from the church's own licensed file".into(),
            },
            attribution: self.attribution.into(),
            ..Bible::default()
        }
    }
}

/// Blocks on the network; run it off the main thread.
pub fn download(url: &str) -> Result<Vec<ImportedVerse>> {
    let mut response = ureq::get(url).call().context("the download failed")?;
    let bytes = response
        .body_mut()
        .with_config()
        .limit(MAX_DOWNLOAD)
        .read_to_vec()
        .context("the download was interrupted")?;
    bible_file::parse(&bytes)
}
