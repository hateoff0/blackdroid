// SPDX-License-Identifier: GPL-3.0-or-later
//! Host glue for the egui sidebar strip: input precedence, layout, the overflow
//! mini-bar and one draw call each.

use std::path::{Path, PathBuf};
use std::time::Instant;

use bdroid_core::keymap::KeymapProfile;
use bdroid_core::valid_package;
use bdroid_panel::keymap::{
    self, Editor, EditorEvent, NewProfile, ProfileChoice, Side, markers::GuestMap,
};
use bdroid_panel::{Action, GAP, WIDTH};
use egui::{Pos2, Vec2};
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

/// The editor and the HUD cover the whole window; the render call passes the
/// real area each frame, so one state survives resizes.
pub(super) fn full_egui_state(host: Size<i32, Physical>) -> EguiState {
    EguiState::new(Rectangle::from_size(Size::from((
        host.w.max(1),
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
    // Bottom-align with the strip: the last hidden button sits where the
    // ellipsis is, so the mini-bar reads as its expansion instead of floating
    // in the middle of the guest.
    let y = (host.h - height).max(0);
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
        if self.graphics.is_detached()
            || self.graphics.is_headless()
            || self.keymap_editor.is_some()
        {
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
        self.panel_popup_egui
            .set_focused(focused && self.panel_open);
        self.editor_egui
            .set_focused(focused && self.keymap_editor.is_some());
        if !focused {
            self.panel_pointer_down = false;
            self.panel_popup = false;
        }
    }

    /// egui keeps its texture atlas in the GL context. Detaching replaces the
    /// renderer, so the next frame would sample textures that no longer exist;
    /// fresh states force a full atlas upload (ADR-0046).
    pub(super) fn reset_egui(&mut self, host: Size<i32, Physical>) {
        self.panel_egui = egui_state(host);
        self.panel_popup_egui = egui_state(host);
        self.editor_egui = full_egui_state(host);
        self.hud_egui = full_egui_state(host);
        self.panel_egui.set_focused(self.panel_open);
        self.panel_popup_egui.set_focused(self.panel_open);
        self.editor_egui.set_focused(self.keymap_editor.is_some());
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
        let position =
            Point::<i32, Logical>::from((host.x as i32 - origin.x, host.y as i32 - origin.y));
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
        if self.panel_popup
            && (self.popup_contains(self.host_pointer) || self.panel_popup_egui.wants_pointer())
        {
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
            self.panel_popup_egui
                .handle_pointer_axis(horizontal, vertical);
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
        let strip = if self.keymap_editor.is_some() {
            self.editor_width()
        } else if self.panel_open {
            WIDTH as i32
        } else {
            return Rectangle::from_size((width, height).into());
        };
        let strip = strip.min(width.saturating_sub(1));
        match self.panel_position {
            PanelPositionArg::Left => {
                Rectangle::new((strip, 0).into(), ((width - strip).max(1), height).into())
            }
            PanelPositionArg::Right => {
                Rectangle::from_size(((width - strip).max(1), height).into())
            }
        }
    }

    /// The editor scales with the guest: a 1280x720 profile stretched to a
    /// 2560x1440 window gets a 2x inspector instead of a 300 px sliver.
    fn ui_scale(&self) -> f32 {
        let host = self.graphics.host_size();
        let guest = self.guest_size;
        let sx = host.w as f32 / guest.w.max(1) as f32;
        let sy = host.h as f32 / guest.h.max(1) as f32;
        sx.min(sy).clamp(1.0, 2.0)
    }

    fn editor_width(&self) -> i32 {
        (keymap::WIDTH * self.ui_scale()).round() as i32
    }

    pub(super) fn refresh_viewport(&mut self) {
        let scale = self.ui_scale();
        if let Some(editor) = self.keymap_editor.as_mut() {
            editor.ui_scale = scale;
        }
        self.viewport = Viewport::in_area(self.scale_mode, self.guest_area(), self.guest_size);
    }

    /// Follow `user.language` in the shared config; open windows update live.
    pub(super) fn poll_language(&mut self) {
        let now = Instant::now();
        let Some(language) = self
            .language_watch
            .as_mut()
            .and_then(|watch| watch.poll(now))
        else {
            return;
        };
        self.language = language;
        self.panel.language = language;
        if let Some(editor) = self.keymap_editor.as_mut() {
            editor.language = language;
        }
        tracing::info!(language = language.as_str(), "UI language changed");
    }

    pub(super) fn open_keymap_editor(&mut self) {
        if self.keymap_editor.is_some()
            || self.graphics.is_detached()
            || self.graphics.is_headless()
        {
            return;
        }
        let Some(source) = self.keymap_reload.as_ref() else {
            return;
        };
        let active = source.active_path().map(Path::to_path_buf);
        let fallback = source.fallback().map(Path::to_path_buf);
        let current = active
            .as_deref()
            .filter(|path| fallback.as_deref() != Some(path))
            .and_then(Path::file_stem)
            .and_then(|stem| stem.to_str())
            .filter(|id| valid_package(id))
            .map_or_else(|| "default".to_owned(), str::to_owned);
        let profile = match self.keymap.as_ref() {
            Some(keymap) => keymap.profile().clone(),
            None => KeymapProfile::empty(self.guest_size.w as u32, self.guest_size.h as u32),
        };
        let foreground = source.foreground_package();

        self.release_keymap();
        self.release_guest_keys();
        self.sync_pointer_lock();
        self.close_panel();
        // Physical touches started before the editor opened would otherwise stay
        // down in the guest, because the editor consumes their release.
        if let Some(touch) = self.seat.get_touch() {
            touch.cancel(self);
        }
        let mut editor = Editor::new(profile, self.language, self.editor_side());
        editor.current = current;
        editor.foreground = foreground;
        editor.profiles = self.editor_profiles();
        self.keymap_editor = Some(editor);
        self.editor_egui.set_focused(true);
        self.editor_egui.handle_pointer_motion(Point::from((
            self.host_pointer.x as i32,
            self.host_pointer.y as i32,
        )));
        self.refresh_viewport();
    }

    fn editor_side(&self) -> Side {
        match self.panel_position {
            PanelPositionArg::Left => Side::Left,
            PanelPositionArg::Right => Side::Right,
        }
    }

    fn close_editor(&mut self) {
        if self.keymap_editor.take().is_none() {
            return;
        }
        self.editor_egui.set_focused(false);
        self.open_panel();
        self.refresh_viewport();
    }

    /// `default` is the fallback file; every other id is a package profile.
    fn editor_profile_path(&self, id: &str) -> Option<PathBuf> {
        let source = self.keymap_reload.as_ref()?;
        if id == "default" {
            return source.fallback().map(Path::to_path_buf);
        }
        valid_package(id).then(|| {
            source
                .profiles_dir()
                .map(|dir| dir.join(format!("{id}.json")))
        })?
    }

    fn editor_profiles(&self) -> Vec<ProfileChoice> {
        let Some(source) = self.keymap_reload.as_ref() else {
            return Vec::new();
        };
        let active = source.active_path();
        let fallback = source.fallback();
        let mut profiles = vec![ProfileChoice {
            id: "default".to_owned(),
            active: fallback.is_some() && active == fallback,
            exists: fallback.is_some_and(Path::is_file),
        }];
        let Some(dir) = source.profiles_dir() else {
            return profiles;
        };
        let Ok(entries) = std::fs::read_dir(dir) else {
            return profiles;
        };
        let mut apps = entries
            .flatten()
            .filter_map(|entry| {
                let path = entry.path();
                if path.extension().and_then(|extension| extension.to_str()) != Some("json") {
                    return None;
                }
                let id = path.file_stem()?.to_str()?.to_owned();
                valid_package(&id).then_some((id, path))
            })
            .collect::<Vec<_>>();
        apps.sort_by(|left, right| left.0.cmp(&right.0));
        profiles.extend(apps.into_iter().map(|(id, path)| ProfileChoice {
            id,
            active: active == Some(path.as_path()),
            exists: true,
        }));
        profiles
    }

    fn editor_event(&mut self, event: EditorEvent) {
        match event {
            EditorEvent::Save => self.save_editor(false),
            EditorEvent::Cancel => self.close_editor(),
            EditorEvent::Switch(id) => self.load_editor_profile(id),
            EditorEvent::Create(kind) => self.create_editor_profile(kind),
            EditorEvent::DeleteProfile(id) => self.delete_editor_profile(id),
            EditorEvent::ConflictReload => self.reload_editor_file(),
            EditorEvent::ConflictOverwrite => self.save_editor(true),
        }
    }

    fn editor_fail(&mut self, message: impl Into<String>) {
        if let Some(editor) = self.keymap_editor.as_mut() {
            editor.fail(message);
        }
    }

    fn load_editor_profile(&mut self, id: String) {
        let profile = match self.editor_profile_path(&id) {
            Some(path) if path.is_file() => match KeymapProfile::load(&path) {
                Ok(profile) => profile,
                Err(error) => {
                    self.editor_fail(format!("cannot read {}: {error}", path.display()));
                    return;
                }
            },
            None => {
                self.editor_fail("this profile has no file yet");
                return;
            }
            _ => KeymapProfile::empty(self.guest_size.w as u32, self.guest_size.h as u32),
        };
        let profiles = self.editor_profiles();
        if let Some(editor) = self.keymap_editor.as_mut() {
            editor.load(id, profile);
            editor.profiles = profiles;
        }
    }

    fn create_editor_profile(&mut self, kind: NewProfile) {
        let id = match kind {
            NewProfile::Default => "default".to_owned(),
            NewProfile::App(id) => id,
        };
        let Some(path) = self.editor_profile_path(&id) else {
            self.editor_fail(format!("cannot resolve the profile path for {id}"));
            return;
        };
        if path.exists() {
            self.editor_fail(format!("{} already exists", path.display()));
            return;
        }
        let profile = KeymapProfile::empty(self.guest_size.w as u32, self.guest_size.h as u32);
        if let Err(error) = profile.write_atomic(&path) {
            self.editor_fail(format!("cannot create {}: {error}", path.display()));
            return;
        }
        self.load_editor_profile(id);
    }

    fn delete_editor_profile(&mut self, id: String) {
        if let Some(path) = self.editor_profile_path(&id)
            && let Err(error) = std::fs::remove_file(&path)
            && error.kind() != std::io::ErrorKind::NotFound
        {
            self.editor_fail(format!("cannot delete {}: {error}", path.display()));
            return;
        }
        tracing::info!(profile = %id, "keymap profile deleted");
        let current = self
            .keymap_editor
            .as_ref()
            .map(|editor| editor.current.clone());
        if current.as_deref() == Some(id.as_str()) {
            self.load_editor_profile("default".to_owned());
        } else {
            let profiles = self.editor_profiles();
            if let Some(editor) = self.keymap_editor.as_mut() {
                editor.profiles = profiles;
            }
        }
    }

    fn save_editor(&mut self, overwrite: bool) {
        let Some(editor) = self.keymap_editor.as_ref() else {
            return;
        };
        let id = editor.current.clone();
        let draft = editor.draft.clone();
        let baseline = editor.baseline.clone();
        let Some(path) = self.editor_profile_path(&id) else {
            self.editor_fail(format!("cannot resolve the profile path for {id}"));
            return;
        };
        if !overwrite && path.is_file() {
            match KeymapProfile::load(&path) {
                Ok(disk) if disk != baseline => {
                    if let Some(editor) = self.keymap_editor.as_mut() {
                        editor.conflict = true;
                    }
                    return;
                }
                Ok(_) => {}
                Err(error) => {
                    tracing::warn!(
                        %error,
                        path = %path.display(),
                        "the profile changed and cannot be read; asking before overwriting"
                    );
                    if let Some(editor) = self.keymap_editor.as_mut() {
                        editor.conflict = true;
                    }
                    return;
                }
            }
        }
        match draft.write_atomic(&path) {
            Ok(()) => {
                tracing::info!(path = %path.display(), "keymap profile saved");
                self.close_editor();
            }
            Err(error) => {
                self.editor_fail(format!("cannot save {}: {error}", path.display()));
            }
        }
    }

    fn reload_editor_file(&mut self) {
        let Some(editor) = self.keymap_editor.as_ref() else {
            return;
        };
        let id = editor.current.clone();
        let Some(path) = self.editor_profile_path(&id) else {
            self.editor_fail(format!("cannot resolve the profile path for {id}"));
            return;
        };
        match KeymapProfile::load(&path) {
            Ok(profile) => {
                let profiles = self.editor_profiles();
                if let Some(editor) = self.keymap_editor.as_mut() {
                    editor.load(id, profile);
                    editor.profiles = profiles;
                }
            }
            Err(error) => {
                self.editor_fail(format!("cannot read {}: {error}", path.display()));
            }
        }
    }

    /// Draw the modal editor (over the whole window) or the input-transparent
    /// HUD over the guest.
    pub(super) fn render_keymap(&mut self) -> anyhow::Result<Vec<FrameElement>> {
        if self.keymap_editor.is_some() {
            self.render_editor()
        } else {
            self.render_hud()
        }
    }

    fn render_editor(&mut self) -> anyhow::Result<Vec<FrameElement>> {
        if self.graphics.is_detached() {
            return Ok(Vec::new());
        }
        let host = self.graphics.host_size();
        let area = Rectangle::<i32, Logical>::from_size(Size::from((host.w.max(1), host.h.max(1))));
        let viewport = self.viewport;
        let guest = self.guest_size;
        let egui = self.editor_egui.clone();
        let mut event = None;
        let element = {
            let Some(editor) = self.keymap_editor.as_mut() else {
                return Ok(Vec::new());
            };
            let map = GuestMap::new(
                Pos2::new(viewport.offset.x as f32, viewport.offset.y as f32),
                Vec2::new(viewport.scale.x as f32, viewport.scale.y as f32),
                (guest.w, guest.h),
                (
                    editor.draft.original_size.width,
                    editor.draft.original_size.height,
                ),
            );
            egui.render(
                |ctx| event = editor.show(ctx, map),
                self.graphics.renderer(),
                area,
                1.0,
                1.0,
            )
            .map_err(|error| anyhow::anyhow!("cannot render the keymap editor: {error:?}"))?
        };
        self.reset_panel_framebuffer()?;
        if let Some(event) = event {
            self.editor_event(event);
        }
        Ok(vec![FrameElement::Panel(element)])
    }

    fn render_hud(&mut self) -> anyhow::Result<Vec<FrameElement>> {
        if self.graphics.is_detached() {
            return Ok(Vec::new());
        }
        let Some(keymap) = self.keymap.as_ref() else {
            return Ok(Vec::new());
        };
        let profile = keymap.profile();
        if profile.overlay_opacity <= 0.0 {
            return Ok(Vec::new());
        }
        let area = self.guest_area();
        let map = GuestMap::new(
            Pos2::new(
                (self.viewport.offset.x - f64::from(area.loc.x)) as f32,
                (self.viewport.offset.y - f64::from(area.loc.y)) as f32,
            ),
            Vec2::new(self.viewport.scale.x as f32, self.viewport.scale.y as f32),
            (self.guest_size.w, self.guest_size.h),
            (profile.original_size.width, profile.original_size.height),
        );
        let logical = Rectangle::<i32, Logical>::new(
            (area.loc.x, area.loc.y).into(),
            (area.size.w, area.size.h).into(),
        );
        let egui = self.hud_egui.clone();
        let language = self.language;
        let element = egui
            .render(
                |ctx| keymap::markers::show_hud(ctx, profile, &map, language),
                self.graphics.renderer(),
                logical,
                1.0,
                1.0,
            )
            .map_err(|error| anyhow::anyhow!("cannot render the keymap HUD: {error:?}"))?;
        self.reset_panel_framebuffer()?;
        Ok(vec![FrameElement::Panel(element)])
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
            let language = self.language;
            let element = egui
                .render(
                    |ctx| action = bdroid_panel::Panel::show_popup(ctx, hidden, language),
                    self.graphics.renderer(),
                    area,
                    1.0,
                    1.0,
                )
                .map_err(|error| anyhow::anyhow!("cannot render the mini-bar: {error:?}"))?;
            self.reset_panel_framebuffer()?;
            out.push(FrameElement::Panel(element));
            if let Some(action) = action {
                // The mini-bar is transient: using one of its buttons should
                // not leave it covering the guest until the next click.
                self.panel_popup = false;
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
                        match bdroid_client::Client::connect(&socket).and_then(|mut client| {
                            client.adb_shell(
                                &name,
                                ["input", "keyevent", "KEYCODE_APP_SWITCH"]
                                    .map(String::from)
                                    .to_vec(),
                            )
                        }) {
                            Ok(_) => tracing::debug!("tapped recents through adb"),
                            Err(error) => {
                                tracing::warn!(%error, "cannot tap recents through adb")
                            }
                        }
                    });
                }
            }
            Action::Keymap => self.open_keymap_editor(),
            Action::Overflow => self.panel_popup = !self.panel_popup,
        }
    }
}

pub(super) fn mouse_button(code: u32) -> Option<MouseButton> {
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
        // Bottom-aligned with the strip, so the last hidden button lines up
        // with the ellipsis that opened it.
        assert_eq!(right.loc.y, 720 - 100);
        assert_eq!(right.loc.y + right.size.h, 720);
        let left = popup_rect(PanelPositionArg::Left, host, 0, 1);
        assert_eq!(left.loc.x, 60);
        // A window shorter than the mini-bar keeps it fully inside.
        let short = popup_rect(PanelPositionArg::Right, Size::from((500, 90)), 444, 2);
        assert_eq!(short.loc.y, 0);
    }
}
