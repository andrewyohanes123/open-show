//! Video and sound playback through GStreamer.

use super::Media;
use anyhow::{Context as _, Result, bail, ensure};
use gpui_kit::{Context, RenderImage, SharedString, Task};
use gstreamer::{self as gst, prelude::*};
use gstreamer_app::{AppSink, AppSinkCallbacks};
use gstreamer_video::{VideoFrameRef, VideoInfo, prelude::*};
use smallvec::smallvec;
use std::{
    path::Path,
    sync::{Arc, Mutex},
    time::Duration,
};

const TICK: Duration = Duration::from_millis(25);

type Latest = Arc<Mutex<Option<gst::Sample>>>;

/// Stops the pipeline when dropped, whatever ended the playback.
struct Pipeline(gst::Element);

impl Drop for Pipeline {
    fn drop(&mut self) {
        let _ = self.0.set_state(gst::State::Null);
    }
}

fn pipeline(path: &Path, sink: &AppSink, mute: bool) -> Result<Pipeline> {
    // Only the name, as the status bar has no room for a whole path.
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    ensure!(path.is_file(), "{name} is not on this computer");
    let uri = gst::glib::filename_to_uri(path, None).context("invalid media path")?;
    let element = gst::ElementFactory::make("playbin3")
        .property("uri", uri.as_str())
        .property("mute", mute)
        .property("video-sink", sink)
        .build()
        .context("GStreamer's playback plugin is missing")?;
    Ok(Pipeline(element))
}

/// Says what went wrong, naming the package to install when a decoder is absent.
fn explain(error: String, path: &Path) -> String {
    let webm = path.extension().is_some_and(|ending| ending.eq_ignore_ascii_case("webm"));
    let needed: &[_] = if webm {
        &[("matroskademux", "gst-plugins-good"), ("vp9dec", "gst-plugins-good")]
    } else {
        &[("qtdemux", "gst-plugins-good"), ("avdec_h264", "gst-libav")]
    };
    let mut missing: Vec<_> = needed
        .iter()
        .filter(|(element, _)| gst::ElementFactory::find(element).is_none())
        .map(|(_, package)| *package)
        .collect();
    missing.dedup();
    if missing.is_empty() {
        return error;
    }
    format!("cannot play this file; install {} and restart OpenShow", missing.join(" and "))
}

/// Why a pipeline did not start; the state change itself only says that.
fn failure(pipeline: &Pipeline, path: &Path) -> String {
    let error = pipeline.0.bus().and_then(|bus| bus.pop_filtered(&[gst::MessageType::Error]));
    let reason = match error.as_ref().map(|message| message.view()) {
        Some(gst::MessageView::Error(error)) => error.error().to_string(),
        _ => "this file cannot be decoded".to_owned(),
    };
    explain(reason, path)
}

fn sink(format: &str) -> AppSink {
    let caps = gst::Caps::builder("video/x-raw").field("format", format).build();
    // Only the newest frame matters; never let a slow redraw build a queue.
    AppSink::builder().caps(&caps).max_buffers(1).drop(true).build()
}

/// Copies a frame out without the padding decoders add to each row.
fn pixels(sample: &gst::Sample) -> Option<image::RgbaImage> {
    let info = VideoInfo::from_caps(sample.caps()?).ok()?;
    let frame = VideoFrameRef::from_buffer_ref_readable(sample.buffer()?, &info).ok()?;
    let row = info.width() as usize * 4;
    let stride = frame.plane_stride()[0] as usize;
    let data = frame.plane_data(0).ok()?;
    let mut out = Vec::with_capacity(row * info.height() as usize);
    for line in data.chunks(stride).take(info.height() as usize) {
        out.extend_from_slice(line.get(..row)?);
    }
    image::RgbaImage::from_raw(info.width(), info.height(), out)
}

/// Saves a frame from shortly after the start, as many clips open on black.
pub fn save_poster(video: &Path, poster: &Path) -> Result<()> {
    gst::init()?;
    let sink = sink("RGBA");
    let pipeline = pipeline(video, &sink, true)?;
    let wait = gst::ClockTime::from_seconds(15);
    if pipeline.0.set_state(gst::State::Paused).is_err() || pipeline.0.state(wait).0.is_err() {
        bail!(failure(&pipeline, video));
    }
    if let Some(length) = pipeline.0.query_duration::<gst::ClockTime>() {
        let at = (length / 10).min(gst::ClockTime::from_seconds(2));
        let _ = pipeline.0.seek_simple(gst::SeekFlags::FLUSH | gst::SeekFlags::ACCURATE, at);
        let _ = pipeline.0.state(wait);
    }
    let sample = sink.try_pull_preroll(wait).context("this file has no picture")?;
    let picture = pixels(&sample).context("unexpected video format")?;
    picture.save(poster).context("cannot save the poster frame")
}

