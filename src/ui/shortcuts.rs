//! The list of keyboard shortcuts, where the operator can choose other keys.

use super::{
    commands::{self, Choices, Command, FIXED, Keys, key_label, key_name},
    palette::palette,
    widgets::*,
};
use gpui_kit::{
    component::input::{Input, InputEvent, InputState},
    prelude::*,
    *,
};

pub enum ShortcutsEvent {
    /// To be saved; the keys already work.
    Changed(Choices),
    Close,
}

/// A key that already belongs to another command.
struct Clash {
    key: String,
    command: Command,
    owner: Command,
}

pub struct ShortcutsDialog {
    search: Entity<InputState>,
    /// The command waiting for a key to be pressed.
    recording: Option<(Command, Subscription)>,
    clash: Option<Clash>,
    _search: Subscription,
}

impl EventEmitter<ShortcutsEvent> for ShortcutsDialog {}

/// Whether every word appears in the name, the group or one of the keys.
fn matches(command: Command, keys: &[String], query: &str) -> bool {
    let labels: Vec<String> = keys.iter().map(|key| key_label(key)).collect();
    let text = format!("{} {} {}", command.label(), command.group(), labels.join(" "));
    let text = text.to_lowercase();
    query.to_lowercase().split_whitespace().all(|word| text.contains(word))
}

impl ShortcutsDialog {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let search = cx.new(|cx| InputState::new(window, cx).placeholder("Search an action or a key"));
        let changed = cx.subscribe(&search, |_, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        });
        Self { search, recording: None, clash: None, _search: changed }
    }

    pub fn focus(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.search.update(cx, |search, cx| search.focus(window, cx));
    }

    pub fn is_recording(&self) -> bool {
        self.recording.is_some()
    }

    /// Takes the next key, whichever it is, before anything else reacts to it.
    fn record(&mut self, command: Command, cx: &mut Context<Self>) {
        let this = cx.weak_entity();
        let listening = cx.intercept_keystrokes(move |event, _, cx| {
            if !event.keystroke.is_modifier_key() {
                cx.stop_propagation();
                let key = key_name(&event.keystroke);
                let _ = this.update(cx, |this, cx| this.pressed(command, key, cx));
            }
        });
        self.recording = Some((command, listening));
        self.clash = None;
        cx.notify();
    }

    fn pressed(&mut self, command: Command, key: String, cx: &mut Context<Self>) {
        // Dropping the listener while it runs is safe only afterwards.
        let listening = self.recording.take();
        cx.defer(move |_| drop(listening));
        match cx.global::<Keys>().choices.owner(&key, command) {
            Some(owner) => self.clash = Some(Clash { key, command, owner }),
            None => self.change(cx, |choices| choices.assign(command, &key)),
        }
        cx.notify();
    }

    fn change(&mut self, cx: &mut Context<Self>, change: impl FnOnce(&mut Choices)) {
        self.clash = None;
        let choices = commands::change(cx, change);
        cx.emit(ShortcutsEvent::Changed(choices));
        cx.notify();
    }

    fn command_row(&self, index: usize, command: Command, cx: &mut Context<Self>) -> Div {
        let choices = &cx.global::<Keys>().choices;
        let (keys, standard) = (choices.keys(command), choices.is_standard(command));
        let recording = self.recording.as_ref().is_some_and(|(at, _)| *at == command);
        let caps = keys.into_iter().enumerate().map(|(at, key)| {
            key_cap(key_label(&key)).flex().items_center().gap_1().h_6().child(
                div()
                    .id(("release", index * 100 + at))
                    .cursor_pointer()
                    .tooltip(tip_of("Remove this key"))
                    .child(icon("x").size_3().text_color(rgb(palette().muted)))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.change(cx, |choices| choices.release(command, &key))
                    })),
            )
        });
        let clash = self.clash.as_ref().filter(|clash| clash.command == command);
        let row = div()
            .flex()
            .items_center()
            .gap_2()
            .min_h_10()
            .px_3()
            .child(div().flex_1().min_w_0().text_sm().child(command.label()))
            .children(caps)
            .when(recording, |this| {
                this.child(
                    div()
                        .flex()
                        .items_center()
                        .h_6()
                        .px_2()
                        .rounded(CORNER)
                        .bg(rgb(palette().accent))
                        .text_color(rgb(palette().on_accent))
                        .text_xs()
                        .child("Press the new key…"),
                )
                .child(button(("cancel-key", index), None, "Cancel", false).on_click(cx.listener(
                    |this, _, _, cx| {
                        this.recording = None;
                        cx.notify();
                    },
                )))
            })
            .when(!recording, |this| {
                this.child(
                    icon_button(("add-key", index), "plus", "Add a key", false)
                        .on_click(cx.listener(move |this, _, _, cx| this.record(command, cx))),
                )
            })
            .child(
                icon_button(("reset-key", index), "rotate-ccw", "Back to the standard keys", false)
                    .when(standard, |this| this.invisible())
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.change(cx, |choices| choices.reset(command))
                    })),
            );
        div().child(row).children(clash.map(|clash| {
            let (key, text) = (
                clash.key.clone(),
                format!("{} already does “{}”.", key_label(&clash.key), clash.owner.label()),
            );
            div()
                .flex()
                .items_center()
                .gap_2()
                .mx_3()
                .mb_2()
                .px_3()
                .py_1()
                .rounded(CORNER)
                .bg(rgb(palette().raised))
                .text_sm()
                .child(icon("triangle-alert").text_color(rgb(palette().live)))
                .child(div().flex_1().min_w_0().child(text))
                .child(button(("take-key", index), None, "Use it here", true).on_click(
                    cx.listener(move |this, _, _, cx| {
                        this.change(cx, |choices| choices.assign(command, &key))
                    }),
                ))
                .child(button(("leave-key", index), None, "Leave it", false).on_click(
                    cx.listener(|this, _, _, cx| {
                        this.clash = None;
                        cx.notify();
                    }),
                ))
        }))
    }
}

