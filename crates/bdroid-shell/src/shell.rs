// SPDX-License-Identifier: GPL-3.0-or-later
//! The per-instance compositor.
//!
//! One `bdroid-shell` process owns one Wayland socket and one host window. The
//! guest sees a fixed `wl_output` at the instance resolution; the host window is
//! resizable and the guest frame is mapped into it by [`ScaledElement`].
//!
//! The display lives in an `Rc<RefCell<_>>` and is dispatched from a calloop fd
//! source. That avoids the `unsafe { display.get_mut() }` pattern used by the
//! upstream examples, because the workspace forbids `unsafe`.

mod gamepad;
mod graphics;
mod handlers;
mod input;
mod keymap;
mod pointer;
mod reload;
mod render;

use std::{
    cell::RefCell,
    os::fd::AsFd,
    path::PathBuf,
    rc::Rc,
    sync::Arc,
    time::{Duration, Instant},
};

use anyhow::{Context, anyhow, bail};
use bdroid_core::keymap::KeymapProfile;
use smithay::{
    backend::{
        renderer::{ImportDma, ImportMemWl, damage::OutputDamageTracker, gles::GlesRenderer},
        winit::{self, WinitEvent},
    },
    desktop::{PopupManager, Space, Window},
    input::{Seat, SeatState, keyboard::XkbConfig, pointer::CursorImageStatus},
    output::{Mode, Output, PhysicalProperties, Scale as OutputScale, Subpixel},
    reexports::{
        calloop::{EventLoop, Interest, Mode as CalloopMode, PostAction, generic::Generic},
        wayland_server::{Display, DisplayHandle, backend::ClientData},
        winit::{
            dpi::LogicalSize,
            window::{Fullscreen, WindowAttributes},
        },
    },
    utils::{Logical, Physical, Point, Size, Transform},
    wayland::{
        compositor::{CompositorClientState, CompositorState},
        dmabuf::{DmabufGlobal, DmabufState},
        selection::data_device::DataDeviceState,
        shell::xdg::XdgShellState,
        shm::ShmState,
        socket::ListeningSocketSource,
        viewporter::ViewporterState,
    },
};
use tracing::{info, warn};

use crate::{
    config::Args,
    scaling::{ScaleMode, Viewport},
};

use gamepad::GamepadSource;
use graphics::Graphics;
use keymap::Keymap;
use pointer::PointerClient;
use reload::KeymapSource;

/// State associated with one Wayland client. Every accepted client gets its own
/// `CompositorClientState`, as required by Smithay.
#[derive(Default)]
pub struct ClientState {
    compositor_state: CompositorClientState,
}

impl ClientData for ClientState {}

/// Everything the compositor needs for one instance.
pub struct Shell {
    display: Rc<RefCell<Display<Shell>>>,
    display_handle: DisplayHandle,
    start_time: Instant,

    graphics: Graphics,

    /// The fixed output advertised to the guest.
    guest_output: Output,
    /// Host-window-sized output used only for damage tracking.
    host_output: Output,
    damage_tracker: OutputDamageTracker,
    guest_size: Size<i32, Logical>,
    refresh: u32,
    scale_mode: ScaleMode,
    viewport: Viewport,

    space: Space<Window>,
    popups: PopupManager,

    compositor_state: CompositorState,
    xdg_shell_state: XdgShellState,
    shm_state: ShmState,
    _output_manager_state: smithay::wayland::output::OutputManagerState,
    _viewporter_state: ViewporterState,
    data_device_state: DataDeviceState,
    dmabuf_state: DmabufState,
    _dmabuf_global: DmabufGlobal,
    seat_state: SeatState<Shell>,
    seat: Seat<Shell>,

    pointer_location: Point<f64, Logical>,
    cursor_status: CursorImageStatus,
    keymap: Option<Keymap>,
    keymap_reload: Option<KeymapSource>,
    gamepad: Option<GamepadSource>,
    pointer: Option<PointerClient>,
    pointer_socket: Option<PathBuf>,
    pointer_locked: bool,
    focused: bool,
    pending_motion: (f64, f64),
    /// The compositor asked to close the window; the run loop destroys it after
    /// the dispatch returns, because a calloop source cannot remove itself.
    detach_requested: bool,
    /// Instance name and daemon socket for the detach report.
    name: Option<String>,
    daemon_socket: Option<PathBuf>,
}