pub struct Player {
    pub media: Media,
    /// Backgrounds repeat; a clip shown for itself plays once and holds.
    pub looping: bool,
    pub frame: Option<Arc<RenderImage>>,
    pub error: Option<SharedString>,
    pipeline: Option<Pipeline>,
    latest: Latest,
    started: bool,
    finished: bool,
    paused: bool,
    _tick: Task<()>,
}

impl Player {
    pub fn new(media: Media, looping: bool, cx: &mut Context<Self>) -> Self {
        let latest = Latest::default();
        let (pipeline, error) = match start(&media, looping, &latest) {
            Ok(pipeline) => (Some(pipeline), None),
            Err(error) => (None, Some(format!("{error:#}").into())),
        };
        let tick = cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(TICK).await;
                if this.update(cx, Self::tick).is_err() {
                    break;
                }
            }
        });
        // Frames live in the GPU atlas until they are dropped explicitly.
        cx.on_release(|this, cx| {
            if let Some(frame) = this.frame.take() {
                cx.drop_image(frame, None);
            }
        })
        .detach();
        Self {
            media,
            looping,
            frame: None,
            error,
            pipeline,
            latest,
            started: false,
            finished: false,
            paused: false,
            _tick: tick,
        }
    }

    pub fn paused(&self) -> bool {
        self.paused
    }

    /// Pauses or resumes; after the end it plays again from the start.
    pub fn toggle_pause(&mut self, cx: &mut Context<Self>) {
        if self.finished {
            self.finished = false;
            self.paused = true;
            self.rewind();
        }
        self.paused = !self.paused;
        if let Some(pipeline) = &self.pipeline {
            let state = if self.paused { gst::State::Paused } else { gst::State::Playing };
            let _ = pipeline.0.set_state(state);
        }
        cx.notify();
    }

    fn rewind(&self) {
        if let Some(pipeline) = &self.pipeline {
            let start = gst::ClockTime::from_mseconds(self.media.trim_start_ms);
            let flags = gst::SeekFlags::FLUSH | gst::SeekFlags::ACCURATE;
            let _ = pipeline.0.seek_simple(flags, start);
        }
    }

    fn tick(&mut self, cx: &mut Context<Self>) {
        let Some(pipeline) = &self.pipeline else { return };
        let (mut ended, mut ready) = (false, false);
        while let Some(message) = pipeline.0.bus().and_then(|bus| bus.pop()) {
            match message.view() {
                gst::MessageView::Eos(_) => ended = true,
                gst::MessageView::AsyncDone(_) => ready = true,
                gst::MessageView::Error(error) => {
                    self.error = Some(explain(error.error().to_string(), &self.media.path).into());
                    cx.notify();
                }
                _ => {}
            }
        }
        if ready && !self.started {
            // Seeking only works once the stream is known.
            self.started = true;
            if self.media.trim_start_ms > 0 {
                self.rewind();
            }
        }
        let position = pipeline.0.query_position::<gst::ClockTime>();
        let past_end = self
            .media
            .trim_end_ms
            .zip(position)
            .is_some_and(|(end, position)| position.mseconds() >= end);
        if (ended || past_end) && !self.finished {
            if self.looping {
                self.rewind();
            } else {
                self.finished = true;
                self.paused = true;
                let _ = pipeline.0.set_state(gst::State::Paused);
                cx.notify();
            }
        }
        let sample = self.latest.lock().ok().and_then(|mut latest| latest.take());
        if let Some(picture) = sample.as_ref().and_then(pixels) {
            // The sink delivers BGRA, which is what GPUI stores.
            let frame = Arc::new(RenderImage::new(smallvec![image::Frame::new(picture)]));
            if let Some(old) = self.frame.replace(frame) {
                cx.drop_image(old, None);
            }
            cx.notify();
        }
    }
}

fn start(media: &Media, looping: bool, latest: &Latest) -> Result<Pipeline> {
    gst::init()?;
    let sink = sink("BGRA");
    let latest = latest.clone();
    sink.set_callbacks(
        AppSinkCallbacks::builder()
            .new_sample(move |sink| {
                let sample = sink.pull_sample().map_err(|_| gst::FlowError::Eos)?;
                if let Ok(mut latest) = latest.lock() {
                    *latest = Some(sample);
                }
                Ok(gst::FlowSuccess::Ok)
            })
            .build(),
    );
    // A background must not talk over the congregation.
    let pipeline = pipeline(&media.path, &sink, looping)?;
    if pipeline.0.set_state(gst::State::Playing).is_err() {
        bail!("playback could not start: {}", failure(&pipeline, &media.path));
    }
    Ok(pipeline)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::media::MediaKind;

    #[test]
    fn a_missing_file_is_named() {
        let gone = Media::new("/nowhere/gone.webm".into(), MediaKind::Video);
        let error = start(&gone, true, &Latest::default()).err().unwrap().to_string();
        assert_eq!(error, "gone.webm is not on this computer");
    }
}
