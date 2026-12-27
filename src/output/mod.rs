//! The windows the congregation and the people on stage see.

use crate::{
    app::{AppState, Role, Screen, ScreenSetup},
    media::tone::{self, Brightness, Tone},
    slide::{Moment, Ratio, Slide, Theme, playing, playing_tone, slide_at, slide_view},
    ui::commands::{Command, Run, Scope},
};
use gpui_kit::{prelude::*, *};
use std::{
    path::PathBuf,
    rc::Rc,
    time::{Duration, Instant},
};

const FADE: Duration = Duration::from_millis(350);

/// Colours on the screens, whatever the operator's own windows look like.
mod ink {
    pub const BASE: u32 = 0x171519;
    pub const TEXT: u32 = 0xf1ecf0;
    pub const MUTED: u32 = 0x9d94a3;
    pub const LINE: u32 = 0x38333d;
    pub const LABEL: u32 = 0x3fb8a4;
    pub const ALERT: u32 = 0xf0705a;
}

#[derive(Clone, PartialEq)]
enum Picture {
    Slide(Box<(Option<Slide>, Theme)>),
    Black,
    Logo(Option<PathBuf>),
}

pub struct OutputView {
    state: Entity<AppState>,
    /// The display this window is on; its setup may change while open.
    display: String,
    /// Known beforehand in a window, whose own shape says nothing.
    ratio: Option<Ratio>,
    current: Picture,
    previous: Picture,
    /// Restarts the fade whenever the picture changes.
    generation: usize,
    opened: Instant,
    /// Redraws for new video frames of the players in use.
    frames: Vec<(EntityId, Subscription)>,
    focus: FocusHandle,
    run: Runner,
    /// How many pixels it has, as far as the state knows.
    seen: Option<(u32, u32)>,
    _observer: Subscription,
    _clock: Task<()>,
}

/// Passes a command on to the operator's window.
pub type Runner = Rc<dyn Fn(Command, &mut App)>;

fn picture(state: &AppState, display: &str) -> Picture {
    match (state.screen, &state.live) {
        (Screen::Black, _) => Picture::Black,
        (Screen::Logo, _) => Picture::Logo(state.logo.clone()),
        (_, None) => Picture::Black,
        (screen, Some(cue)) => {
            // Kept without the running clock, which must not cause a fade.
            let slide = cue.current().filter(|_| screen == Screen::Show);
            let slide = slide.map(|slide| state.shown(&cue.item, slide));
            let setup = state.screens.get(display).cloned().unwrap_or_default();
            Picture::Slide(Box::new((slide, state.theme_on(&setup, &cue.item))))
        }
    }
}

/// The logo as large as its place allows; `size` is that of the built-in one.
pub fn logo(path: &Option<PathBuf>, size: Pixels, brightness: Brightness) -> AnyElement {
    let area = div().size_full().flex().items_center().justify_center();
    match path.clone() {
        Some(path) => {
            let tone = Tone::new(brightness, 0.0, false);
            let picture = img(move |window: &mut Window, cx: &mut App| {
                tone::load(&path, tone, window, cx).map(Ok)
            });
            area.bg(black())
                .child(picture.size_full().object_fit(ObjectFit::Contain))
                .into_any_element()
        }
        None => area
            .bg(rgb(brightness.of(ink::BASE)))
            .text_color(rgb(brightness.of(ink::TEXT)))
            .text_size(size)
            .child("OpenShow")
            .into_any_element(),
    }
}

/// Sizes given for a 1920 × 1080 screen, scaled to the real one.
#[derive(Clone, Copy)]
struct Unit(f32);

impl Unit {
    fn of_window(window: &Window) -> Self {
        let size = window.viewport_size();
        Self((f32::from(size.width) / 1920.0).min(f32::from(size.height) / 1080.0))
    }

    fn of(self, size: f32) -> Pixels {
        px(size * self.0)
    }
}

/// A message running along the screen.
fn ticker(message: String, unit: Unit) -> Div {
    div()
        .w_full()
        .flex_none()
        .py(unit.of(16.0))
        .bg(black().opacity(0.92))
        .text_color(white())
        .text_size(unit.of(40.0))
        .overflow_hidden()
        .child(div().whitespace_nowrap().child(message).with_animation(
            "ticker",
            Animation::new(Duration::from_secs(18)).repeat(),
            |line, progress| line.ml(relative(1.0 - 2.0 * progress)),
        ))
}

/// The number of a child whose parents are asked to come.
fn nursery(number: String, unit: Unit) -> Div {
    div()
        .flex_none()
        .px(unit.of(24.0))
        .py(unit.of(8.0))
        .rounded(unit.of(12.0))
        .bg(rgb(ink::ALERT))
        .text_color(white())
        .text_size(unit.of(48.0))
        .line_height(relative(1.1))
        .child(number)
}

