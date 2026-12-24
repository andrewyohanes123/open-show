//! Reads a real EasyWorship profile, which cannot be part of the repository:
//!
//! EASYWORSHIP=<profile, schedule or folder> cargo test --test easyworship -- --ignored --nocapture

use openshow::{db::songs::Song, import::easyworship};
use std::path::PathBuf;

#[test]
#[ignore = "needs a real profile in EASYWORSHIP"]
fn reads_a_real_profile_and_writes_it_again() {
    let path = PathBuf::from(std::env::var_os("EASYWORSHIP").expect("EASYWORSHIP is not set"));
    let profile = easyworship::open(&path).unwrap();
    let slides: usize = profile.songs.iter().map(|song| song.sections.len()).sum();
    println!("{} songs, {slides} slides, {} files", profile.songs.len(), profile.files.len());
    println!("problems: {:?}", profile.problems);
    let mut labels = std::collections::BTreeMap::<&str, usize>::new();
    for (label, _) in profile.songs.iter().flat_map(|song| &song.sections) {
        *labels.entry(label).or_default() += 1;
    }
    println!("{labels:?}");
    let markup = |text: &str| text.contains(['\\', '{', '}', '\0', '\u{fffd}']);
    for song in &profile.songs {
        assert!(!markup(&song.title), "{}", song.title);
        assert!(!song.sections.iter().any(|(_, text)| markup(text)), "{}", song.title);
    }
    if profile.songs.is_empty() {
        return;
    }
    let songs: Vec<Song> = profile.songs.iter().cloned().map(Song::from).collect();
    let copy = std::env::temp_dir().join(format!("openshow-{}.ewprofile", std::process::id()));
    easyworship::export(&copy, "Copy", &songs).unwrap();
    let again = easyworship::open(&copy);
    std::fs::remove_file(&copy).unwrap();
    let again = again.unwrap();
    assert_eq!(profile.songs.len(), again.songs.len());
    for (one, two) in profile.songs.iter().zip(&again.songs) {
        assert_eq!((&one.title, &one.sections), (&two.title, &two.sections));
    }
}
