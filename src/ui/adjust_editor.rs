//! The dialog that adjusts brightness, contrast and colour of a picture or
//! video, with a small picture that shows the result at once.

use super::{palette::palette, widgets::*};
use crate::media::{
    Media, MediaKind,
    adjust::{Adjust, Order},
};
use gpui_kit::{
    component::slider::{Slider, SliderEvent, SliderState},
    prelude::*,
    *,
};
use image::RgbaImage;
use smallvec::smallvec;
use std::{path::Path, sync::Arc};

/// Large enough for the dialog, and small enough to follow a slider.
const PREVIEW: (u32, u32) = (960, 540);

pub enum AdjustEvent {
    Done(Adjust),
    Cancel,
}

pub struct AdjustEditor {
    name: SharedString,
    kind: MediaKind,
    adjust: Adjust,
    /// The picture as it is, in the order GPUI has colours in.
    plain: Option<RgbaImage>,
    shown: Option<Arc<RenderImage>>,
    problem: Option<SharedString>,
    sliders: [Entity<SliderState>; 4],
    focus: FocusHandle,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<AdjustEvent> for AdjustEditor {}

fn values(adjust: &mut Adjust) -> [&mut i8; 4] {
    [&mut adjust.brightness, &mut adjust.contrast, &mut adjust.color, &mut adjust.warmth]
}

fn small(path: &Path) -> anyhow::Result<RgbaImage> {
    let picture = image::ImageReader::open(path)?.with_guessed_format()?.decode()?;
    let mut small = match picture.width() > PREVIEW.0 || picture.height() > PREVIEW.1 {
        true => picture.thumbnail(PREVIEW.0, PREVIEW.1).into_rgba8(),
        false => picture.into_rgba8(),
    };
    small.pixels_mut().for_each(|pixel| pixel.0.swap(0, 2));
    Ok(small)
}

impl AdjustEditor {
    pub fn new(media: &Media, cx: &mut Context<Self>) -> Self {
        let mut adjust = media.adjust;
        let sliders = values(&mut adjust).map(|value| {
            let value = f32::from(*value);
            cx.new(|_| SliderState::new().max(100.0).min(-100.0).step(1.0).default_value(value))
        });
        let subscriptions = sliders.iter().enumerate().map(|(index, slider)| {
            cx.subscribe(slider, move |this, _, event: &SliderEvent, cx| {
                if let SliderEvent::Change(value) = event {
                    *values(&mut this.adjust)[index] = value.end().round() as i8;
                    this.show(cx);
                }
            })
        });
        let subscriptions = subscriptions.collect();
        // Of a video it is the frame that stands for it in the library.
        let still = media.still();
        let picture = cx.background_spawn(async move {
            small(&still.ok_or_else(|| anyhow::anyhow!("there is no picture of it"))?)
        });
        cx.spawn(async move |this, cx| {
            let picture = picture.await;
            let _ = this.update(cx, |this, cx| {
                match picture {
                    Ok(picture) => this.plain = Some(picture),
                    Err(error) => this.problem = Some(format!("No preview: {error:#}").into()),
                }
                this.show(cx);
            });
        })
        .detach();
        cx.on_release(|this, cx| {
            if let Some(shown) = this.shown.take() {
                cx.drop_image(shown, None);
            }
        })
        .detach();
        Self {
            name: media.path.file_name().unwrap_or_default().to_string_lossy().into_owned().into(),
            kind: media.kind,
            adjust,
            plain: None,
            shown: None,
            problem: None,
            sliders,
            focus: cx.focus_handle(),
            _subscriptions: subscriptions,
        }
    }

    pub fn focus(&self, window: &mut Window, cx: &mut App) {
        window.focus(&self.focus, cx);
    }

    fn show(&mut self, cx: &mut Context<Self>) {
        if let Some(mut picture) = self.plain.clone() {
            self.adjust.apply(&mut picture, Order::Bgra, |value| value);
            let picture = Arc::new(RenderImage::new(smallvec![image::Frame::new(picture)]));
            if let Some(last) = self.shown.replace(picture) {
                cx.drop_image(last, None);
            }
        }
        cx.notify();
    }

    fn reset(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.adjust = Adjust::default();
        for slider in &self.sliders {
            slider.update(cx, |slider, cx| slider.set_value(0.0, window, cx));
        }
        self.show(cx);
    }
}

impl Render for AdjustEditor {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut adjust = self.adjust;
        let names = ["Brightness", "Contrast", "Colour", "Warmth"];
        let rows = names.into_iter().zip(&self.sliders).zip(values(&mut adjust)).map(
            |((name, slider), value)| {
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .h_9()
                    .text_sm()
                    .child(
                        div()
                            .w(sized(88.0))
                            .flex_none()
                            .text_color(rgb(palette().muted))
                            .child(name),
                    )
                    .child(div().flex_1().child(Slider::new(slider)))
                    .child(div().w(sized(40.0)).flex_none().text_right().child(match *value {
                        1.. => format!("+{value}"),
                        _ => value.to_string().replace('-', "−"),
                    }))
            },
        );
        let preview = div()
            .h(sized(300.0))
            .flex()
            .items_center()
            .justify_center()
            .overflow_hidden()
            .rounded(CORNER)
            .bg(black())
            .child(match (&self.shown, &self.problem) {
                (Some(shown), _) => img(ImageSource::Render(shown.clone()))
                    .size_full()
                    .object_fit(ObjectFit::Contain)
                    .into_any_element(),
                (None, problem) => div()
                    .text_sm()
                    .text_color(white().opacity(0.7))
                    .children(problem.clone())
                    .into_any_element(),
            });
        let note = match self.kind {
            MediaKind::Video => {
                "The file itself stays as it is. OpenShow prepares an adjusted copy in the \
                 background, which slow computers play with less effort."
            }
            _ => "The file itself stays as it is.",
        };
        let content = div()
            .flex()
            .flex_col()
            .min_h_0()
            .child(
                div()
                    .px_5()
                    .pb_4()
                    .child(
                        div()
                            .pb_2()
                            .truncate()
                            .text_sm()
                            .text_color(rgb(palette().muted))
                            .child(self.name.clone()),
                    )
                    .child(preview)
                    .child(div().pt_3().children(rows))
                    .child(div().pt_2().text_xs().text_color(rgb(palette().muted)).child(note)),
            )
            .child(
                dialog_buttons()
                    .child(
                        outlined(button("reset-adjust", Some("undo-2"), "Reset", false))
                            .on_click(cx.listener(|this, _, window, cx| this.reset(window, cx))),
                    )
                    .child(div().flex_1())
                    .child(
                        outlined(button("cancel-adjust", None, "Cancel", false))
                            .on_click(cx.listener(|_, _, _, cx| cx.emit(AdjustEvent::Cancel))),
                    )
                    .child(button("apply-adjust", None, "Apply", true).on_click(
                        cx.listener(|this, _, _, cx| cx.emit(AdjustEvent::Done(this.adjust))),
                    )),
            );
        dialog("Adjust", 560.0, content).track_focus(&self.focus).on_key_down(cx.listener(
            |this, event: &KeyDownEvent, _, cx| {
                match event.keystroke.key.as_str() {
                    "escape" => cx.emit(AdjustEvent::Cancel),
                    "enter" => cx.emit(AdjustEvent::Done(this.adjust)),
                    _ => return,
                }
                cx.stop_propagation();
            },
        ))
    }
}
