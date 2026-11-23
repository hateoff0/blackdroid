// SPDX-License-Identifier: GPL-3.0-or-later
//! Render elements that draw the guest and the sidebar into one host frame.
//!
//! Smithay's `WaylandSurfaceRenderElement` derives its destination from the surface
//! view and output scale. The shell needs a destination that follows the host window,
//! so [`ScaledElement`] keeps the source buffer and delegates drawing while overriding
//! the element geometry.

use smithay::backend::renderer::{
    RendererSuper,
    element::{Element, Id, Kind, RenderElement, UnderlyingStorage, texture::TextureRenderElement},
    gles::GlesTexture,
    glow::GlowRenderer,
    utils::{CommitCounter, DamageSet, OpaqueRegions},
};
use smithay::{
    backend::renderer::element::surface::WaylandSurfaceRenderElement,
    utils::{Buffer as BufferCoords, Physical, Rectangle, Scale, Transform},
};

pub struct ScaledElement {
    inner: WaylandSurfaceRenderElement<GlowRenderer>,
    geometry: Rectangle<i32, Physical>,
}

impl ScaledElement {
    pub fn new(
        inner: WaylandSurfaceRenderElement<GlowRenderer>,
        geometry: Rectangle<i32, Physical>,
    ) -> Self {
        Self { inner, geometry }
    }
}

impl Element for ScaledElement {
    fn id(&self) -> &Id {
        self.inner.id()
    }

    fn current_commit(&self) -> CommitCounter {
        self.inner.current_commit()
    }

    fn geometry(&self, _scale: Scale<f64>) -> Rectangle<i32, Physical> {
        self.geometry
    }

    fn src(&self) -> Rectangle<f64, BufferCoords> {
        self.inner.src()
    }

    fn transform(&self) -> Transform {
        self.inner.transform()
    }

    fn damage_since(
        &self,
        _scale: Scale<f64>,
        commit: Option<CommitCounter>,
    ) -> DamageSet<i32, Physical> {
        if commit == Some(self.current_commit()) {
            DamageSet::default()
        } else {
            DamageSet::from_slice(&[Rectangle::from_size(self.geometry.size)])
        }
    }

    fn opaque_regions(&self, _scale: Scale<f64>) -> OpaqueRegions<i32, Physical> {
        OpaqueRegions::default()
    }

    fn alpha(&self) -> f32 {
        self.inner.alpha()
    }

    fn kind(&self) -> Kind {
        self.inner.kind()
    }
}

impl RenderElement<GlowRenderer> for ScaledElement {
    fn draw(
        &self,
        frame: &mut <GlowRenderer as RendererSuper>::Frame<'_, '_>,
        src: Rectangle<f64, BufferCoords>,
        dst: Rectangle<i32, Physical>,
        damage: &[Rectangle<i32, Physical>],
        opaque_regions: &[Rectangle<i32, Physical>],
    ) -> Result<(), <GlowRenderer as RendererSuper>::Error> {
        self.inner.draw(frame, src, dst, damage, opaque_regions)
    }

    fn underlying_storage(&self, renderer: &mut GlowRenderer) -> Option<UnderlyingStorage<'_>> {
        self.inner.underlying_storage(renderer)
    }
}

/// One element of the host frame. The enum exists only because the damage tracker
/// needs a single element type for the guest surfaces and the egui texture.
#[allow(clippy::large_enum_variant)] // the guest element is built every frame; a Box would add an allocation per window
pub enum FrameElement {
    Guest(ScaledElement),
    Panel(TextureRenderElement<GlesTexture>),
}

macro_rules! delegate {
    ($self:ident, $method:ident $(, $arg:ident)*) => {
        match $self {
            Self::Guest(element) => element.$method($($arg),*),
            Self::Panel(element) => element.$method($($arg),*),
        }
    };
}

impl Element for FrameElement {
    fn id(&self) -> &Id {
        delegate!(self, id)
    }

    fn current_commit(&self) -> CommitCounter {
        delegate!(self, current_commit)
    }

    fn geometry(&self, scale: Scale<f64>) -> Rectangle<i32, Physical> {
        delegate!(self, geometry, scale)
    }

    fn src(&self) -> Rectangle<f64, BufferCoords> {
        delegate!(self, src)
    }

    fn transform(&self) -> Transform {
        delegate!(self, transform)
    }

    fn damage_since(
        &self,
        scale: Scale<f64>,
        commit: Option<CommitCounter>,
    ) -> DamageSet<i32, Physical> {
        delegate!(self, damage_since, scale, commit)
    }

    fn opaque_regions(&self, scale: Scale<f64>) -> OpaqueRegions<i32, Physical> {
        delegate!(self, opaque_regions, scale)
    }

    fn alpha(&self) -> f32 {
        delegate!(self, alpha)
    }

    fn kind(&self) -> Kind {
        delegate!(self, kind)
    }
}

impl RenderElement<GlowRenderer> for FrameElement {
    fn draw(
        &self,
        frame: &mut <GlowRenderer as RendererSuper>::Frame<'_, '_>,
        src: Rectangle<f64, BufferCoords>,
        dst: Rectangle<i32, Physical>,
        damage: &[Rectangle<i32, Physical>],
        opaque_regions: &[Rectangle<i32, Physical>],
    ) -> Result<(), <GlowRenderer as RendererSuper>::Error> {
        match self {
            Self::Guest(element) => <ScaledElement as RenderElement<GlowRenderer>>::draw(
                element,
                frame,
                src,
                dst,
                damage,
                opaque_regions,
            ),
            Self::Panel(element) => <TextureRenderElement<GlesTexture> as RenderElement<
                GlowRenderer,
            >>::draw(
                element, frame, src, dst, damage, opaque_regions
            ),
        }
    }

    fn underlying_storage(&self, renderer: &mut GlowRenderer) -> Option<UnderlyingStorage<'_>> {
        match self {
            Self::Guest(element) => {
                <ScaledElement as RenderElement<GlowRenderer>>::underlying_storage(
                    element, renderer,
                )
            }
            Self::Panel(element) => <TextureRenderElement<GlesTexture> as RenderElement<
                GlowRenderer,
            >>::underlying_storage(element, renderer),
        }
    }
}
