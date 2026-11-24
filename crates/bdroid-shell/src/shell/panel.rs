// SPDX-License-Identifier: GPL-3.0-or-later
//! Host glue for the egui sidebar strip: input precedence, layout, the overflow
//! mini-bar and one draw call each.

use bdroid_panel::{Action, GAP, WIDTH};
use smithay::{
    backend::input::MouseButton,
    utils::{Logical, Physical, Point, Rectangle, Size},
};
use smithay_egui::EguiState;

use super::Shell;
use crate::config::PanelPositionArg;
use crate::render::FrameElement;
use crate::scaling::Viewport;

/// Android `Generic.kl` codes for the guest's navigation keys. `APP_SWITCH`
/// (580) is deliberately absent: xkb keycodes stop at 255, so the guest's
/// keyboard bridge cannot carry it; recents goes to the guest via adb instead.
const KEY_BACK: u32 = 158;
const KEY_HOME: u32 = 172;

pub(super) fn egui_state(host: Size<i32, Physical>) -> EguiState {
    EguiState::new(Rectangle::from_size(Size::from((
        WIDTH as i32,
        host.h.max(1),
    ))))
}

/// Where the mini-bar sits: beside the strip, on its inner side.
fn popup_rect(
    position: PanelPositionArg,
    host: Size<i32, Physical>,
    strip_x: i32,
    hidden: usize,
) -> Rectangle<i32, Physical> {
    let width = WIDTH as i32;
    let height = (bdroid_panel::popup_height(hidden)).ceil() as i32;
    let x = match position {
        PanelPositionArg::Left => (strip_x + width + GAP as i32).max(0),
        PanelPositionArg::Right => (strip_x - width - GAP as i32).max(0),
    };
    let y = ((host.h - height) / 2).clamp(0, (host.h - height).max(0));
    Rectangle::new(Point::from((x, y)), Size::from((width, height.max(1))))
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
        self.panel_popup = false;
        self.panel_pointer_down = false;
        self.panel_egui.set_focused(true);
        self.panel_popup_egui.set_focused(true);
        let origin = self.panel_rect().loc;
        self.panel_egui.handle_pointer_motion(Point::from((
            self.host_pointer.x as i32 - origin.x,
            self.host_pointer.y as i32 - origin.y,
        )));
        self.refresh_viewport();
    }

    pub(super) fn close_panel(&mut self) {
        if !self.panel_open {
            return;
        }
        self.panel_open = false;
        self.panel_popup = false;
        self.panel_pointer_down = false;
        self.panel_egui.set_focused(false);
        self.panel_popup_egui.set_focused(false);
        self.refresh_viewport();
    }

    /// The panel stays open across focus loss; only its input state is dropped.
    /// The mini-bar is transient, so it closes.
    pub(super) fn focus_panel(&mut self, focused: bool) {
        self.panel_egui.set_focused(focused && self.panel_open);
        self.panel_popup_egui.set_focused(focused && self.panel_open);
        if !focused {
            self.panel_pointer_down = false;
            self.panel_popup = false;
        }
    }

    /// The navigation buttons that collapsed into the ellipsis at the current
    /// host height.
    fn popup_hidden(&self) -> &'static [Action] {
        bdroid_panel::split(self.graphics.host_size().h as f32).1
    }

    fn popup_contains(&self, host: Point<f64, Physical>) -> bool {
        if !self.panel_popup {
            return false;
        }
        let rect = self.popup_rect();
        host.x >= f64::from(rect.loc.x)
            && host.x < f64::from(rect.loc.x + rect.size.w)
            && host.y >= f64::from(rect.loc.y)
            && host.y < f64::from(rect.loc.y + rect.size.h)
    }

    fn popup_rect(&self) -> Rectangle<i32, Physical> {
        let host = self.graphics.host_size();
        popup_rect(
            self.panel_position,
            host,
            self.panel_rect().loc.x,
            self.popup_hidden().len(),
        )
    }

    pub(super) fn panel_pointer_motion(&mut self, host: Point<f64, Physical>) -> bool {
        if !self.panel_open {
            return false;
        }
        if self.panel_popup {
            // Always feed the mini-bar while it is open, even outside it:
            // egui only clears a widget's hover flag when it sees a motion
            // event elsewhere, and a stale hover would keep swallowing the
            // clicks meant to dismiss it or toggle the ellipsis.
            let origin = self.popup_rect().loc;
            self.panel_popup_egui.handle_pointer_motion(Point::from((
                host.x as i32 - origin.x,
                host.y as i32 - origin.y,
            )));
            if self.popup_contains(host) {
                return true;
            }
        }
        let origin = self.panel_rect().loc;
        let position = Point::<i32, Logical>::from((
            host.x as i32 - origin.x,
            host.y as i32 - origin.y,
        ));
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
        if self.panel_popup && (self.popup_contains(self.host_pointer) || self.panel_popup_egui.wants_pointer()) {
            self.panel_pointer_down = pressed;
            if let Some(button) = mouse_button(code) {
                self.panel_popup_egui.handle_pointer_button(button, pressed);
            }
            return true;
        }
        if self.panel_popup && pressed && !self.panel_contains(self.host_pointer) {
            // A click outside the mini-bar only dismisses it.
            self.panel_popup = false;
            return true;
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
        if self.popup_contains(self.host_pointer) {
            self.panel_popup_egui.handle_pointer_axis(horizontal, vertical);
            return true;
        }
        if !self.panel_contains(self.host_pointer) && !self.panel_egui.wants_pointer() {
            return false;
        }
        self.panel_egui.handle_pointer_axis(horizontal, vertical);
        true
    }

    pub(super) fn panel_contains(&self, host: Point<f64, Physical>) -> bool {
        let strip = self.panel_rect();
        host.x >= f64::from(strip.loc.x)
            && host.x < f64::from(strip.loc.x + strip.size.w)
            && host.y >= 0.0
            && host.y < f64::from(self.graphics.host_size().h)
    }

    /// The host rectangle the strip occupies.
    pub(super) fn panel_rect(&self) -> Rectangle<i32, Physical> {
        let host = self.graphics.host_size();
        let x = match self.panel_position {
            PanelPositionArg::Left => 0,
            PanelPositionArg::Right => (host.w - WIDTH as i32).max(0),
        };
        Rectangle::new(
            Point::from((x, 0)),
            Size::from((WIDTH as i32, host.h.max(1))),
        )
    }

    /// The host rectangle the guest is mapped into. The strip takes space
    /// instead of covering Android, so the guest is rescaled when it toggles.
    /// The transient mini-bar overlaps the guest and does not move this rect.
    pub(super) fn guest_area(&self) -> Rectangle<i32, Physical> {
        let host = self.graphics.host_size();
        let width = host.w.max(1);
        let height = host.h.max(1);
        if !self.panel_open {
            return Rectangle::from_size((width, height).into());
        }
        let strip = (WIDTH as i32).min(width.saturating_sub(1));
        match self.panel_position {
            PanelPositionArg::Left => {
                Rectangle::new((strip, 0).into(), ((width - strip).max(1), height).into())
            }
            PanelPositionArg::Right => {
                Rectangle::from_size(((width - strip).max(1), height).into())
            }
        }
    }

    pub(super) fn refresh_viewport(&mut self) {
        self.viewport = Viewport::in_area(self.scale_mode, self.guest_area(), self.guest_size);
    }

    /// Redraw the panel textures and return them as the topmost frame elements,
    /// mini-bar first because nothing must draw over it.
    // SAFETY: resets the framebuffer binding of this shell's private GL context;
    // no other thread uses it (ADR-0032).
    #[allow(unsafe_code)]
    pub(super) fn render_panel(&mut self) -> anyhow::Result<Vec<FrameElement>> {
        if !self.panel_open || self.graphics.is_detached() {
            return Ok(Vec::new());
        }
        let mut out = Vec::new();
        let hidden = self.popup_hidden();
        if hidden.is_empty() {
            self.panel_popup = false;
        }
        if self.panel_popup {
            let rect = self.popup_rect();
            let area = Rectangle::<i32, Logical>::new(
                (rect.loc.x, rect.loc.y).into(),
                (rect.size.w, rect.size.h).into(),
            );
            let egui = self.panel_popup_egui.clone();
            let mut action = None;
            let element = egui
                .render(
                    |ctx| action = bdroid_panel::Panel::show_popup(ctx, hidden),
                    self.graphics.renderer(),
                    area,
                    1.0,
                    1.0,
                )
                .map_err(|error| anyhow::anyhow!("cannot render the mini-bar: {error:?}"))?;
            self.reset_panel_framebuffer()?;
            out.push(FrameElement::Panel(element));
            if let Some(action) = action {
                self.panel_action(action);
            }
        }
        let strip = self.panel_rect();
        let area = Rectangle::<i32, Logical>::new(
            (strip.loc.x, strip.loc.y).into(),
            (strip.size.w, strip.size.h).into(),
        );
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
        self.reset_panel_framebuffer()?;
        out.push(FrameElement::Panel(element));
        if let Some(action) = action {
            self.panel_action(action);
        }
        Ok(out)
    }

    #[allow(unsafe_code)]
    fn reset_panel_framebuffer(&mut self) -> anyhow::Result<()> {
        self.graphics
            .renderer()
            .with_context(|gl| unsafe {
                use smithay::reexports::glow::HasContext as _;
                gl.bind_framebuffer(smithay::reexports::glow::FRAMEBUFFER, None);
            })
            .map_err(|error| anyhow::anyhow!("cannot reset the panel framebuffer: {error:?}"))
    }

    fn panel_action(&mut self, action: Action) {
        match action {
            Action::Back => self.tap_guest_key(KEY_BACK),
            Action::Home => self.tap_guest_key(KEY_HOME),
            Action::Recents => {
                // The seat cannot carry `APP_SWITCH` (xkb keycodes stop at 255),
                // so the guest's own key broadcast does it through adb. The
                // daemon may be down; that belongs off the render thread.
                if let (Some(socket), Some(name)) = (self.daemon_socket.clone(), self.name.clone())
                {
                    std::thread::spawn(move || {
                        match bdroid_client::Client::connect(&socket).and_then(
                            |mut client| {
                                client.adb_shell(
                                    &name,
                                    [
                                        "input",
                                        "keyevent",
                                        "KEYCODE_APP_SWITCH",
                                    ]
                                    .map(String::from)
                                    .to_vec(),
                                )
                            },
                        ) {
                            Ok(_) => tracing::debug!("tapped recents through adb"),
                            Err(error) => {
                                tracing::warn!(%error, "cannot tap recents through adb")
                            }
                        }
                    });
                }
            }
            Action::Keymap => {}
            Action::Overflow => self.panel_popup = !self.panel_popup,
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

    #[test]
    fn the_mini_bar_sits_inside_the_guest_beside_the_strip() {
        let host = Size::from((1336, 720));
        let right = popup_rect(PanelPositionArg::Right, host, 1336 - 56, 2);
        assert_eq!(right.loc.x, 1336 - 56 - 56 - 4);
        assert_eq!(right.size.w, 56);
        assert_eq!(right.loc.y, (720 - 100) / 2); // centered on the popup height
        let left = popup_rect(PanelPositionArg::Left, host, 0, 1);
        assert_eq!(left.loc.x, 60);
        // A window shorter than the mini-bar keeps it fully inside.
        let short = popup_rect(PanelPositionArg::Right, Size::from((500, 90)), 444, 2);
        assert_eq!(short.loc.y, 0);
    }
}
