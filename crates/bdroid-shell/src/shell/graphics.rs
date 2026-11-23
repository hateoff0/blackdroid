// SPDX-License-Identifier: GPL-3.0-or-later
//! The output sink of one shell: a host window or an offscreen EGL target (ADR-0032).
//!
//! Both variants own a [`GlowRenderer`]. The window variant presents through winit;
//! the headless variant renders the guest frame into a persistent texture and drops
//! it, which keeps the dmabuf import and buffer-release paths identical. Closing the
//! window replaces the window backend with the headless one (ADR-0033): Wayland has
//! no unmap, so the toplevel is destroyed together with its winit event loop and the
//! renderer is re-created surfaceless. Render elements import their buffer with the
//! current renderer on every frame, so a new context keeps the guest buffers working.

use anyhow::anyhow;
use smithay::{
    backend::{
        allocator::Fourcc,
        egl::{EGLContext, EGLDisplay, native::EGLSurfacelessDisplay},
        renderer::{
            Bind, Offscreen as _,
            damage::OutputDamageTracker,
            gles::{GlesRenderer, GlesTexture},
            glow::GlowRenderer,
        },
        winit::WinitGraphicsBackend,
    },
    reexports::winit::window::Window as WinitWindow,
    utils::{Buffer as BufferCoords, Physical, Size, Transform},
};

use crate::render::FrameElement;

const CLEAR: [f32; 4] = [0.0, 0.0, 0.0, 1.0];

pub(super) enum Graphics {
    Window(Box<WinitGraphicsBackend<GlowRenderer>>),
    Headless(Box<Headless>),
}

pub(super) struct Headless {
    renderer: GlowRenderer,
    target: GlesTexture,
    size: Size<i32, Physical>,
    /// The offscreen texture keeps its contents between frames, so after the first
    /// full render the damage tracker may use the previous frame as its base.
    first_frame: bool,
}

impl Headless {
    fn new(width: i32, height: i32) -> anyhow::Result<Self> {
        let size = Size::from((width, height));
        let mut renderer = surfaceless_renderer()?;
        let target = renderer
            .create_buffer(
                Fourcc::Xrgb8888,
                Size::<i32, BufferCoords>::from((width, height)),
            )
            .map_err(|err| anyhow!("cannot create the headless render target: {err:?}"))?;
        Ok(Self {
            renderer,
            target,
            size,
            first_frame: true,
        })
    }
}

impl Graphics {
    pub(super) fn from_backend(backend: WinitGraphicsBackend<GlowRenderer>) -> Self {
        Self::Window(Box::new(backend))
    }

    /// Return to the host-window sink after a detach (ADR-0046).
    pub(super) fn attach(&mut self, backend: WinitGraphicsBackend<GlowRenderer>) {
        *self = Self::Window(Box::new(backend));
    }

    pub(super) fn headless(width: i32, height: i32) -> anyhow::Result<Self> {
        Ok(Self::Headless(Box::new(Headless::new(width, height)?)))
    }

    pub(super) fn is_headless(&self) -> bool {
        matches!(self, Self::Headless(_))
    }

    pub(super) fn is_detached(&self) -> bool {
        matches!(self, Self::Headless(_))
    }

    pub(super) fn host_size(&self) -> Size<i32, Physical> {
        match self {
            Self::Window(backend) => backend.window_size(),
            Self::Headless(headless) => headless.size,
        }
    }

    /// The window backend presents through a surface whose vertical origin is
    /// flipped; the offscreen target uses the normal orientation.
    pub(super) fn host_transform(&self) -> Transform {
        match self {
            Self::Window(_) => Transform::Flipped180,
            Self::Headless(_) => Transform::Normal,
        }
    }

    pub(super) fn window(&self) -> Option<&WinitWindow> {
        match self {
            Self::Window(backend) => Some(backend.window()),
            Self::Headless(_) => None,
        }
    }

    pub(super) fn renderer(&mut self) -> &mut GlowRenderer {
        match self {
            Self::Window(backend) => backend.renderer(),
            Self::Headless(headless) => &mut headless.renderer,
        }
    }

    /// Replace the host window with the offscreen sink at its current size.
    ///
    /// The window backend is dropped here and the caller removes its winit event
    /// loop, which destroys the toplevel. A failure leaves the window untouched so
    /// the caller can keep it open.
    pub(super) fn detach(&mut self) -> anyhow::Result<()> {
        let Self::Window(backend) = self else {
            return Ok(());
        };
        let size = backend.window_size();
        let headless = Headless::new(size.w, size.h)?;
        *self = Self::Headless(Box::new(headless));
        Ok(())
    }

    pub(super) fn render(
        &mut self,
        damage_tracker: &mut OutputDamageTracker,
        elements: &[FrameElement],
    ) -> anyhow::Result<()> {
        match self {
            Self::Window(backend) => {
                let age = backend.buffer_age().unwrap_or(0);
                let damage = {
                    let (renderer, mut framebuffer) = backend
                        .bind()
                        .map_err(|err| anyhow!("cannot bind the host window: {err:?}"))?;
                    let result = damage_tracker
                        .render_output(renderer, &mut framebuffer, age, elements, CLEAR)
                        .map_err(|err| anyhow!("cannot render the host window: {err:?}"))?;
                    result.damage.cloned()
                };
                if let Some(damage) = damage {
                    backend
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
/// are safe. The shell never shares the context with another thread. The renderer is
/// wrapped in `GlowRenderer` so the egui panel and the guest share one GL context.
#[allow(unsafe_code)]
fn surfaceless_renderer() -> anyhow::Result<GlowRenderer> {
    // SAFETY: the surfaceless display is created and used only on this thread, and no
    // other code in the process creates an EGL display for the same native handle.
    let display = unsafe { EGLDisplay::new(EGLSurfacelessDisplay) }
        .map_err(|err| anyhow!("cannot open the surfaceless EGL display: {err:?}"))?;
    let context = EGLContext::new(&display)
        .map_err(|err| anyhow!("cannot create the headless EGL context: {err:?}"))?;
    // SAFETY: the context was just created and is not current on another thread.
    let renderer = unsafe { GlesRenderer::new(context) }
        .map_err(|err| anyhow!("cannot create the headless GLES renderer: {err:?}"))?;
    Ok(renderer.into())
}
