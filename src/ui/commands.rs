//! Everything the operator can do from the keyboard: names, the keys
//! EasyWorship 7 uses, and the operator's own choices.

use crate::text::editor;
use gpui_kit::{
    Action, App, BorrowAppContext, Global, KeyBinding, KeyBindingContextPredicate, Keystroke,
    OperatingSystem, component::kbd::Kbd,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Where a shortcut works. A text field always keeps the keys it needs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scope {
    /// The main window.
    Main,
    /// The song and presentation editor.
    Editor,
    /// Text being edited on a slide.
    Text,
}

impl Scope {
    /// Key context of the main window; outputs that take the keyboard use it too.
    pub const MAIN: &str = "OpenShow";
    pub const EDITOR: &str = "SlideEditor";
    const OUTSIDE_FIELDS: &str = "OpenShow && !Input";

    /// Two shortcuts may share a key only if they never work at once.
    fn overlaps(self, other: Self) -> bool {
        (self == Self::Main) == (other == Self::Main)
    }

    fn context(self, key: &Keystroke) -> &'static str {
        match (self, types(key)) {
            (Self::Main, true) => Self::OUTSIDE_FIELDS,
            (Self::Main, false) => Self::MAIN,
            (Self::Editor, true) => "SlideEditor && !Input && !RichEditor",
            (Self::Editor, false) => Self::EDITOR,
            (Self::Text, _) => editor::CONTEXT,
        }
    }
}

/// Whether a key writes or moves in a text field.
fn types(key: &Keystroke) -> bool {
    let modifiers = key.modifiers;
    let function = key.key.len() > 1
        && key.key.strip_prefix('f').is_some_and(|number| number.parse::<u8>().is_ok());
    !(modifiers.control || modifiers.alt || modifiers.platform || function)
}

macro_rules! commands {
    ($($group:literal { $($name:ident $scope:ident $id:literal $label:literal [$($key:literal),*])* })*) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub enum Command { $($($name,)*)* }

        impl Command {
            pub const ALL: &[Self] = &[$($(Self::$name,)*)*];

            /// Name in the saved settings; must never change.
            pub fn id(self) -> &'static str {
                match self { $($(Self::$name => $id,)*)* }
            }

            pub fn label(self) -> &'static str {
                match self { $($(Self::$name => $label,)*)* }
            }

            pub fn group(self) -> &'static str {
                match self { $($(Self::$name => $group,)*)* }
            }

            pub fn scope(self) -> Scope {
                match self { $($(Self::$name => Scope::$scope,)*)* }
            }

            /// The keys EasyWorship 7 uses, where it has any. Only the arrows
            /// differ: left and right turn slides, up and down change items.
            pub fn standard_keys(self) -> &'static [&'static str] {
                match self { $($(Self::$name => &[$($key),*],)*)* }
            }
        }
    };
}

