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
    /// The schedules that were opened or saved last, newest first.
    pub recent: Vec<Recent>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Recent {
    pub path: PathBuf,
    /// Seconds since 1970.
    pub opened: i64,
}

/// More than these nobody looks through.
const RECENT: usize = 12;

impl Preferences {
    /// Puts a schedule at the top of the recent ones.
    pub fn used(&mut self, path: PathBuf, opened: i64) {
        self.recent.retain(|recent| recent.path != path);
        self.recent.insert(0, Recent { path, opened });
        self.recent.truncate(RECENT);
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct WindowSize {
    pub width: f32,
    pub height: f32,
    pub maximized: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_last_schedule_is_the_first_of_the_recent_ones() {
        let mut prefs = Preferences::default();
        for number in 0..20 {
            prefs.used(format!("/{number}.openshow").into(), number);
        }
        assert_eq!(prefs.recent.len(), RECENT);
        prefs.used("/15.openshow".into(), 50);
        assert_eq!(prefs.recent.len(), RECENT, "no file is there twice");
        assert_eq!(prefs.recent[0], Recent { path: "/15.openshow".into(), opened: 50 });
        assert_eq!(prefs.recent[1].path, PathBuf::from("/19.openshow"));
        // Kept from a version that did not have the list.
        let old: Preferences = serde_json::from_str(r#"{"studio":true}"#).unwrap();
        assert!(old.studio && old.recent.is_empty());
    }
}
