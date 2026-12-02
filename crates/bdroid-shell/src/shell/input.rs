// SPDX-License-Identifier: GPL-3.0-or-later
//! Host input translated into guest coordinates.
//!
//! The host window is resizable while the guest output is fixed. Pointer and
//! touch positions are mapped through [`crate::scaling::Viewport`] before they
//! reach the seat, so letterbox bars and non-1:1 scales behave correctly.

use std::time::Instant;

use bdroid_core::keymap::{FpsPointer, InputId, KeymapProfile};
use smithay::{
    backend::{
        input::{
            AbsolutePositionEvent, Axis, AxisSource, ButtonState, InputEvent, KeyState,
            KeyboardKeyEvent, PointerAxisEvent, PointerButtonEvent, TouchCancelEvent,
            TouchDownEvent, TouchEvent, TouchUpEvent,
        },
        winit::WinitInput,
    },
    desktop::WindowSurfaceType,
    input::{
        keyboard::{FilterResult, Keycode},
        pointer::{AxisFrame, ButtonEvent, MotionEvent as PointerMotionEvent},
        touch::{DownEvent, MotionEvent as TouchMotion, UpEvent},
    },
    reexports::wayland_server::protocol::wl_surface::WlSurface,
    utils::{Logical, Physical, Point, SERIAL_COUNTER, Serial},
};

use super::{
    Shell,
    gamepad::{GamepadEvent, GamepadSource},
    keymap::{Keymap, TouchCommand},
    pointer::PointerClient,
    reload::KeymapChange,
};

/// Linux evdev code for Escape, used to leave FPS look or cancel a cast.
const KEY_ESC: u32 = 1;
/// Linux evdev code for the left mouse button.
const BTN_LEFT: u32 = 0x110;

impl Shell {
    /// While the editor is open every key belongs to it: bindings are captured
    /// from the same events, and the guest must not see a half chord.
    fn feed_editor_keyboard(
        &mut self,
        keycode: Keycode,
        key_state: KeyState,
        serial: Serial,
        time: u32,
    ) {
        let Some(keyboard) = self.seat.get_keyboard() else {
            return;
        };
        let egui = self.editor_egui.clone();
        let pressed = key_state == KeyState::Pressed;
        // egui sees keysyms only; the capture needs the physical key.
        let evdev = keycode.raw().saturating_sub(8);
        let _ = keyboard.input::<(), _>(
            self,
            keycode,
            key_state,
            serial,
            time,
            move |shell, modifiers, handle| {
                egui.handle_keyboard(&handle, pressed, *modifiers);
                if let Some(editor) = shell.keymap_editor.as_mut() {
                    editor.key_event(evdev, pressed, smithay_egui::convert_modifiers(*modifiers));
                }
                FilterResult::Intercept(())
            },
        );
    }

    /// Find the surface under a guest-space point. Smithay expects the second
    /// tuple element to be the surface origin in guest space, not the local
    /// pointer position, so it can translate events before sending them.
    fn surface_under(
        &self,
        point: Point<f64, Logical>,
    ) -> Option<(WlSurface, Point<f64, Logical>)> {
        let (window, location) = self.space.element_under(point)?;
        let (surface, local) =
            window.surface_under(point - location.to_f64(), WindowSurfaceType::ALL)?;
        Some((surface, location.to_f64() + local.to_f64()))
    }

    pub(super) fn handle_input(&mut self, event: InputEvent<WinitInput>) {
        if self.graphics.is_detached() {
            return;
        }
        match event {
            InputEvent::Keyboard { event } => self.handle_keyboard(event),
            InputEvent::PointerMotionAbsolute { event } => self.handle_pointer_motion(event),
            InputEvent::PointerButton { event } => self.handle_pointer_button(event),
            InputEvent::PointerAxis { event } => self.handle_pointer_axis(event),
            InputEvent::TouchDown { event } => self.handle_touch_down(event),
            InputEvent::TouchMotion { event } => self.handle_touch_motion(event),
            InputEvent::TouchUp { event } => self.handle_touch_up(event),
            InputEvent::TouchCancel { event } => self.handle_touch_cancel(event),
            _ => {}
        }
    }

