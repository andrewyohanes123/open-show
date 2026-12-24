//! How the operator left the window, for the next start. What the service
//! itself needs, such as themes and screens, is saved with those.

use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// Unknown and missing values are fine: every version adds its own.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Preferences {
    /// Prepares items in Preview first, instead of showing them when selected.
    pub studio: bool,
    /// Shows number, author and copyright on the first slide of a song.
    pub credits: bool,
    /// The open library tab, by the name of the command that opens it.
    pub tab: String,
    /// Abbreviations of the chosen Bibles, in display order.
    pub bibles: Vec<String>,
    /// Where files were last opened or saved.
    pub folder: Option<PathBuf>,
    pub window: Option<WindowSize>,
    /// Width of the schedule, height of the library, and the part of the width
    /// that Preview takes from Live.
    pub schedule: Option<f32>,
    pub library: Option<f32>,
    pub preview: Option<f32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct WindowSize {
    pub width: f32,
    pub height: f32,
    pub maximized: bool,
}
