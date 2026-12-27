//! Copies of adjusted pictures and videos that have the adjustment in them
//! already and are no larger than the screen needs. A slow computer plays
//! them with little effort. They are made in the background, one by one;
//! until one is ready the original is adjusted while it is shown.

use super::{Media, MediaKind, adjust::{Adjust, Order}};
use anyhow::{Context as _, Result, bail, ensure};
use gpui_kit::{App, Global, Task};
use gstreamer::{self as gst, prelude::*};
use image::imageops::FilterType;
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, SystemTime},
};

/// Changes whenever copies are made in another way.
const VERSION: u32 = 1;
/// Copies nobody has used for this long are deleted.
const KEPT: Duration = Duration::from_secs(30 * 24 * 60 * 60);
/// Longer videos would take too much time and room.
const LONGEST: gst::ClockTime = gst::ClockTime::from_seconds(20 * 60);
/// Until a screen was used, the most usual size counts.
pub const USUAL: (u32, u32) = (1920, 1080);

/// Something that should have a copy.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Wanted {
    pub path: PathBuf,
    pub video: bool,
    pub adjust: Adjust,
}

impl Wanted {
    pub fn of(media: &Media) -> Option<Self> {
        let video = match media.kind {
            MediaKind::Image => false,
            MediaKind::Video => true,
            MediaKind::Audio => return None,
        };
        let Media { path, adjust, .. } = media.clone();
        (!adjust.is_plain()).then_some(Self { path, video, adjust })
    }

    pub fn picture(path: &Path, adjust: Adjust) -> Option<Self> {
        (!adjust.is_plain()).then(|| Self { path: path.to_owned(), video: false, adjust })
    }
}

/// How the work that is going on can be influenced.
#[derive(Default)]
struct Control {
    /// Waits, as a video on the screens needs the computer.
    hold: AtomicBool,
    cancel: AtomicBool,
}

/// What became of something wanted.
struct Made {
    /// `None` if it could not be made.
    path: Option<PathBuf>,
    /// The screen it was made for.
    screen: (u32, u32),
}

#[derive(Default)]
pub struct Proxies {
    folder: Option<PathBuf>,
    /// Pixels of the screen the audience sees.
    screen: (u32, u32),
    wanted: Vec<Wanted>,
    made: HashMap<Wanted, Made>,
    work: Option<(Wanted, Arc<Control>, Task<()>)>,
    hold: bool,
}

impl Global for Proxies {}

/// Starts with the copies in a folder. Old ones are deleted.
pub fn init(folder: Option<PathBuf>, screen: Option<(u32, u32)>, cx: &mut App) {
    if let Some(folder) = folder.clone() {
        std::thread::spawn(move || clear(&folder, KEPT));
    }
    cx.set_global(Proxies { folder, screen: screen.unwrap_or(USUAL), ..Proxies::default() });
}

/// Deletes copies that were not used for a while, and unfinished ones.
fn clear(folder: &Path, kept: Duration) {
    for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
        let path = entry.path();
        let age = entry.metadata().and_then(|file| file.modified());
        let age = age.ok().and_then(|time| SystemTime::now().duration_since(time).ok());
        let partial = path.extension().is_some_and(|ending| ending == "partial");
        // Another window of OpenShow may be working on one right now.
        let kept = if partial { Duration::from_secs(60 * 60) } else { kept };
        if path.is_file() && age.is_some_and(|age| age > kept) {
            let _ = std::fs::remove_file(path);
        }
    }
}

/// The copy of something, if there is one already.
pub fn find(path: &Path, video: bool, adjust: Adjust, cx: &App) -> Option<PathBuf> {
    if adjust.is_plain() {
        return None;
    }
    let wanted = Wanted { path: path.to_owned(), video, adjust };
    cx.try_global::<Proxies>()?.made.get(&wanted)?.path.clone()
}

/// Goes without a copy that turned out to be damaged.
pub fn reject(path: &Path, adjust: Adjust, cx: &mut App) {
    let proxies = cx.default_global::<Proxies>();
    let wanted = Wanted { path: path.to_owned(), video: true, adjust };
    if let Some(copy) = proxies.made.get_mut(&wanted).and_then(|copy| copy.path.take()) {
        let _ = std::fs::remove_file(copy);
    }
}

