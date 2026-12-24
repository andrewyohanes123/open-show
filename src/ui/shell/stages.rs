//! What is prepared and what the congregation sees: Preview and Live side by
//! side in Studio mode, one large Live panel in Live mode.

use super::*;

impl Shell {
    pub(super) fn stages(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        if !self.state.read(cx).prefs.studio {
            return card(self.stage(true, window, cx)).into_any_element();
        }
        let (schedule, _, share) = self.start;
        let room = f32::from(window.viewport_size().width) - schedule;
        let side = |live: bool| {
            let part = if live { 1.0 - share } else { share };
            resizable_panel().size(px((room * part).max(1.0)))
        };
        h_resizable("stages")
            .with_state(&self.splits[2])
            .child(side(false).child(card(self.stage(false, window, cx))))
            .child(side(true).child(card(self.stage(true, window, cx))))
            .into_any_element()
    }

    fn stage(&self, live: bool, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        // A low window keeps its height for the slide itself.
        let tile = if window.viewport_size().height < sized(760.0) { 92.0 } else { 148.0 };
        let height = tile * 9.0 / 16.0;
        let state = self.state.read(cx);
        let studio = state.prefs.studio;
        let cue: Option<&Cue> = if live { state.live.as_ref() } else { state.preview.as_ref() };
        let color = if live { palette().live } else { palette().accent };
        let title = if live { "Live" } else { "Preview" };
        let hidden = live && state.screen != Screen::Show;
        let active = studio && cue.is_some() && live == state.drives_live();
        let tiles = cue.into_iter().flat_map(|cue| {
            cue.item.slides.iter().enumerate().map(|(index, slide)| {
                let current = index == cue.slide;
                let shown = state.shown(&cue.item, slide);
                div()
                    .id((title, index))
                    .w(sized(state.ratio.width_at(height)))
                    .flex_none()
                    .cursor_pointer()
                    .child(
                        div()
                            .h(sized(height))
                            .border_2()
                            .border_color(rgb(if current { color } else { palette().line }))
                            .child(slide_view(Some(shown), cue.item.theme.clone(), state.ratio)),
                    )
                    .child(div().pt_1().text_xs().truncate().text_color(rgb(palette().muted))
                        .child(slide.label.clone()))
                    .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                        window.focus(&this.focus, cx);
                        let double = event.click_count() == 2;
                        this.change(cx, |state| {
                            state.on_live = live;
                            let cue = if live { &mut state.live } else { &mut state.preview };
                            if let Some(cue) = cue {
                                cue.slide = index;
                            }
                            if double && !live {
                                state.go_live();
                            }
                        })
                    }))
            })
        });
        let name = cue.map(|cue| cue.item.title.clone()).unwrap_or_default();
        let clip = state.live_clip(cx).filter(|_| live);
        let clip = clip.map(|clip| (clip.clone(), clip.read(cx).paused()));
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(
                heading(title, color)
                    // The arrow keys move through this one.
                    .when(active, |this| {
                        this.child(
                            div()
                                .id(("active", usize::from(live)))
                                .tooltip(tip_of("The arrow keys move through these slides"))
                                .child(icon("keyboard").text_color(rgb(palette().muted))),
                        )
                    })
                    .child(div().flex_1().min_w_0().truncate().font_weight(FontWeight::NORMAL)
                        .text_color(rgb(palette().muted)).child(name))
                    .when_some(clip, |this, (clip, paused)| {
                        let (glyph, label) =
                            if paused { ("play", "Play") } else { ("pause", "Pause") };
                        this.child(button("pause", Some(glyph), label, false).h_7().on_click(
                            move |_, _, cx| clip.update(cx, |clip, cx| clip.toggle_pause(cx)),
                        ))
                    })
                    .when(live, |this| {
                        this.child(
                            button("credits", Some("copyright"), "Song credits", state.prefs.credits)
                                .h_7()
                                .tooltip(tip_of(
                                    "Shows number, author and copyright on the first slide of a \
                                     song. Some licences, such as CCLI, require this line.",
                                ))
                                .on_click(Self::runs(Command::SongCredits, cx)),
                        )
                    })
                    .when(!live, |this| {
                        this.child(button("go-live", Some("play"), "Go live", cue.is_some())
                            .h_7()
                            .tooltip(command_tip(Command::GoLive, cx))
                            .on_click(Self::runs(Command::GoLive, cx)))
                    }),
            )
            .children(live.then(|| self.notices(cx)).into_iter().flatten())
            .child(div().flex_1().min_h_0().p_3().bg(rgb(palette().field))
                .when(cue.is_none() && !studio, |this| {
                    this.child(hint("Select an item in the schedule to show it here and on the screens"))
                })
                .children(cue.map(|cue| {
                let slide = match live {
                    true => state.live_slide(),
                    false => cue.current().map(|slide| state.shown(&cue.item, slide)),
                };
                match state.screen {
                    Screen::Black if live => div().size_full().bg(black()).into_any_element(),
                    Screen::Logo if live => output::logo(&state.logo, px(40.0), Brightness::default()),
                    _ => slide_view(slide.filter(|_| !hidden), cue.item.theme.clone(), state.ratio)
                        .into_any_element(),
                }
            })))
            .child(
                div()
                    .id(if live { "live-tiles" } else { "preview-tiles" })
                    .h(sized(height + 43.0))
                    .flex_none()
                    .flex()
                    .gap_2()
                    .p_2()
                    .overflow_x_scroll()
                    .track_scroll(&self.strips[usize::from(live)].0)
                    .children(tiles),
            )
    }

    /// Why the congregation may see something else than the operator expects.
    fn notices(&self, cx: &Context<Self>) -> Vec<Div> {
        let state = self.state.read(cx);
        let notice = |text: &'static str, action: &'static str, command: Command| {
            strip(text).child(
                outlined(button(command.id(), None, action, false))
                    .h_6()
                    .on_click(Self::runs(command, cx)),
            )
        };
        let mut notices = Vec::new();
        if self.outputs.is_empty() {
            notices.push(if self.output_on {
                notice("No screen is set up to show this", "Choose screens", Command::ShowScreens)
            } else {
                notice("The output is off, so only you see this", "Turn on", Command::Output)
            });
        }
        if state.prefs.studio {
            return notices;
        }
        match state.screen {
            Screen::Black => notices.push(notice(
                "Black stays on while you select, so you can prepare",
                "Show the slide",
                Command::Black,
            )),
            Screen::Logo => notices.push(notice(
                "The logo stays on while you select, so you can prepare",
                "Show the slide",
                Command::Logo,
            )),
            Screen::Show | Screen::Clear => {}
        }
        if state.live_changed() {
            notices.push(
                strip("This item has changed in the schedule since it went live").child(
                    outlined(button("apply-changes", None, "Show changes", false)).h_6().on_click(
                        cx.listener(|this, _, window, cx| {
                            window.focus(&this.focus, cx);
                            this.change(cx, AppState::refresh_live);
                        }),
                    ),
                ),
            );
        }
        notices
    }

    /// In Live mode there is no Preview, so something from the library is
    /// shown small beside it before it goes live.
    pub(super) fn prepared(&self, cx: &Context<Self>) -> Option<impl IntoElement> {
        let state = self.state.read(cx);
        let cue = state.preview.as_ref().filter(|_| !state.prefs.studio && self.tab.is_content())?;
        let slide = cue.current().map(|slide| state.shown(&cue.item, slide));
        let count = match cue.item.slides.len() {
            1 => "1 slide".to_owned(),
            count => format!("{count} slides"),
        };
        Some(
            div()
                .w(sized(PREPARED))
                .flex_none()
                .h_full()
                .overflow_hidden()
                .flex()
                .flex_col()
                .gap_2()
                .px_3()
                .border_l_1()
                .border_color(rgb(palette().line))
                .child(
                    div()
                        .flex()
                        .gap_2()
                        .text_xs()
                        .child(div().flex_1().min_w_0().truncate().child(cue.item.title.clone()))
                        .child(div().flex_none().text_color(rgb(palette().muted)).child(count)),
                )
                .child(
                    div()
                        .h(sized(110.0))
                        .flex_none()
                        .child(slide_view(slide, cue.item.theme.clone(), state.ratio)),
                )
                .child(
                    div()
                        .flex()
                        .flex_none()
                        .gap_1()
                        .child(
                            button("prepared-live", Some("play"), "Go live", true)
                                .h_7()
                                .tooltip(command_tip(Command::GoLive, cx))
                                .on_click(Self::runs(Command::GoLive, cx)),
                        )
                        .child(
                            button("prepared-add", Some("plus"), "Schedule", false)
                                .h_7()
                                .tooltip(tip_of("Add to the schedule"))
                                .on_click(cx.listener(|this, _, _, cx| this.schedule_preview(cx))),
                        ),
                ),
        )
    }
}

/// Width of the small preview beside the library.
pub(super) const PREPARED: f32 = 220.0;

fn strip(text: &'static str) -> Div {
    div()
        .flex()
        .flex_none()
        .items_center()
        .gap_2()
        .mx_3()
        .mb_2()
        .h_8()
        .pl_3()
        .pr_1()
        .rounded(CORNER)
        .bg(rgb(palette().raised))
        .text_sm()
        .child(icon("info").text_color(rgb(palette().muted)))
        .child(div().flex_1().min_w_0().truncate().child(text))
}
