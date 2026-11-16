// SPDX-License-Identifier: GPL-3.0-or-later
//! Host-window rendering for one guest output.

use smithay::{
    backend::renderer::{
        element::{AsRenderElements, Element, surface::WaylandSurfaceRenderElement},
        gles::GlesRenderer,
    },
    input::pointer::CursorImageStatus,
    output::Output,
    utils::Scale,
};

use crate::render::ScaledElement;

use super::Shell;

impl Shell {
    pub(super) fn render_frame(&mut self) -> anyhow::Result<()> {
        let renderer = self.graphics.renderer();
        let mut elements: Vec<ScaledElement> = Vec::new();
        // Smithay expects the element list topmost first: the first element
        // contributes opaque regions that hide the ones after it.
        for window in self.space.elements().rev() {
            let location = self
                .space
                .element_location(window)
                .unwrap_or_default()
                .to_physical_precise_round(Scale::from(1.0));
            let inner: Vec<WaylandSurfaceRenderElement<GlesRenderer>> =
                window.render_elements(renderer, location, Scale::from(1.0), 1.0);
            for element in inner {
                let geometry = self
                    .viewport
                    .map_geometry(element.geometry(Scale::from(1.0)));
                elements.push(ScaledElement::new(element, geometry));
            }
        }

        self.graphics.render(&mut self.damage_tracker, &elements)?;

        if let Some(window) = self.graphics.window() {
            window.set_cursor_visible(host_cursor_visible(
                self.pointer_locked,
                &self.cursor_status,
            ));
        }

        let output = self.guest_output.clone();
        for window in self.space.elements() {
            window.send_frame(&output, self.start_time.elapsed(), None, |_, _| {
                Some(Output::clone(&output))
            });
        }

        Ok(())
    }
}

/// The host cursor is the only pointer the user sees over the guest. Hide it only
/// while FPS mode owns the pointer; a guest `Hidden` status must not leave the
/// window without any cursor at all.
fn host_cursor_visible(pointer_locked: bool, _status: &CursorImageStatus) -> bool {
    !pointer_locked
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_fps_lock_hides_the_host_cursor() {
        assert!(!host_cursor_visible(
            true,
            &CursorImageStatus::default_named()
        ));
        assert!(host_cursor_visible(false, &CursorImageStatus::Hidden));
        assert!(host_cursor_visible(
            false,
            &CursorImageStatus::default_named()
        ));
    }
}