impl OutputView {
    pub fn new(
        state: Entity<AppState>,
        display: String,
        ratio: Option<Ratio>,
        run: Runner,
        cx: &mut Context<Self>,
    ) -> Self {
        let current = picture(state.read(cx), &display);
        let observer = cx.observe(&state, |this: &mut Self, state, cx| {
            let next = picture(state.read(cx), &this.display);
            if next != this.current {
                this.previous = std::mem::replace(&mut this.current, next);
                this.generation += 1;
            }
            this.follow_players(cx);
            cx.notify();
        });
        let clock = cx.spawn(async move |this: WeakEntity<Self>, cx| {
            loop {
                cx.background_executor().timer(Duration::from_secs(1)).await;
                let alive = this.update(cx, |this, cx| {
                    if this.setup(cx).role() == Role::Stage {
                        cx.notify();
                    }
                });
                if alive.is_err() {
                    break;
                }
            }
        });
        let mut this = Self {
            state,
            display,
            ratio,
            seen: None,
            previous: current.clone(),
            current,
            generation: 0,
            opened: Instant::now(),
            frames: Vec::new(),
            focus: cx.focus_handle(),
            run,
            _observer: observer,
            _clock: clock,
        };
        this.follow_players(cx);
        let id = cx.entity_id();
        cx.on_release(move |this, cx| {
            this.state.update(cx, |state, cx| state.set_output(id, None, cx));
        })
        .detach();
        this
    }

    fn setup(&self, cx: &App) -> ScreenSetup {
        self.state.read(cx).screens.get(&self.display).cloned().unwrap_or_default()
    }

    fn follow_players(&mut self, cx: &mut Context<Self>) {
        let players = self.state.read(cx).players.clone();
        self.frames.retain(|(id, _)| players.iter().any(|player| player.entity_id() == *id));
        for player in players {
            if !self.frames.iter().any(|(id, _)| *id == player.entity_id()) {
                let redraw = cx.observe(&player, |_, _, cx| cx.notify());
                self.frames.push((player.entity_id(), redraw));
            }
        }
    }

    fn paint(&self, picture: &Picture, look: (Ratio, Brightness), cx: &App) -> AnyElement {
        let (ratio, brightness) = look;
        let content = match picture {
            Picture::Black => return div().size_full().bg(black()).into_any_element(),
            Picture::Logo(path) => return logo(path, px(96.0), brightness),
            Picture::Slide(content) => content,
        };
        let state = self.state.read(cx);
        let (mut slide, theme) = (**content).clone();
        let tone = playing_tone(slide.as_ref(), &theme, brightness);
        let video = playing(slide.as_ref(), &theme)
            .and_then(|(media, looping)| state.player(&media, looping, cx)?.read(cx).frame(tone));
        if slide.as_ref().is_some_and(|slide| slide.countdown.is_some())
            && let Some(live) = state.live_slide().filter(|live| live.countdown.is_some())
        {
            slide = Some(live);
        }
        // Counted from the epoch of the window, so slides share one movement.
        let time = self.opened.elapsed().as_secs_f32() + Moment::default().time;
        let moment = Moment { video, time, brightness, ..Moment::default() };
        slide_at(slide, theme, ratio, moment).into_any_element()
    }

