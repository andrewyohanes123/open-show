//! What was done to the schedule, the library and the themes, to take it back
//! and to do it again.

use super::*;
use crate::db::media::MediaEntry;

/// Each step keeps copies of the schedule and the themes, so there has to be
/// an end.
const STEPS: usize = 50;

/// Changes of the same thing in a theme that follow each other this quickly,
/// such as those of a colour being dragged, are one step.
const PAUSE: Duration = Duration::from_secs(1);

/// Longer titles would take the status bar for themselves.
const TITLE: usize = 32;

/// All that a step may change, apart from the library.
#[derive(Clone)]
struct Moment {
    schedule: Vec<Item>,
    selected: Place,
    live_at: Place,
    preview: Option<Cue>,
    live: Option<Cue>,
    themes: Vec<Theme>,
    theme: usize,
    /// The theme of each screen that has a setup.
    screens: BTreeMap<String, Option<String>>,
    logo: Option<PathBuf>,
}

fn same_item(one: &Option<Cue>, other: &Option<Cue>) -> bool {
    one.as_ref().map(|cue| &cue.item) == other.as_ref().map(|cue| &cue.item)
}

/// Whether both are the same thing, perhaps in another look.
fn same_thing(one: &Cue, other: &Cue) -> bool {
    one.item.title == other.item.title && one.item.slides.len() == other.item.slides.len()
}

impl Moment {
    /// Whether something is different, other than what is selected.
    fn differs(&self, other: &Self) -> bool {
        self.schedule != other.schedule
            || self.themes != other.themes
            || self.logo != other.logo
            || !same_item(&self.preview, &other.preview)
            || !same_item(&self.live, &other.live)
    }

    fn fits(&self, schedule: &[Item], themes: &[Theme]) -> bool {
        self.schedule == schedule && self.themes == themes
    }
}

/// How the entries of the schedule moved, for the places in it.
#[derive(Clone, Copy)]
pub(super) enum Shift {
    Inserted(usize),
    Removed(usize),
    Moved(usize, usize),
}

impl Shift {
    fn apply(self, place: &mut Place, back: bool) {
        match (self, back) {
            (Self::Inserted(index), false) | (Self::Removed(index), true) => place.inserted(index),
            (Self::Inserted(index), true) | (Self::Removed(index), false) => place.removed(index),
            (Self::Moved(from, to), false) => place.moved(from, to),
            (Self::Moved(from, to), true) => place.moved(to, from),
        }
    }
}

/// Something in the library before and after a step. `None` where it did not
/// exist.
enum Stored {
    Song(i64, [Option<Song>; 2]),
    Presentation(i64, [Option<Item>; 2]),
    Media(i64, [Option<MediaEntry>; 2]),
}

impl Stored {
    fn differs(&self) -> bool {
        match self {
            Self::Song(_, [before, after]) => before != after,
            Self::Presentation(_, [before, after]) => before != after,
            Self::Media(_, [before, after]) => before != after,
        }
    }

    fn put(&self, db: &mut Database, back: bool) -> Result<()> {
        let side = usize::from(!back);
        match self {
            Self::Song(id, song) => match &song[side] {
                Some(song) => db.save_song(song).map(|_| ()),
                None => db.delete_song(*id),
            },
            Self::Presentation(id, item) => match &item[side] {
                Some(item) => db.save_presentation(Some(*id), item).map(|_| ()),
                None => db.delete_presentation(*id),
            },
            Self::Media(id, entry) => match &entry[side] {
                Some(entry) => db.restore_media(entry),
                None => db.delete_media(*id),
            },
        }
    }
}

/// Which parts of which theme were changed, and when that was last.
struct Edit {
    theme: usize,
    parts: Vec<String>,
    at: Instant,
}

struct Step {
    name: String,
    before: Moment,
    after: Moment,
    shift: Option<Shift>,
    stored: Option<Stored>,
    edit: Option<Edit>,
}

/// The last step comes at the end of each.
#[derive(Default)]
pub(super) struct History {
    undo: Vec<Step>,
    redo: Vec<Step>,
}

