//! What a right click offers. It never selects anything, as that would show
//! an item to everyone in Live mode: each menu names what it is about, and
//! every choice in it is about that.

use super::*;
use crate::app::shortened;
use gpui_kit::component::menu::PopupMenu;

/// Longer names would make a menu wider than what it offers.
const NAME: usize = 40;

/// Something in the library that is about to be deleted.
pub(super) enum Doomed {
    Song(i64, String),
    Presentation(i64, String),
}

fn named(menu: PopupMenu, name: &str) -> PopupMenu {
    menu.label(shortened(name, NAME))
}

/// Everything there is to read on a slide.
fn words_of(slide: &Slide) -> String {
    let texts = slide.documents().map(|document| document.to_plain().trim().to_owned());
    texts.filter(|text| !text.is_empty()).collect::<Vec<_>>().join("\n\n")
}

impl Shell {
    pub(super) fn entry_menu(
        index: usize,
        cx: &Context<Self>,
    ) -> impl Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu + use<> {
        let shell = cx.entity();
        move |menu, window, cx| {
            let this = shell.read(cx);
            let state = this.state.read(cx);
            let Some(item) = state.schedule.get(index) else {
                return menu;
            };
            let (own_look, own_colors) = (item.has_own_look(), item.has_own_colors());
            let (editable, copied) = (item.editable(), this.copied.is_some());
            let current = item.theme.name.clone();
            let themes: Vec<String> = state.themes.iter().map(|theme| theme.name.clone()).collect();
            let menu = named(menu, &item.title)
                .item(
                    choice(&shell, "pencil", "Edit", move |this: &mut Self, window, cx| {
                        this.edit_entry(index, window, cx)
                    })
                    .action(Command::EditItem.action())
                    .disabled(!editable),
                )
                .item(
                    choice(&shell, "copy-plus", "Duplicate", move |this: &mut Self, _, cx| {
                        this.duplicate_entry(index, cx)
                    })
                    .action(Command::DuplicateItem.action()),
                )
                .separator()
                .item(
                    choice(&shell, "scissors", "Cut", move |this: &mut Self, _, cx| {
                        this.cut_entry(index, cx)
                    })
                    .action(Command::CutItem.action()),
                )
                .item(
                    choice(&shell, "copy", "Copy", move |this: &mut Self, _, cx| {
                        this.copy_entry(index, cx)
                    })
                    .action(Command::CopyItem.action()),
                )
                .item(
                    choice(
                        &shell,
                        "clipboard-paste",
                        "Paste after",
                        move |this: &mut Self, _, cx| this.paste_entry(Some(index), cx),
                    )
                    .action(Command::PasteItem.action())
                    .disabled(!copied),
                )
                .separator();
            let menu = if own_look {
                // Pictures and imported slides bring their own.
                menu.item(
                    choice(&shell, "palette", "Change theme", |_: &mut Self, _, _| {})
                        .disabled(true),
                )
            } else {
                let shell = shell.clone();
                let icon = Some(menu_icon("palette"));
                menu.submenu_with_icon(icon, "Change theme", window, cx, move |menu, _, _| {
                    let themes = themes.iter().enumerate();
                    themes.fold(menu.scrollable(true), |menu, (at, name)| {
                        let act = move |this: &mut Self, _: &mut Window, cx: &mut Context<Self>| {
                            this.change(cx, |state| state.set_entry_theme(index, at))
                        };
                        menu.item(plain_choice(&shell, name.clone(), act).checked(*name == current))
                    })
                })
            };
            menu.item(
                choice(
                    &shell,
                    "droplet",
                    "Use the theme's colours",
                    move |this: &mut Self, _, cx| this.use_theme_colors(index, cx),
                )
                .disabled(!own_colors),
            )
            .separator()
            .item(
                choice(&shell, "trash", "Delete", move |this: &mut Self, _, cx| {
                    this.change(cx, |state| state.remove(index))
                })
                .action(Command::RemoveItem.action())
                .danger(),
            )
        }
    }

