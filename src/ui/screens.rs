//! How large the screens are before there is a window. GPUI knows only whole
//! scale factors at that point, so on a laptop enlarged by a quarter it takes
//! the screen for much smaller than it is.

use gpui_kit::{App, Pixels, Size};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Screen {
    /// As windows measure it.
    pub size: Size<Pixels>,
    /// How many real pixels each of those has.
    pub factor: f32,
}

pub fn screens(cx: &App) -> Vec<Screen> {
    #[cfg(target_os = "linux")]
    if super::scale::on_wayland() {
        match wayland::screens() {
            Ok(screens) if !screens.is_empty() => return screens,
            Ok(_) => {}
            Err(error) => eprintln!("guessing the size of the screens: {error:#}"),
        }
    }
    let mut displays = cx.displays();
    // The window opens on the primary one, where the system says which it is.
    if let Some(primary) = cx.primary_display() {
        displays.retain(|display| display.id() == primary.id());
    }
    // Here the factor is known only to windows, which correct it at once.
    displays.iter().map(|display| Screen { size: display.bounds().size, factor: 1.0 }).collect()
}

#[cfg(target_os = "linux")]
mod wayland {
    use super::Screen;
    use anyhow::Result;
    use gpui_kit::{px, size};
    use wayland_client::{
        Connection, Dispatch, Proxy, QueueHandle, WEnum, delegate_noop,
        globals::{GlobalListContents, registry_queue_init},
        protocol::{
            wl_output::{self, WlOutput},
            wl_registry::{self, WlRegistry},
        },
    };
    use wayland_protocols::xdg::xdg_output::zv1::client::{
        zxdg_output_manager_v1::ZxdgOutputManagerV1,
        zxdg_output_v1::{self, ZxdgOutputV1},
    };

    /// The longer side in real pixels, and the size on the desktop.
    #[derive(Clone, Copy, Default)]
    struct Output {
        pixels: i32,
        logical: (i32, i32),
    }

    struct Outputs(Vec<Output>);

    impl Dispatch<WlRegistry, GlobalListContents> for Outputs {
        fn event(
            _: &mut Self,
            _: &WlRegistry,
            _: wl_registry::Event,
            _: &GlobalListContents,
            _: &Connection,
            _: &QueueHandle<Self>,
        ) {
        }
    }

    impl Dispatch<WlOutput, usize> for Outputs {
        fn event(
            outputs: &mut Self,
            _: &WlOutput,
            event: wl_output::Event,
            index: &usize,
            _: &Connection,
            _: &QueueHandle<Self>,
        ) {
            if let wl_output::Event::Mode { flags: WEnum::Value(flags), width, height, .. } = event
                && flags.contains(wl_output::Mode::Current)
            {
                outputs.0[*index].pixels = width.max(height);
            }
        }
    }

    impl Dispatch<ZxdgOutputV1, usize> for Outputs {
        fn event(
            outputs: &mut Self,
            _: &ZxdgOutputV1,
            event: zxdg_output_v1::Event,
            index: &usize,
            _: &Connection,
            _: &QueueHandle<Self>,
        ) {
            if let zxdg_output_v1::Event::LogicalSize { width, height } = event {
                outputs.0[*index].logical = (width, height);
            }
        }
    }

    delegate_noop!(Outputs: ignore ZxdgOutputManagerV1);

    pub fn screens() -> Result<Vec<Screen>> {
        let connection = Connection::connect_to_env()?;
        let (globals, mut queue) = registry_queue_init::<Outputs>(&connection)?;
        let handle = queue.handle();
        let manager: ZxdgOutputManagerV1 = globals.bind(&handle, 1..=3, ())?;
        let names = globals.contents().with_list(|globals| {
            let outputs = globals.iter().filter(|it| it.interface == WlOutput::interface().name);
            outputs.map(|output| output.name).collect::<Vec<_>>()
        });
        let mut outputs = Outputs(vec![Output::default(); names.len()]);
        for (index, name) in names.into_iter().enumerate() {
            let output: WlOutput = globals.registry().bind(name, 1, &handle, index);
            manager.get_xdg_output(&output, &handle, index);
        }
        queue.roundtrip(&mut outputs)?;
        let known = outputs.0.into_iter().filter(|output| output.logical.0.min(output.logical.1) > 0);
        Ok(known
            .map(|Output { pixels, logical: (width, height) }| Screen {
                size: size(px(width as f32), px(height as f32)),
                factor: pixels.max(1) as f32 / width.max(height) as f32,
            })
            .collect())
    }
}