/// What was taken back or done again.
#[derive(Debug, PartialEq)]
pub struct Done {
    pub name: String,
    /// The song or the media in the library that is different now.
    pub song: Option<i64>,
    pub media: Option<i64>,
    pub presentation: bool,
}

/// The start of a title that is too long for its place.
pub fn shortened(title: &str, most: usize) -> String {
    let short: String = title.chars().take(most).collect();
    if short.len() < title.len() { short.trim_end().to_owned() + "…" } else { short }
}

/// What a step is called, such as "delete Amazing Grace".
pub(super) fn step_name(action: &str, title: &str) -> String {
    format!("{action} {}", shortened(title, TITLE)).trim_end().to_owned()
}

/// The parts of a theme that are different in another one.
fn changed_parts(old: &Theme, new: &Theme) -> Vec<String> {
    let parts = |theme: &Theme| match serde_json::to_value(theme) {
        Ok(serde_json::Value::Object(parts)) => parts,
        _ => Default::default(),
    };
    let (old, new) = (parts(old), parts(new));
    let names: std::collections::BTreeSet<&String> = old.keys().chain(new.keys()).collect();
    names.into_iter().filter(|name| old.get(*name) != new.get(*name)).cloned().collect()
}

impl AppState {
    fn moment(&self) -> Moment {
        let screens = self.screens.iter();
        Moment {
            schedule: self.schedule.clone(),
            selected: self.selected,
            live_at: self.live_at,
            preview: self.preview.clone(),
            live: self.live.clone(),
            themes: self.themes.clone(),
            theme: self.theme,
            screens: screens.map(|(key, setup)| (key.clone(), setup.theme.clone())).collect(),
            logo: self.logo.clone(),
        }
    }

    /// Changes something that can be taken back under this name.
    pub(super) fn record(
        &mut self,
        name: String,
        shift: Option<Shift>,
        change: impl FnOnce(&mut Self),
    ) {
        let before = self.moment();
        change(self);
        self.keep(Step { name, after: self.moment(), before, shift, stored: None, edit: None });
    }

    /// The same for what is changed in the library, too.
    fn record_stored(&mut self, name: String, stored: Stored, change: impl FnOnce(&mut Self)) {
        let before = self.moment();
        change(self);
        let (after, stored) = (self.moment(), Some(stored).filter(Stored::differs));
        self.keep(Step { name, before, after, shift: None, stored, edit: None });
    }

    /// Applies an edited theme everywhere it is used, see `alter_theme`.
    pub fn change_theme(&mut self, index: usize, theme: Theme) {
        let Some(old) = self.themes.get(index).cloned() else {
            return;
        };
        let before = self.moment();
        self.alter_theme(index, theme);
        let parts = changed_parts(&old, &self.themes[index]);
        let edit = Some(Edit { theme: index, parts, at: Instant::now() });
        let name = step_name("change of theme", &old.name);
        self.keep(Step { name, after: self.moment(), before, shift: None, stored: None, edit });
    }

    fn keep(&mut self, step: Step) {
        if step.stored.is_none() && !step.before.differs(&step.after) {
            return;
        }
        let History { undo, redo } = &mut self.history;
        redo.clear();
        // What was done otherwise in between cannot be taken back, and
        // neither can anything before that.
        let now = &step.before;
        if undo.last().is_some_and(|last| !last.after.fits(&now.schedule, &now.themes)) {
            undo.clear();
        }
        if let Some(last) = undo.last_mut()
            && let (Some(old), Some(new)) = (&last.edit, &step.edit)
            && (old.theme, &old.parts) == (new.theme, &new.parts)
            && new.at.duration_since(old.at) < PAUSE
        {
            (last.after, last.edit) = (step.after, step.edit);
            return;
        }
        undo.push(step);
        if undo.len() > STEPS {
            undo.remove(0);
        }
    }

    pub(super) fn forget_steps(&mut self) {
        self.history = History::default();
    }