    /// For the part of the schedule without entries.
    pub(super) fn schedule_menu(
        cx: &Context<Self>,
    ) -> impl Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu + use<> {
        let shell = cx.entity();
        move |menu, _, cx| {
            let copied = shell.read(cx).copied.is_some();
            menu.item(
                choice(&shell, "clipboard-paste", "Paste", |this: &mut Self, _, cx| {
                    this.paste_entry(None, cx)
                })
                .action(Command::PasteItem.action())
                .disabled(!copied),
            )
            .separator()
            .item(Self::command_choice(&shell, "music", Command::NewSong))
            .item(Self::command_choice(
                &shell,
                "presentation",
                Command::NewPresentation,
            ))
        }
    }

    fn command_choice(
        shell: &Entity<Self>,
        glyph: &'static str,
        command: Command,
    ) -> PopupMenuItem {
        choice(shell, glyph, command.label(), move |this: &mut Self, window, cx| {
            this.run(command, window, cx)
        })
        .action(command.action())
    }

    pub(super) fn song_menu(
        id: i64,
        title: SharedString,
        cx: &Context<Self>,
    ) -> impl Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu + use<> {
        let shell = cx.entity();
        move |menu, _, _| {
            let doomed = title.to_string();
            named(menu, &title)
                .item(choice(&shell, "play", "Go live", move |this: &mut Self, _, cx| {
                    if this.preview_song(id, cx) {
                        this.change(cx, AppState::go_live);
                    }
                }))
                .item(choice(
                    &shell,
                    "plus",
                    "Add to the schedule",
                    move |this: &mut Self, _, cx| this.schedule_song(id, cx),
                ))
                .separator()
                .item(Self::command_choice(&shell, "music", Command::NewSong))
                .item(choice(&shell, "pencil", "Edit", move |this: &mut Self, window, cx| {
                    this.edit_library_song(id, window, cx)
                }))
                .item(choice(&shell, "copy-plus", "Duplicate", move |this: &mut Self, _, cx| {
                    this.duplicate_song(id, cx)
                }))
                .separator()
                .item(
                    choice(&shell, "trash", "Delete…", move |this: &mut Self, window, cx| {
                        let doomed = Doomed::Song(id, doomed.clone());
                        this.open_overlay(Overlay::Delete(doomed), window, cx)
                    })
                    .danger(),
                )
        }
    }

    pub(super) fn deck_menu(
        id: i64,
        cx: &Context<Self>,
    ) -> impl Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu + use<> {
        let shell = cx.entity();
        move |menu, _, cx| {
            let decks = &shell.read(cx).presentations;
            let Some((_, item)) = decks.iter().find(|(known, _)| *known == id) else {
                return menu;
            };
            let (shown, added, doomed) = (item.clone(), item.clone(), item.title.clone());
            named(menu, &item.title)
                .item(choice(&shell, "play", "Go live", move |this: &mut Self, _, cx| {
                    let item = shown.clone();
                    this.change(cx, |state| {
                        state.show(item);
                        state.go_live();
                    })
                }))
                .item(choice(
                    &shell,
                    "plus",
                    "Add to the schedule",
                    move |this: &mut Self, _, cx| this.add_to_schedule(added.clone(), cx),
                ))
                .separator()
                .item(Self::command_choice(&shell, "presentation", Command::NewPresentation))
                .item(choice(&shell, "pencil", "Edit", move |this: &mut Self, window, cx| {
                    this.edit_presentation(id, window, cx)
                }))
                .item(choice(&shell, "copy-plus", "Duplicate", move |this: &mut Self, _, cx| {
                    let copy = this.keep(cx, |state| state.duplicate_presentation(id));
                    this.report(copy, cx);
                    this.load_media(cx);
                }))
                .separator()
                .item(
                    choice(&shell, "trash", "Delete…", move |this: &mut Self, window, cx| {
                        let doomed = Doomed::Presentation(id, doomed.clone());
                        this.open_overlay(Overlay::Delete(doomed), window, cx)
                    })
                    .danger(),
                )
        }
    }