impl Render for ShortcutsDialog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let query = self.search.read(cx).value().to_string();
        let choices = cx.global::<Keys>().choices.clone();
        let mut group = "";
        let mut rows: Vec<AnyElement> = Vec::new();
        let title = |text: &'static str| {
            div()
                .px_3()
                .pt_4()
                .pb_1()
                .text_xs()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(rgb(palette().muted))
                .child(text)
                .into_any_element()
        };
        for (index, &command) in Command::ALL.iter().enumerate() {
            if !matches(command, &choices.keys(command), &query) {
                continue;
            }
            if command.group() != group {
                group = command.group();
                rows.push(title(group));
            }
            rows.push(self.command_row(index, command, cx).into_any_element());
        }
        let nothing = rows.is_empty();
        if query.trim().is_empty() {
            rows.push(title("Always the same"));
            rows.extend(FIXED.into_iter().map(|(label, key)| {
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .h_10()
                    .px_3()
                    .text_sm()
                    .child(div().flex_1().child(label))
                    .child(key_cap(key))
                    .into_any_element()
            }));
        }
        let content = div()
            .flex()
            .flex_col()
            .min_h_0()
            .child(
                div()
                    .px_5()
                    .pb_3()
                    .child(
                        div().pb_3().text_sm().text_color(rgb(palette().muted)).child(
                            "The standard keys are those of EasyWorship 7, except that the arrows \
                             left and right turn slides. \
                             A key may be used once in the main window and once in the editor.",
                        ),
                    )
                    .child(Input::new(&self.search)),
            )
            .child(
                div()
                    .id("shortcut-list")
                    .h(sized(460.0))
                    .min_h_0()
                    .flex_shrink_1()
                    .pl_2()
                    .pr_4()
                    .pb_3()
                    .children(rows)
                    .when(nothing, |this| this.child(hint("No action or key matches")))
                    .scrolls_down(),
            )
            .child(
                dialog_buttons()
                    .when(!choices.all_standard(), |this| {
                        this.child(
                            outlined(button("reset-all", None, "Reset all", false)).on_click(
                                cx.listener(|this, _, _, cx| {
                                    this.recording = None;
                                    this.change(cx, Choices::reset_all)
                                }),
                            ),
                        )
                    })
                    .child(button("close", None, "Close", true).on_click(
                        cx.listener(|_, _, _, cx| cx.emit(ShortcutsEvent::Close)),
                    )),
            );
        dialog("Keyboard shortcuts", 700.0, content)
    }
}

#[cfg(test)]
mod tests {
    use super::{Command, matches};

    #[test]
    fn actions_are_found_by_name_and_by_key() {
        let keys = ["ctrl-b".to_owned()];
        for query in ["", "black", "BLACK ctrl", "ctrl+b"] {
            assert!(matches(Command::Black, &keys, query), "{query}");
        }
        assert!(!matches(Command::Black, &keys, "logo"));
    }
}
