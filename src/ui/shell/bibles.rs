//! The Bibles in the library: choosing, importing, renaming and removing
//! them, and finding verses.

use super::*;
use crate::{
    db::{Database, bibles::free_abbreviation},
    import::bible_file::{self, BibleFile, language_code, language_name},
};
use anyhow::Context as _;
use gpui_kit::component::menu::PopupMenu;

/// How many missing parts are named one by one.
const NAMED_GAPS: usize = 6;

/// What a Bible is called, to be checked by the operator.
pub(super) struct BibleForm {
    name: Entity<InputState>,
    abbreviation: Entity<InputState>,
    language: Entity<InputState>,
    copyright: Entity<InputState>,
    purpose: Purpose,
    problem: Option<SharedString>,
    _events: Vec<Subscription>,
}

enum Purpose {
    Import {
        license: String,
        verses: Vec<ImportedVerse>,
        /// What was found: how much of it, and what is missing.
        found: SharedString,
        missing: Option<SharedString>,
        /// Read from the same files, to be asked about after this one.
        next: Vec<BibleFile>,
    },
    Rename(Bible),
}

impl BibleForm {
    /// The cursor starts in the name.
    pub fn focus(&self, window: &mut Window, cx: &mut App) {
        self.name.update(cx, |name, cx| name.focus(window, cx));
    }
}

impl Shell {
    pub(super) fn load_bibles(&mut self, cx: &mut Context<Self>) {
        let bibles = self.state.read(cx).db.bibles();
        let Some(bibles) = self.report(bibles, cx) else { return };
        // A Bible that was replaced by a newer copy stays chosen.
        let named = |id: &i64| self.bibles.iter().find(|bible| bible.id == *id);
        let chosen: Vec<(i64, String)> = match self.versions.is_empty() {
            true => self.state.read(cx).prefs.bibles.iter().map(|it| (0, it.clone())).collect(),
            false => {
                let versions = self.versions.iter().filter_map(named);
                versions.map(|bible| (bible.id, bible.abbreviation.clone())).collect()
            }
        };
        let known = |(id, name): &(i64, String)| {
            let same = bibles.iter().find(|bible| bible.id == *id);
            same.or_else(|| bibles.iter().find(|bible| bible.abbreviation == *name))
        };
        self.versions = chosen.iter().filter_map(known).map(|bible| bible.id).take(2).collect();
        self.versions.dedup();
        if self.versions.is_empty() {
            self.versions.extend(bibles.first().map(|bible| bible.id));
        }
        self.bibles = bibles;
    }

    /// Runs after the operator has seen the licence of an offered Bible.
    fn add_bible(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.offer = None;
        cx.notify();
        let Source::Download(url) = OFFERS[index].source else {
            return self.choose_bibles(Some(index), window, cx);
        };
        self.status = Some(format!("Downloading {}…", OFFERS[index].abbreviation).into());
        let work = cx.background_spawn(async move { catalog::download(url) });
        cx.spawn_in(window, async move |this, cx| {
            let verses = work.await;
            let _ = this.update_in(cx, |this, window, cx| {
                if let Some(verses) = this.report(verses, cx) {
                    this.store_bible(OFFERS[index].bible(), verses, Vec::new(), window, cx);
                }
            });
        })
        .detach();
    }

