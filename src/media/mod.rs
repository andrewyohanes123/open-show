//! Pictures, video, sound and imported PowerPoint files.

pub mod adjust;
pub mod look;
mod pdf;
pub mod player;
pub mod proxy;
pub mod tone;

use crate::db::data_dir;
use adjust::Adjust;
use anyhow::{Context as _, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use std::{
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::{Duration, Instant},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MediaKind {
    Image,
    Video,
    Audio,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Media {
    pub path: PathBuf,
    pub kind: MediaKind,
    #[serde(default)]
    pub trim_start_ms: u64,
    #[serde(default)]
    pub trim_end_ms: Option<u64>,
    /// A frame saved when the video was imported.
    #[serde(default)]
    pub poster: Option<PathBuf>,
    #[serde(default, skip_serializing_if = "Adjust::is_plain")]
    pub adjust: Adjust,
}

impl Media {
    pub fn new(path: PathBuf, kind: MediaKind) -> Self {
        let adjust = Adjust::default();
        Self { path, kind, trim_start_ms: 0, trim_end_ms: None, poster: None, adjust }
    }

    /// Whether it plays in the same way, however it is adjusted.
    pub fn plays_like(&self, other: &Self) -> bool {
        self.path == other.path
            && self.kind == other.kind
            && (self.trim_start_ms, self.trim_end_ms) == (other.trim_start_ms, other.trim_end_ms)
    }

    /// The picture that stands for this media when it is not playing.
    pub fn still(&self) -> Option<PathBuf> {
        match self.kind {
            MediaKind::Image => Some(self.path.clone()),
            MediaKind::Video => self.poster.clone(),
            MediaKind::Audio => None,
        }
    }
}

pub fn classify(path: &Path) -> Option<MediaKind> {
    let extension = path.extension()?.to_str()?.to_lowercase();
    match extension.as_str() {
        "png" | "jpg" | "jpeg" | "webp" | "gif" | "bmp" => Some(MediaKind::Image),
        "mp4" | "mov" | "mkv" | "webm" | "avi" | "m4v" | "mpg" | "mpeg" | "wmv" => {
            Some(MediaKind::Video)
        }
        "mp3" | "wav" | "ogg" | "flac" | "m4a" | "opus" | "aac" => Some(MediaKind::Audio),
        _ => None,
    }
}

/// Prepares a file for the library. Slow for video; run off the main thread.
pub fn import(path: &Path) -> Result<Media> {
    let kind = classify(path)
        .with_context(|| format!("{} is not a supported media file", path.display()))?;
    let mut media = Media::new(path.canonicalize()?, kind);
    if kind == MediaKind::Video {
        let dir = data_dir()?.join("posters");
        std::fs::create_dir_all(&dir)?;
        let poster = dir.join(format!("{}.png", unique_name(path)));
        player::save_poster(&media.path, &poster)?;
        media.poster = Some(poster);
    }
    Ok(media)
}

fn unique_name(path: &Path) -> String {
    let stem: String = path
        .file_stem()
        .unwrap_or_default()
        .to_string_lossy()
        .chars()
        .map(|c| if c.is_alphanumeric() { c } else { '-' })
        .collect();
    let time = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_millis());
    format!("{stem}-{time}")
}

fn run(command: &mut Command, purpose: &str) -> Result<()> {
    let name = command.get_program().to_string_lossy().into_owned();
    let output = command
        .output()
        .with_context(|| format!("{purpose} needs {name}, which is not installed"))?;
    if !output.status.success() {
        bail!("{name} failed: {}", String::from_utf8_lossy(&output.stderr).trim());
    }
    Ok(())
}

/// Renders each slide of a PowerPoint, OpenDocument or PDF file to a picture.
pub fn import_presentation(path: &Path) -> Result<Vec<Media>> {
    let dir = data_dir()?.join("presentations").join(unique_name(path));
    std::fs::create_dir_all(&dir)?;
    let result = render_presentation(path, &dir);
    if result.is_err() {
        // The folder was created just above, so nothing else can be in it.
        let _ = std::fs::remove_dir_all(&dir);
    }
    result
}

fn render_presentation(path: &Path, dir: &Path) -> Result<Vec<Media>> {
    let pictures = if path.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("pdf")) {
        pdf::pages(path, dir)?
    } else {
        let converted = convert_to_pdf(path, dir)?;
        let pictures = pdf::pages(&converted, dir)?;
        let _ = std::fs::remove_file(&converted);
        pictures
    };
    Ok(pictures.into_iter().map(|path| Media::new(path, MediaKind::Image)).collect())
}

fn convert_to_pdf(path: &Path, dir: &Path) -> Result<PathBuf> {
    ensure!(path.is_file(), "{} does not exist", path.display());
    let pdf = dir.join(path.file_stem().unwrap_or_default()).with_extension("pdf");
    let Some(office) = program(&["soffice", "libreoffice"], &[r"LibreOffice\program\soffice.exe"])
    else {
        if cfg!(windows) {
            return convert_with_powerpoint(path, pdf);
        }
        bail!("importing presentations needs LibreOffice, which is not installed");
    };
    // A private profile keeps this working while LibreOffice is open.
    let profile = dir.join("profile");
    let address = profile.to_string_lossy().replace('\\', "/").replace(' ', "%20");
    let address = format!("file:///{}", address.trim_start_matches('/'));
    let converted = run(
        Command::new(office)
            .arg(format!("-env:UserInstallation={address}"))
            .args(["--headless", "--convert-to", "pdf", "--outdir"])
            .arg(dir)
            .arg(path),
        "Importing presentations",
    );
    let _ = std::fs::remove_dir_all(profile);
    converted?;
    ensure!(pdf.exists(), "LibreOffice could not read this presentation");
    Ok(pdf)
}

/// PowerPoint itself does the work if it is there and LibreOffice is not.
fn convert_with_powerpoint(path: &Path, pdf: PathBuf) -> Result<PathBuf> {
    // The names travel as variables, so nothing in them can act as a command.
    let script = "$ErrorActionPreference='Stop'; \
        $app = New-Object -ComObject PowerPoint.Application; \
        $deck = $app.Presentations.Open($env:OPENSHOW_FROM, -1, 0, 0); \
        $deck.SaveAs($env:OPENSHOW_TO, 32); $deck.Close(); \
        if ($app.Presentations.Count -eq 0) { $app.Quit() }";
    run(
        Command::new("powershell")
            .args(["-NoProfile", "-NonInteractive", "-Command", script])
            .env("OPENSHOW_FROM", std::path::absolute(path)?)
            .env("OPENSHOW_TO", std::path::absolute(&pdf)?),
        "Importing presentations",
    )
    .context("importing presentations needs LibreOffice or Microsoft PowerPoint")?;
    ensure!(pdf.exists(), "PowerPoint could not read this presentation");
    Ok(pdf)
}

/// Finds an installed program, first by name and then, on Windows, in the
/// folders programs are installed to.
fn program(names: &[&str], windows: &[&str]) -> Option<PathBuf> {
    let suffix = std::env::consts::EXE_SUFFIX;
    let path = std::env::var_os("PATH").unwrap_or_default();
    let on_path = names.iter().flat_map(|name| {
        let file = format!("{name}{suffix}");
        std::env::split_paths(&path).map(move |dir| dir.join(&file)).collect::<Vec<_>>()
    });
    let folders = ["ProgramFiles", "ProgramFiles(x86)", "LOCALAPPDATA"]
        .into_iter()
        .filter(|_| cfg!(windows))
        .filter_map(std::env::var_os)
        .map(PathBuf::from);
    let installed: Vec<PathBuf> =
        folders.flat_map(|dir| windows.iter().map(move |file| dir.join(file))).collect();
    on_path.chain(installed).find(|file| file.is_file())
}

const PAGE_LIMIT: Duration = Duration::from_secs(60);

/// Runs a command that might never finish by itself, such as a browser
/// waiting for a page.
fn run_within(limit: Duration, command: &mut Command) -> Result<()> {
    let name = command.get_program().to_string_lossy().into_owned();
    let mut child = command
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .with_context(|| format!("cannot start {name}"))?;
    let start = Instant::now();
    loop {
        if let Some(status) = child.try_wait()? {
            ensure!(status.success(), "{name} stopped with an error");
            return Ok(());
        }
        if start.elapsed() > limit {
            let _ = child.kill();
            let _ = child.wait();
            bail!("{name} did not finish within {} seconds", limit.as_secs());
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

const BROWSERS: [&str; 6] = [
    "chromium",
    "google-chrome-stable",
    "google-chrome",
    "brave",
    "microsoft-edge-stable",
    "vivaldi-stable",
];

const WINDOWS_BROWSERS: [&str; 3] = [
    r"Microsoft\Edge\Application\msedge.exe",
    r"Google\Chrome\Application\chrome.exe",
    r"BraveSoftware\Brave-Browser\Application\brave.exe",
];

/// Accepts only web addresses, so nothing typed here can reach local files or
/// be read as a browser option.
fn web_address(text: &str) -> Result<String> {
    let text = text.trim();
    let address = if text.contains("://") { text.to_owned() } else { format!("https://{text}") };
    let host = address.strip_prefix("https://").or_else(|| address.strip_prefix("http://"));
    let valid = host.is_some_and(|host| !host.is_empty() && !host.contains(char::is_whitespace));
    ensure!(valid, "{text} is not a web address");
    Ok(address)
}

/// Takes a picture of a web page with an installed browser and an empty,
/// temporary profile.
pub fn capture_page(address: &str) -> Result<Media> {
    let address = web_address(address)?;
    let browser = program(&BROWSERS, &WINDOWS_BROWSERS)
        .context("capturing a web page needs Chromium or another Chrome-based browser")?;
    let dir = data_dir()?.join("pages");
    std::fs::create_dir_all(&dir)?;
    let name = unique_name(Path::new("page"));
    let (picture, profile) = (dir.join(format!("{name}.png")), dir.join(format!("{name}-profile")));
    let result = run_within(
        PAGE_LIMIT,
        Command::new(browser)
            .arg("--headless=new")
            .arg(format!("--user-data-dir={}", profile.display()))
            .arg(format!("--screenshot={}", picture.display()))
            // 1920 × 1080 pixels, with text large enough for a room.
            .args(["--window-size=1280,720", "--force-device-scale-factor=1.5"])
            .args(["--hide-scrollbars", "--mute-audio"])
            // Lets scripts and images settle before the picture is taken. The
            // browser's own --timeout is no use: it delivers blank pictures.
            .args(["--virtual-time-budget=8000", "--no-first-run"])
            .arg(&address),
    );
    let _ = std::fs::remove_dir_all(&profile);
    result?;
    ensure!(picture.exists(), "the browser did not deliver a picture of {address}");
    Ok(Media::new(picture, MediaKind::Image))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stuck_programs_are_stopped() {
        let quick = Duration::from_millis(200);
        assert!(run_within(quick, &mut Command::new("true")).is_ok());
        assert!(run_within(quick, &mut Command::new("false")).is_err());
        let error = run_within(quick, Command::new("sleep").arg("30")).unwrap_err();
        assert!(error.to_string().contains("did not finish"), "{error}");
    }

    #[test]
    fn only_web_addresses_are_captured() {
        assert_eq!(web_address(" example.org/a ").unwrap(), "https://example.org/a");
        assert_eq!(web_address("http://example.org").unwrap(), "http://example.org");
        for bad in ["", "file:///etc/passwd", "https://", "two words", "javascript://x y"] {
            assert!(web_address(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn files_are_classified_by_extension() {
        assert_eq!(classify(Path::new("a/B.JPG")), Some(MediaKind::Image));
        assert_eq!(classify(Path::new("clip.webm")), Some(MediaKind::Video));
        assert_eq!(classify(Path::new("song.flac")), Some(MediaKind::Audio));
        assert_eq!(classify(Path::new("notes.txt")), None);
        assert_eq!(classify(Path::new("none")), None);
    }
}