/// Whether copies are being made right now.
pub fn is_working(cx: &App) -> bool {
    cx.try_global::<Proxies>().is_some_and(|proxies| proxies.work.is_some() && !proxies.hold)
}

/// Follows the screen. Copies for another size are made anew; until then the
/// ones there are do. Those stay in the folder for when that screen is back.
pub fn set_screen(screen: (u32, u32), cx: &mut App) {
    let proxies = cx.default_global::<Proxies>();
    if proxies.screen == screen || screen.0 == 0 || screen.1 == 0 {
        return;
    }
    proxies.screen = screen;
    cancel(&mut proxies.work);
    next(cx);
}

/// Says what should have a copy, the most urgent first. While `hold` is on,
/// no work is done for it.
pub fn want(wanted: Vec<Wanted>, hold: bool, cx: &mut App) {
    let proxies = cx.default_global::<Proxies>();
    if proxies.wanted == wanted && proxies.hold == hold {
        return;
    }
    (proxies.wanted, proxies.hold) = (wanted, hold);
    match &proxies.work {
        Some((work, control, _)) if proxies.wanted.contains(work) => {
            control.hold.store(hold, Ordering::Relaxed)
        }
        _ => cancel(&mut proxies.work),
    }
    // An adjustment that was changed again leaves a copy nobody needs.
    let wanted = &proxies.wanted;
    let replaced = |own: &Wanted| {
        !wanted.contains(own) && wanted.iter().any(|it| it.path == own.path && it.video == own.video)
    };
    for (_, copy) in proxies.made.extract_if(|own, _| replaced(own)) {
        // One that is playing goes on until it is closed.
        copy.path.map(std::fs::remove_file);
    }
    next(cx);
}

fn cancel(work: &mut Option<(Wanted, Arc<Control>, Task<()>)>) {
    if let Some((_, control, _)) = work.take() {
        control.cancel.store(true, Ordering::Relaxed);
    }
}

/// Starts with the next copy, unless one is being made.
fn next(cx: &mut App) {
    let proxies = cx.default_global::<Proxies>();
    let Some(folder) = proxies.folder.clone().filter(|_| proxies.work.is_none()) else { return };
    let done = |wanted: &Wanted| {
        proxies.made.get(wanted).is_some_and(|copy| copy.screen == proxies.screen)
    };
    let missing = proxies.wanted.iter().find(|wanted| !done(wanted));
    let Some(wanted) = missing.cloned() else { return };
    let (screen, control) = (proxies.screen, Arc::new(Control::default()));
    control.hold.store(proxies.hold, Ordering::Relaxed);
    let (sender, receiver) = async_channel::bounded(1);
    std::thread::spawn({
        let (wanted, control) = (wanted.clone(), control.clone());
        move || {
            let _ = sender.send_blocking(copy_of(&wanted, screen, &folder, &control));
        }
    });
    let task = cx.spawn({
        let wanted = wanted.clone();
        async move |cx| {
            let Ok(copy) = receiver.recv().await else { return };
            cx.update(|cx| {
                if let Err(error) = &copy {
                    eprintln!("{} is adjusted as it plays: {error:#}", wanted.path.display());
                }
                let proxies = cx.default_global::<Proxies>();
                proxies.made.insert(wanted, Made { path: copy.ok(), screen });
                proxies.work = None;
                next(cx);
                cx.refresh_windows();
            });
        }
    });
    cx.default_global::<Proxies>().work = Some((wanted, control, task));
}

/// Finds or makes a copy. Takes about as long as the video itself, or less.
fn copy_of(wanted: &Wanted, screen: (u32, u32), folder: &Path, control: &Control) -> Result<PathBuf> {
    let file = std::fs::metadata(&wanted.path)?;
    let time = file.modified()?.duration_since(SystemTime::UNIX_EPOCH).unwrap_or_default();
    let Wanted { path, video, adjust } = wanted;
    // Another file in the same place gets another name.
    let source = format!("{VERSION}|{}|{}|{time:?}|{adjust:?}|{screen:?}", path.display(), file.len());
    let name = uuid::Uuid::new_v5(&uuid::Uuid::NAMESPACE_OID, source.as_bytes()).simple();
    let copy = folder.join(format!("{name}.{}", if *video { "webm" } else { "png" }));
    if let Ok(file) = std::fs::File::options().append(true).open(&copy) {
        // Shows when it was last used.
        let _ = file.set_modified(SystemTime::now());
        return Ok(copy);
    }
    std::fs::create_dir_all(folder)?;
    let partial = folder.join(format!("{name}.partial"));
    let made = match video {
        true => copy_video(path, *adjust, screen, &partial, control),
        false => copy_picture(path, *adjust, screen, &partial, control),
    };
    let made = made.and_then(|()| Ok(std::fs::rename(&partial, &copy)?));
    if made.is_err() {
        let _ = std::fs::remove_file(&partial);
    }
    made.map(|()| copy)
}