    /// Saves a Bible and then asks about the `next` ones. Saving takes a
    /// second or two, in which the screens must not stand still.
    fn store_bible(
        &mut self,
        bible: Bible,
        verses: Vec<ImportedVerse>,
        next: Vec<BibleFile>,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        self.status = Some(format!("Saving {}…", bible.abbreviation).into());
        cx.notify();
        let library = self.state.read(cx).db.path();
        let work = cx.background_spawn(async move {
            let library = library.context("the library is not in a file")?;
            Database::open_beside(&library)?.save_bible(&bible, &verses)?;
            anyhow::Ok(format!("{} added: {} verses", bible.abbreviation, grouped(verses.len())))
        });
        cx.spawn_in(window, async move |this, cx| {
            let saved = work.await;
            let _ = this.update_in(cx, |this, window, cx| {
                if let Some(added) = this.report(saved, cx) {
                    this.status = Some(added.into());
                    this.load_bibles(cx);
                    this.remember_versions(cx);
                    this.find_verses(cx);
                }
                if !next.is_empty() {
                    this.ask_about(next, None, window, cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn import_bible(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.show_tab(Tab::Scriptures, cx);
        self.choose_bibles(None, window, cx);
    }

    /// Reads the chosen files and asks about every Bible in them. `offer` is
    /// the translation the operator is adding, if it is one from the list.
    fn choose_bibles(&mut self, offer: Option<usize>, window: &Window, cx: &mut Context<Self>) {
        self.choose_files(true, window, cx, move |this, paths, window, cx| {
            this.status = Some("Reading the Bible…".into());
            cx.notify();
            let work = cx.background_spawn(async move { bible_file::read(&paths) });
            cx.spawn_in(window, async move |this, cx| {
                let (bibles, problems) = work.await;
                let _ = this.update_in(cx, |this, window, cx| {
                    this.status = (!problems.is_empty()).then(|| problems.join("; ").into());
                    cx.notify();
                    this.ask_about(bibles, offer, window, cx);
                });
            })
            .detach();
        });
    }

    /// Shows the form for the first of these Bibles.
    fn ask_about(
        &mut self,
        mut bibles: Vec<BibleFile>,
        offer: Option<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if bibles.is_empty() {
            return self.close_overlay(window, cx);
        }
        let file = bibles.remove(0);
        let gaps = file.gaps();
        let found = format!(
            "{} {}, {} verses{}, from a {} file",
            file.books(),
            if file.books() == 1 { "book" } else { "books" },
            grouped(file.verses.len()),
            if gaps.is_empty() { ", nothing missing" } else { "" },
            file.format,
        );
        let mut missing = Vec::new();
        if !gaps.is_empty() {
            let mut text = format!("Missing: {}", gaps[..gaps.len().min(NAMED_GAPS)].join(", "));
            if gaps.len() > NAMED_GAPS {
                text += &format!(" and {} more", grouped(gaps.len() - NAMED_GAPS));
            }
            missing.push(text + ". Some translations leave out verses on purpose.");
        }
        if !file.unknown.is_empty() {
            missing.push(format!("Left out, not among the 66 books: {}.", file.unknown.join(", ")));
        }
        let bible = match offer {
            Some(index) => OFFERS[index].bible(),
            None => Bible {
                id: 0,
                abbreviation: file.abbreviation,
                name: file.name,
                language: file.language,
                license: "Imported from the church's own file".into(),
                attribution: file.copyright,
            },
        };
        let purpose = Purpose::Import {
            license: bible.license.clone(),
            verses: file.verses,
            found: found.into(),
            missing: (!missing.is_empty()).then(|| missing.join(" ").into()),
            next: bibles,
        };
        self.open_bible_form(&bible, purpose, window, cx);
    }

    fn rename_bible(&mut self, bible: Bible, window: &mut Window, cx: &mut Context<Self>) {
        self.open_bible_form(&bible.clone(), Purpose::Rename(bible), window, cx);
    }

    fn open_bible_form(
        &mut self,
        bible: &Bible,
        purpose: Purpose,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut field = |value: &str, placeholder: &'static str| {
            cx.new(|cx| {
                InputState::new(window, cx).placeholder(placeholder).default_value(value.to_owned())
            })
        };
        let form = BibleForm {
            name: field(&bible.name, "New Living Translation"),
            abbreviation: field(&bible.abbreviation, "NLT"),
            language: field(language_name(&bible.language), "English"),
            copyright: field(&bible.attribution, "© and the year, or Public domain"),
            purpose,
            problem: None,
            _events: Vec::new(),
        };
        let fields = [&form.name, &form.abbreviation, &form.language, &form.copyright];
        let events = fields.map(|field| {
            cx.subscribe_in(field, window, |this, _, event: &InputEvent, window, cx| match event {
                // Whether the abbreviation is taken shows while typing.
                InputEvent::Change => cx.notify(),
                InputEvent::PressEnter { .. } if this.taken_abbreviation(cx).is_none() => {
                    this.save_bible_form(false, window, cx)
                }
                _ => {}
            })
        });
        let form = BibleForm { _events: events.into(), ..form };
        self.open_overlay(Overlay::Bible(Box::new(form)), window, cx);
    }

    /// The other Bible that has the abbreviation in the form.
    fn taken_abbreviation(&self, cx: &App) -> Option<&Bible> {
        let Some(Overlay::Bible(form)) = &self.overlay else { return None };
        let typed = form.abbreviation.read(cx).value().trim().to_lowercase();
        let own = match &form.purpose {
            Purpose::Rename(bible) => bible.id,
            Purpose::Import { .. } => 0,
        };
        self.bibles
            .iter()
            .find(|bible| bible.id != own && bible.abbreviation.to_lowercase() == typed)
    }

    /// Saves the form. With `both`, a taken abbreviation gets a number;
    /// otherwise the import replaces the Bible that has it.
    fn save_bible_form(&mut self, both: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Overlay::Bible(form)) = &mut self.overlay else { return };
        let read = |field: &Entity<InputState>| field.read(cx).value().trim().to_owned();
        let mut bible = Bible {
            id: 0,
            abbreviation: read(&form.abbreviation),
            name: read(&form.name),
            language: language_code(&read(&form.language)),
            license: String::new(),
            attribution: read(&form.copyright),
        };
        form.problem = match (bible.name.is_empty(), bible.abbreviation.is_empty()) {
            (true, _) => Some("The Bible needs a name".into()),
            (_, true) => Some("The Bible needs an abbreviation; slides show it".into()),
            _ => None,
        };
        if form.problem.is_some() {
            return cx.notify();
        }
        if both {
            let taken = self.bibles.iter().map(|bible| bible.abbreviation.as_str());
            bible.abbreviation = free_abbreviation(&bible.abbreviation, taken);
        }
        // Taken out of the form, as saving needs the whole window.
        let Some(Overlay::Bible(form)) = self.overlay.take() else { return };
        let mut form = *form;
        match form.purpose {
            Purpose::Import { license, verses, next, .. } => {
                bible.license = license;
                self.close_overlay(window, cx);
                self.store_bible(bible, verses, next, window, cx);
            }
            Purpose::Rename(old) => {
                bible = Bible { id: old.id, license: old.license.clone(), ..bible };
                if let Err(error) = self.state.read(cx).db.rename_bible(&bible) {
                    form.problem = Some(format!("{error:#}").into());
                    form.purpose = Purpose::Rename(old);
                    self.overlay = Some(Overlay::Bible(Box::new(form)));
                    return cx.notify();
                }
                self.close_overlay(window, cx);
                self.load_bibles(cx);
                self.remember_versions(cx);
            }
        }
    }

    /// Goes on with the next Bible from the same files.
    fn skip_bible(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let next = match self.overlay.take() {
            Some(Overlay::Bible(form)) => match form.purpose {
                Purpose::Import { next, .. } => next,
                Purpose::Rename(_) => Vec::new(),
            },
            _ => Vec::new(),
        };
        self.ask_about(next, None, window, cx);
    }

    pub(super) fn bible_dialog(&self, form: &BibleForm, cx: &Context<Self>) -> impl IntoElement {
        let field = |label: &'static str, field: &Entity<InputState>| {
            div()
                .flex()
                .flex_col()
                .gap_1()
                .child(div().text_xs().text_color(rgb(palette().muted)).child(label))
                .child(Input::new(field))
        };
        let taken = self.taken_abbreviation(cx);
        let note = |text: SharedString| {
            div().text_sm().text_color(rgb(palette().muted)).child(text)
        };
        let (title, action, more) = match &form.purpose {
            Purpose::Import { next, .. } => ("Import Bible", "Import", next.len()),
            Purpose::Rename(_) => ("Rename Bible", "Save", 0),
        };
        let title = match more {
            0 => title.to_owned(),
            more => format!("{title} ({more} more to come)"),
        };
        let importing = matches!(form.purpose, Purpose::Import { .. });
        let warning = taken.map(|bible| {
            let (short, name) = (&bible.abbreviation, &bible.name);
            let taken = format!("{short} is in the library already: {name}");
            match importing {
                true if bible.is_bundled() => format!("{taken}. It comes with the app and stays."),
                true => format!("{taken}. Replace it, or keep both?"),
                false => taken,
            }
        });
        let warning = form.problem.clone().or(warning.map(SharedString::from));
        let save = |id: &'static str, label: String, main: bool, both: bool| {
            let button = button(id, None, label, main);
            let button = if main { button } else { outlined(button) };
            button.on_click(cx.listener(move |this, _, window, cx| {
                this.save_bible_form(both, window, cx)
            }))
        };
        // The one that came with the app could not be brought back.
        let replaces = taken.filter(|bible| importing && !bible.is_bundled());
        let content = div()
            .child(
                div()
                    .px_5()
                    .pb_5()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(field("Name", &form.name))
                    .child(
                        div()
                            .flex()
                            .gap_3()
                            .child(field("Abbreviation, as on the slides", &form.abbreviation).w(sized(220.0)))
                            .child(field("Language", &form.language).flex_1()),
                    )
                    .child(field("Copyright", &form.copyright))
                    .when_some(warning, |this, warning| {
                        this.child(div().text_sm().text_color(rgb(palette().live)).child(warning))
                    })
                    .map(|this| match &form.purpose {
                        Purpose::Import { found, missing, .. } => this
                            .child(div().text_sm().child(found.clone()))
                            .children(missing.clone().map(note))
                            .child(note("Import only translations your church may use.".into())),
                        Purpose::Rename(_) => this.child(note(
                            "Items in the schedule keep the name they were added with.".into(),
                        )),
                    }),
            )
            .child(
                dialog_buttons()
                    .child(
                        outlined(button("skip-bible", None, if more > 0 { "Skip" } else { "Cancel" }, false))
                            .on_click(cx.listener(|this, _, window, cx| this.skip_bible(window, cx))),
                    )
                    .map(|this| match (taken, importing) {
                        (Some(_), true) => this
                            .child(save("keep-both", "Keep both".into(), replaces.is_none(), true))
                            .children(replaces.map(|bible| {
                                save("replace", format!("Replace {}", bible.abbreviation), true, false)
                            })),
                        (Some(_), false) => this,
                        (None, _) => this.child(save("save-bible", action.into(), true, false)),
                    }),
            );
        dialog(title, 520.0, content)
    }

    pub(super) fn remove_bible_dialog(
        &self,
        bible: &Bible,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let id = bible.id;
        let text = format!(
            "{} will be gone from the library. Verses in schedules stay. To get it back, \
             import it again.",
            bible.name
        );
        let content = div().child(div().px_5().pb_5().text_sm().child(text)).child(
            dialog_buttons()
                .child(outlined(button("keep-bible", None, "Cancel", false)).on_click(
                    cx.listener(|this, _, window, cx| this.close_overlay(window, cx)),
                ))
                .child(button("remove-bible", None, "Remove", true).on_click(cx.listener(
                    move |this, _, window, cx| {
                        this.close_overlay(window, cx);
                        let removed = this.state.update(cx, |state, _| state.db.delete_bible(id));
                        this.report(removed, cx);
                        this.load_bibles(cx);
                        this.remember_versions(cx);
                        this.find_verses(cx);
                    },
                ))),
        );
        dialog(format!("Remove {}?", bible.abbreviation), 460.0, content)
    }

    fn bible_menu(
        bible: Bible,
        cx: &Context<Self>,
    ) -> impl Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu + use<> {
        let shell = cx.entity();
        move |menu, _, _| {
            // The one that came with the app could not be brought back.
            if bible.is_bundled() {
                return menu;
            }
            let (renamed, removed) = (bible.clone(), bible.clone());
            menu.label(bible.abbreviation.clone())
                .item(choice(&shell, "pencil", "Rename…", move |this: &mut Self, window, cx| {
                    this.rename_bible(renamed.clone(), window, cx)
                }))
                .item(
                    choice(&shell, "trash", "Remove…", move |this: &mut Self, window, cx| {
                        this.open_overlay(Overlay::RemoveBible(removed.clone()), window, cx)
                    })
                    .danger(),
                )
        }
    }

    fn place_of(&self, verse: &Verse) -> String {
        let version = self.versions.first();
        let bible = version.and_then(|id| self.bibles.iter().find(|bible| bible.id == *id));
        let language = bible.map_or("", |bible| bible.language.as_str());
        format!("{} {}:{}", book_name(verse.book, language), verse.chapter, verse.verse)
    }

    /// For a verse, or for all that are picked if it is one of them.
    fn verse_menu(
        index: usize,
        cx: &Context<Self>,
    ) -> impl Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu + use<> {
        let shell = cx.entity();
        move |menu, _, cx| {
            let this = shell.read(cx);
            let rows = match this.picked.rows.contains(&index) {
                true => this.picked.rows.clone(),
                false => vec![index],
            };
            let verses: Vec<&Verse> = rows.iter().filter_map(|row| this.verses.get(*row)).collect();
            let Some(first) = verses.first() else {
                return menu;
            };
            let name = match verses.len() {
                1 => this.place_of(first),
                count => format!("{count} verses"),
            };
            let lines =
                verses.iter().map(|verse| format!("{} {}", this.place_of(verse), verse.text));
            let text = lines.collect::<Vec<_>>().join("\n");
            let passages = passages_of(verses.iter().copied());
            let shown = passages.clone();
            menu.label(name)
                .item(choice(&shell, "play", "Go live", move |this: &mut Self, _, cx| {
                    if this.preview_scripture(&shown, cx) {
                        this.change(cx, AppState::go_live);
                    }
                }))
                .item(choice(
                    &shell,
                    "plus",
                    "Add to the schedule",
                    move |this: &mut Self, _, cx| {
                        if let Some(item) = this.scripture(&passages, cx) {
                            this.add_to_schedule(item, cx);
                        }
                    },
                ))
                .separator()
                .item(choice(&shell, "copy", "Copy text", move |_: &mut Self, _, cx| {
                    cx.write_to_clipboard(ClipboardItem::new_string(text.clone()))
                }))
        }
    }

    fn preview_picked(&mut self, cx: &mut Context<Self>) -> bool {
        let verses = self.picked.rows.iter().filter_map(|row| self.verses.get(*row));
        let passages = passages_of(verses);
        !passages.is_empty() && self.preview_scripture(&passages, cx)
    }

    /// Adds the verses picked in the list or, without any, what is typed. As
    /// words to search for are no passage, that may leave what was prepared.
    fn add_passages(&mut self, cx: &mut Context<Self>) {
        let picked = !self.picked.rows.is_empty();
        if !(if picked { self.preview_picked(cx) } else { self.preview_reference(cx) }) {
            return;
        }
        let cue = self.state.read(cx).preview.clone();
        if let Some(cue) = cue.filter(|cue| cue.item.kind == Kind::Scripture) {
            self.add_to_schedule(cue.item, cx);
        }
    }

    pub(super) fn verse_list(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let versions = self.bibles.iter().enumerate().map(|(index, bible)| {
            let id = bible.id;
            let place = self.versions.iter().position(|chosen| *chosen == id);
            let small = |button: Stateful<Div>| button.h_6().min_w_6().px_1();
            let (renamed, removed) = (bible.clone(), bible.clone());
            // Over the end of the name, so names keep their room.
            let tools = div()
                .absolute()
                .top_1()
                .bottom_1()
                .right_1()
                .flex()
                .items_center()
                .bg(rgb(palette().raised))
                .invisible()
                .group_hover("bible", |style| style.visible())
                .child(small(icon_button(("rename-bible", index), "pencil", "Rename", false)).on_click(
                    cx.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        this.rename_bible(renamed.clone(), window, cx);
                    }),
                ))
                .child(small(icon_button(("remove-bible", index), "trash", "Remove", false)).on_click(
                    cx.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        this.open_overlay(Overlay::RemoveBible(removed.clone()), window, cx);
                    }),
                ));
            row(("bible", index), place.is_some())
                .group("bible")
                .child(div().min_w_12().max_w_24().flex_none().truncate()
                    .font_weight(FontWeight::SEMIBOLD).child(bible.abbreviation.clone()))
                .child(div().flex_1().min_w_0().truncate().text_color(rgb(palette().muted))
                    .child(bible.name.clone()))
                // The one that came with the app could not be brought back.
                .when(!bible.is_bundled(), |this| this.child(tools))
                .on_click(cx.listener(move |this, _, _, cx| {
                    match this.versions.iter().position(|chosen| *chosen == id) {
                        Some(at) if this.versions.len() > 1 => {
                            this.versions.remove(at);
                        }
                        Some(_) => {}
                        None => {
                            this.versions.truncate(1);
                            this.versions.push(id);
                        }
                    }
                    this.remember_versions(cx);
                    this.find_verses(cx);
                }))
                .context_menu(Self::bible_menu(bible.clone(), cx))
        });
        let offers = OFFERS.iter().enumerate().filter_map(|(index, offer)| {
            if self.bibles.iter().any(|bible| bible.abbreviation == offer.abbreviation) {
                return None;
            }
            let (glyph, action) = match offer.source {
                Source::Download(_) => ("download", "Accept and download"),
                Source::LicensedFile => ("file-down", "Choose licensed file"),
            };
            let open = self.offer == Some(index);
            Some(
                div()
                    .child(
                        row(("offer", index), open)
                            .text_color(rgb(palette().muted))
                            .child(icon(glyph).text_color(rgb(palette().muted)))
                            .child(div().w_10().child(offer.abbreviation))
                            .child(div().flex_1().min_w_0().truncate().child(offer.name))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.offer = (!open).then_some(index);
                                cx.notify();
                            })),
                    )
                    .when(open, |this| {
                        this.child(
                            div()
                                .p_2()
                                .flex()
                                .flex_col()
                                .gap_1()
                                .text_xs()
                                .child(offer.license)
                                .child(div().text_color(rgb(palette().muted)).child(offer.attribution))
                                .child(button(("accept", index), None, action, true).on_click(
                                    cx.listener(move |this, _, window, cx| this.add_bible(index, window, cx)),
                                )),
                        )
                    }),
            )
        });
        let nothing_found =
            self.verses.is_empty() && !self.verse_search.read(cx).value().trim().is_empty();
        let language = self
            .versions
            .first()
            .and_then(|id| self.bibles.iter().find(|bible| bible.id == *id))
            .map(|bible| bible.language.clone())
            .unwrap_or_default();
        let (add, more) = match self.picked.rows.len() {
            0 => ("Add passage".to_owned(), None),
            1 => ("Add verse".to_owned(), Some("Ctrl + click picks more verses, Shift + click a range")),
            count => (format!("Add {count} verses"), None),
        };
        let more = more.filter(|_| self.verses.len() > 1);
        let list = uniform_list(
            "verse-list",
            self.verses.len(),
            cx.processor(move |this, range: Range<usize>, _, cx| {
                range
                    .filter_map(|index| this.verses.get(index).cloned().map(|verse| (index, verse)))
                    .map(|(index, verse)| {
                        let place = format!(
                            "{} {}:{}",
                            book_name(verse.book, &language),
                            verse.chapter,
                            verse.verse
                        );
                        row(("verse", index), this.picked.rows.contains(&index))
                            .child(div().w(sized(150.0)).flex_none().truncate()
                                .text_color(rgb(palette().accent)).child(place))
                            .child(div().flex_1().min_w_0().truncate().child(verse.text))
                            .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                                window.focus(&this.focus, cx);
                                let (add, range) =
                                    (event.modifiers().secondary(cx), event.modifiers().shift);
                                this.picked.click(index, add, range);
                                let shown = this.preview_picked(cx);
                                if shown && event.click_count() == 2 && !add && !range {
                                    this.change(cx, AppState::go_live);
                                }
                            }))
                            .context_menu(Self::verse_menu(index, cx))
                    })
                    .collect::<Vec<_>>()
            }),
        )
        .track_scroll(&self.verse_scroll)
        .size_full();
        div()
            .size_full()
            .flex()
            .child(
                div()
                    .id("versions")
                    .w(sized(240.0))
                    .flex_none()
                    .px_3()
                    .children(versions)
                    .children(offers)
                    .when(self.versions.len() < 2, |this| {
                        this.child(hint("Pick a second translation to show both together"))
                    })
                    .scrolls_down(),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .flex()
                            .flex_none()
                            // On a small window the last button gets its own line.
                            .flex_wrap()
                            .items_center()
                            .gap_1()
                            .px_2()
                            .pb_2()
                            .child(
                                div()
                                    .flex_1()
                                    .min_w(sized(180.0))
                                    .max_w(sized(320.0))
                                    .child(Input::new(&self.verse_search)),
                            )
                            .child(button("add-passage", Some("plus"), add, false)
                                .tooltip(tip_of("Add this to the schedule as one item"))
                                .on_click(cx.listener(|this, _, _, cx| this.add_passages(cx))))
                            .when_some(more, |this, more| {
                                this.child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .truncate()
                                        .px_2()
                                        .text_xs()
                                        .text_color(rgb(palette().muted))
                                        .child(more),
                                )
                            })
                            .child(button("import-bibles", Some("file-down"), "Import Bible", false)
                                .ml_auto()
                                .tooltip(tip_of(
                                    "Import whole translations: Zefania, OSIS, USFX, USFM, \
                                     OpenSong, MyBible, MySword or CSV",
                                ))
                                .on_click(Self::runs(Command::ImportBible, cx))),
                    )
                    .when(nothing_found, |this| {
                        this.child(hint("No verse matches in the first translation"))
                    })
                    .child(
                        div()
                            .relative()
                            .flex_1()
                            .min_h_0()
                            .px_3()
                            .child(list)
                            .child(scrollbars(&self.verse_scroll, ScrollbarAxis::Vertical)),
                    ),
            )
    }
}

