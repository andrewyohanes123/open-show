//! Builds `assets/preset.db` from public-domain sources.
//!
//! usage: seed <kjv_usfx.xml> <openhymnal directory> <output.db>

use anyhow::{Context as _, Result, ensure};
use openshow::{
    db::{Database, bibles::Bible, songs::Song},
    import::{abc, usfx},
};
use std::path::{Path, PathBuf};

/// Verses in the 66-book KJV.
const KJV_VERSES: usize = 31_102;

fn main() -> Result<()> {
    let args: Vec<PathBuf> = std::env::args_os().skip(1).map(PathBuf::from).collect();
    let [kjv, hymnal, output] = args.as_slice() else {
        anyhow::bail!("usage: seed <kjv_usfx.xml> <openhymnal directory> <output.db>");
    };
    if output.exists() {
        std::fs::remove_file(output)?;
    }
    let mut db = Database::open(output)?;

    let verses = usfx::parse(&std::fs::read_to_string(kjv).context("cannot read the KJV")?)?;
    ensure!(verses.len() == KJV_VERSES, "expected {KJV_VERSES} KJV verses, got {}", verses.len());
    db.save_bible(
        &Bible {
            abbreviation: "KJV".into(),
            name: "King James Version".into(),
            language: "eng".into(),
            license: "Public domain".into(),
            attribution: "Text from eBible.org".into(),
            ..Bible::default()
        },
        &verses,
    )?;

    let mut files = Vec::new();
    collect_abc(&hymnal.join("Complete"), &mut files)?;
    files.sort();
    let (mut added, mut skipped) = (0, Vec::new());
    let mut titles = std::collections::HashSet::new();
    for file in &files {
        let source = decode(&std::fs::read(file)?);
        let name = file.file_stem().unwrap_or_default().to_string_lossy().into_owned();
        if !abc::is_public_domain(&source) {
            skipped.push(name);
            continue;
        }
        // The same words set to another tune would only be a duplicate here.
        if let Some(song) = abc::parse(&source).filter(|song| titles.insert(song.title.clone())) {
            db.save_song(&Song::from(song))?;
            added += 1;
        }
    }
    ensure!(added > 0, "no hymns found under {}", hymnal.display());
    db.conn.execute_batch("INSERT INTO verse_fts(verse_fts) VALUES ('optimize'); VACUUM;")?;

    println!("{} verses, {added} hymns from {} files", verses.len(), files.len());
    println!("{} files skipped as not public domain: {}", skipped.len(), skipped.join(", "));
    Ok(())
}

fn collect_abc(dir: &Path, files: &mut Vec<PathBuf>) -> Result<()> {
    for entry in std::fs::read_dir(dir).with_context(|| format!("cannot read {}", dir.display()))? {
        let path = entry?.path();
        if path.is_dir() {
            collect_abc(&path, files)?;
        } else if path.extension().is_some_and(|ext| ext == "abc") {
            files.push(path);
        }
    }
    Ok(())
}

/// The hymnal mixes UTF-8 and Latin-1 files.
fn decode(bytes: &[u8]) -> String {
    match std::str::from_utf8(bytes) {
        Ok(text) => text.to_owned(),
        Err(_) => bytes.iter().map(|&byte| char::from(byte)).collect(),
    }
}