    fn handle_keyboard(&mut self, event: impl KeyboardKeyEvent<WinitInput>) {
        let serial = SERIAL_COUNTER.next_serial();
        let key_state = event.state();
        let keycode = event.key_code();
        let time = event.time_msec();
        // Smithay hands out XKB keycodes; keymap bindings are evdev codes.
        let evdev = keycode.raw().saturating_sub(8);

        if self.keymap_editor.is_some() {
            self.feed_editor_keyboard(keycode, key_state, serial, time);
            return;
        }

        if evdev == self.key_sidebar {
            if key_state == KeyState::Pressed {
                self.toggle_panel();
            }
            return;
        }
        // The fullscreen key is reserved for the host window: swallow press and
        // release so the guest never sees a key it did not receive a press for.
        if evdev == self.key_fullscreen {
            if key_state == KeyState::Pressed {
                self.toggle_fullscreen();
            }
            return;
        }
        if evdev == KEY_ESC && key_state == KeyState::Pressed {
            let fps = self
                .keymap
                .as_ref()
                .is_some_and(|keymap| keymap.fps_pointer().is_some());
            let cast = self
                .keymap
                .as_ref()
                .is_some_and(|keymap| keymap.cast_active());
            let mouse_touch = self
                .keymap
                .as_ref()
                .is_some_and(|keymap| keymap.mouse_touch_down());
            if fps || cast || mouse_touch {
                self.pending_motion = (0.0, 0.0);
                if (fps || cast)
                    && let Some(pointer) = self.pointer.as_mut()
                {
                    pointer.release_buttons();
                }
                if fps && let Some(keymap) = self.keymap.as_mut() {
                    keymap.exit_fps();
                }
                if cast && let Some(keymap) = self.keymap.as_mut() {
                    keymap.abort_cast();
                }
                if mouse_touch && let Some(keymap) = self.keymap.as_mut() {
                    keymap.mouse_up();
                }
                self.flush_keymap();
                return;
            }
        }

        if let Some(keymap) = self.keymap.as_mut() {
            let input = InputId::Key(evdev);
            if keymap.intercepts(&input) {
                match key_state {
                    KeyState::Pressed => keymap.press(input, Instant::now()),
                    KeyState::Released => keymap.release(input, Instant::now()),
                }
                self.flush_keymap();
                return;
            }
        }

        self.forward_keyboard(keycode, key_state, serial, time);
    }

    fn forward_keyboard(
        &mut self,
        keycode: Keycode,
        key_state: KeyState,
        serial: Serial,
        time: u32,
    ) {
        let evdev = keycode.raw().saturating_sub(8);
        match key_state {
            KeyState::Pressed => {
                self.guest_keys.insert(evdev);
            }
            KeyState::Released => {
                self.guest_keys.remove(&evdev);
            }
        }
        let Some(keyboard) = self.seat.get_keyboard() else {
            return;
        };
        let _ = keyboard.input::<(), _>(self, keycode, key_state, serial, time, |_, _, _| {
            FilterResult::Forward
        });
    }

    /// Lift every key the guest saw before the editor took the keyboard or the
    /// window lost focus; their releases would otherwise be swallowed.
    pub(super) fn release_guest_keys(&mut self) {
        let time = self.start_time.elapsed().as_millis() as u32;
        for evdev in std::mem::take(&mut self.guest_keys) {
            let serial = SERIAL_COUNTER.next_serial();
            self.forward_keyboard(Keycode::new(evdev + 8), KeyState::Released, serial, time);
        }
    }

