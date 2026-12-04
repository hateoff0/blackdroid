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
mod language;
mod panel;
mod pointer;
mod reload;
mod render;

use std::{
    cell::RefCell,
    collections::HashSet,
    io::{BufRead, BufReader, Write},
    os::{
        fd::AsFd,
        unix::net::{UnixListener, UnixStream},
    },
    path::{Path, PathBuf},
    rc::Rc,
    sync::Arc,
    time::{Duration, Instant},
};

use anyhow::{Context, anyhow, bail};
use bdroid_core::Language;
use bdroid_core::keymap::KeymapProfile;
use smithay::{
    backend::{
        renderer::{ImportDma, ImportMemWl, damage::OutputDamageTracker, glow::GlowRenderer},
        winit::{self, WinitEvent, WinitEventLoop},
    },
    desktop::{PopupManager, Space, Window},
    input::{Seat, SeatState, keyboard::XkbConfig, pointer::CursorImageStatus},
    output::{Mode, Output, PhysicalProperties, Scale as OutputScale, Subpixel},
    reexports::{
        calloop::{EventLoop, Interest, Mode as CalloopMode, PostAction, generic::Generic},
        wayland_server::{Display, DisplayHandle, backend::ClientData},
        winit::{
            dpi::LogicalSize,
            platform::wayland::WindowAttributesExtWayland,
            window::{Fullscreen, Icon, WindowAttributes},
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
    /// Last host-window pointer position, kept for panel hit-testing because a
    /// button event carries no position of its own.
    host_pointer: Point<f64, Physical>,
    cursor_status: CursorImageStatus,
    keymap: Option<Keymap>,
    keymap_reload: Option<KeymapSource>,
    gamepad: Option<GamepadSource>,
    pointer: Option<PointerClient>,
    /// Evdev keys the guest keyboard currently sees down, so the editor or a
    /// focus loss can lift them instead of leaving Android with a stuck key.
    guest_keys: HashSet<u32>,
    pointer_socket: Option<PathBuf>,
    pointer_locked: bool,
    focused: bool,
    /// Android has an editor focused; bindings are paused and keys pass through.
    ime_paused: bool,
    pending_motion: (f64, f64),
    panel: bdroid_panel::Panel,
    panel_egui: smithay_egui::EguiState,
    panel_popup_egui: smithay_egui::EguiState,
    /// The modal keymap editor replaces the strip while it is open.
    keymap_editor: Option<bdroid_panel::keymap::Editor>,
    editor_egui: smithay_egui::EguiState,
    /// The in-game controller overlay; input-transparent, drawn over the guest.
    hud_egui: smithay_egui::EguiState,
    /// Resolved `user.language`, shared by the strip, the editor and the HUD.
    language: Language,
    language_watch: Option<language::LanguageWatch>,
    /// The transient mini-bar holding the buttons that did not fit the strip.
    panel_popup: bool,
    panel_position: crate::config::PanelPositionArg,
    panel_open: bool,
    /// The sidebar state to restore when the window is reopened.
    panel_on_attach: bool,
    /// The panel received the press and must receive the matching release,
    /// even if the pointer leaves the panel before the release.
    panel_pointer_down: bool,
    /// Host keys reserved for the window and the panel; never sent to the guest.
    key_sidebar: u32,
    key_fullscreen: u32,
    /// The compositor asked to close the window; the run loop destroys it after
    /// the dispatch returns, because a calloop source cannot remove itself.
    detach_requested: bool,
    /// The control socket asked for the window back; the run loop recreates it
    /// because the winit loop is not reachable from a calloop callback.
    attach_requested: bool,
    /// Accepted control connection waiting for the result of an attach.
    control_reply: Option<UnixStream>,
    control: Option<UnixListener>,
    control_path: Option<PathBuf>,
    /// `--headless`: no window can ever be attached.
    headless: bool,
    title: String,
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
        let key_sidebar = bdroid_core::hotkey::function_keycode(&args.key_sidebar)
            .map_err(|error| anyhow!("invalid --key-sidebar: {error}"))?;
        let key_fullscreen = bdroid_core::hotkey::function_keycode(&args.key_fullscreen)
            .map_err(|error| anyhow!("invalid --key-fullscreen: {error}"))?;
        if key_sidebar == key_fullscreen {
            bail!("--key-sidebar and --key-fullscreen must be different keys");
        }
        let start_panel = !headless && !args.no_sidebar;
        let name = args.name.clone();
        let daemon_socket = args.daemon_socket.clone();
        let language_watch = language::LanguageWatch::new(args.config.clone());
        let language = language_watch.language();
        let display_handle = display.borrow().handle();
        let guest_size: Size<i32, Logical> = (args.width, args.height).into();
        let refresh_mhz = (args.refresh as i32) * 1000;
        let scale_mode = ScaleMode::from(args.scale);
        let keymap = if headless {
            None
        } else {
            initial_keymap(args.keymap.as_deref(), (args.width, args.height))?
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

        let mut shell = Self {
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
            host_pointer: Point::from((0.0, 0.0)),
            cursor_status: CursorImageStatus::default_named(),
            keymap,
            guest_keys: HashSet::new(),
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
            ime_paused: false,
            pending_motion: (0.0, 0.0),
            panel: bdroid_panel::Panel { language },
            panel_egui: panel::egui_state(host_size),
            panel_popup_egui: panel::egui_state(host_size),
            keymap_editor: None,
            editor_egui: panel::full_egui_state(host_size),
            hud_egui: panel::full_egui_state(host_size),
            language,
            language_watch: Some(language_watch),
            panel_popup: false,
            panel_position: args.panel_position,
            panel_open: false,
            panel_on_attach: start_panel,
            panel_pointer_down: false,
            key_sidebar,
            key_fullscreen,
            detach_requested: false,
            attach_requested: false,
            control_reply: None,
            control: None,
            control_path: args.control_socket.clone(),
            headless: args.headless,
            title: args.title.clone(),
            name,
            daemon_socket,
        };
        if start_panel {
            shell.open_panel();
        }
        Ok(shell)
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
                self.focus_panel(self.focused);
                if !self.focused {
                    self.release_keymap();
                    self.release_guest_keys();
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

    fn take_attach_request(&mut self) -> bool {
        std::mem::take(&mut self.attach_requested)
    }

    fn window_state_path(&self) -> Option<PathBuf> {
        self.control_path
            .as_ref()
            .map(|path| path.with_extension("window"))
    }

    /// Mirror the window state next to the control socket so the daemon can recover
    /// it after a restart without asking the shell.
    fn write_window_state(&self) {
        let Some(path) = self.window_state_path() else {
            return;
        };
        let state = if self.headless {
            "headless"
        } else if self.graphics.is_detached() {
            "detached"
        } else {
            "open"
        };
        if let Err(error) = std::fs::write(&path, format!("{state}\n")) {
            warn!(%error, path = %path.display(), "cannot write the window state");
        }
    }

    /// Read one command from a pending control connection. Only `open` exists;
    /// the reply waits until the run loop has tried to recreate the window.
    fn accept_control(&mut self) {
        let Some(listener) = &self.control else {
            return;
        };
        let stream = match listener.accept() {
            Ok((stream, _)) => stream,
            Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => return,
            Err(error) => {
                warn!(%error, "cannot accept a window control connection");
                return;
            }
        };
        let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
        let mut command = String::new();
        let read = BufReader::new(&stream).read_line(&mut command);
        match (read, command.trim()) {
            (Ok(_), "open") => {
                self.attach_requested = true;
                self.control_reply = Some(stream);
            }
            (Ok(_), other) => {
                let mut stream = stream;
                let _ = writeln!(stream, "error unknown command {other}");
            }
            (Err(error), _) => {
                let mut stream = stream;
                let _ = writeln!(stream, "error cannot read the command: {error}");
            }
        }
    }

    fn reply_control(&mut self, result: anyhow::Result<()>) {
        let Some(mut stream) = self.control_reply.take() else {
            return;
        };
        let line = match result {
            Ok(()) => "window open\n".to_owned(),
            Err(error) => format!("error {error:#}\n"),
        };
        if let Err(error) = stream.write_all(line.as_bytes()) {
            warn!(%error, "cannot answer the window control connection");
        }
    }

    /// Recreate the host window on the running winit loop and render into it again.
    ///
    /// The guest kept its Wayland socket and its Android session while detached, so
    /// this only swaps the output sink; it never calls `session.start`.
    fn attach_window(&mut self, event_loop: &mut WinitEventLoop) -> anyhow::Result<()> {
        if self.headless {
            bail!("this shell was started headless and has no window");
        }
        if !self.graphics.is_detached() {
            return Ok(());
        }
        let attributes = WindowAttributes::default()
            .with_title(self.title.clone())
            .with_name("bdroid-shell", "bdroid-shell")
            .with_window_icon(window_icon())
            .with_inner_size(LogicalSize::new(
                f64::from(self.guest_size.w),
                f64::from(self.guest_size.h),
            ));
        let window = event_loop
            .create_window(attributes)
            .map_err(|err| anyhow!("cannot create the host window: {err:?}"))?;
        let backend = match winit::init_from_window::<GlowRenderer>(window) {
            Ok(backend) => backend,
            Err(err) => {
                // Do not keep an invisible window when the renderer cannot bind it.
                event_loop.release_window();
                return Err(anyhow!("cannot render into the host window: {err:?}"));
            }
        };
        self.graphics.attach(backend);
        let size = self.graphics.host_size();
        self.reset_egui(size);
        self.focused = true;
        self.resize(size);
        if self.panel_on_attach {
            self.open_panel();
        }
        self.write_window_state();
        info!("window reopened; the guest session was not restarted");
        Ok(())
    }

    /// Closing the window keeps the instance alive (ADR-0033). The compositor
    /// renders into an offscreen target so the guest keeps its display, and the
    /// daemon only stops the instance on a real shell exit.
    fn detach_window(&mut self) -> anyhow::Result<()> {
        self.panel_on_attach = self.panel_open;
        self.close_panel();
        self.graphics.detach()?;
        let size = self.graphics.host_size();
        self.reset_egui(size);
        self.focused = false;
        self.release_keymap();
        self.release_guest_keys();
        self.host_output.change_current_state(
            None,
            Some(self.graphics.host_transform()),
            None,
            None,
        );
        self.damage_tracker = OutputDamageTracker::from_output(&self.host_output);
        self.write_window_state();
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
        self.refresh_viewport();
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

/// The blackdroid mark for the host window, premultiplied RGBA from `assets/icon.svg`.
fn window_icon() -> Option<Icon> {
    Icon::from_rgba(include_bytes!("../assets/icon.rgba").to_vec(), 64, 64).ok()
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

    let (graphics, mut winit_loop) = if args.headless {
        (Graphics::headless(args.width, args.height)?, None)
    } else {
        let attributes = WindowAttributes::default()
            .with_title(args.title.clone())
            .with_name("bdroid-shell", "bdroid-shell")
            .with_window_icon(window_icon())
            .with_inner_size(LogicalSize::new(
                f64::from(args.width),
                f64::from(args.height),
            ));
        let (backend, event_loop) = winit::init_from_attributes::<GlowRenderer>(attributes)
            .map_err(|err| anyhow!("cannot create the host window: {err:?}"))?;
        (Graphics::from_backend(backend), Some(event_loop))
    };

    let mut shell = Shell::new(&mut event_loop, display, args, graphics)?;
    if let Some(path) = shell.control_path.clone() {
        let listener = bind_control(&path)?;
        shell.control = Some(
            listener
                .try_clone()
                .with_context(|| format!("cannot duplicate the control socket {path:?}"))?,
        );
        event_loop
            .handle()
            .insert_source(
                Generic::new(listener, Interest::READ, CalloopMode::Level),
                |_, _, shell: &mut Shell| {
                    shell.accept_control();
                    Ok(PostAction::Continue)
                },
            )
            .map_err(|err| anyhow!("cannot watch the control socket: {err:?}"))?;
    }
    shell.write_window_state();
    let frame_budget = Duration::from_secs_f64(1.0 / f64::from(shell.refresh.max(1)));

    loop {
        // The winit loop stays alive while detached so a later `open` can create
        // a new window on it (ADR-0046). It is pumped by hand because the attach
        // path needs the loop itself, which a calloop source would own.
        if let Some(winit_loop) = winit_loop.as_mut() {
            winit_loop.dispatch_new_events(|event| shell.handle_winit_event(event));
        }

        let dispatch = event_loop.dispatch(Some(frame_budget), &mut shell);

        // A calloop source cannot remove itself, so the close request is applied
        // here. Dropping the window's last reference destroys the toplevel: Wayland
        // has no unmap, and a minimized window keeps a task entry the user asked
        // to remove. The guest display lives on the shell's own Wayland display.
        if shell.take_detach_request() {
            match shell.detach_window() {
                Ok(()) => {
                    if let Some(winit_loop) = winit_loop.as_mut() {
                        winit_loop.release_window();
                    }
                }
                Err(err) => warn!(%err, "cannot detach the window; keeping it open"),
            }
        }

        // The control socket only records the request; the window is created here,
        // where the winit loop is reachable.
        if shell.take_attach_request() {
            let result = match winit_loop.as_mut() {
                Some(winit_loop) => shell.attach_window(winit_loop),
                None => Err(anyhow!("no winit event loop")),
            };
            shell.reply_control(result);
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

    if let Some(path) = &shell.control_path {
        let _ = std::fs::remove_file(path);
        let _ = std::fs::remove_file(path.with_extension("window"));
    }
    Ok(())
}

/// Load the fallback keymap if its file exists. The daemon always passes the
/// path so the editor can create the profile later; the reload source starts
/// watching it, and a missing file simply means no keymap at startup.
fn initial_keymap(path: Option<&Path>, size: (i32, i32)) -> anyhow::Result<Option<Keymap>> {
    let Some(path) = path else {
        return Ok(None);
    };
    if !path.is_file() {
        info!(path = %path.display(), "keymap profile not created yet");
        return Ok(None);
    }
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
    Ok(Some(Keymap::new(profile, size)))
}

/// Bind the window control socket and leave a stale one behind if it is a socket.
fn bind_control(path: &Path) -> anyhow::Result<UnixListener> {
    if let Some(parent) = path.parent() {
        bdroid_core::ensure_private_dir(parent)
            .with_context(|| format!("cannot create {}", parent.display()))?;
    }
    match std::fs::remove_file(path) {
        Ok(()) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => {
            return Err(error).with_context(|| format!("cannot clear {}", path.display()));
        }
    }
    let listener = UnixListener::bind(path)
        .with_context(|| format!("cannot bind the control socket {}", path.display()))?;
    listener
        .set_nonblocking(true)
        .context("cannot make the control socket nonblocking")?;
    std::fs::set_permissions(path, std::os::unix::fs::PermissionsExt::from_mode(0o600))
        .with_context(|| format!("cannot restrict {}", path.display()))?;
    Ok(listener)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_path(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!(
            "bdroid-shell-keymap-{}-{name}.json",
            std::process::id()
        ))
    }

    #[test]
    fn a_missing_keymap_does_not_block_startup() {
        let path = temp_path("missing");
        let _ = std::fs::remove_file(&path);
        assert!(initial_keymap(Some(&path), (1280, 720)).unwrap().is_none());
    }

    #[test]
    fn a_broken_keymap_is_still_an_error() {
        let path = temp_path("broken");
        std::fs::write(&path, "not json").unwrap();
        assert!(initial_keymap(Some(&path), (1280, 720)).is_err());
        let _ = std::fs::remove_file(&path);
    }
}