    fn stage(&self, unit: Unit, cx: &App) -> AnyElement {
        let state = self.state.read(cx);
        let look = |color, size| Theme {
            background: (0, 0),
            size,
            color,
            margin: 32.0,
            shadow: false,
            ..Theme::default()
        };
        let cue = state.live.as_ref();
        // Musicians keep their words even while the audience sees black.
        let now = state.live_slide().map(|slide| Slide { caption: String::new(), ..slide });
        let next = cue.and_then(|cue| cue.item.slides.get(cue.slide + 1)).cloned();
        let label = now.as_ref().map(|slide| slide.label.clone()).unwrap_or_default();
        let next_label = next.as_ref().map_or("End".to_owned(), |next| format!("Next: {}", next.label));
        let hidden = match state.screen {
            Screen::Show => None,
            Screen::Clear => Some("Text cleared"),
            Screen::Black => Some("Screen black"),
            Screen::Logo => Some("Showing logo"),
        };
        let muted = rgb(ink::MUTED);
        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(black())
            .text_color(white())
            .text_size(unit.of(30.0))
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(unit.of(16.0))
                    .px(unit.of(24.0))
                    .h(unit.of(76.0))
                    .child(div().text_color(rgb(ink::LABEL)).child(label))
                    .child(div().flex_1().min_w_0().truncate().text_color(muted)
                        .child(cue.map(|cue| cue.item.title.clone()).unwrap_or_default()))
                    .children(hidden.map(|text| div().text_color(rgb(ink::ALERT)).child(text)))
                    .children(state.nursery.clone().map(|number| nursery(number, unit)))
                    .child(jiff::Zoned::now().strftime("%H:%M:%S").to_string()),
            )
            .child(div().flex_1().min_h_0().child(slide_view(now, look(0xffffff, 54.0), Ratio::Wide)))
            .child(
                div()
                    .h(relative(0.26))
                    .flex_none()
                    .flex()
                    .items_center()
                    .border_t_1()
                    .border_color(rgb(ink::LINE))
                    .child(div().w(unit.of(320.0)).flex_none().px(unit.of(24.0)).text_color(muted).child(next_label))
                    .child(div().h_full().flex_1().min_w_0()
                        .child(slide_view(next, look(ink::MUTED, 84.0), Ratio::Wide))),
            )
            .children(state.stage_message.clone().map(|message| {
                div()
                    .flex_none()
                    .px(unit.of(24.0))
                    .py(unit.of(12.0))
                    .bg(rgb(ink::LABEL))
                    .text_color(rgb(ink::BASE))
                    .text_size(unit.of(44.0))
                    .child(message)
            }))
            .children(state.message.clone().map(|message| ticker(message, unit)))
            .into_any_element()
    }
}

impl Render for OutputView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let setup = self.setup(cx);
        let stage = setup.role() == Role::Stage;
        let ratio = setup.ratio.or(self.ratio);
        let ratio = ratio.unwrap_or_else(|| Ratio::of(window.viewport_size()));
        let look = (ratio, setup.brightness);
        let pixels = window.viewport_size().map(|side| {
            (f32::from(side) * window.scale_factor()).round().max(0.0) as u32
        });
        let seen = (!stage).then_some((pixels.width, pixels.height));
        if self.seen != seen {
            self.seen = seen;
            let (state, id) = (self.state.clone(), cx.entity_id());
            // Not while everything is being painted.
            cx.defer(move |cx| state.update(cx, |state, cx| state.set_output(id, seen, cx)));
        }
        let unit = Unit::of_window(window);
        let moving = |picture: &Picture| match picture {
            Picture::Slide(content) => {
                let (slide, theme) = &**content;
                let covered = slide.as_ref().is_some_and(|slide| slide.media.is_some());
                theme.motion.is_some() && theme.media.is_none() && !covered
            }
            _ => false,
        };
        if !stage && moving(&self.current) {
            window.request_animation_frame();
        }
        let layer = |child: AnyElement| div().absolute().inset_0().child(child);
        let layer_of = |color: Hsla| div().absolute().inset_0().bg(color);
        let pictures = if stage {
            vec![layer(self.stage(unit, cx)).into_any_element()]
        } else {
            vec![
                layer(self.paint(&self.previous, look, cx)).into_any_element(),
                layer(self.paint(&self.current, look, cx))
                    .with_animation(("fade", self.generation), Animation::new(FADE), |layer, at| {
                        layer.opacity(at)
                    })
                    .into_any_element(),
            ]
        };
        let (state, run) = (self.state.read(cx), self.run.clone());
        div()
            .relative()
            .size_full()
            .bg(black())
            .key_context(Scope::MAIN)
            .track_focus(&self.focus)
            .on_action(move |command: &Run, _, cx| run(command.0, cx))
            .children(pictures)
            // The stage display makes room for alerts, so no words get covered.
            .when(!stage, |this| {
                this.children(state.message.clone().map(|message| {
                    div().absolute().bottom_0().w_full().child(ticker(message, unit))
                }))
                .children(state.nursery.clone().map(|number| {
                    let edge = unit.of(36.0);
                    div().absolute().top(edge).right(edge).child(nursery(number, unit))
                }))
            })
            // Over everything, or the alerts would still be glaring.
            .when(!stage && setup.brightness.veil() > 0.0, |this| {
                this.child(layer_of(black().opacity(setup.brightness.veil())))
            })
    }
}

/// Identifies a display across restarts, so its setup can be remembered.
pub fn display_key(display: &Rc<dyn PlatformDisplay>) -> String {
    display.uuid().map_or_else(|_| format!("{:?}", display.id()), |uuid| uuid.to_string())
}