commands! {
    "Live" {
        GoLive Main "go-live" "Go live" ["pagedown"]
        ClearText Main "clear-text" "Clear text" ["ctrl-shift-c"]
        Black Main "black" "Black screen" ["ctrl-b"]
        Logo Main "logo" "Show logo" ["ctrl-l"]
        SwapScreens Main "swap-screens" "Switch between output and controls" ["ctrl-space"]
        Output Main "output" "Start or stop the output" []
        SwitchRatio Main "switch-ratio" "Switch between 16:9 and 4:3" []
        PauseClip Main "pause-clip" "Pause or play video" []
        SongCredits Main "song-credits" "Show song credits" []
    }
    "Move" {
        NextSlide Main "next-slide" "Next slide" ["right"]
        PreviousSlide Main "previous-slide" "Previous slide" ["left"]
        FirstSlide Main "first-slide" "First slide" ["home"]
        LastSlide Main "last-slide" "Last slide" ["end"]
        NextItem Main "next-item" "Next item in the schedule" ["down"]
        PreviousItem Main "previous-item" "Previous item in the schedule" ["up"]
        JumpVerse Main "jump-verse" "Go to a verse: key, number, Enter" ["v"]
        JumpChorus Main "jump-chorus" "Go to a chorus: key, number, Enter" ["c"]
        JumpBridge Main "jump-bridge" "Go to a bridge: key, number, Enter" []
    }
    "Schedule" {
        Home Main "home" "Home screen" []
        NewSchedule Main "new-schedule" "New schedule" []
        OpenSchedule Main "open-schedule" "Open schedule" ["ctrl-o"]
        ClearRecent Main "clear-recent" "Clear recent schedules" []
        SaveSchedule Main "save-schedule" "Save schedule" ["ctrl-s"]
        SaveScheduleAs Main "save-schedule-as" "Save schedule as…" []
        EditItem Main "edit-item" "Edit selected item" ["ctrl-e"]
        DuplicateItem Main "duplicate-item" "Duplicate selected item" ["ctrl-d"]
        CutItem Main "cut-item" "Cut selected item" ["ctrl-x"]
        CopyItem Main "copy-item" "Copy selected item" ["ctrl-c"]
        PasteItem Main "paste-item" "Paste after the selected item" ["ctrl-v"]
        RemoveItem Main "remove-item" "Delete selected item" ["ctrl-delete"]
        ThemeForAll Main "theme-for-all" "Use the current theme for all items" []
        ThemeColors Main "theme-colors" "Use the theme's colours in the selected item" []
        UndoChange Main "undo-look" "Undo the last change" ["ctrl-z"]
        RedoChange Main "redo-change" "Redo the last change" ["ctrl-y", "ctrl-shift-z"]
    }
    "Alerts" {
        Alerts Main "alerts" "Open alerts" ["ctrl-n"]
        LiveMessage Main "live-message" "New message on the live screen" ["ctrl-m"]
        StageMessage Main "stage-message" "New message for the stage only" ["ctrl-f"]
        ChildNumber Main "child-number" "Call a child's parents" []
    }
    "Library" {
        ShowSongs Main "show-songs" "Songs" []
        ShowScriptures Main "show-scriptures" "Scriptures" []
        ShowMedia Main "show-media" "Media" []
        ShowPresentations Main "show-presentations" "Presentations" []
        ShowThemes Main "show-themes" "Themes" []
        ShowScreens Main "show-screens" "Screens" []
        NewSong Main "new-song" "New song" []
        NewPresentation Main "new-presentation" "New presentation" []
        ImportSongs Main "import-songs" "Import songs" []
        ImportBible Main "import-bible" "Import Bible" []
        ImportMedia Main "import-media" "Import pictures, video and sound" []
        ImportPresentation Main "import-presentation" "Import PowerPoint" []
        ThemesFromFiles Main "themes-from-files" "New themes from pictures or video" []
        CopyStyle Main "copy-style" "Copy the current theme's style to other themes" []
        ExportSongs Main "export-songs" "Export songs to EasyWorship" []
        UsageReport Main "usage-report" "Save song usage report" []
    }
    "View" {
        StudioMode Main "studio-mode" "Studio mode" []
        FollowSystem Main "appearance-system" "Same as the computer" []
        LightMode Main "appearance-light" "Light" []
        DarkMode Main "appearance-dark" "Dark" []
        Shortcuts Main "shortcuts" "Keyboard shortcuts" []
        Quit Main "quit" "Exit" []
    }
    "Editor" {
        SaveEdit Editor "save-edit" "Save and close" ["ctrl-s"]
        ZoomIn Editor "zoom-in" "Zoom in" ["ctrl-="]
        ZoomOut Editor "zoom-out" "Zoom out" ["ctrl--"]
        ZoomFit Editor "zoom-fit" "Fit slide to the window" ["ctrl-0"]
        ZoomFull Editor "zoom-full" "Zoom to 100%" ["ctrl-1"]
        Undo Editor "undo" "Undo" ["ctrl-z"]
        Redo Editor "redo" "Redo" ["ctrl-y", "ctrl-shift-z"]
        AddTextBox Editor "add-text-box" "Add a text box" []
        AddPicture Editor "add-picture" "Add a picture" []
        AddShape Editor "add-shape" "Add a rectangle" []
        Duplicate Editor "duplicate" "Duplicate" ["ctrl-d"]
        BringForward Editor "bring-forward" "Bring forward" ["ctrl-]"]
        SendBackward Editor "send-backward" "Send backward" ["ctrl-["]
        SplitSlide Text "split-slide" "New slide, or split at the cursor" ["ctrl-enter"]
        Indent Text "indent" "Move line right" ["tab"]
        Outdent Text "outdent" "Move line left, or make it a new slide's name" ["shift-tab"]
        InsertTab Text "insert-tab" "Insert a tab" ["ctrl-tab"]
        Bold Text "bold" "Bold" ["ctrl-b"]
        Italic Text "italic" "Italic" ["ctrl-i"]
        Underline Text "underline" "Underline" ["ctrl-u"]
        AlignLeft Text "align-left" "Align left" ["ctrl-l"]
        AlignCenter Text "align-center" "Centre" ["ctrl-e"]
        AlignRight Text "align-right" "Align right" ["ctrl-r"]
        AlignJustify Text "align-justify" "Justify" ["ctrl-j"]
    }
}