    /// The step to take back or to do again. None once something else was
    /// changed, or that would be lost with it.
    fn next_step(&self, back: bool) -> Option<&Step> {
        let step = if back { self.history.undo.last() } else { self.history.redo.last() }?;
        let now = if back { &step.after } else { &step.before };
        now.fits(&self.schedule, &self.themes).then_some(step)
    }

    pub fn undoable(&self) -> Option<&str> {
        self.next_step(true).map(|step| step.name.as_str())
    }

    pub fn redoable(&self) -> Option<&str> {
        self.next_step(false).map(|step| step.name.as_str())
    }

    pub fn undo(&mut self) -> Result<Option<Done>> {
        self.travel(true)
    }

    pub fn redo(&mut self) -> Result<Option<Done>> {
        self.travel(false)
    }

    fn travel(&mut self, back: bool) -> Result<Option<Done>> {
        if self.next_step(back).is_none() {
            return Ok(None);
        }
        let History { undo, redo } = &mut self.history;
        let (from, to) = if back { (undo, redo) } else { (redo, undo) };
        let Some(step) = from.last() else {
            return Ok(None);
        };
        // First, as nothing else of this can fail.
        if let Some(stored) = &step.stored {
            stored.put(&mut self.db, back)?;
        }
        let Some(mut step) = from.pop() else {
            return Ok(None);
        };
        // A later change of the same theme is a step of its own.
        step.edit = None;
        let mut done =
            Done { name: step.name.clone(), song: None, media: None, presentation: false };
        match step.stored {
            Some(Stored::Song(id, _)) => done.song = Some(id),
            Some(Stored::Media(id, _)) => done.media = Some(id),
            Some(Stored::Presentation(..)) => done.presentation = true,
            None => {}
        }
        let (now, then) =
            if back { (&step.after, &step.before) } else { (&step.before, &step.after) };
        let (now, then, shift) = (now.clone(), then.clone(), step.shift);
        to.push(step);
        self.go_to_moment(now, then, shift, back);
        Ok(Some(done))
    }

    /// Goes from one side of a step to the other. The operator may have
    /// selected something else since, and that stays: this never brings
    /// another item to the screens.
    fn go_to_moment(&mut self, now: Moment, then: Moment, shift: Option<Shift>, back: bool) {
        let studio = self.prefs.studio;
        let (same_preview, same_live) =
            (same_item(&self.preview, &now.preview), same_item(&self.live, &now.live));
        let untouched =
            self.selected == now.selected && if studio { same_preview } else { same_live };
        let entry = self.selected().and_then(|index| self.schedule.get(index));
        let shows_entry = entry.is_some() && self.preview.as_ref().map(|cue| &cue.item) == entry;

        if self.live_at == now.live_at && same_live {
            self.live_at = then.live_at;
        } else if let Some(shift) = shift {
            shift.apply(&mut self.live_at, back);
        }
        if untouched {
            self.selected = then.selected;
        } else if let Some(shift) = shift {
            shift.apply(&mut self.selected, back);
        }
        let changed = then.schedule != now.schedule;
        self.schedule = then.schedule;

        let wear = |cue: &mut Cue, item: Item| {
            cue.slide = cue.slide.min(item.slides.len().saturating_sub(1));
            cue.item = item;
        };
        if same_preview && (untouched || !studio) {
            match (&mut self.preview, then.preview) {
                (Some(cue), Some(then)) if same_thing(cue, &then) => wear(cue, then.item),
                // Only Studio mode prepares what is added to the schedule.
                (cue, then) if studio => *cue = then,
                _ => {}
            }
        } else if studio && shows_entry {
            let entry = self.selected().and_then(|index| self.schedule.get(index)).cloned();
            if let (Some(cue), Some(item)) = (&mut self.preview, entry) {
                wear(cue, item);
            }
        }
        // As with every other change, Studio mode leaves the screens alone.
        if !studio
            && same_live
            && let (Some(cue), Some(then)) = (&mut self.live, then.live)
            && same_thing(cue, &then)
        {
            wear(cue, then.item);
        }

        if then.themes != now.themes {
            let current = self.current_theme().name.clone();
            let place = then.themes.iter().position(|theme| theme.name == current);
            self.theme = match self.theme == now.theme {
                true => then.theme,
                false => place.unwrap_or(self.theme).min(then.themes.len() - 1),
            };
            self.themes = then.themes;
            for (key, theme) in then.screens {
                if let Some(setup) = self.screens.get_mut(&key)
                    && now.screens.get(&key) == Some(&setup.theme)
                {
                    setup.theme = theme;
                }
            }
        } else if changed {
            self.follow_theme();
        }
        if self.logo == now.logo {
            self.logo = then.logo;
        }
    }