/// The size of a copy that still fills the screen. Never larger than the
/// original, and even, as videos have to be.
fn size_for((width, height): (u32, u32), screen: (u32, u32)) -> (u32, u32) {
    let of = |own: u32, screen: u32| f64::from(screen) / f64::from(own.max(1));
    let scale = of(width, screen.0).max(of(height, screen.1)).min(1.0);
    let scaled = |own: u32| ((f64::from(own) * scale / 2.0).round() as u32 * 2).max(2);
    (scaled(width), scaled(height))
}

fn copy_picture(
    path: &Path,
    adjust: Adjust,
    screen: (u32, u32),
    copy: &Path,
    control: &Control,
) -> Result<()> {
    let moving = path.extension().is_some_and(|ending| ending.eq_ignore_ascii_case("gif"));
    ensure!(!moving, "it may move");
    while control.hold.load(Ordering::Relaxed) && !control.cancel.load(Ordering::Relaxed) {
        std::thread::sleep(Duration::from_millis(200));
    }
    ensure!(!control.cancel.load(Ordering::Relaxed), "not needed any more");
    let picture = image::ImageReader::open(path)?.with_guessed_format()?.decode()?.into_rgba8();
    let (width, height) = size_for(picture.dimensions(), screen);
    let mut picture = match picture.dimensions() == (width, height) {
        true => picture,
        false => image::imageops::resize(&picture, width, height, FilterType::CatmullRom),
    };
    adjust.apply(&mut picture, Order::Rgba, |value| value);
    picture.save_with_format(copy, image::ImageFormat::Png)?;
    Ok(())
}

/// Stops the work when dropped, whatever ended it.
struct Work(gst::Pipeline);

impl Drop for Work {
    fn drop(&mut self) {
        let _ = self.0.set_state(gst::State::Null);
    }
}

fn copy_video(
    path: &Path,
    adjust: Adjust,
    screen: (u32, u32),
    copy: &Path,
    control: &Control,
) -> Result<()> {
    gst::init()?;
    let element = |name: &str| {
        let element = gst::ElementFactory::make(name).build();
        element.with_context(|| format!("GStreamer has no {name}"))
    };
    let uri = gst::glib::filename_to_uri(path, None).context("invalid media path")?;
    let source = element("uridecodebin")?;
    source.set_property("uri", uri.as_str());
    let (scale, frames) = (element("videoscale")?, element("capsfilter")?);
    // It keeps the proportions by itself.
    scale.set_property("add-borders", false);
    let encoder = element("vp8enc")?;
    // Fast, and good enough to be seen once more. Half of the computer stays
    // free for whoever prepares a service meanwhile.
    let threads = std::thread::available_parallelism().map_or(1, |count| count.get() / 2);
    for (name, value) in [
        ("deadline", "1"),
        ("cpu-used", "4"),
        ("end-usage", "cq"),
        ("cq-level", "14"),
        ("target-bitrate", "12000000"),
        // Repeating and trimming jump to a place, which has to be near one.
        ("keyframe-max-dist", "30"),
        ("threads", &threads.clamp(1, 8).to_string()),
    ] {
        encoder.set_property_from_str(name, value);
    }
    let (mux, sink) = (element("webmmux")?, element("filesink")?);
    sink.set_property("location", copy);
    let first = element("videoconvert")?;
    let video = [
        first.clone(),
        scale,
        frames.clone(),
        element("queue")?,
        element("videoconvert")?,
        encoder,
        element("queue")?,
        mux.clone(),
        sink,
    ];
    let work = Work(gst::Pipeline::new());
    work.0.add(&source)?;
    work.0.add_many(&video)?;
    gst::Element::link_many(&video)?;
    let adjusted = frames.static_pad("src").context("no frames")?;
    adjusted.add_probe(gst::PadProbeType::BUFFER, move |_, info| {
        if let Some(buffer) = info.buffer_mut()
            && let Ok(mut pixels) = buffer.make_mut().map_writable()
        {
            adjust.apply(&mut pixels, Order::Bgra, |value| value);
        }
        gst::PadProbeReturn::Ok
    });

    // The streams are only known once the file was opened.
    let problem = Arc::new(Mutex::new(None));
    let (pipeline, trouble) = (work.0.downgrade(), problem.clone());
    source.connect_pad_added(move |_, pad| {
        let Some(pipeline) = pipeline.upgrade() else { return };
        let caps = pad.current_caps().unwrap_or_else(|| pad.query_caps(None));
        let Some(stream) = caps.structure(0) else { return };
        let linked = if stream.name().starts_with("video/") {
            let entry = first.static_pad("sink").filter(|entry| !entry.is_linked());
            entry.map_or(Ok(()), |entry| {
                let side = |name| stream.get::<i32>(name).map(|side| side.max(1) as u32);
                let (width, height) = size_for((side("width")?, side("height")?), screen);
                let caps = gst::Caps::builder("video/x-raw")
                    .field("format", "BGRA")
                    .field("width", width as i32)
                    .field("height", height as i32)
                    .build();
                frames.set_property("caps", &caps);
                pad.link(&entry)?;
                Ok(())
            })
        } else if stream.name().starts_with("audio/") && mux.pads().len() < 3 {
            add_sound(&pipeline, pad, &mux)
        } else {
            Ok(())
        };
        if let (Err(error), Ok(mut problem)) = (linked, trouble.lock()) {
            *problem = Some(error);
        }
    });
    run(&work.0, control, &problem)
}