/// Keys every text field has, listed for reference.
pub const FIXED: [(&str, &str); 9] = [
    ("Copy", "Ctrl+C"),
    ("Cut", "Ctrl+X"),
    ("Paste", "Ctrl+V"),
    ("Select all", "Ctrl+A"),
    ("Go to a slide: its number, then Enter", "0 – 9"),
    ("New line", "Enter"),
    ("Editor: zoom towards the pointer", "Ctrl + scroll"),
    ("Editor: move around the slide", "Space + drag"),
    ("Editor: nudge or delete the selected object", "Arrows, Delete"),
];

/// Runs a command of the main window or the editor.
#[derive(Clone, Debug, PartialEq, Action)]
#[action(namespace = openshow, no_json)]
pub struct Run(pub Command);

impl Command {
    pub fn action(self) -> Box<dyn Action> {
        match self {
            Self::Indent => Box::new(editor::Indent),
            Self::Outdent => Box::new(editor::Outdent),
            Self::InsertTab => Box::new(editor::InsertTab),
            Self::SplitSlide => Box::new(editor::SplitSlide),
            Self::Bold => Box::new(editor::ToggleBold),
            Self::Italic => Box::new(editor::ToggleItalic),
            Self::Underline => Box::new(editor::ToggleUnderline),
            Self::AlignLeft => Box::new(editor::AlignLeft),
            Self::AlignCenter => Box::new(editor::AlignCenter),
            Self::AlignRight => Box::new(editor::AlignRight),
            Self::AlignJustify => Box::new(editor::AlignJustify),
            _ => Box::new(Run(self)),
        }
    }

    /// Whether a text field that has the keyboard is meant instead, even if
    /// it has no use for the key right now.
    fn leaves_fields_alone(self) -> bool {
        use Command::*;
        matches!(
            self,
            EditItem
                | DuplicateItem
                | CutItem
                | CopyItem
                | PasteItem
                | RemoveItem
                | UndoChange
                | RedoChange
        )
    }

    fn context(self, key: &Keystroke) -> &'static str {
        match self.leaves_fields_alone() {
            true => Scope::OUTSIDE_FIELDS,
            false => self.scope().context(key),
        }
    }

    pub fn by_id(id: &str) -> Option<Self> {
        Self::ALL.iter().copied().find(|command| command.id() == id)
    }
}

const SYSTEM: OperatingSystem =
    if cfg!(windows) { OperatingSystem::Windows } else { OperatingSystem::Linux };

fn parse(key: &str) -> Option<Keystroke> {
    Keystroke::parse_with_os(key, SYSTEM).ok().filter(|key| !key.key.is_empty())
}

/// How a key is written on buttons and in menus.
pub fn key_label(key: &str) -> String {
    parse(key).map_or_else(|| key.to_owned(), |key| Kbd::format(&key))
}

/// A pressed key in the form it is saved in.
pub fn key_name(key: &Keystroke) -> String {
    Keystroke { key_char: None, ..key.clone() }.unparse(SYSTEM)
}