    /// Saves a song in the library, returning its id.
    pub fn save_song(&mut self, song: &Song) -> Result<i64> {
        let action = if song.id.is_some() { "edit song" } else { "new song" };
        self.store_song(action, song)
    }

    fn store_song(&mut self, action: &str, song: &Song) -> Result<i64> {
        let before = song.id.map(|id| self.db.song(id)).transpose()?.flatten();
        let id = self.db.save_song(song)?;
        let stored = Stored::Song(id, [before, self.db.song(id)?]);
        self.record_stored(step_name(action, &song.title), stored, |_| {});
        Ok(id)
    }

    /// Adds a copy of a song to the library, returning its id.
    pub fn duplicate_song(&mut self, id: i64) -> Result<i64> {
        let song = self.db.song(id)?.context("the song no longer exists")?;
        let copy = Song { id: None, title: format!("{} (copy)", song.title), ..song };
        self.store_song("duplicate song", &copy)
    }

    pub fn delete_song(&mut self, id: i64) -> Result<()> {
        let Some(song) = self.db.song(id)? else {
            return Ok(());
        };
        self.db.delete_song(id)?;
        let name = step_name("delete song", &song.title);
        self.record_stored(name, Stored::Song(id, [Some(song), None]), |_| {});
        Ok(())
    }

    /// Saves a presentation in the library, or a new one without an `id`.
    pub fn save_presentation(&mut self, id: Option<i64>, item: &Item) -> Result<i64> {
        let action = if id.is_some() { "edit presentation" } else { "new presentation" };
        self.store_presentation(action, id, item)
    }

    fn store_presentation(&mut self, action: &str, id: Option<i64>, item: &Item) -> Result<i64> {
        let before = id.map(|id| self.db.presentation(id)).transpose()?.flatten();
        let id = self.db.save_presentation(id, item)?;
        let stored = Stored::Presentation(id, [before, Some(item.clone())]);
        self.record_stored(step_name(action, &item.title), stored, |_| {});
        Ok(id)
    }

    pub fn duplicate_presentation(&mut self, id: i64) -> Result<i64> {
        let item = self.db.presentation(id)?.context("the presentation no longer exists")?;
        let copy = Item { title: format!("{} (copy)", item.title), ..item };
        self.store_presentation("duplicate presentation", None, &copy)
    }

    pub fn delete_presentation(&mut self, id: i64) -> Result<()> {
        let Some(item) = self.db.presentation(id)? else {
            return Ok(());
        };
        self.db.delete_presentation(id)?;
        let name = step_name("delete presentation", &item.title);
        self.record_stored(name, Stored::Presentation(id, [Some(item), None]), |_| {});
        Ok(())
    }

    /// Changes a picture, video or sound of the library, and with it whatever
    /// `follow` changes elsewhere.
    fn alter_media(
        &mut self,
        action: &str,
        id: i64,
        alter: impl FnOnce(&Database) -> Result<()>,
        follow: impl FnOnce(&mut Self, &MediaEntry),
    ) -> Result<()> {
        let before = self.db.media_entry(id)?.context("it is no longer in the library")?;
        alter(&self.db)?;
        let stored = Stored::Media(id, [Some(before.clone()), self.db.media_entry(id)?]);
        self.record_stored(step_name(action, &before.title), stored, |state| {
            follow(state, &before)
        });
        Ok(())
    }

