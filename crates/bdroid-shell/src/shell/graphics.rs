// SPDX-License-Identifier: GPL-3.0-or-later
//! The output sink of one shell: a host window or an offscreen EGL target (ADR-0032).
//!
//! Both variants own the same [`GlesRenderer`]. The window variant presents through
//! winit; the headless variant renders the guest frame into a persistent texture and
//! drops it, which keeps the dmabuf import and buffer-release paths identical.

use anyhow::anyhow;
use smithay::{
    backend::{
        allocator::Fourcc,
        egl::{EGLContext, EGLDisplay, native::EGLSurfacelessDisplay},
        renderer::{
            Bind, Offscreen as _,
            damage::OutputDamageTracker,
            gles::{GlesRenderer, GlesTexture},
        },
        winit::WinitGraphicsBackend,
    },
    reexports::winit::window::Window as WinitWindow,
    utils::{Buffer as BufferCoords, Physical, Size, Transform},
};

use crate::render::ScaledElement;

const CLEAR: [f32; 4] = [0.0, 0.0, 0.0, 1.0];

pub(super) enum Graphics {
    Window(Box<WindowGraphics>),
    Headless(Box<Headless>),
}

pub(super) struct WindowGraphics {
    backend: WinitGraphicsBackend<GlesRenderer>,
    /// Set after the window is closed: frames go to this texture and are dropped,
    /// while the guest keeps its display and buffer flow.
    offscreen: Option<Offscreen>,
}

struct Offscreen {
    target: GlesTexture,
    size: Size<i32, Physical>,
    first_frame: bool,
}

impl WindowGraphics {
    pub(super) fn new(backend: WinitGraphicsBackend<GlesRenderer>) -> Self {
        Self {
            backend,
            offscreen: None,
        }
    }

    /// Keep the compositor and the Wayland socket alive without presenting to the
    /// host. Frames still render into an offscreen target so the guest keeps its
    /// display and its buffers are released.
    fn detach(&mut self) -> anyhow::Result<()> {
        if self.offscreen.is_some() {
            return Ok(());
        }
        let size = self.backend.window_size();
        let target = self
            .backend
            .renderer()
            .create_buffer(
                Fourcc::Xrgb8888,
                Size::<i32, BufferCoords>::from((size.w, size.h)),
            )
            .map_err(|err| anyhow!("cannot create the detached render target: {err:?}"))?;
        self.offscreen = Some(Offscreen {
            target,
            size,
            first_frame: true,
        });
        let window = self.backend.window();
        // Wayland ignores `set_visible`; `set_minimized` reaches xdg_toplevel.
        // X11 hides on `set_visible` and also accepts the minimize request.
        window.set_visible(false);
        window.set_minimized(true);
        Ok(())
    }
}

pub(super) struct Headless {
    renderer: GlesRenderer,
    target: GlesTexture,
    size: Size<i32, Physical>,
    /// The offscreen texture keeps its contents between frames, so after the first
    /// full render the damage tracker may use the previous frame as its base.
    first_frame: bool,
}

impl Graphics {
    pub(super) fn from_backend(backend: WinitGraphicsBackend<GlesRenderer>) -> Self {
        Self::Window(Box::new(WindowGraphics::new(backend)))
    }

    pub(super) fn headless(width: i32, height: i32) -> anyhow::Result<Self> {
        let size = Size::from((width, height));
        let mut renderer = surfaceless_renderer()?;
        let target = renderer
            .create_buffer(
                Fourcc::Xrgb8888,
                Size::<i32, BufferCoords>::from((width, height)),
            )
            .map_err(|err| anyhow!("cannot create the headless render target: {err:?}"))?;
        Ok(Self::Headless(Box::new(Headless {
            renderer,
            target,
            size,
            first_frame: true,
        })))
    }

    pub(super) fn is_headless(&self) -> bool {
        matches!(self, Self::Headless(_))
    }

    pub(super) fn is_detached(&self) -> bool {
        matches!(self, Self::Window(window) if window.offscreen.is_some())
    }

    pub(super) fn host_size(&self) -> Size<i32, Physical> {
        match self {
            Self::Window(window) => window
                .offscreen
                .as_ref()
                .map_or_else(|| window.backend.window_size(), |offscreen| offscreen.size),
            Self::Headless(headless) => headless.size,
        }
    }

