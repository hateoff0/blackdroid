// SPDX-License-Identifier: GPL-3.0-or-later
//! Host glue for the egui sidebar: input precedence, snapshot and one draw call.

use std::{
    path::Path,
    time::{Duration, Instant},
};

use bdroid_core::keymap::FpsPointer;
use bdroid_panel::{Snapshot, WIDTH};
use smithay::{
    backend::input::MouseButton,
    utils::{Logical, Physical, Point, Rectangle, Size},
};
use smithay_egui::EguiState;

use super::Shell;
use crate::render::FrameElement;

pub(super) fn egui_state(host: Size<i32, Physical>) -> EguiState {
    EguiState::new(Rectangle::from_size(Size::from((
        WIDTH as i32,
        host.h.max(1),
    ))))
}

pub(super) fn keymap_label(path: &Path) -> String {
    path.file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("keymap")
        .to_owned()
}

impl Shell {
    pub(super) fn toggle_panel(&mut self) {
        if self.panel_open {
            self.close_panel();
        } else {
            self.open_panel();
        }
    }

    pub(super) fn open_panel(&mut self) {
        if self.graphics.is_detached() || self.graphics.is_headless() {
            return;
        }
        // FPS look owns a hidden pointer and a lifted touch; opening the panel
        // releases both before it takes any input.
        self.release_keymap();
        self.sync_pointer_lock();
        self.panel_open = true;
        self.panel_pointer_down = false;
        self.panel_egui.set_focused(true);
        self.panel_egui.handle_pointer_motion(Point::from((
            self.host_pointer.x as i32,
            self.host_pointer.y as i32,
        )));
        self.refresh_panel();
    }

    pub(super) fn close_panel(&mut self) {
        if !self.panel_open {
            return;
        }
        self.panel_open = false;
        self.panel_pointer_down = false;
        self.panel_egui.set_focused(false);
    }

    /// The panel stays open across focus loss; only its input state is dropped.
    pub(super) fn focus_panel(&mut self, focused: bool) {
        self.panel_egui.set_focused(focused && self.panel_open);
        if !focused {
            self.panel_pointer_down = false;
        }
    }

    pub(super) fn panel_pointer_motion(&mut self, host: Point<f64, Physical>) -> bool {
        if !self.panel_open {
            return false;
        }
        let position = Point::<i32, Logical>::from((host.x as i32, host.y as i32));
        self.panel_egui.handle_pointer_motion(position);
        self.panel_contains(host) || self.panel_egui.wants_pointer()
    }

    pub(super) fn panel_pointer_button(&mut self, code: u32, pressed: bool) -> bool {
        if !self.panel_open {
            return false;
        }
        if !pressed && !self.panel_pointer_down {
            // The press went to the guest. Its release must follow it even when
            // the pointer happens to end over the panel.
            return false;
        }
        if pressed && !self.panel_contains(self.host_pointer) && !self.panel_egui.wants_pointer() {
            return false;
        }
        self.panel_pointer_down = pressed;
        if let Some(button) = mouse_button(code) {
            self.panel_egui.handle_pointer_button(button, pressed);
        }
        true
    }

    pub(super) fn panel_pointer_axis(&mut self, horizontal: f64, vertical: f64) -> bool {
        if !self.panel_open {
            return false;
        }
        if !self.panel_contains(self.host_pointer) && !self.panel_egui.wants_pointer() {
            return false;
        }
        self.panel_egui.handle_pointer_axis(horizontal, vertical);
        true
    }

    pub(super) fn panel_contains(&self, host: Point<f64, Physical>) -> bool {
        host.x >= 0.0
            && host.x < f64::from(WIDTH)
            && host.y >= 0.0
            && host.y < f64::from(self.graphics.host_size().h)
    }

