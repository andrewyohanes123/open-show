//! What a right click offers in the editor. Nothing here is on the screens,
//! so the slide or the thing under the pointer may be selected for it.

use super::*;
use crate::text::editor;
use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};

type Change = fn(&mut SongEditor, &mut Window, &mut Context<SongEditor>);

impl SongEditor {
    pub(super) fn slide_menu(
        index: usize,
        cx: &Context<Self>,
    ) -> impl Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu + use<> {
        let editor = cx.entity();
        move |menu, _, cx| {
            let this = editor.read(cx);
            let Some(slide) = this.slides.get(index) else {
                return menu;
            };
            let count = this.slides.len();
            let new = if this.deck { "New slide" } else { "New section" };
            // These work on the slide that is open.
            let item = |glyph, label, change: Change| {
                choice(&editor, glyph, label, move |this: &mut Self, window, cx| {
                    if index != this.current {
                        this.open_slide(index, window, cx);
                    }
                    change(this, window, cx)
                })
            };
            menu.label(slide.label.clone())
                .item(item("plus", new, |this, window, cx| this.add_slide(window, cx)))
                .item(
                    item("copy-plus", "Duplicate", |this, window, cx| {
                        this.select(None, false, window, cx);
                        this.duplicate(window, cx)
                    })
                    .action(Command::Duplicate.action()),
                )
                .separator()
                .item(
                    item("arrow-up", "Move up", |this, window, cx| {
                        this.move_slide(false, window, cx)
                    })
                    .disabled(index == 0),
                )
                .item(
                    item("arrow-down", "Move down", |this, window, cx| {
                        this.move_slide(true, window, cx)
                    })
                    .disabled(index + 1 == count),
                )
                .separator()
                .item(
                    item("trash", "Delete", |this, window, cx| this.remove_slide(window, cx))
                        .disabled(count == 1)
                        .danger(),
                )
        }
    }

    /// Selects what a right click hit, so that the menu is about that.
    pub(super) fn point_at(
        &mut self,
        spot: Option<Element>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // The words of a song are all there is, and text being edited keeps
        // its selection.
        if self.deck && !(self.editing && spot == self.selected) {
            self.select(spot, false, window, cx);
        }
    }

    /// For the slide itself: what is selected decides what there is to do.
    pub(super) fn canvas_menu(
        cx: &Context<Self>,
    ) -> impl Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu + use<> {
        let owner = cx.entity();
        move |menu, _, cx| {
            let this = owner.read(cx);
            let item = |glyph, label, change: Change| -> PopupMenuItem {
                choice(&owner, glyph, label, change)
            };
            if this.editing {
                let text = this.editor.read(cx);
                let nothing = !text.has_selection();
                return menu
                    .item(
                        item("scissors", "Cut", |this, _, cx| {
                            this.editor.update(cx, |editor, cx| editor.cut(cx))
                        })
                        .action(Box::new(editor::Cut))
                        .disabled(nothing),
                    )
                    .item(
                        item("copy", "Copy", |this, _, cx| {
                            this.editor.update(cx, |editor, cx| editor.copy(cx))
                        })
                        .action(Box::new(editor::Copy))
                        .disabled(nothing),
                    )
                    .item(
                        item("clipboard-paste", "Paste", |this, _, cx| {
                            this.editor.update(cx, |editor, cx| editor.paste(cx))
                        })
                        .action(Box::new(editor::Paste)),
                    );
            }
            if !this.deck {
                return menu;
            }
            let object = matches!(this.selected, Some(Element::Object(_)));
            let paste =
                item("clipboard-paste", "Paste", |this, window, cx| this.paste_object(window, cx))
                    .disabled(this.copied.is_none());
            let command = |glyph, label, command: Command| {
                choice(&owner, glyph, label, move |this: &mut Self, window, cx| {
                    this.run(command, window, cx)
                })
                .action(command.action())
            };
            let menu = if object {
                menu.item(item("scissors", "Cut", |this, window, cx| this.cut_object(window, cx)))
                    .item(item("copy", "Copy", |this, _, _| this.copy_object()))
                    .item(paste)
                    .item(command("copy-plus", "Duplicate", Command::Duplicate))
            } else {
                menu.item(paste)
            };
            let menu = menu.separator();
            if this.selected.is_none() {
                return menu
                    .item(command("type", Command::AddTextBox.label(), Command::AddTextBox))
                    .item(command("image", Command::AddPicture.label(), Command::AddPicture))
                    .item(command("square", Command::AddShape.label(), Command::AddShape));
            }
            let menu = menu
                .item(command("bring-to-front", "Bring forward", Command::BringForward))
                .item(command("send-to-back", "Send backward", Command::SendBackward));
            if !object {
                return menu;
            }
            menu.separator().item(
                item("trash", "Delete", |this, window, cx| {
                    this.remove_object(window, cx);
                })
                .danger(),
            )
        }
    }

    pub(super) fn copy_object(&mut self) {
        if let Some(Element::Object(index)) = self.selected {
            self.copied = Some(self.slide().objects[index].clone());
        }
    }

    pub(super) fn cut_object(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(object) = self.remove_object(window, cx) {
            self.copied = Some(object);
        }
    }

    pub(super) fn paste_object(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(object) = self.copied.clone() {
            self.add_copy(object, window, cx);
        }
    }
}
