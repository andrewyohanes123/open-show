//! What is prepared and what the congregation sees: Preview and Live side by
//! side in Studio mode, one large Live panel in Live mode.

use super::*;
use gpui_kit::component::{
    Icon, Side, Sizable,
    button::{Button, ButtonVariants},
    menu::{DropdownMenu, PopupMenuItem},
};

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
        let state = self.state.read(cx);
        let view = if live { state.prefs.live_slides } else { state.prefs.preview_slides };
        // A low window keeps its height for the slide itself.
        let low = window.viewport_size().height < sized(760.0);
        let height = if low && view == SlideView::Strip { 52.0 } else { view.height() };
        let studio = state.prefs.studio;
        let cue: Option<&Cue> = if live { state.live.as_ref() } else { state.preview.as_ref() };
        let color = if live { palette().live } else { palette().accent };
        let title = if live { "Live" } else { "Preview" };
        let hidden = live && state.screen != Screen::Show;
        let active = studio && cue.is_some() && live == state.drives_live();
        let mut tiles = cue.into_iter().flat_map(|cue| {
            cue.item.slides.iter().enumerate().map(|(index, slide)| {
                let current = index == cue.slide;
                // Without the large slide this is where a countdown is seen.
                let clock = (live && current).then(|| state.live_slide()).flatten();
                let shown = clock.unwrap_or_else(|| state.shown(&cue.item, slide));
                let picture = div()
                    .h(sized(height))
                    .flex_none()
                    .border_2()
                    .border_color(rgb(if current { color } else { palette().line }))
                    .child(slide_view(Some(shown), cue.item.theme.clone(), state.ratio));
                // The border lies inside the height.
                let width = sized(state.ratio.width_at(height - 4.0) + 4.0);
                let label = slide.label.clone();
                let quiet = |text: String| {
                    div().truncate().text_color(rgb(palette().muted)).child(text)
                };
                let tile = div().id((title, index)).flex_none().cursor_pointer();
                let tile = match view {
                    SlideView::List => tile
                        .flex()
                        .items_center()
                        .gap_3()
                        .w_full()
                        .p_1()
                        .rounded(CORNER)
                        .text_sm()
                        .when(current, |this| this.bg(rgb(palette().raised)))
                        .hover(|style| style.bg(rgb(palette().raised)))
                        .child(picture.w(width))
                        .child(quiet(format!("{}", index + 1)).w(sized(24.0)).flex_none())
                        .child(div().w(sized(110.0)).flex_none().truncate().child(label))
                        .child(quiet(first_line(slide)).flex_1().min_w_0()),
                    SlideView::Strip => {
                        tile.w(width).child(picture).child(quiet(label).pt_1().text_xs())
                    }
                    _ => tile.w(width).child(picture).child(
                        quiet(format!("{}  {label}", index + 1)).pt_1().text_xs(),
                    ),
                };
                tile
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
                    .child(self.view_menu(live, view, cx))
                    .when(!live, |this| {
                        this.child(button("go-live", Some("play"), "Go live", cue.is_some())
                            .h_7()
                            .tooltip(command_tip(Command::GoLive, cx))
                            .on_click(Self::runs(Command::GoLive, cx)))
                    }),
            )
            .children(live.then(|| self.notices(cx)).into_iter().flatten())
            .when(view != SlideView::Strip, |this| {
                let area = div().id(if live { "live-slides" } else { "preview-slides" });
                let area = area.size_full().flex().p_3().map(|area| match view {
                    SlideView::List => area.flex_col().gap_0p5(),
                    _ => area.flex_wrap().content_start().gap_3(),
                });
                let area = match cue {
                    Some(_) => area.children(tiles.by_ref()),
                    None => area.child(hint(if studio {
                        "Select an item in the schedule to prepare it"
                    } else {
                        "Select an item in the schedule to show it here and on the screens"
                    })),
                };
                // The words are off the screens, which no tile would tell.
                let area = area.when(hidden, |area| area.opacity(0.55));
                this.child(
                    div()
                        .relative()
                        .flex_1()
                        .min_h_0()
                        .when(view != SlideView::List, |this| this.bg(rgb(palette().field)))
                        .child(area.scrolls_down().follow(&self.strips[usize::from(live)].0))
                        // Over the slides, so it gets the wheel before they scroll.
                        .child(div().absolute().inset_0().on_scroll(cx.listener(
                            move |this, event: &ScrollEvent, _, cx| {
                                this.resize_slides(live, event, cx)
                            },
                        ))),
                )
            })
            .when(view == SlideView::Strip, |this| this.child(div().flex_1().min_h_0().p_3().bg(rgb(palette().field))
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
            .child({
                let strip = div()
                    .id(if live { "live-tiles" } else { "preview-tiles" })
                    .h(sized(height + 43.0))
                    .flex_none()
                    .flex()
                    .gap_2()
                    .p_2();
                match cue {
                    Some(_) => strip
                        .children(tiles)
                        .scrolls_across()
                        .follow(&self.strips[usize::from(live)].0)
                        .into_any_element(),
                    None => strip.into_any_element(),
                }
            }))
    }

    /// Chooses how the slides are shown, like the View button of Explorer.
    fn view_menu(&self, live: bool, view: SlideView, cx: &Context<Self>) -> impl IntoElement {
        let shell = cx.entity();
        let button = Button::new(("slide-view", usize::from(live)))
            .ghost()
            .font_weight(FontWeight::SEMIBOLD)
            .small()
            .icon(menu_icon(glyph_of(view)))
            .label("View")
            .dropdown_caret(true)
            .tooltip("How the slides are shown")
            .dropdown_menu_with_anchor(Anchor::TopRight, move |menu, _, _| {
                SlideView::ALL.into_iter().fold(menu.check_side(Side::Right), |menu, choice| {
                    let shell = shell.clone();
                    let item = PopupMenuItem::new(choice.label())
                        .icon(menu_icon(glyph_of(choice)))
                        .checked(choice == view)
                        .on_click(move |_, _, cx| {
                            shell.update(cx, |shell, cx| shell.show_slides_as(live, choice, cx))
                        });
                    let menu = menu.item(item);
                    if choice == SlideView::Strip { menu.separator() } else { menu }
                })
            })
            .on_open_change(cx.listener(|_, open: &bool, window, cx| {
                // The arrow keys are for the slides again, once it is gone.
                if !*open {
                    cx.on_next_frame(window, |this, window, cx| window.focus(&this.focus, cx));
                }
            }));
        // The menu would take over the letters of the heading.
        div().flex_none().font_weight(FontWeight::NORMAL).child(button)
    }

    fn show_slides_as(&mut self, live: bool, view: SlideView, cx: &mut Context<Self>) {
        self.remember(cx, |prefs| match live {
            true => prefs.live_slides = view,
            false => prefs.preview_slides = view,
        });
        // The current slide is somewhere else now, so look for it again.
        self.strips[usize::from(live)].1 = None;
        self.follow_slides(cx);
        cx.notify();
    }

    /// Ctrl and the wheel change the size of the tiles.
    fn resize_slides(&mut self, live: bool, event: &ScrollEvent, cx: &mut Context<Self>) {
        if !event.modifiers.secondary(cx) {
            self.wheel = 0.0;
            return;
        }
        cx.stop_propagation();
        // A touchpad sends many small steps.
        self.wheel += f32::from(event.delta.pixel_delta(px(NOTCH)).y);
        if self.wheel.abs() < NOTCH {
            return;
        }
        let prefs = &self.state.read(cx).prefs;
        let view = if live { prefs.live_slides } else { prefs.preview_slides };
        let next = view.step(self.wheel > 0.0);
        self.wheel = 0.0;
        if next != view {
            self.show_slides_as(live, next, cx);
        }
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
        let studio = state.prefs.studio;
        // Among tiles nothing else tells what the screens really show.
        let tiles = state.prefs.live_slides != SlideView::Strip;
        match state.screen {
            Screen::Black if studio && tiles => {
                notices.push(notice("The screens are black", "Show the slide", Command::Black))
            }
            Screen::Logo if studio && tiles => {
                notices.push(notice("The screens show the logo", "Show the slide", Command::Logo))
            }
            Screen::Clear if tiles => notices.push(notice(
                "The screens show only the background",
                "Show the words",
                Command::ClearText,
            )),
            Screen::Black if !studio => notices.push(notice(
                "Black stays on while you select, so you can prepare",
                "Show the slide",
                Command::Black,
            )),
            Screen::Logo if !studio => notices.push(notice(
                "The logo stays on while you select, so you can prepare",
                "Show the slide",
                Command::Logo,
            )),
            _ => {}
        }
        if studio {
            return notices;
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

/// What one notch of a mouse wheel scrolls.
const NOTCH: f32 = 40.0;

fn glyph_of(view: SlideView) -> &'static str {
    match view {
        SlideView::Strip => "gallery-thumbnails",
        SlideView::ExtraLarge => "square",
        SlideView::Large => "grid-2x2",
        SlideView::Medium => "grid-3x2",
        SlideView::Small => "grid-3x3",
        SlideView::List => "list",
    }
}

fn menu_icon(name: &'static str) -> Icon {
    Icon::empty().path(format!("icons/{name}.svg"))
}

/// The first words of a slide, wherever on it they are.
fn first_line(slide: &Slide) -> String {
    let boxes = slide.objects.iter().filter_map(|object| object.document());
    let texts = std::iter::once(&slide.document).chain(boxes).map(|document| document.to_plain());
    let mut lines = texts.flat_map(|text| {
        text.lines().map(|line| line.trim().to_owned()).collect::<Vec<_>>()
    });
    lines.find(|line| !line.is_empty()).unwrap_or_default()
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