    /// Tap a navigation key for the toolbar. The strip is not a keyboard focus
    /// owner, so all it does is send the press/release pair to the focused guest.
    pub(super) fn tap_guest_key(&mut self, evdev: u32) {
        let Some(keyboard) = self.seat.get_keyboard() else {
            return;
        };
        let time = self.start_time.elapsed().as_millis() as u32;
        for state in [KeyState::Pressed, KeyState::Released] {
            let serial = SERIAL_COUNTER.next_serial();
            let _ = keyboard.input::<(), _>(
                self,
                Keycode::new(evdev + 8),
                state,
                serial,
                time,
                |_, _, _| FilterResult::Forward,
            );
        }
    }

    fn handle_pointer_motion(&mut self, event: impl AbsolutePositionEvent<WinitInput>) {
        let host_size = self.graphics.host_size();
        let host = Point::<f64, Physical>::from((
            event.x_transformed(host_size.w),
            event.y_transformed(host_size.h),
        ));
        self.host_pointer = host;
        if self.keymap_editor.is_some() {
            self.editor_egui
                .handle_pointer_motion(Point::from((host.x as i32, host.y as i32)));
            return;
        }
        if self.panel_pointer_motion(host) {
            return;
        }
        let serial = SERIAL_COUNTER.next_serial();
        let time = event.time_msec();
        let Some(pointer) = self.seat.get_pointer() else {
            return;
        };

        let Some(guest) = self.viewport.host_to_guest(host, self.guest_size) else {
            if self
                .keymap
                .as_ref()
                .is_some_and(|keymap| keymap.mouse_as_touch())
            {
                return;
            }
            pointer.motion(
                self,
                None,
                &PointerMotionEvent {
                    location: self.pointer_location,
                    serial,
                    time,
                },
            );
            pointer.frame(self);
            return;
        };

        self.pointer_location = guest;
        if self
            .keymap
            .as_ref()
            .is_some_and(|keymap| keymap.wants_pointer_lock())
        {
            // FPS look is driven by relative motion. Forwarding the absolute host
            // pointer would move Android's mouse over game UI and can trigger
            // hover/press on fire or reload controls.
            return;
        }
        let mouse_touch = self
            .keymap
            .as_ref()
            .is_some_and(|keymap| keymap.mouse_as_touch());
        if let Some(keymap) = self.keymap.as_mut() {
            keymap.pointer_motion((guest.x, guest.y));
        }
        self.flush_keymap();
        if mouse_touch {
            // The mouse drives a touch; the guest must not also see a pointer.
            return;
        }
        let under = self.surface_under(guest);
        pointer.motion(
            self,
            under,
            &PointerMotionEvent {
                location: guest,
                serial,
                time,
            },
        );
        pointer.frame(self);
    }

    fn handle_pointer_button(&mut self, event: impl PointerButtonEvent<WinitInput>) {
        let serial = SERIAL_COUNTER.next_serial();
        let button = event.button_code();
        let button_state = event.state();
        let time = event.time_msec();
        let pointer_location = self.pointer_location;

        if self.keymap_editor.is_some() {
            if let Some(button) = super::panel::mouse_button(button) {
                self.editor_egui
                    .handle_pointer_button(button, button_state == ButtonState::Pressed);
            }
            return;
        }

        if self.panel_pointer_button(button, button_state == ButtonState::Pressed) {
            return;
        }

        if let Some(keymap) = self.keymap.as_mut() {
            let input = InputId::Mouse(button);
            if keymap.wants_pointer_lock() {
                if keymap.intercepts(&input) {
                    match button_state {
                        ButtonState::Pressed => keymap.press(input, Instant::now()),
                        ButtonState::Released => keymap.release(input, Instant::now()),
                    }
                    self.flush_keymap();
                    return;
                }
                if keymap.fps_pointer() == Some(FpsPointer::Mouse) {
                    if let Some(pointer) = self.pointer.as_mut() {
                        pointer.set_button(button, button_state == ButtonState::Pressed);
                    }
                    return;
                }
                // While FPS look owns the pointer, an unbound mouse button must not
                // reach Android: the guest switches from touch look to mouse input
                // and the camera stalls until the button is released.
                return;
            }
            if keymap.mouse_as_touch() {
                if button == BTN_LEFT {
                    keymap.pointer_motion((pointer_location.x, pointer_location.y));
                    match button_state {
                        ButtonState::Pressed => keymap.mouse_down(),
                        ButtonState::Released => keymap.mouse_up(),
                    }
                    self.flush_keymap();
                }
                // Other buttons and scroll are pointer events, not touches.
                return;
            }
            if keymap.intercepts(&input) {
                match button_state {
                    ButtonState::Pressed => keymap.press(input, Instant::now()),
                    ButtonState::Released => keymap.release(input, Instant::now()),
                }
                self.flush_keymap();
                return;
            }
        }

        let Some(pointer) = self.seat.get_pointer() else {
            return;
        };

        tracing::info!(
            button,
            pressed = button_state == ButtonState::Pressed,
            locked = self.pointer_locked,
            wanted = self
                .keymap
                .as_ref()
                .is_some_and(|keymap| keymap.wants_pointer_lock()),
            "host pointer button"
        );
        if button_state == ButtonState::Pressed && !pointer.is_grabbed() {
            let focus = self
                .space
                .element_under(self.pointer_location)
                .and_then(|(window, _)| {
                    window
                        .toplevel()
                        .map(|toplevel| toplevel.wl_surface().clone())
                });
            if let Some(keyboard) = self.seat.get_keyboard() {
                keyboard.set_focus(self, focus, serial);
            }
        }

        pointer.button(
            self,
            &ButtonEvent {
                button,
                state: button_state,
                serial,
                time,
            },
        );
        pointer.frame(self);
    }