/// Sends a sound stream to the copy as well.
fn add_sound(pipeline: &gst::Pipeline, pad: &gst::Pad, mux: &gst::Element) -> Result<()> {
    let names = ["queue", "audioconvert", "audioresample", "opusenc", "queue"];
    let parts = names.map(|name| gst::ElementFactory::make(name).build());
    let parts = parts.into_iter().collect::<Result<Vec<_>, _>>()?;
    pipeline.add_many(&parts)?;
    gst::Element::link_many(&parts)?;
    parts[parts.len() - 1].link(mux)?;
    for part in &parts {
        part.sync_state_with_parent()?;
    }
    pad.link(&parts[0].static_pad("sink").context("no place for sound")?)?;
    Ok(())
}

fn run(
    pipeline: &gst::Pipeline,
    control: &Control,
    problem: &Mutex<Option<anyhow::Error>>,
) -> Result<()> {
    let bus = pipeline.bus().context("no messages")?;
    let mut playing = false;
    loop {
        ensure!(!control.cancel.load(Ordering::Relaxed), "not needed any more");
        let play = !control.hold.load(Ordering::Relaxed);
        if play != playing {
            playing = play;
            let state = if play { gst::State::Playing } else { gst::State::Paused };
            pipeline.set_state(state).context("this file cannot be decoded")?;
        }
        if let Some(problem) = problem.lock().ok().and_then(|mut problem| problem.take()) {
            return Err(problem);
        }
        let length = pipeline.query_duration::<gst::ClockTime>();
        ensure!(length.is_none_or(|length| length <= LONGEST), "it is too long");
        let ends = [gst::MessageType::Eos, gst::MessageType::Error];
        let message = bus.timed_pop_filtered(gst::ClockTime::from_mseconds(200), &ends);
        match message.as_ref().map(|message| message.view()) {
            Some(gst::MessageView::Eos(_)) => return Ok(()),
            Some(gst::MessageView::Error(error)) => bail!("{}", error.error()),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Folder(PathBuf);

    impl Folder {
        fn new(name: &str) -> Self {
            let folder = format!("openshow-{name}-{}", std::process::id());
            let folder = std::env::temp_dir().join(folder);
            let _ = std::fs::remove_dir_all(&folder);
            std::fs::create_dir_all(&folder).unwrap();
            Self(folder)
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    const GREY: Adjust = Adjust { brightness: 0, contrast: 0, color: -100, warmth: 0 };

    #[test]
    fn copies_fill_the_screen_and_are_never_larger_than_the_original() {
        assert_eq!(size_for((1920, 1080), (1024, 768)), (1366, 768));
        assert_eq!(size_for((3840, 2160), (1920, 1080)), (1920, 1080));
        assert_eq!(size_for((1080, 1920), (1024, 768)), (1024, 1820));
        assert_eq!(size_for((640, 360), (1920, 1080)), (640, 360));
        assert_eq!(size_for((1, 1), (1024, 768)), (2, 2));
    }

    #[test]
    fn a_picture_is_copied_once_and_again_when_it_changes() {
        let folder = Folder::new("proxy-picture");
        let photo = folder.0.join("photo.png");
        let paint = |color: [u8; 4]| {
            image::RgbaImage::from_pixel(400, 200, image::Rgba(color)).save(&photo).unwrap();
        };
        paint([200, 40, 40, 255]);
        let wanted = Wanted::picture(&photo, GREY).unwrap();
        let make = |screen| copy_of(&wanted, screen, &folder.0.join("copies"), &Control::default());
        let copy = make((100, 75)).unwrap();
        let picture = image::open(&copy).unwrap().into_rgba8();
        assert_eq!(picture.dimensions(), (150, 76));
        let [r, g, b, a] = picture.get_pixel(10, 10).0;
        assert!(r == g && g == b && a == 255);
        assert_eq!(make((100, 75)).unwrap(), copy);
        assert_ne!(make((200, 150)).unwrap(), copy, "another screen");
        paint([40, 40, 200, 128]);
        assert_ne!(make((100, 75)).unwrap(), copy, "another picture");
        assert_eq!(image::open(&photo).unwrap().into_rgba8().get_pixel(0, 0).0, [40, 40, 200, 128]);
    }

    #[test]
    fn a_video_is_copied_with_its_sound() {
        let folder = Folder::new("proxy-video");
        let clip = folder.0.join("clip one.webm");
        gst::init().unwrap();
        let script = "videotestsrc num-buffers=30 pattern=red ! video/x-raw,width=640,height=360,\
             framerate=30/1 ! vp8enc deadline=1 ! webmmux name=mux ! filesink name=out \
             audiotestsrc num-buffers=40 ! audioconvert ! opusenc ! mux.";
        let pipeline = gst::parse::launch(script).unwrap().downcast::<gst::Pipeline>().unwrap();
        pipeline.by_name("out").unwrap().set_property("location", &clip);
        let work = Work(pipeline);
        run(&work.0, &Control::default(), &Mutex::new(None)).unwrap();
        drop(work);

        let wanted = Wanted { path: clip.clone(), video: true, adjust: GREY };
        let copies = folder.0.join("copies");
        let copy = copy_of(&wanted, (320, 180), &copies, &Control::default()).unwrap();
        let still = folder.0.join("still.png");
        super::super::player::save_poster(&copy, &still).unwrap();
        let picture = image::open(&still).unwrap().into_rgba8();
        assert_eq!(picture.dimensions(), (320, 180));
        let [r, g, b, _] = picture.get_pixel(100, 100).0;
        assert!(r.abs_diff(g) < 6 && g.abs_diff(b) < 6 && r > 40, "{r} {g} {b}");
        let copied = std::fs::read(&copy).unwrap();
        assert!(copied.windows(6).any(|part| part == b"A_OPUS"), "the sound is missing");

        // What is not needed any more leaves nothing behind.
        let control = Control::default();
        control.cancel.store(true, Ordering::Relaxed);
        assert!(copy_of(&wanted, (160, 90), &copies, &control).is_err());
        std::fs::write(&clip, "no video").unwrap();
        assert!(copy_of(&wanted, (320, 180), &copies, &Control::default()).is_err());
        assert_eq!(std::fs::read_dir(&copies).unwrap().count(), 1);
    }

    #[test]
    fn copies_nobody_used_for_long_are_deleted() {
        let folder = Folder::new("proxy-old");
        let file = |name: &str, days: u64| {
            let path = folder.0.join(name);
            std::fs::write(&path, name).unwrap();
            let time = SystemTime::now() - Duration::from_secs(days * 24 * 60 * 60);
            std::fs::File::options().append(true).open(&path).unwrap().set_modified(time).unwrap();
            path
        };
        let [new, old, cut] = [file("a.webm", 5), file("b.webm", 40), file("c.partial", 1)];
        clear(&folder.0, KEPT);
        assert_eq!([new, old, cut].map(|path| path.exists()), [true, false, false]);
    }
}