    pub(super) fn media_menu(
        id: i64,
        cx: &Context<Self>,
    ) -> impl Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu + use<> {
        let shell = cx.entity();
        move |menu, _, cx| {
            let this = shell.read(cx);
            let Some(entry) = this.media.iter().find(|entry| entry.id == id) else {
                return menu;
            };
            let item =
                Item::from_media(entry.title.clone(), Kind::Media, vec![entry.media.clone()]);
            let (kind, media) = (entry.media.kind, entry.media.clone());
            let is_logo = this.state.read(cx).logo.as_ref() == Some(&entry.media.path);
            let menu = named(menu, &entry.title)
                .item(choice(&shell, "play", "Go live", move |this: &mut Self, window, cx| {
                    this.select_media(id, window, cx);
                    this.change(cx, AppState::go_live);
                }))
                .item(choice(
                    &shell,
                    "plus",
                    "Add to the schedule",
                    move |this: &mut Self, _, cx| this.add_to_schedule(item.clone(), cx),
                ))
                .separator();
            let menu = match kind {
                MediaKind::Audio => menu,
                _ => menu
                    .item(choice(
                        &shell,
                        "sliders-horizontal",
                        "Adjust…",
                        move |this: &mut Self, window, cx| {
                            this.adjust(&media, Adjusted::Media(id), window, cx)
                        },
                    ))
                    .item(choice(
                        &shell,
                        "palette",
                        "Use as background",
                        move |this: &mut Self, window, cx| this.use_as_background(id, window, cx),
                    )),
            };
            let menu = match kind {
                MediaKind::Image => menu.item(
                    choice(
                        &shell,
                        if is_logo { "check" } else { "church" },
                        "Use as logo",
                        move |this: &mut Self, window, cx| this.use_as_logo(id, window, cx),
                    )
                    .checked(is_logo),
                ),
                _ => menu,
            };
            let menu = if kind == MediaKind::Audio { menu } else { menu.separator() };
            menu.item(
                choice(&shell, "trash", "Remove", move |this: &mut Self, _, cx| {
                    this.delete_media(id, cx)
                })
                .danger(),
            )
        }
    }

    pub(super) fn theme_menu(
        index: usize,
        cx: &Context<Self>,
    ) -> impl Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu + use<> {
        let shell = cx.entity();
        move |menu, _, cx| {
            let state = shell.read(cx).state.read(cx);
            let Some(theme) = state.themes.get(index) else {
                return menu;
            };
            let several = state.themes.len() > 1;
            let copy = theme.clone();
            named(menu, &theme.name)
                .item(choice(&shell, "palette", "Use", move |this: &mut Self, window, cx| {
                    this.configure(window, cx, |state| state.choose_theme(index))
                }))
                .item(choice(
                    &shell,
                    "list-checks",
                    "Use for all items",
                    move |this: &mut Self, _, cx| this.use_theme_for_all(index, cx),
                ))
                .separator()
                .item(choice(
                    &shell,
                    "copy-plus",
                    "Duplicate",
                    move |this: &mut Self, window, cx| {
                        this.configure(window, cx, |state| state.add_theme(copy.clone()))
                    },
                ))
                .item(
                    choice(
                        &shell,
                        "paintbrush",
                        "Copy style…",
                        move |this: &mut Self, window, cx| this.open_copy_style(index, window, cx),
                    )
                    .disabled(!several),
                )
                .separator()
                .item(
                    choice(&shell, "trash", "Delete", move |this: &mut Self, window, cx| {
                        this.configure(window, cx, |state| state.remove_theme(index))
                    })
                    .disabled(!several)
                    .danger(),
                )
        }
    }

