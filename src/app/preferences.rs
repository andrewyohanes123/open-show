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
    /// How Preview and Live show the slides of their item.
    pub preview_slides: SlideView,
    pub live_slides: SlideView,
    /// Pixels of the screen the audience saw last.
    pub screen: Option<(u32, u32)>,
    /// The schedules that were opened or saved last, newest first.
    pub recent: Vec<Recent>,
}

/// The ways to look through the slides of an item.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum SlideView {
    /// The current slide as large as possible, and all of them in a row.
    #[default]
    Strip,
    ExtraLarge,
    Large,
    Medium,
    Small,
    /// One below the other, with their first line.
    List,
}

impl SlideView {
    pub const ALL: [Self; 6] =
        [Self::Strip, Self::ExtraLarge, Self::Large, Self::Medium, Self::Small, Self::List];

    pub fn label(self) -> &'static str {
        match self {
            Self::Strip => "Slide and strip",
            Self::ExtraLarge => "Extra large tiles",
            Self::Large => "Large tiles",
            Self::Medium => "Medium tiles",
            Self::Small => "Small tiles",
            Self::List => "List",
        }
    }

    /// Height of a slide in this view.
    pub fn height(self) -> f32 {
        match self {
            Self::Strip => 83.0,
            Self::ExtraLarge => 270.0,
            Self::Large => 180.0,
            Self::Medium => 120.0,
            Self::Small => 76.0,
            Self::List => 44.0,
        }
    }

    /// The next size, as holding Ctrl and turning the wheel does in Explorer.
    /// The large slide with its strip is no size of the tiles.
    pub fn step(self, larger: bool) -> Self {
        let at = Self::ALL.iter().position(|view| *view == self).unwrap_or(0);
        let next = if larger { at.saturating_sub(1) } else { at + 1 };
        match self {
            Self::Strip => self,
            _ => Self::ALL[next.clamp(1, Self::ALL.len() - 1)],
        }
    }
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
    fn tiles_change_their_size_within_limits() {
        let sizes = |larger: bool, from: SlideView| {
            std::iter::successors(Some(from), move |view| Some(view.step(larger))).take(6)
        };
        let smaller: Vec<_> = sizes(false, SlideView::ExtraLarge).collect();
        assert_eq!(smaller[..5], SlideView::ALL[1..]);
        assert_eq!(smaller[5], SlideView::List);
        assert_eq!(sizes(true, SlideView::List).last(), Some(SlideView::ExtraLarge));
        assert_eq!(SlideView::Strip.step(true), SlideView::Strip);
        assert!(smaller[..5].is_sorted_by(|a, b| a.height() > b.height()));
    }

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