    /// Redraw the panel texture and return it as the topmost frame element.
    // SAFETY: resets the framebuffer binding of this shell's private GL context;
    // no other thread uses it (ADR-0032).
    #[allow(unsafe_code)]
    pub(super) fn render_panel(&mut self) -> anyhow::Result<Option<FrameElement>> {
        if !self.panel_open || self.graphics.is_detached() {
            return Ok(None);
        }
        let host = self.graphics.host_size();
        let area = Rectangle::from_size(Size::from((WIDTH as i32, host.h.max(1))));
        let egui = self.panel_egui.clone();
        let panel = &mut self.panel;
        let mut action = None;
        let element = egui
            .render(
                |ctx| action = panel.show(ctx),
                self.graphics.renderer(),
                area,
                1.0,
                1.0,
            )
            .map_err(|error| anyhow::anyhow!("cannot render the panel: {error:?}"))?;
        // smithay-egui paints into its own texture framebuffer and leaves the
        // context surfaceless with that framebuffer bound. Without rebinding the
        // default framebuffer here, the next host frame never reaches the window
        // back buffer and the window stays transparent. Each frame binds its own
        // target, so the default one is the neutral state.
        self.graphics
            .renderer()
            .with_context(|gl| unsafe {
                use smithay::reexports::glow::HasContext as _;
                gl.bind_framebuffer(smithay::reexports::glow::FRAMEBUFFER, None);
            })
            .map_err(|error| anyhow::anyhow!("cannot reset the panel framebuffer: {error:?}"))?;
        if action == Some(bdroid_panel::Action::Close) {
            self.close_panel();
        }
        Ok(Some(FrameElement::Panel(element)))
    }

    pub(super) fn refresh_panel(&mut self) {
        let instance = self.name.clone().unwrap_or_else(|| self.title.clone());
        let window = if self.graphics.is_headless() {
            "headless"
        } else if self.graphics.is_detached() {
            "detached"
        } else {
            "open"
        };
        self.panel.set_snapshot(Snapshot {
            instance,
            window: window.to_owned(),
            display: format!(
                "{}×{} · {} Hz",
                self.guest_size.w, self.guest_size.h, self.refresh
            ),
            keymap: self
                .keymap_label
                .clone()
                .unwrap_or_else(|| "none".to_owned()),
            pointer: self.pointer_label().to_owned(),
            fps: self.fps.map(|fps| fps.round() as u32),
        });
    }

    fn pointer_label(&self) -> &'static str {
        match self.keymap.as_ref() {
            None => "touch",
            Some(keymap) if keymap.fps_pointer() == Some(FpsPointer::Mouse) => {
                if self.pointer_locked {
                    "mouse · locked"
                } else {
                    "mouse"
                }
            }
            Some(keymap) if keymap.mouse_as_touch() => "mouse as touch",
            Some(keymap) if keymap.has_mouse_fps() => "touch · FPS",
            Some(_) => "touch",
        }
    }

    /// One present per rendered frame; refresh the snapshot at most once a second.
    pub(super) fn record_frame(&mut self) {
        self.fps_frames = self.fps_frames.saturating_add(1);
        let elapsed = self.fps_since.elapsed();
        if elapsed < Duration::from_secs(1) {
            return;
        }
        self.fps = Some(self.fps_frames as f32 / elapsed.as_secs_f32());
        self.fps_frames = 0;
        self.fps_since = Instant::now();
        if self.panel_open {
            self.refresh_panel();
        }
    }
}

fn mouse_button(code: u32) -> Option<MouseButton> {
    match code {
        0x110 => Some(MouseButton::Left),
        0x111 => Some(MouseButton::Right),
        0x112 => Some(MouseButton::Middle),
        0x113 => Some(MouseButton::Back),
        0x114 => Some(MouseButton::Forward),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_evdev_buttons_to_winit_buttons() {
        assert_eq!(mouse_button(0x110), Some(MouseButton::Left));
        assert_eq!(mouse_button(0x111), Some(MouseButton::Right));
        assert_eq!(mouse_button(0x112), Some(MouseButton::Middle));
        assert_eq!(mouse_button(0x113), Some(MouseButton::Back));
        assert_eq!(mouse_button(0x114), Some(MouseButton::Forward));
        assert_eq!(mouse_button(0x115), None);
    }
}