    /// For a slide in Live or Preview.
    pub(super) fn slide_menu(
        live: bool,
        index: usize,
        cx: &Context<Self>,
    ) -> impl Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu + use<> {
        let shell = cx.entity();
        move |menu, _, cx| {
            let state = shell.read(cx).state.read(cx);
            let cue = if live { &state.live } else { &state.preview };
            let Some((cue, slide)) =
                cue.as_ref().and_then(|cue| Some((cue, cue.item.slides.get(index)?)))
            else {
                return menu;
            };
            let entry = if live { state.live_entry() } else { state.selected() };
            let entry = entry.filter(|entry| state.schedule[*entry].editable());
            let words = words_of(slide);
            let name = match slide.label.trim() {
                "" => format!("Slide {}", index + 1),
                label if label == cue.item.title => label.to_owned(),
                label => format!("{}  ·  {label}", shortened(&cue.item.title, NAME / 2)),
            };
            let menu = named(menu, &name);
            let menu = if live {
                menu
            } else {
                menu.item(choice(
                    &shell,
                    "play",
                    "Go live from here",
                    move |this: &mut Self, _, cx| {
                        this.change(cx, |state| {
                            if let Some(cue) = &mut state.preview {
                                cue.slide = index;
                            }
                            state.go_live();
                        })
                    },
                ))
            };
            menu.item(
                choice(&shell, "pencil", "Edit item", move |this: &mut Self, window, cx| {
                    if let Some(entry) = entry {
                        this.edit_entry(entry, window, cx);
                    }
                })
                .disabled(entry.is_none()),
            )
            .item(
                choice(&shell, "copy", "Copy words", {
                    let words = words.clone();
                    move |_: &mut Self, _, cx| {
                        cx.write_to_clipboard(ClipboardItem::new_string(words.clone()))
                    }
                })
                .disabled(words.is_empty()),
            )
        }
    }

    /// For one of the last schedules on the home screen.
    pub(super) fn file_menu(
        path: PathBuf,
        cx: &Context<Self>,
    ) -> impl Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu + use<> {
        let shell = cx.entity();
        move |menu, _, _| {
            let name = path.file_stem().unwrap_or_default().to_string_lossy();
            let (opened, forgotten) = (path.clone(), path.clone());
            named(menu, &name)
                .item(choice(&shell, "folder-open", "Open", move |this: &mut Self, _, cx| {
                    this.open_recent(opened.clone(), cx)
                }))
                .separator()
                .item(choice(&shell, "x", "Take off this list", move |this: &mut Self, _, cx| {
                    this.forget(&forgotten, cx)
                }))
        }
    }

    pub(super) fn copy_entry(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(item) = self.state.read(cx).schedule.get(index).cloned() else {
            return;
        };
        self.note(format!("Copied “{}”", item.title), cx);
        self.copied = Some(item);
    }

    pub(super) fn cut_entry(&mut self, index: usize, cx: &mut Context<Self>) {
        let mut cut = None;
        self.change(cx, |state| cut = state.cut(index));
        if let Some(item) = cut {
            self.note(format!("Cut “{}”", item.title), cx);
            self.copied = Some(item);
        }
    }

    /// Pastes after this entry, or at the end.
    pub(super) fn paste_entry(&mut self, after: Option<usize>, cx: &mut Context<Self>) {
        let Some(item) = self.copied.clone() else {
            return self.note("Copy or cut an item of the schedule first", cx);
        };
        let index = after.map_or(self.state.read(cx).schedule.len(), |index| index + 1);
        self.change(cx, |state| state.paste(index, item));
        self.schedule_scroll.0.scroll_to_item(index);
    }

    pub(super) fn duplicate_entry(&mut self, index: usize, cx: &mut Context<Self>) {
        self.change(cx, |state| state.duplicate(index));
        self.schedule_scroll.0.scroll_to_item(index + 1);
    }

