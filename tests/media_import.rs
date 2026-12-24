//! End-to-end media import. Needs GStreamer, ffmpeg and LibreOffice, so it
//! only runs on request:
//! `OPENSHOW_DATA_DIR=<empty dir> cargo test --test media_import -- --ignored`

use openshow::{
    app::{Item, Kind},
    db::{Database, data_dir},
    media::{self, MediaKind},
};
use std::{path::Path, process::Command};

fn run(command: &mut Command) {
    let output = command.output().unwrap();
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
}

#[test]
#[ignore = "needs external media tools"]
fn imports_video_and_slides() {
    assert!(std::env::var_os("OPENSHOW_DATA_DIR").is_some(), "set OPENSHOW_DATA_DIR first");
    let dir = data_dir().unwrap().join("samples");
    std::fs::create_dir_all(&dir).unwrap();

    let clip = dir.join("Colour test.mp4");
    run(Command::new("ffmpeg")
        .args(["-y", "-f", "lavfi", "-i", "testsrc2=size=1278x720:rate=30:duration=6"])
        // Silent sound track, so playing the sample makes no noise.
        .args(["-f", "lavfi", "-i", "anullsrc", "-shortest"])
        .args(["-pix_fmt", "yuv420p", "-c:a", "aac"])
        .arg(&clip));
    let video = media::import(&clip).unwrap();
    assert_eq!(video.kind, MediaKind::Video);
    let poster = image::open(video.poster.as_ref().unwrap()).unwrap();
    // An odd width makes decoders pad rows, which must not skew the picture.
    assert_eq!((poster.width(), poster.height()), (1278, 720));

    let source = dir.join("Deck.fodp");
    std::fs::write(&source, deck(&["Announcements", "Second slide"])).unwrap();
    run(Command::new("soffice")
        .arg(format!("-env:UserInstallation=file://{}", dir.join("profile").display()))
        .args(["--headless", "--convert-to", "pptx", "--outdir"])
        .arg(&dir)
        .arg(&source));
    let slides = media::import_presentation(&dir.join("Deck.pptx")).unwrap();
    assert_eq!(slides.len(), 2);

    assert!(media::import(Path::new("/nonexistent.mp4")).is_err());
    assert!(media::import_presentation(&dir.join("Deck.missing")).is_err());

    let db = Database::open_user_library(include_bytes!("../assets/preset.db")).unwrap();
    db.add_media("Colour test", &video).unwrap();
    let deck = Item::from_media("Deck".into(), Kind::Presentation, slides);
    db.save_presentation(None, &deck).unwrap();
}

fn deck(titles: &[&str]) -> String {
    let pages: String = titles
        .iter()
        .map(|title| {
            format!(
                r#"<draw:page draw:name="{title}"><draw:frame svg:x="2cm" svg:y="6cm" svg:width="22cm" svg:height="4cm"><draw:text-box><text:p>{title}</text:p></draw:text-box></draw:frame></draw:page>"#
            )
        })
        .collect();
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?><office:document xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:draw="urn:oasis:names:tc:opendocument:xmlns:drawing:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0" xmlns:svg="urn:oasis:names:tc:opendocument:xmlns:svg-compatible:1.0" office:version="1.3" office:mimetype="application/vnd.oasis.opendocument.presentation"><office:body><office:presentation>{pages}</office:presentation></office:body></office:document>"#
    )
}
