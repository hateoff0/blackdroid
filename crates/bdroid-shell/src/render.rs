// SPDX-License-Identifier: GPL-3.0-or-later
//! Render element that draws a guest surface at a mapped destination rectangle.
//!
//! Smithay's `WaylandSurfaceRenderElement` derives its destination from the surface
//! view and output scale. The shell needs a destination that follows the host window,
//! so this wrapper keeps the source buffer and delegates drawing while overriding the
//! element geometry.

use smithay::backend::renderer::{
    RendererSuper,
    element::{Element, Id, Kind, RenderElement, UnderlyingStorage},
    gles::GlesRenderer,
    utils::{CommitCounter, DamageSet, OpaqueRegions},
};
use smithay::{
    backend::renderer::element::surface::WaylandSurfaceRenderElement,
    utils::{Buffer as BufferCoords, Physical, Rectangle, Scale, Transform},
};

pub struct ScaledElement {
    inner: WaylandSurfaceRenderElement<GlesRenderer>,
    geometry: Rectangle<i32, Physical>,
}

impl ScaledElement {
    pub fn new(
        inner: WaylandSurfaceRenderElement<GlesRenderer>,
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

impl RenderElement<GlesRenderer> for ScaledElement {
    fn draw(
        &self,
        frame: &mut <GlesRenderer as RendererSuper>::Frame<'_, '_>,
        src: Rectangle<f64, BufferCoords>,
        dst: Rectangle<i32, Physical>,
        damage: &[Rectangle<i32, Physical>],
        opaque_regions: &[Rectangle<i32, Physical>],
    ) -> Result<(), <GlesRenderer as RendererSuper>::Error> {
        self.inner.draw(frame, src, dst, damage, opaque_regions)
    }

    fn underlying_storage(&self, renderer: &mut GlesRenderer) -> Option<UnderlyingStorage<'_>> {
        self.inner.underlying_storage(renderer)
    }
}
