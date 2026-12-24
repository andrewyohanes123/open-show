//! Readers for song and Bible files.

pub mod abc;
pub mod bible_file;
pub mod catalog;
pub mod easyworship;
pub mod rtf;
pub mod song_file;
pub mod usfx;

/// A song read from a file, before it is stored.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ImportedSong {
    pub title: String,
    pub author: String,
    pub copyright: String,
    pub ccli: String,
    pub songbook: String,
    pub number: String,
    pub source: String,
    /// Section label ("Verse 1") and its lines.
    pub sections: Vec<(String, String)>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ImportedVerse {
    /// 1-based position in the 66-book canon.
    pub book: u8,
    pub chapter: u16,
    pub verse: u16,
    pub text: String,
}