/// The operator's choices, by command. Commands that are missing here have
/// their standard keys.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Choices(BTreeMap<String, Vec<String>>);

impl Choices {
    pub fn keys(&self, command: Command) -> Vec<String> {
        match self.0.get(command.id()) {
            Some(keys) => keys.clone(),
            None => command.standard_keys().iter().map(|key| (*key).to_owned()).collect(),
        }
    }

    pub fn is_standard(&self, command: Command) -> bool {
        !self.0.contains_key(command.id())
    }

    pub fn all_standard(&self) -> bool {
        self.0.is_empty()
    }

    fn set(&mut self, command: Command, keys: Vec<String>) {
        if keys == command.standard_keys() {
            self.0.remove(command.id());
        } else {
            self.0.insert(command.id().to_owned(), keys);
        }
    }

    /// The command that would react to `key` where `command` works.
    pub fn owner(&self, key: &str, command: Command) -> Option<Command> {
        Command::ALL.iter().copied().find(|other| {
            *other != command
                && other.scope().overlaps(command.scope())
                && self.keys(*other).iter().any(|used| used == key)
        })
    }

    /// Gives `key` to `command`, taking it from whichever command had it.
    pub fn assign(&mut self, command: Command, key: &str) {
        while let Some(owner) = self.owner(key, command) {
            self.release(owner, key);
        }
        let mut keys = self.keys(command);
        if !keys.iter().any(|used| used == key) {
            keys.push(key.to_owned());
        }
        self.set(command, keys);
    }

    pub fn release(&mut self, command: Command, key: &str) {
        let mut keys = self.keys(command);
        keys.retain(|used| used != key);
        self.set(command, keys);
    }

    /// Back to the standard keys, which other commands may have taken over.
    pub fn reset(&mut self, command: Command) {
        self.0.remove(command.id());
        for key in command.standard_keys() {
            self.assign(command, key);
        }
    }

    pub fn reset_all(&mut self) {
        self.0.clear();
    }

    /// Drops what an older or damaged library may hold.
    fn checked(mut self) -> Self {
        self.0.retain(|id, _| Command::by_id(id).is_some());
        for keys in self.0.values_mut() {
            keys.retain(|key| parse(key).is_some());
        }
        // A key the operator chose stays theirs when a new version gives it to
        // another command.
        for (id, keys) in self.0.clone() {
            let Some(command) = Command::by_id(&id) else { continue };
            for key in keys {
                while let Some(owner) =
                    self.owner(&key, command).filter(|owner| self.is_standard(*owner))
                {
                    self.release(owner, &key);
                }
            }
        }
        self
    }
}

/// The keys in force.
pub struct Keys {
    pub choices: Choices,
    /// What the text fields and menus themselves need.
    base: Vec<KeyBinding>,
}

impl Global for Keys {}

/// Must run after everything else has bound its keys.
pub fn init(choices: Choices, cx: &mut App) {
    let base = cx.key_bindings().borrow().bindings().cloned().collect();
    cx.set_global(Keys { choices: choices.checked(), base });
    bind(cx);
}

/// Changes the keys everywhere at once and returns them for saving.
pub fn change(cx: &mut App, change: impl FnOnce(&mut Choices)) -> Choices {
    cx.update_global::<Keys, _>(|keys, _| change(&mut keys.choices));
    bind(cx);
    cx.global::<Keys>().choices.clone()
}

fn bind(cx: &mut App) {
    let keys = cx.global::<Keys>();
    let mut bindings = keys.base.clone();
    for &command in Command::ALL {
        for key in keys.choices.keys(command) {
            let Some(stroke) = parse(&key) else { continue };
            let context = command.context(&stroke);
            let context = KeyBindingContextPredicate::parse(context).expect("contexts are valid");
            let context = Some(context.into());
            let binding = KeyBinding::load(&key, command.action(), context, false, None, cx);
            bindings.extend(binding);
        }
    }
    cx.clear_key_bindings();
    cx.bind_keys(bindings);
}

/// The first key of a command, for menus and tooltips.
pub fn hint(command: Command, cx: &App) -> Option<String> {
    let keys = cx.try_global::<Keys>()?.choices.keys(command);
    keys.first().map(|key| key_label(key))
}