impl Shell {
    fn new(
        event_loop: &mut EventLoop<Self>,
        display: Rc<RefCell<Display<Self>>>,
        args: Args,
        mut graphics: Graphics,
    ) -> anyhow::Result<Self> {
        let headless = graphics.is_headless();
        let name = args.name.clone();
        let daemon_socket = args.daemon_socket.clone();
        let display_handle = display.borrow().handle();
        let guest_size: Size<i32, Logical> = (args.width, args.height).into();
        let refresh_mhz = (args.refresh as i32) * 1000;
        let scale_mode = ScaleMode::from(args.scale);
        let keymap = if headless {
            None
        } else {
            if let Some(path) = &args.keymap
                && !path.is_file()
            {
                bail!("cannot load keymap {}: not found", path.display());
            }
            match &args.keymap {
                Some(path) => {
                    let profile = KeymapProfile::load(path)
                        .with_context(|| format!("cannot load keymap {}", path.display()))?;
                    for diagnostic in profile.diagnostics() {
                        warn!(%diagnostic, "keymap");
                    }
                    info!(
                        mappings = profile.mappings.len(),
                        path = %path.display(),
                        "keymap loaded"
                    );
                    Some(Keymap::new(profile, (args.width, args.height)))
                }
                None => None,
            }
        };
        let gamepad = keymap
            .as_ref()
            .filter(|keymap| keymap.uses_gamepad())
            .map(|_| GamepadSource::start());
        let mouse_profile = keymap.as_ref().is_some_and(|keymap| keymap.has_mouse_fps());
        let pointer_socket = args.pointer_socket.clone();
        let pointer = if headless {
            None
        } else {
            match (&pointer_socket, mouse_profile) {
                (Some(path), true) => Some(PointerClient::connect(path).with_context(|| {
                    format!(
                        "cannot connect to the POINTER input socket {}",
                        path.display()
                    )
                })?),
                (None, true) => {
                    bail!("the keymap uses pointer = \"mouse\" but --pointer-socket is missing")
                }
                _ => None,
            }
        };

        let compositor_state = CompositorState::new::<Self>(&display_handle);
        let xdg_shell_state = XdgShellState::new::<Self>(&display_handle);
        let mut shm_state = ShmState::new::<Self>(&display_handle, vec![]);
        shm_state.update_formats(graphics.renderer().shm_formats());
        let output_manager_state =
            smithay::wayland::output::OutputManagerState::new_with_xdg_output::<Self>(
                &display_handle,
            );
        let viewporter_state = ViewporterState::new::<Self>(&display_handle);
        let data_device_state = DataDeviceState::new::<Self>(&display_handle);

        let mut seat_state = SeatState::new();
        let mut seat = seat_state.new_wl_seat(&display_handle, "bdroid");
        seat.add_keyboard(XkbConfig::default(), 200, 25)
            .map_err(|err| anyhow!("cannot create keyboard: {err}"))?;
        seat.add_pointer();
        seat.add_touch();

        let guest_mode = Mode {
            size: Size::from((args.width, args.height)),
            refresh: refresh_mhz,
        };
        let guest_output = Output::new(
            format!("bdroid-{}", args.socket),
            PhysicalProperties {
                size: (0, 0).into(),
                subpixel: Subpixel::Unknown,
                make: "blackdroid".into(),
                model: "Android".into(),
            },
        );
        guest_output.create_global::<Self>(&display_handle);
        guest_output.change_current_state(
            Some(guest_mode),
            Some(Transform::Normal),
            Some(OutputScale::Integer(1)),
            Some(Point::from((0, 0))),
        );
        guest_output.set_preferred(guest_mode);

        let host_size = graphics.host_size();
        let host_mode = Mode {
            size: host_size,
            refresh: refresh_mhz,
        };
        let host_output = Output::new(
            "bdroid-host".into(),
            PhysicalProperties {
                size: (0, 0).into(),
                subpixel: Subpixel::Unknown,
                make: "blackdroid".into(),
                model: "Host".into(),
            },
        );
        // Winit's EGL surface is presented with the opposite vertical origin, so the
        // damage tracker must render the host frame through a 180-degree flip. This
        // matches the winit backend in Smithay's `anvil` example. The offscreen
        // target has no such flip.
        host_output.change_current_state(
            Some(host_mode),
            Some(graphics.host_transform()),
            Some(OutputScale::Integer(1)),
            Some(Point::from((0, 0))),
        );
        host_output.set_preferred(host_mode);
        let damage_tracker = OutputDamageTracker::from_output(&host_output);

        let (dmabuf_state, dmabuf_global) =
            Self::create_dmabuf_global(&display_handle, &mut graphics);

        let socket = ListeningSocketSource::with_name(&args.socket)
            .map_err(|err| anyhow!("cannot bind Wayland socket {:?}: {err}", args.socket))?;
        event_loop
            .handle()
            .insert_source(socket, |stream, _, state: &mut Self| {
                match state
                    .display_handle
                    .insert_client(stream, Arc::new(ClientState::default()))
                {
                    Ok(_) => info!("wayland client connected"),
                    Err(err) => warn!(%err, "failed to accept wayland client"),
                }
            })
            .map_err(|err| anyhow!("cannot watch Wayland socket: {err:?}"))?;

        let display_fd = {
            let display = display.borrow();
            display
                .as_fd()
                .try_clone_to_owned()
                .context("cannot duplicate the Wayland display fd")?
        };
        event_loop
            .handle()
            .insert_source(
                Generic::new(display_fd, Interest::READ, CalloopMode::Level),
                |_, _, state: &mut Self| {
                    let display = state.display.clone();
                    let mut display = display.borrow_mut();
                    if let Err(err) = display.dispatch_clients(state) {
                        warn!(%err, "wayland dispatch failed");
                    }
                    if let Err(err) = display.flush_clients() {
                        warn!(%err, "wayland flush failed");
                    }
                    Ok(PostAction::Continue)
                },
            )
            .map_err(|err| anyhow!("cannot watch the Wayland display: {err:?}"))?;

        let viewport = Viewport::new(scale_mode, host_size, guest_size);
        let mut space = Space::default();
        space.map_output(&guest_output, (0, 0));

        Ok(Self {
            display,
            display_handle,
            start_time: Instant::now(),
            graphics,
            guest_output,
            host_output,
            damage_tracker,
            guest_size,
            refresh: args.refresh,
            scale_mode,
            viewport,
            space,
            popups: PopupManager::default(),
            compositor_state,
            xdg_shell_state,
            shm_state,
            _output_manager_state: output_manager_state,
            _viewporter_state: viewporter_state,
            data_device_state,
            dmabuf_state,
            _dmabuf_global: dmabuf_global,
            seat_state,
            seat,
            pointer_location: Point::from((0.0, 0.0)),
            cursor_status: CursorImageStatus::default_named(),
            keymap,
            keymap_reload: (!headless && (args.keymap.is_some() || args.profiles.is_some())).then(
                || {
                    KeymapSource::new(
                        args.keymap.clone(),
                        args.profiles.clone(),
                        args.foreground.clone(),
                    )
                },
            ),
            gamepad,
            pointer,
            pointer_socket,
            pointer_locked: false,
            focused: true,
            pending_motion: (0.0, 0.0),
            detach_requested: false,
            name,
            daemon_socket,
        })
    }