/// The socket a display is plugged into, such as "HDMI-A-1". GPUI passes on
/// only a hash of that name, so it is looked up among the computer's sockets.
pub fn socket(display: &Rc<dyn PlatformDisplay>) -> Option<String> {
    let id = display.uuid().ok()?;
    let sockets = std::fs::read_dir("/sys/class/drm").ok()?;
    let names = sockets.filter_map(|entry| entry.ok()?.file_name().into_string().ok());
    socket_named(id, names)
}

/// The system lists sockets as "card1-HDMI-A-1".
fn socket_named(id: uuid::Uuid, names: impl Iterator<Item = String>) -> Option<String> {
    names
        .filter_map(|name| name.split_once('-').map(|(_, socket)| socket.to_owned()))
        .find(|socket| uuid::Uuid::new_v5(&uuid::Uuid::NAMESPACE_DNS, socket.as_bytes()) == id)
}

type Opening = Task<Result<WindowHandle<OutputView>>>;

/// How an output uses its display.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    Screen,
    /// In a window, as the operator is working on this display.
    Window,
    /// In front of the operator's window, taking the keyboard.
    Swapped,
}

/// What an output window shows and whom it obeys.
#[derive(Clone)]
struct Source {
    state: Entity<AppState>,
    display: String,
    ratio: Option<Ratio>,
    run: Runner,
}

pub fn open(
    state: Entity<AppState>,
    display: &Rc<dyn PlatformDisplay>,
    place: Place,
    ratio: Ratio,
    run: Runner,
    cx: &mut App,
) -> Opening {
    let own = (place == Place::Window).then_some(ratio);
    let source = Source { state, display: display_key(display), ratio: own, run };
    let (id, bounds) = (Some(display.id()), display.bounds());
    let fullscreen = WindowBounds::Fullscreen(bounds);
    match place {
        Place::Screen => {}
        Place::Window => {
            let height = 540.0;
            let size = size(px(ratio.width_at(height)), px(height));
            let bounds = Bounds::centered(None, size, cx);
            let bounds = WindowBounds::Windowed(bounds);
            return open_with(bounds, None, WindowKind::Normal, false, source, cx);
        }
        Place::Swapped => {
            return open_with(fullscreen, id, WindowKind::Normal, true, source, cx);
        }
    }

    // Under Wayland the compositor decides where a fullscreen window goes,
    // which could cover the operator. A layer surface names its display.
    #[cfg(target_os = "linux")]
    if std::env::var_os("WAYLAND_DISPLAY").is_some() {
        use layer_shell::{Anchor, KeyboardInteractivity, Layer, LayerShellOptions};
        let kind = WindowKind::LayerShell(LayerShellOptions {
            namespace: "openshow-output".into(),
            layer: Layer::Overlay,
            anchor: Anchor::all(),
            // Covers panels instead of being pushed aside by them.
            exclusive_zone: Some(px(-1.0)),
            keyboard_interactivity: KeyboardInteractivity::None,
            ..LayerShellOptions::default()
        });
        let surface = Bounds::new(Point::default(), bounds.size);
        let opening =
            open_with(WindowBounds::Windowed(surface), id, kind, false, source.clone(), cx);
        return cx.spawn(async move |cx| match opening.await {
            Ok(opened) => Ok(opened),
            // Not every compositor offers layer surfaces.
            Err(_) => {
                cx.update(|cx| open_with(fullscreen, id, WindowKind::Normal, false, source, cx)).await
            }
        });
    }
    open_with(fullscreen, id, WindowKind::Normal, false, source, cx)
}

fn open_with(
    bounds: WindowBounds,
    display_id: Option<DisplayId>,
    kind: WindowKind,
    focus: bool,
    source: Source,
    cx: &mut App,
) -> Opening {
    let options = WindowOptions {
        window_bounds: Some(bounds),
        display_id,
        kind,
        titlebar: None,
        focus,
        app_id: Some("openshow-output".into()),
        ..WindowOptions::default()
    };
    // Not the kit's `open_window`: its root view draws a frame and a shadow.
    cx.open_window(options, move |window, cx| {
        let Source { state, display, ratio, run } = source;
        let view = cx.new(|cx| OutputView::new(state, display, ratio, run, cx));
        window.focus(&view.read(cx).focus.clone(), cx);
        view
    })
}

#[cfg(test)]
mod tests {
    use super::socket_named;
    use uuid::Uuid;

    #[test]
    fn displays_are_recognised_by_their_socket() {
        let names = || ["version", "card1", "card1-DP-3", "card1-HDMI-A-1"].map(String::from);
        let id = Uuid::new_v5(&Uuid::NAMESPACE_DNS, b"HDMI-A-1");
        assert_eq!(socket_named(id, names().into_iter()).as_deref(), Some("HDMI-A-1"));
        assert_eq!(socket_named(Uuid::nil(), names().into_iter()), None);
    }
}