    fn handle_pointer_axis(&mut self, event: impl PointerAxisEvent<WinitInput>) {
        let horizontal = event
            .amount(Axis::Horizontal)
            .unwrap_or_else(|| event.amount_v120(Axis::Horizontal).unwrap_or(0.0) * 15.0 / 120.0);
        let vertical = event
            .amount(Axis::Vertical)
            .unwrap_or_else(|| event.amount_v120(Axis::Vertical).unwrap_or(0.0) * 15.0 / 120.0);
        // Wayland axis values follow the scroll direction (positive = down/right);
        // egui wants the content movement, which is the opposite.
        let (egui_horizontal, egui_vertical) = (-horizontal, -vertical);
        if self.keymap_editor.is_some() {
            self.editor_egui
                .handle_pointer_axis(egui_horizontal, egui_vertical);
            return;
        }
        if self
            .keymap
            .as_ref()
            .is_some_and(|keymap| keymap.mouse_as_touch())
        {
            // Scroll is a pointer event; mouse-as-touch mode only emits touches.
            return;
        }
        let source = event.source();
        let horizontal_discrete = event.amount_v120(Axis::Horizontal);
        let vertical_discrete = event.amount_v120(Axis::Vertical);

        if self.panel_pointer_axis(egui_horizontal, egui_vertical) {
            return;
        }

        let mut frame = AxisFrame::new(event.time_msec()).source(source);
        if horizontal != 0.0 {
            frame = frame.value(Axis::Horizontal, horizontal);
            if let Some(discrete) = horizontal_discrete {
                frame = frame.v120(Axis::Horizontal, discrete as i32);
            }
        }
        if vertical != 0.0 {
            frame = frame.value(Axis::Vertical, vertical);
            if let Some(discrete) = vertical_discrete {
                frame = frame.v120(Axis::Vertical, discrete as i32);
            }
        }
        if source == AxisSource::Finger {
            if event.amount(Axis::Horizontal) == Some(0.0) {
                frame = frame.stop(Axis::Horizontal);
            }
            if event.amount(Axis::Vertical) == Some(0.0) {
                frame = frame.stop(Axis::Vertical);
            }
        }

        if self
            .keymap
            .as_ref()
            .is_some_and(|keymap| keymap.wants_pointer_lock())
        {
            return;
        }
        let Some(pointer) = self.seat.get_pointer() else {
            return;
        };
        pointer.axis(self, frame);
        pointer.frame(self);
    }

