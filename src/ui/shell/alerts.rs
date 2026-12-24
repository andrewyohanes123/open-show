//! Messages for the congregation, the stage, or the parents of a child.

use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum AlertTarget {
    Live,
    Stage,
    Child,
}

impl AlertTarget {
    pub const ALL: [Self; 3] = [Self::Live, Self::Stage, Self::Child];

    pub fn label(self) -> &'static str {
        match self {
            Self::Live => "Live screen",
            Self::Stage => "Stage only",
            Self::Child => "Child number",
        }
    }

    pub fn glyph(self) -> &'static str {
        match self {
            Self::Live => "message-square-text",
            Self::Stage => "mic-vocal",
            Self::Child => "bell-ring",
        }
    }

    fn explanation(self) -> &'static str {
        match self {
            Self::Live => "Runs along the bottom of every screen.",
            Self::Stage => "Only for the screens set up as Stage.",
            Self::Child => "Shows the number in a corner, to call the parents.",
        }
    }

    pub fn text(self, state: &AppState) -> Option<&String> {
        match self {
            Self::Live => state.message.as_ref(),
            Self::Stage => state.stage_message.as_ref(),
            Self::Child => state.nursery.as_ref(),
        }
    }

    pub fn set(self, state: &mut AppState, text: Option<String>) {
        *match self {
            Self::Live => &mut state.message,
            Self::Stage => &mut state.stage_message,
            Self::Child => &mut state.nursery,
        } = text;
    }
}

impl Shell {
    pub(super) fn open_alerts(
        &mut self,
        target: AlertTarget,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.alert_target = target;
        self.open_overlay(Overlay::Alerts, window, cx);
    }

    pub(super) fn show_alert(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.alert.read(cx).value().trim().to_owned();
        if text.is_empty() {
            return;
        }
        let target = self.alert_target;
        self.change(cx, |state| target.set(state, Some(text)));
        self.alert.update(cx, |alert, cx| alert.set_value("", window, cx));
        self.close_overlay(window, cx);
    }

    pub(super) fn alerts_dialog(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let state = self.state.read(cx);
        let shown = AlertTarget::ALL.map(|target| (target, target.text(state).cloned()));
        let stage = state.screens.values().any(|setup| setup.role() == Role::Stage);
        let targets = AlertTarget::ALL.into_iter().map(|target| {
            button(target.label(), Some(target.glyph()), target.label(), self.alert_target == target)
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.open_alerts(target, window, cx)
                }))
        });
        let targets: Vec<_> = targets.collect();
        let active = shown.into_iter().filter_map(|(target, text)| {
            Some(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .h_9()
                    .text_sm()
                    .child(icon(target.glyph()).text_color(rgb(palette().live)))
                    .child(div().flex_1().min_w_0().truncate().child(text?))
                    .child(
                        outlined(button(("stop", target as usize), None, "Stop", false)).on_click(
                            cx.listener(move |this, _, _, cx| {
                                this.change(cx, |state| target.set(state, None));
                                cx.notify();
                            }),
                        ),
                    ),
            )
        });
        let active: Vec<_> = active.collect();
        let missing = self.alert_target == AlertTarget::Stage && !stage;
        let content = div()
            .flex()
            .flex_col()
            .child(
                div()
                    .px_5()
                    .pb_5()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(div().flex().gap_1().children(targets))
                    .child(Input::new(&self.alert))
                    .child(div().text_sm().text_color(rgb(palette().muted)).child(match missing {
                        true => "No screen is set up as Stage yet; see Screens.",
                        false => self.alert_target.explanation(),
                    }))
                    .when(!active.is_empty(), |this| {
                        this.child(
                            div()
                                .pt_2()
                                .border_t_1()
                                .border_color(rgb(palette().line))
                                .children(active),
                        )
                    }),
            )
            .child(
                dialog_buttons()
                    .child(outlined(button("alert-close", None, "Close", false)).on_click(
                        cx.listener(|this, _, window, cx| this.close_overlay(window, cx)),
                    ))
                    .child(button("alert-show", None, "Show", true).on_click(
                        cx.listener(|this, _, window, cx| this.show_alert(window, cx)),
                    )),
            );
        dialog("Alerts", 520.0, content)
    }
}