    fn create_dmabuf_global(
        display_handle: &DisplayHandle,
        graphics: &mut Graphics,
    ) -> (DmabufState, DmabufGlobal) {
        let mut state = DmabufState::new();
        let global =
            state.create_global::<Self>(display_handle, graphics.renderer().dmabuf_formats());
        (state, global)
    }

    fn refresh_mhz(&self) -> i32 {
        (self.refresh as i32) * 1000
    }

    fn handle_winit_event(&mut self, event: WinitEvent) {
        match event {
            WinitEvent::Resized { size, .. } => self.resize(size),
            WinitEvent::Input(event) => self.handle_input(event),
            WinitEvent::CloseRequested => self.detach_requested = true,
            WinitEvent::Focus(focused) => {
                self.focused = focused && !self.graphics.is_detached();
                if !self.focused {
                    self.release_keymap();
                }
            }
            WinitEvent::PointerMotionRelative { delta_x, delta_y } => {
                // Read immediately, apply once per frame: the guest samples touches
                // at its display rate, and one motion per frame avoids jitter from
                // a burst of sub-frame touch events.
                self.pending_motion.0 += delta_x;
                self.pending_motion.1 += delta_y;
            }
            WinitEvent::Redraw => {}
        }
    }

    fn take_detach_request(&mut self) -> bool {
        std::mem::take(&mut self.detach_requested)
    }