#[cfg(test)]
mod tests {
    // Named imports: GPUI's glob would shadow the built-in `#[test]`.
    use super::{Choices, Command, Scope, key_label, parse, types};

    #[test]
    fn standard_keys_are_valid_and_distinct() {
        let choices = Choices::default();
        for &command in Command::ALL {
            for key in command.standard_keys() {
                assert!(parse(key).is_some(), "{key}");
                assert_eq!(choices.owner(key, command), None, "{key} is used twice");
            }
            let same = Command::ALL.iter().filter(|other| other.id() == command.id());
            assert_eq!(same.count(), 1, "{} is used twice", command.id());
        }
    }

    #[test]
    fn a_key_moves_from_one_command_to_another() {
        let mut choices = Choices::default();
        assert_eq!(choices.owner("ctrl-b", Command::Logo), Some(Command::Black));
        choices.assign(Command::Logo, "ctrl-b");
        assert_eq!(choices.keys(Command::Logo), ["ctrl-l", "ctrl-b"]);
        assert!(choices.keys(Command::Black).is_empty());
        // The editor keeps its own Ctrl+B.
        assert_eq!(choices.keys(Command::Bold), ["ctrl-b"]);

        choices.reset(Command::Black);
        assert_eq!(choices.keys(Command::Black), ["ctrl-b"]);
        assert_eq!(choices.keys(Command::Logo), ["ctrl-l"]);
        assert!(choices.all_standard());
    }

    #[test]
    fn unknown_commands_and_keys_are_forgotten() {
        let saved = r#"{"go-live":["enter","ctrl-"],"no-such":["a"]}"#;
        let choices: Choices = serde_json::from_str(saved).unwrap();
        let choices = choices.checked();
        assert_eq!(choices.keys(Command::GoLive), ["enter"]);
        assert_eq!(serde_json::to_string(&choices).unwrap(), r#"{"go-live":["enter"]}"#);
    }

    #[test]
    fn chosen_keys_win_over_new_standard_ones() {
        // Saved when the arrows up and down still turned slides.
        let saved = r#"{"next-slide":["down","space"],"output":["f11"]}"#;
        let choices: Choices = serde_json::from_str(saved).unwrap();
        let choices = choices.checked();
        assert_eq!(choices.keys(Command::NextSlide), ["down", "space"]);
        assert!(choices.keys(Command::NextItem).is_empty());
        assert_eq!(choices.keys(Command::PreviousItem), ["up"]);
        assert_eq!(choices.keys(Command::Output), ["f11"]);
    }

    #[test]
    fn text_fields_keep_the_keys_they_need() {
        let key = |name: &str| parse(name).unwrap();
        for name in ["v", "space", "home", "shift-tab", "1", "f"] {
            assert!(types(&key(name)), "{name}");
            assert!(Scope::Main.context(&key(name)).contains("!Input"), "{name}");
        }
        for name in ["ctrl-b", "alt-f", "f5", "f12"] {
            assert!(!types(&key(name)), "{name}");
        }
    }

    #[test]
    fn keys_of_the_schedule_mean_the_text_in_a_field() {
        for command in [Command::CutItem, Command::CopyItem, Command::UndoChange] {
            for name in command.standard_keys() {
                assert!(command.context(&parse(name).unwrap()).contains("!Input"), "{name}");
            }
        }
        // Whoever chose another key for something keeps it.
        let saved = r#"{"logo":["ctrl-x"]}"#;
        let choices = serde_json::from_str::<Choices>(saved).unwrap().checked();
        assert_eq!(choices.keys(Command::Logo), ["ctrl-x"]);
        assert!(choices.keys(Command::CutItem).is_empty());
    }

    #[test]
    fn keys_are_written_as_on_the_keyboard() {
        assert_eq!(key_label("ctrl-delete"), "Ctrl+Delete");
        assert_eq!(key_label("pagedown"), "Page Down");
        assert_eq!(key_label("ctrl--"), "Ctrl+-");
    }
}
