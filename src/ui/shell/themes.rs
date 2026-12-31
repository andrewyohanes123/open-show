//! What a theme does beyond the item it was chosen for: all items at once, the
//! colours of single words, and passing its style on to other themes.

use super::*;

/// "1 item", "2 items".
fn count(number: usize, one: &str) -> String {
    format!("{number} {one}{}", if number == 1 { "" } else { "s" })
}

impl Shell {
    pub(super) fn use_theme_for_all(&mut self, index: usize, cx: &mut Context<Self>) {
        let mut used = 0;
        self.change(cx, |state| used = state.use_theme_for_all(index));
        let name = &self.state.read(cx).current_theme().name;
        self.status = Some(match used {
            0 => "Nothing in the schedule follows a theme yet".into(),
            _ => format!("{} in the schedule now with “{name}”", count(used, "item")).into(),
        });
    }

    pub(super) fn use_theme_colors(&mut self, index: usize, cx: &mut Context<Self>) {
        let state = self.state.read(cx);
        let Some(item) = state.schedule.get(index) else { return };
        let (title, own) = (item.title.clone(), item.has_own_colors());
        self.status = Some(match own {
            true => format!("All words of “{title}” now have the colour of its theme").into(),
            false => format!("“{title}” has no colours of its own").into(),
        });
        self.change(cx, |state| state.use_theme_colors(index));
    }

    pub(super) fn open_copy_style(
        &mut self,
        from: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_overlay(
            Overlay::CopyStyle { from, chosen: Vec::new(), colors: true },
            window,
            cx,
        );
    }

    pub(super) fn copy_style_dialog(
        &self,
        style: usize,
        chosen: &[usize],
        colors: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let state = self.state.read(cx);
        let from = &state.themes[style];
        let others: Vec<usize> = (0..state.themes.len()).filter(|index| *index != style).collect();
        let tiles = others.iter().map(|&index| {
            let (own, on) = (&state.themes[index], chosen.contains(&index));
            // Those that are chosen already show what they will look like.
            let theme = if on { own.styled_like(from, colors) } else { own.clone() };
            theme_tile(("style-to", index), theme, (state.ratio, TILE), on).on_click(cx.listener(
                move |this, _, _, cx| {
                    if let Some(Overlay::CopyStyle { chosen, .. }) = &mut this.overlay {
                        match chosen.iter().position(|other| *other == index) {
                            Some(at) => drop(chosen.remove(at)),
                            None => chosen.push(index),
                        }
                    }
                    cx.notify();
                },
            ))
        });
        let all = chosen.len() == others.len();
        let choose = if all { Vec::new() } else { others.clone() };
        let to = chosen.to_vec();
        let content = div()
            .flex()
            .flex_col()
            .min_h_0()
            .child(div().flex_none().px_5().pb_3().text_sm().child(
                "Font, size, margin, bold, shadow and borders go to the themes you choose, and to \
                 the items that use them. Names and backgrounds stay as they are.",
            ))
            .child(
                div()
                    .flex()
                    .flex_none()
                    .gap_2()
                    .px_5()
                    .pb_3()
                    .child(
                        outlined(button("style-all", None, if all { "None" } else { "All" }, false))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if let Some(Overlay::CopyStyle { chosen, .. }) = &mut this.overlay {
                                    chosen.clone_from(&choose);
                                }
                                cx.notify();
                            })),
                    )
                    .child(
                        outlined(button("style-colors", None, "Colours too", colors))
                            .tooltip(tip_of("Off, each theme keeps the colours that suit it"))
                            .on_click(cx.listener(|this, _, _, cx| {
                                if let Some(Overlay::CopyStyle { colors, .. }) = &mut this.overlay {
                                    *colors = !*colors;
                                }
                                cx.notify();
                            })),
                    ),
            )
            .child(grid("style-grid").flex_initial().px_5().children(tiles).scrolls_down())
            .child(
                dialog_buttons()
                    .child(outlined(button("style-cancel", None, "Cancel", false)).on_click(
                        cx.listener(|this, _, window, cx| this.close_overlay(window, cx)),
                    ))
                    .when(!to.is_empty(), |this| {
                        let label = format!("Copy to {}", count(to.len(), "theme"));
                        this.child(button("style-copy", None, label, true).on_click(cx.listener(
                            move |this, _, window, cx| {
                                this.close_overlay(window, cx);
                                this.configure(window, cx, |state| {
                                    state.copy_style(style, &to, colors)
                                });
                                let name = &this.state.read(cx).themes[style].name;
                                let themes = count(to.len(), "theme");
                                this.status =
                                    Some(format!("Copied the style of “{name}” to {themes}").into());
                            },
                        )))
                    }),
            );
        dialog(format!("Copy the style of “{}”", from.name), 640.0, content)
    }
}