    /// The window backend presents through a surface whose vertical origin is
    /// flipped; the offscreen targets use the normal orientation.
    pub(super) fn host_transform(&self) -> Transform {
        match self {
            Self::Window(window) if window.offscreen.is_some() => Transform::Normal,
            Self::Window(_) => Transform::Flipped180,
            Self::Headless(_) => Transform::Normal,
        }
    }

    pub(super) fn window(&self) -> Option<&WinitWindow> {
        match self {
            Self::Window(window) => Some(window.backend.window()),
            Self::Headless(_) => None,
        }
    }

    pub(super) fn renderer(&mut self) -> &mut GlesRenderer {
        match self {
            Self::Window(window) => window.backend.renderer(),
            Self::Headless(headless) => &mut headless.renderer,
        }
    }

    pub(super) fn detach(&mut self) -> anyhow::Result<()> {
        match self {
            Self::Window(window) => window.detach(),
            Self::Headless(_) => Ok(()),
        }
    }

    pub(super) fn render(
        &mut self,
        damage_tracker: &mut OutputDamageTracker,
        elements: &[ScaledElement],
    ) -> anyhow::Result<()> {
        match self {
            Self::Window(window) => {
                if let Some(offscreen) = window.offscreen.as_mut() {
                    let age = if offscreen.first_frame { 0 } else { 1 };
                    offscreen.first_frame = false;
                    let renderer = window.backend.renderer();
                    let mut framebuffer = renderer
                        .bind(&mut offscreen.target)
                        .map_err(|err| anyhow!("cannot bind the detached target: {err:?}"))?;
                    let _ = damage_tracker
                        .render_output(renderer, &mut framebuffer, age, elements, CLEAR)
                        .map_err(|err| anyhow!("cannot render the detached frame: {err:?}"))?;
                    return Ok(());
                }
                let age = window.backend.buffer_age().unwrap_or(0);
                let damage = {
                    let (renderer, mut framebuffer) = window
                        .backend
                        .bind()
                        .map_err(|err| anyhow!("cannot bind the host window: {err:?}"))?;
                    let result = damage_tracker
                        .render_output(renderer, &mut framebuffer, age, elements, CLEAR)
                        .map_err(|err| anyhow!("cannot render the host window: {err:?}"))?;
                    result.damage.cloned()
                };
                if let Some(damage) = damage {
                    window
                        .backend
                        .submit(Some(&damage))
                        .map_err(|err| anyhow!("cannot submit the host frame: {err:?}"))?;
                }
            }
            Self::Headless(headless) => {
                let age = if headless.first_frame { 0 } else { 1 };
                headless.first_frame = false;
                let mut framebuffer = headless
                    .renderer
                    .bind(&mut headless.target)
                    .map_err(|err| anyhow!("cannot bind the headless target: {err:?}"))?;
                let _ = damage_tracker
                    .render_output(
                        &mut headless.renderer,
                        &mut framebuffer,
                        age,
                        elements,
                        CLEAR,
                    )
                    .map_err(|err| anyhow!("cannot render the headless frame: {err:?}"))?;
            }
        }
        Ok(())
    }
}

/// A GLES renderer without a window or display server.
///
/// The workspace forbids `unsafe` outside this initialization (ADR-0032): Smithay's
/// EGL entry points are `unsafe` because they call into the driver and because an
/// `EGLContext` must not be current on another thread. This function creates the
/// display and context, makes them current on the calling thread and hands the
/// context to `GlesRenderer`; the renderer owns it from then on and all later calls
/// are safe. The shell never shares the context with another thread.
#[allow(unsafe_code)]
fn surfaceless_renderer() -> anyhow::Result<GlesRenderer> {
    // SAFETY: the surfaceless display is created and used only on this thread, and no
    // other code in the process creates an EGL display for the same native handle.
    let display = unsafe { EGLDisplay::new(EGLSurfacelessDisplay) }
        .map_err(|err| anyhow!("cannot open the surfaceless EGL display: {err:?}"))?;
    let context = EGLContext::new(&display)
        .map_err(|err| anyhow!("cannot create the headless EGL context: {err:?}"))?;
    // SAFETY: the context was just created and is not current on another thread.
    unsafe { GlesRenderer::new(context) }
        .map_err(|err| anyhow!("cannot create the headless GLES renderer: {err:?}"))
}