    fn handle_touch_down(&mut self, event: impl TouchDownEvent<WinitInput>) {
        if self.keymap_editor.is_some() {
            return;
        }
        let serial = SERIAL_COUNTER.next_serial();
        let slot = event.slot();
        let time = event.time_msec();
        let host_size = self.graphics.host_size();
        let host = Point::<f64, Physical>::from((
            event.x_transformed(host_size.w),
            event.y_transformed(host_size.h),
        ));
        if self.panel_open && self.panel_contains(host) {
            return;
        }
        let Some(location) = self.viewport.host_to_guest(host, self.guest_size) else {
            return;
        };
        self.pointer_location = location;
        let under = self.surface_under(location);
        let Some(touch) = self.seat.get_touch() else {
            return;
        };
        touch.down(
            self,
            under,
            &DownEvent {
                slot,
                location,
                serial,
                time,
            },
        );
        touch.frame(self);
    }

    fn handle_touch_motion(
        &mut self,
        event: impl TouchEvent<WinitInput> + AbsolutePositionEvent<WinitInput>,
    ) {
        if self.keymap_editor.is_some() {
            return;
        }
        let slot = event.slot();
        let time = event.time_msec();
        let host_size = self.graphics.host_size();
        let host = Point::<f64, Physical>::from((
            event.x_transformed(host_size.w),
            event.y_transformed(host_size.h),
        ));
        let Some(location) = self.viewport.host_to_guest(host, self.guest_size) else {
            return;
        };
        self.pointer_location = location;
        let under = self.surface_under(location);
        let Some(touch) = self.seat.get_touch() else {
            return;
        };
        touch.motion(
            self,
            under,
            &TouchMotion {
                slot,
                location,
                time,
            },
        );
        touch.frame(self);
    }

    fn handle_touch_up(&mut self, event: impl TouchUpEvent<WinitInput>) {
        if self.keymap_editor.is_some() {
            return;
        }
        let serial = SERIAL_COUNTER.next_serial();
        let slot = event.slot();
        let time = event.time_msec();
        let Some(touch) = self.seat.get_touch() else {
            return;
        };
        touch.up(self, &UpEvent { slot, serial, time });
        touch.frame(self);
    }

    fn handle_touch_cancel(&mut self, event: impl TouchCancelEvent<WinitInput>) {
        let _ = event;
        if self.keymap_editor.is_some() {
            return;
        }
        let Some(touch) = self.seat.get_touch() else {
            return;
        };
        touch.cancel(self);
    }

    /// Apply keymap commands produced by the last input event.
    pub(super) fn flush_keymap(&mut self) {
        let commands = match self.keymap.as_mut() {
            Some(keymap) => keymap.drain(),
            None => return,
        };
        for command in commands {
            self.apply_touch(command);
        }
        self.sync_pointer_lock();
    }

    /// Lock and hide the host pointer while FPS look or a captured cast is active.
    pub(super) fn sync_pointer_lock(&mut self) {
        let wanted = self
            .keymap
            .as_ref()
            .is_some_and(|keymap| keymap.wants_pointer_lock());
        if wanted == self.pointer_locked {
            return;
        }
        let Some(window) = self.graphics.window() else {
            return;
        };
        if wanted {
            match window.set_cursor_grab(smithay::reexports::winit::window::CursorGrabMode::Locked)
            {
                Ok(()) => {
                    window.set_cursor_visible(false);
                    self.pointer_locked = true;
                    tracing::info!("pointer locked for fps look or a cast");
                }
                Err(error) => {
                    self.pointer_locked = false;
                    eprintln!("bdroid-shell: cannot lock the pointer: {error}");
                }
            }
        } else {
            // A button held when the look toggle turns off would otherwise stay
            // pressed in the guest: the next physical release arrives while mouse
            // FPS is inactive and is not routed to the helper.
            if let Some(pointer) = self.pointer.as_mut() {
                pointer.release_buttons();
            }
            let _ = window.set_cursor_grab(smithay::reexports::winit::window::CursorGrabMode::None);
            window.set_cursor_visible(true);
            self.pointer_locked = false;
            tracing::info!("pointer released");
        }
    }