/// The verses chosen in the list, in the order they were clicked.
#[derive(Default)]
pub(super) struct Picked {
    rows: Vec<usize>,
    /// Where a range starts.
    from: usize,
}

impl Picked {
    /// Chooses only this row or, to `add`, also this row or no longer. A
    /// `range` goes from the row clicked before to this one.
    fn click(&mut self, row: usize, add: bool, range: bool) {
        if !add {
            self.rows.clear();
        }
        if range {
            for row in self.from.min(row)..=self.from.max(row) {
                if !self.rows.contains(&row) {
                    self.rows.push(row);
                }
            }
            return;
        }
        self.from = row;
        match self.rows.iter().position(|picked| *picked == row) {
            Some(at) => _ = self.rows.remove(at),
            None => self.rows.push(row),
        }
    }
}

/// 31,172 rather than 31172.
fn grouped(number: usize) -> String {
    let digits = number.to_string();
    let mut grouped = String::new();
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            grouped.push(',');
        }
        grouped.push(digit);
    }
    grouped
}

#[cfg(test)]
mod tests {
    use super::{Picked, grouped};

    #[test]
    fn verses_are_picked_like_files() {
        let (plain, ctrl, shift) = ((false, false), (true, false), (false, true));
        let mut picked = Picked::default();
        let mut after = |row, (add, range)| {
            picked.click(row, add, range);
            picked.rows.clone()
        };
        assert_eq!(after(4, plain), [4]);
        assert_eq!(after(1, ctrl), [4, 1]);
        assert_eq!(after(7, ctrl), [4, 1, 7]);
        assert_eq!(after(1, ctrl), [4, 7]);
        assert_eq!(after(3, shift), [1, 2, 3]);
        assert_eq!(after(0, shift), [0, 1], "it still starts at the same verse");
        assert_eq!(after(5, plain), [5]);
        assert_eq!(after(7, (true, true)), [5, 6, 7]);
        assert_eq!(after(5, plain), [5]);
    }

    #[test]
    fn long_numbers_are_grouped() {
        assert_eq!([7, 502, 1000, 31172].map(grouped), ["7", "502", "1,000", "31,172"]);
        assert_eq!(grouped(1_234_567), "1,234,567");
    }
}