    /// Closing the window keeps the instance alive (ADR-0033). The compositor
    /// renders into an offscreen target so the guest keeps its display, and the
    /// daemon only stops the instance on a real shell exit.
    fn detach_window(&mut self) -> anyhow::Result<()> {
        self.graphics.detach()?;
        self.focused = false;
        self.release_keymap();
        self.host_output.change_current_state(
            None,
            Some(self.graphics.host_transform()),
            None,
            None,
        );
        self.damage_tracker = OutputDamageTracker::from_output(&self.host_output);
        info!("window closed; the instance keeps running in the background");
        if let (Some(socket), Some(name)) = (self.daemon_socket.clone(), self.name.clone()) {
            // The daemon may be down; its retry belongs off the render thread.
            std::thread::spawn(move || {
                match bdroid_client::Client::connect(&socket)
                    .and_then(|mut client| client.window_detached(&name))
                {
                    Ok(_) => info!("reported the detached window to the daemon"),
                    Err(error) => {
                        warn!(%error, "cannot report the detached window to the daemon")
                    }
                }
            });
        }
        Ok(())
    }

    fn resize(&mut self, size: Size<i32, Physical>) {
        // The window is gone; the offscreen target and the damage tracker keep
        // the size they had when it was closed.
        if self.graphics.is_detached() {
            return;
        }
        let size = Size::from((size.w.max(1), size.h.max(1)));
        let mode = Mode {
            size,
            refresh: self.refresh_mhz(),
        };
        self.host_output.change_current_state(
            Some(mode),
            Some(self.graphics.host_transform()),
            Some(OutputScale::Integer(1)),
            Some(Point::from((0, 0))),
        );
        self.host_output.set_preferred(mode);
        self.damage_tracker = OutputDamageTracker::from_output(&self.host_output);
        self.viewport = Viewport::new(self.scale_mode, size, self.guest_size);
    }

    fn toggle_fullscreen(&mut self) {
        let Some(window) = self.graphics.window() else {
            return;
        };
        if window.fullscreen().is_some() {
            window.set_fullscreen(None);
        } else {
            window.set_fullscreen(Some(Fullscreen::Borderless(None)));
        }
    }
}

pub fn run(args: Args) -> anyhow::Result<()> {
    if args.width <= 0 || args.height <= 0 {
        bail!("width and height must be positive");
    }
    if args.refresh == 0 || args.refresh > 1000 {
        bail!("refresh must be between 1 and 1000 Hz");
    }

    let mut event_loop =
        EventLoop::<Shell>::try_new().context("cannot create the shell event loop")?;
    let display = Rc::new(RefCell::new(
        Display::new().context("cannot create the Wayland display")?,
    ));

    let (graphics, event_source) = if args.headless {
        (Graphics::headless(args.width, args.height)?, None)
    } else {
        let attributes = WindowAttributes::default()
            .with_title(args.title.clone())
            .with_inner_size(LogicalSize::new(
                f64::from(args.width),
                f64::from(args.height),
            ));
        let (backend, source) = winit::init_from_attributes::<GlesRenderer>(attributes)
            .map_err(|err| anyhow!("cannot create the host window: {err:?}"))?;
        (Graphics::from_backend(backend), Some(source))
    };

    let mut shell = Shell::new(&mut event_loop, display, args, graphics)?;
    let mut window_source = None;
    if let Some(source) = event_source {
        window_source = Some(
            event_loop
                .handle()
                .insert_source(source, |event, _, shell| shell.handle_winit_event(event))
                .map_err(|err| anyhow!("cannot watch the host window: {err:?}"))?,
        );
    }
    let frame_budget = Duration::from_secs_f64(1.0 / f64::from(shell.refresh.max(1)));

    loop {
        let dispatch = event_loop.dispatch(Some(frame_budget), &mut shell);

        // A calloop source cannot remove itself, so the close request is applied
        // here. Dropping the winit event loop destroys the toplevel: Wayland has
        // no unmap, and a minimized window keeps a task entry the user asked to
        // remove. The guest display lives on the shell's own Wayland display.
        if shell.take_detach_request() {
            match shell.detach_window() {
                Ok(()) => {
                    if let Some(token) = window_source.take() {
                        event_loop.handle().remove(token);
                    }
                }
                Err(err) => warn!(%err, "cannot detach the window; keeping it open"),
            }
        }

        if let Err(err) = dispatch {
            warn!(%err, "shell event loop failed");
            break;
        }

        // Input may have arrived during the wait; flush touch events before the
        // render so the guest sees them one frame earlier.
        if let Err(err) = shell.display_handle.flush_clients() {
            warn!(%err, "wayland flush failed");
        }

        shell.tick_keymap();
        shell.space.refresh();
        shell.popups.cleanup();

        if let Err(err) = shell.render_frame() {
            warn!(%err, "shell render failed");
        }
        if let Err(err) = shell.display_handle.flush_clients() {
            warn!(%err, "wayland flush failed");
        }
    }

    Ok(())
}