    /// Poll the resolved profile and the IME marker.
    fn poll_keymap_reload(&mut self) {
        let Some((change, ime)) = self.keymap_reload.as_mut().map(|source| {
            let change = source.poll(Instant::now());
            (change, source.ime_active())
        }) else {
            return;
        };
        if let Some(change) = change {
            self.apply_keymap_change(change);
        }
        self.set_ime_paused(ime);
    }

    fn apply_keymap_change(&mut self, change: KeymapChange) {
        let profile = match change {
            KeymapChange::Load(path) => match KeymapProfile::load(&path) {
                Ok(profile) => Some((path, profile)),
                Err(error) => {
                    tracing::warn!(
                        %error,
                        path = %path.display(),
                        "keymap reload failed; keeping the old profile"
                    );
                    return;
                }
            },
            KeymapChange::Unload => None,
        };
        let Some((path, profile)) = profile else {
            tracing::info!("keymap unloaded; no profile applies");
            self.replace_keymap(None);
            return;
        };
        if profile.uses_mouse_fps() && !self.ensure_pointer() {
            tracing::warn!(
                path = %path.display(),
                "keymap reload needs pointer = \"mouse\" but the POINTER socket is unavailable; keeping the old profile"
            );
            return;
        }
        for diagnostic in profile.diagnostics() {
            tracing::warn!(%diagnostic, "keymap");
        }
        tracing::info!(
            mappings = profile.mappings.len(),
            path = %path.display(),
            "keymap reloaded"
        );
        self.replace_keymap(Some(profile));
    }

    fn set_ime_paused(&mut self, paused: bool) {
        if self.ime_paused == paused {
            return;
        }
        self.ime_paused = paused;
        if let Some(keymap) = self.keymap.as_mut() {
            keymap.set_suspended(paused);
        }
        // The routing changes at both edges: keys forwarded on one side must not
        // stay down after the other side takes over.
        self.release_guest_keys();
        self.flush_keymap();
        tracing::info!(
            paused,
            "android editor focus changed; key bindings {}",
            if paused { "paused" } else { "resumed" }
        );
    }

    /// Connect the relative-pointer helper on first use so a profile selected
    /// after startup does not need a shell restart.
    fn ensure_pointer(&mut self) -> bool {
        if self.pointer.is_some() {
            return true;
        }
        let Some(path) = self.pointer_socket.clone() else {
            return false;
        };
        match PointerClient::connect(&path) {
            Ok(pointer) => {
                self.pointer = Some(pointer);
                true
            }
            Err(error) => {
                tracing::warn!(
                    %error,
                    path = %path.display(),
                    "cannot connect to the POINTER input socket"
                );
                false
            }
        }
    }

    fn replace_keymap(&mut self, profile: Option<KeymapProfile>) {
        let commands = match self.keymap.as_mut() {
            Some(keymap) => {
                keymap.release_all();
                keymap.drain()
            }
            None => Vec::new(),
        };
        for command in commands {
            self.apply_touch(command);
        }
        self.pending_motion = (0.0, 0.0);
        self.keymap =
            profile.map(|profile| Keymap::new(profile, (self.guest_size.w, self.guest_size.h)));
        if let Some(keymap) = self.keymap.as_mut() {
            // Seed mouse-as-touch with the cursor's current guest position so the
            // first click after a reload lands where the user points.
            keymap.pointer_motion((self.pointer_location.x, self.pointer_location.y));
            keymap.set_suspended(self.ime_paused);
        }
        if self.gamepad.is_none()
            && self
                .keymap
                .as_ref()
                .is_some_and(|keymap| keymap.uses_gamepad())
        {
            self.gamepad = Some(GamepadSource::start());
        }
        self.sync_pointer_lock();
    }