    pub fn trim_media(&mut self, id: i64, start_ms: u64, end_ms: Option<u64>) -> Result<()> {
        self.alter_media("trim", id, |db| db.trim_media(id, start_ms, end_ms), |_, _| {})
    }

    pub fn delete_media(&mut self, id: i64) -> Result<()> {
        self.alter_media("remove", id, |db| db.delete_media(id), |_, _| {})
    }

    /// Adjusts a picture or video in the library, and wherever the schedule
    /// shows it for itself.
    pub fn adjust_media(&mut self, id: i64, adjust: Adjust) -> Result<()> {
        self.alter_media(
            "adjust",
            id,
            |db| db.adjust_media(id, adjust),
            |state, entry| state.adjust_entries(&entry.media.path, adjust),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn song(title: &str) -> Song {
        let section = Section { label: "Verse 1".into(), document: Document::from_plain("line") };
        Song { title: title.into(), sections: vec![section], ..Song::default() }
    }

    fn item(title: &str) -> Item {
        Item::from_song(&song(title), &Theme::default())
    }

    fn service(titles: &str, studio: bool) -> AppState {
        let mut state = AppState::new(Database::in_memory().unwrap());
        state.schedule = titles.split(' ').map(item).collect();
        state.prefs.studio = studio;
        state
    }

    fn titles(state: &AppState) -> String {
        state.schedule.iter().map(|item| item.title.as_str()).collect::<Vec<_>>().join(" ")
    }

    fn title(cue: &Option<Cue>) -> &str {
        cue.as_ref().map_or("", |cue| cue.item.title.as_str())
    }

    #[test]
    fn every_change_of_the_schedule_goes_back_and_forth() {
        type Change = fn(&mut AppState);
        let changes: [(&str, &str, Change); 9] = [
            ("add X", "A B C X", |state| state.add(item("X"))),
            ("add X", "A X B C", |state| state.insert(1, item("X"))),
            ("paste X", "A B X C", |state| state.paste(2, item("X"))),
            ("duplicate B", "A B B C", |state| state.duplicate(1)),
            ("delete B", "A C", |state| state.remove(1)),
            ("cut A", "B C", |state| assert_eq!(state.cut(0).unwrap().title, "A")),
            ("move A", "B C A", |state| state.reorder(0, 2)),
            ("edit Y", "A Y C", |state| state.replace(1, item("Y"))),
            ("theme of B", "A B C", |state| state.set_entry_theme(1, 3)),
        ];
        for studio in [false, true] {
            for selected in 0..3 {
                for (name, result, change) in changes {
                    let mut state = service("A B C", studio);
                    state.select(selected);
                    if studio {
                        state.go_live();
                    }
                    let look = |state: &AppState| {
                        (state.schedule.clone(), state.selected(), state.live_entry())
                    };
                    let live = title(&state.live).to_owned();
                    let before = look(&state);
                    change(&mut state);
                    let after = look(&state);
                    assert_eq!((titles(&state).as_str(), state.undoable()), (result, Some(name)));
                    for _ in 0..2 {
                        assert_eq!(state.undo().unwrap().unwrap().name, name);
                        assert!(look(&state) == before, "{name} undone with {selected}");
                        assert_eq!((state.undoable(), title(&state.live)), (None, live.as_str()));
                        assert_eq!(state.redo().unwrap().unwrap().name, name);
                        assert!(look(&state) == after, "{name} redone with {selected}");
                        assert_eq!((state.redoable(), title(&state.live)), (None, live.as_str()));
                    }
                }
            }
        }
    }

    #[test]
    fn what_was_selected_since_stays_selected() {
        for studio in [false, true] {
            let mut state = service("A B C", studio);
            state.select(0);
            state.remove(0);
            state.select(1);
            assert_eq!(state.schedule[1].title, "C");
            state.undo().unwrap();
            assert_eq!((titles(&state).as_str(), state.selected()), ("A B C", Some(2)));
            assert_eq!(title(if studio { &state.preview } else { &state.live }), "C");
            state.redo().unwrap();
            assert_eq!((titles(&state).as_str(), state.selected()), ("B C", Some(1)));
        }
    }

    #[test]
    fn a_song_from_the_library_on_the_screen_stays_there() {
        let mut state = service("A B", false);
        state.select(0);
        state.remove(0);
        state.show(item("X"));
        state.go_live();
        state.undo().unwrap();
        assert_eq!((title(&state.live), state.live_entry(), state.selected()), ("X", None, None));
        state.step_item(true);
        assert_eq!(title(&state.live), "A");
    }

    #[test]
    fn the_theme_of_one_item_reaches_the_screen_in_live_mode_only() {
        for studio in [false, true] {
            let mut state = service("A B", studio);
            state.select(0);
            state.go_live();
            let look = |state: &AppState| state.live.as_ref().unwrap().item.theme.name.clone();
            let (old, new) = (look(&state), state.themes[3].name.clone());
            state.set_entry_theme(0, 3);
            assert_eq!((state.schedule[0].theme.name == new, look(&state) == new), (true, !studio));
            assert_eq!((&state.schedule[1].theme.name, state.theme), (&old, 3));
            state.undo().unwrap();
            assert_eq!((&state.schedule[0].theme.name, look(&state)), (&old, old.clone()));

            // An item that is not selected leaves the current theme alone.
            let current = state.theme;
            state.set_entry_theme(1, 3);
            assert_eq!((state.theme, look(&state)), (current, old));
        }
    }

    #[test]
    fn songs_of_the_library_come_and_go() {
        let mut state = service("A", false);
        let new = Song { author: "Ana".into(), ccli: "42".into(), ..song("New") };
        let id = state.save_song(&new).unwrap();
        let first = state.db.song(id).unwrap().unwrap();
        let second = Song { title: "Renamed".into(), ..first.clone() };
        state.save_song(&second).unwrap();
        let copy = state.duplicate_song(id).unwrap();
        assert_eq!(state.db.song(copy).unwrap().unwrap().title, "Renamed (copy)");
        state.delete_song(id).unwrap();
        // Saving it unchanged is nothing to undo.
        state.save_song(&state.db.song(copy).unwrap().unwrap()).unwrap();
        assert_eq!(state.undoable(), Some("delete song Renamed"));

        let done = state.undo().unwrap().unwrap();
        assert_eq!((done.name.as_str(), done.song), ("delete song Renamed", Some(id)));
        assert_eq!(state.db.song(id).unwrap(), Some(second.clone()));
        assert_eq!(state.db.search_songs("line").unwrap().len(), 2);
        state.undo().unwrap();
        assert_eq!(state.db.song(copy).unwrap(), None);
        state.undo().unwrap();
        assert_eq!(state.db.song(id).unwrap(), Some(first));
        state.undo().unwrap();
        assert_eq!((state.db.song(id).unwrap(), state.undoable()), (None, None));
        assert_eq!(state.undo().unwrap(), None);
        for _ in 0..4 {
            state.redo().unwrap().unwrap();
        }
        assert_eq!((state.db.song(id).unwrap(), state.redoable()), (None, None));
        assert_eq!(state.db.all_songs().unwrap().len(), 1);
        assert_eq!(second.title, "Renamed");
    }

    #[test]
    fn presentations_and_media_come_and_go() {
        let mut state = service("A", false);
        let deck = Item::from_deck("Deck", vec![Slide::default()], &Theme::default());
        let id = state.save_presentation(None, &deck).unwrap();
        state.duplicate_presentation(id).unwrap();
        state.delete_presentation(id).unwrap();
        assert_eq!(state.db.presentations().unwrap().len(), 1);
        state.undo().unwrap();
        assert_eq!(state.db.presentation(id).unwrap(), Some(deck));
        state.undo().unwrap();
        assert_eq!(state.db.presentations().unwrap().len(), 1);

        let clip = Media::new("/tmp/clip.mp4".into(), MediaKind::Video);
        let id = state.db.add_media("Clip", &clip).unwrap();
        state.trim_media(id, 1000, Some(5000)).unwrap();
        state.adjust_media(id, Adjust { contrast: 20, ..Adjust::default() }).unwrap();
        let entry = state.db.media_entry(id).unwrap();
        state.delete_media(id).unwrap();
        assert_eq!(state.db.media().unwrap(), []);
        assert_eq!(state.undo().unwrap().unwrap().media, Some(id));
        assert_eq!(state.db.media_entry(id).unwrap(), entry);
        state.undo().unwrap();
        state.undo().unwrap();
        assert_eq!(state.db.media_entry(id).unwrap().unwrap().media, clip);
        // A time that is not allowed changes nothing.
        assert!(state.trim_media(id, 5000, Some(1000)).is_err());
        assert_eq!(state.redoable(), Some("trim Clip"));
    }

    #[test]
    fn themes_come_back_with_their_items_and_screens() {
        let mut state = service("A", false);
        state.select(0);
        state.choose_theme(1);
        let (themes, name) = (state.themes.clone(), state.themes[1].name.clone());
        let setup = ScreenSetup { theme: Some(name.clone()), ..ScreenSetup::default() };
        state.screens.insert("projector".into(), setup);

        // The one before it goes, and the current one stays the current one.
        state.remove_theme(0);
        assert_eq!((state.theme, state.current_theme()), (0, &themes[1]));
        state.undo().unwrap();
        assert_eq!((state.theme, &state.themes), (1, &themes));

        state.remove_theme(1);
        assert_eq!(state.screens["projector"].theme, None);
        state.undo().unwrap();
        assert_eq!((state.theme, &state.themes), (1, &themes));
        assert_eq!(state.screens["projector"].theme.as_ref(), Some(&name));

        state.change_theme(1, Theme { name: "Renamed".into(), ..themes[1].clone() });
        assert_eq!(state.screens["projector"].theme.as_deref(), Some("Renamed"));
        state.undo().unwrap();
        assert_eq!(state.screens["projector"].theme.as_ref(), Some(&name));
        assert_eq!((&state.schedule[0].theme, &state.themes), (&themes[1], &themes));

        state.add_theme(themes[1].clone());
        assert_eq!(state.theme, themes.len());
        state.undo().unwrap();
        assert_eq!((state.theme, &state.themes), (1, &themes));

        state.set_logo(Some("/tmp/logo.png".into()));
        state.undo().unwrap();
        assert_eq!(state.logo, None);
    }

    #[test]
    fn dragging_a_colour_is_one_step() {
        let mut state = service("A", false);
        let theme = state.themes[0].clone();
        for color in [1, 2, 3] {
            state.change_theme(0, Theme { color, ..state.themes[0].clone() });
        }
        state.change_theme(0, Theme { size: 90.0, ..state.themes[0].clone() });
        state.undo().unwrap();
        assert_eq!((state.themes[0].color, state.themes[0].size), (3, theme.size));
        state.undo().unwrap();
        assert_eq!((&state.themes[0], state.undoable()), (&theme, None));
    }

    #[test]
    fn another_schedule_starts_without_steps() {
        let mut state = service("A B", false);
        state.remove(0);
        state.undo().unwrap();
        state.remove(0);
        state.replace_schedule(vec![item("C")]);
        assert_eq!((state.undoable(), state.redoable()), (None, None));
        // A new step is the end of what could be done again.
        state.duplicate(0);
        state.undo().unwrap();
        state.reorder(0, 0);
        assert_eq!(state.redoable(), Some("duplicate C"));
        state.add(item("D"));
        assert_eq!(state.redoable(), None);
    }

    #[test]
    fn long_titles_are_cut_short() {
        assert_eq!(step_name("delete", "Amazing Grace"), "delete Amazing Grace");
        assert_eq!(step_name("delete", ""), "delete");
        assert_eq!(shortened("Größer als alles", 5), "Größe…");
        assert_eq!(shortened("one two", 4), "one…");
    }
}