    fn duplicate_song(&mut self, id: i64, cx: &mut Context<Self>) {
        let copy = self.keep(cx, |state| state.duplicate_song(id));
        let Some(copy) = self.report(copy, cx) else {
            return;
        };
        self.find_songs(cx);
        self.song = Some(copy);
        if let Some(row) = self.songs.iter().position(|song| song.id == copy) {
            self.song_scroll.scroll_to_item(row, ScrollStrategy::Center);
            self.note(format!("Added “{}”", self.songs[row].title), cx);
        }
    }

    pub(super) fn delete_media(&mut self, id: i64, cx: &mut Context<Self>) {
        let deleted = self.keep(cx, |state| state.delete_media(id));
        self.report(deleted, cx);
        self.load_media(cx);
    }

    pub(super) fn delete_dialog(&self, doomed: &Doomed, cx: &Context<Self>) -> impl IntoElement {
        let (Doomed::Song(id, title) | Doomed::Presentation(id, title)) = doomed;
        let (id, is_song) = (*id, matches!(doomed, Doomed::Song(..)));
        let key = commands::hint(Command::UndoChange, cx);
        let undo = key.map_or(String::new(), |key| {
            format!(" {key} brings it back until you open another schedule or close OpenShow.")
        });
        let text = format!(
            "It will be gone from the library. Items in schedules stay, as they have a copy of \
             their own.{undo}"
        );
        let content =
            div().child(div().px_5().pb_5().text_sm().child(text)).child(
                dialog_buttons()
                    .child(outlined(button("keep-it", None, "Cancel", false)).on_click(
                        cx.listener(|this, _, window, cx| this.close_overlay(window, cx)),
                    ))
                    .child(button("delete-it", None, "Delete", true).on_click(cx.listener(
                        move |this, _, window, cx| {
                            this.close_overlay(window, cx);
                            let deleted = this.keep(cx, |state| match is_song {
                                true => state.delete_song(id),
                                false => state.delete_presentation(id),
                            });
                            this.report(deleted, cx);
                            this.find_songs(cx);
                            this.load_media(cx);
                        },
                    ))),
            );
        dialog(format!("Delete “{}”?", shortened(title, NAME)), 460.0, content)
    }

    /// Takes back the last change, or does it again.
    pub(super) fn travel(&mut self, back: bool, window: &mut Window, cx: &mut Context<Self>) {
        let setup = |state: &AppState| (state.themes.clone(), state.logo.clone());
        let before = setup(self.state.read(cx));
        let mut done = Ok(None);
        self.change(cx, |state| done = if back { state.undo() } else { state.redo() });
        let Some(done) = self.report(done, cx) else {
            return;
        };
        let Some(done) = done else {
            return self.note(if back { "Nothing to undo" } else { "Nothing to redo" }, cx);
        };
        if setup(self.state.read(cx)) != before {
            // Saves them, too.
            self.configure(window, cx, |_| {});
        }
        if let Some(id) = done.song {
            self.find_songs(cx);
            let there = self.state.read(cx).db.song(id).is_ok_and(|song| song.is_some());
            let state = self.state.read(cx);
            let prepared = state.library_cue().is_some_and(|cue| cue.item.song == Some(id));
            if there && prepared {
                self.preview_song(id, cx);
            }
        }
        if done.presentation || done.media.is_some() {
            self.load_media(cx);
        }
        if let Some(id) = done.media.filter(|id| self.media_selected == Some(*id)) {
            let path =
                self.media.iter().find(|entry| entry.id == id).map(|it| it.media.path.clone());
            let shown = self.state.read(cx).library_cue().and_then(|cue| cue.current());
            let shown =
                shown.and_then(|slide| slide.media.as_ref()).map(|media| media.path.clone());
            if path.is_some() && path == shown {
                self.select_media(id, window, cx);
            }
        }
        self.note(format!("{}: {}", if back { "Undone" } else { "Redone" }, done.name), cx);
    }
}