    /// Feed gamepad edges from the background readers. Input is ignored while
    /// the host window is unfocused, but the channel is still drained so it
    /// cannot grow in the background.
    fn drain_gamepad(&mut self) {
        let events = match self.gamepad.as_ref() {
            Some(gamepad) => gamepad.poll().collect::<Vec<_>>(),
            None => return,
        };
        if events.is_empty() || !self.focused {
            return;
        }
        let now = Instant::now();
        for event in events {
            let Some(keymap) = self.keymap.as_mut() else {
                break;
            };
            match event {
                GamepadEvent::Button { name, pressed } => {
                    let input = InputId::Gamepad(name.to_owned());
                    if pressed {
                        keymap.press(input, now);
                    } else {
                        keymap.release(input, now);
                    }
                }
                GamepadEvent::Axis { name, value } => keymap.axis(name, value, now),
            }
        }
        self.flush_keymap();
    }

    /// Advance tap/swipe/repeat timers and flush accumulated pointer motion once
    /// per frame.
    pub(super) fn tick_keymap(&mut self) {
        self.poll_language();
        // The editor released every touch and pauses the engine; reloading a
        // profile under the draft would be confusing and could replug inputs.
        if self.keymap_editor.is_some() {
            return;
        }
        self.poll_keymap_reload();
        self.drain_gamepad();
        let motion = std::mem::take(&mut self.pending_motion);
        let mouse =
            self.keymap.as_ref().and_then(|keymap| keymap.fps_pointer()) == Some(FpsPointer::Mouse);
        if motion != (0.0, 0.0) {
            if mouse {
                let delta = self
                    .keymap
                    .as_ref()
                    .and_then(|keymap| keymap.mouse_delta(motion.0, motion.1));
                if let (Some(delta), Some(pointer)) = (delta, self.pointer.as_mut()) {
                    pointer.report(delta.0, delta.1);
                }
            }
            // Fire mappings that follow the look also need the delta while the
            // FPS pointer is the native relative pointer.
            if let Some(keymap) = self.keymap.as_mut() {
                keymap.relative_motion(motion.0, motion.1, Instant::now());
            }
        }
        let commands = match self.keymap.as_mut() {
            Some(keymap) => {
                keymap.tick(Instant::now());
                keymap.drain()
            }
            None => return,
        };
        for command in commands {
            self.apply_touch(command);
        }
        self.sync_pointer_lock();
    }

    /// Focus loss: lift every synthesized touch so the guest cannot see a stuck finger.
    pub(super) fn release_keymap(&mut self) {
        self.pending_motion = (0.0, 0.0);
        if let Some(pointer) = self.pointer.as_mut() {
            pointer.release_buttons();
        }
        if let Some(keymap) = self.keymap.as_mut() {
            keymap.release_all();
        }
        self.flush_keymap();
    }

    fn apply_touch(&mut self, command: TouchCommand) {
        let time = self.start_time.elapsed().as_millis() as u32;
        match command {
            TouchCommand::Down { slot, position } => {
                let location = Point::<f64, Logical>::from(position);
                let under = self.surface_under(location);
                let serial = SERIAL_COUNTER.next_serial();
                let Some(touch) = self.seat.get_touch() else {
                    return;
                };
                touch.down(
                    self,
                    under,
                    &DownEvent {
                        slot: Some(slot).into(),
                        location,
                        serial,
                        time,
                    },
                );
                touch.frame(self);
            }
            TouchCommand::Motion { slot, position } => {
                let location = Point::<f64, Logical>::from(position);
                let under = self.surface_under(location);
                let Some(touch) = self.seat.get_touch() else {
                    return;
                };
                touch.motion(
                    self,
                    under,
                    &TouchMotion {
                        slot: Some(slot).into(),
                        location,
                        time,
                    },
                );
                touch.frame(self);
            }
            TouchCommand::Up { slot } => {
                let serial = SERIAL_COUNTER.next_serial();
                let Some(touch) = self.seat.get_touch() else {
                    return;
                };
                touch.up(
                    self,
                    &UpEvent {
                        slot: Some(slot).into(),
                        serial,
                        time,
                    },
                );
                touch.frame(self);
            }
        }
    }
}
