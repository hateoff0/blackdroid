// SPDX-License-Identifier: GPL-3.0-or-later
//! The keymap editor and HUD entry points. The shell owns the profile files and
//! input routing; this module owns the draft, the inspector and marker drags.

pub mod fields;
pub mod markers;
pub mod new;

use bdroid_core::Language;
use bdroid_core::keymap::{
    DirectionBinding, InputBinding, InputId, KeymapProfile, Mapping, Position,
};
use bdroid_core::valid_package;
use egui::{
    Align, Align2, Color32, ComboBox, Context, Frame, Id, Key, Layout, Modal, Pos2, Rect, RichText,
    ScrollArea, Sense, SidePanel, Slider, Stroke, StrokeKind, TextEdit, Ui, Vec2,
};

use super::{i18n, icons, theme};
use markers::{GuestMap, PointKind};
use new::MappingKind;

/// The inspector is wider than the strip; the shell reserves this much space
/// beside the guest and never lets the editor cover it.
pub const WIDTH: f32 = 300.0;

const DIM: Color32 = Color32::from_black_alpha(96);
const DANGER: Color32 = Color32::from_rgb(239, 68, 68);
/// Markers stay usable in the editor even when the HUD is set to 0%.
const EDITOR_MIN_ALPHA: f32 = 0.35;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Side {
    #[default]
    Left,
    Right,
}

/// One entry of the profile picker. The shell resolves ids to paths.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProfileChoice {
    /// `default` or the foreground package.
    pub id: String,
    /// True when this profile is the one the running game uses.
    pub active: bool,
    /// False for a default profile that has no file yet.
    pub exists: bool,
}

/// The mapping field a capture writes to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BindSlot {
    Main,
    UpBoost,
    Up,
    Down,
    Left,
    Right,
    PadUp,
    PadDown,
    PadLeft,
    PadRight,
}

/// What the user asked the shell to do. The editor stays open until the shell
/// removes it; a failed save calls [`Editor::fail`] instead.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EditorEvent {
    Save,
    Cancel,
    Switch(String),
    Create(NewProfile),
    DeleteProfile(String),
    /// The shell reloads the disk copy into the editor.
    ConflictReload,
    /// The shell saves the draft over the changed file.
    ConflictOverwrite,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NewProfile {
    Default,
    /// Any Android package name typed in the dialog.
    App(String),
}

#[derive(Debug, Clone)]
enum AfterDiscard {
    Close,
    Switch(String),
    Create(NewProfile),
}

#[derive(Debug, Clone)]
enum Confirm {
    Discard(AfterDiscard),
    DeleteProfile(String),
    DeleteMapping(usize),
}

enum Drag {
    Palette(MappingKind),
    Point {
        mapping: usize,
        kind: PointKind,
        offset: Vec2,
    },
}

/// Input capture in progress: `chord` is what will be bound, `held` are the
/// non-modifier inputs still down. The chord commits when everything lifts.
struct Capture {
    slot: BindSlot,
    chord: Vec<InputId>,
    held: Vec<InputId>,
    seen: bool,
}

enum CaptureStep {
    Pending,
    Finished(InputBinding),
}

impl Capture {
    fn new(slot: BindSlot) -> Self {
        Self {
            slot,
            chord: Vec::new(),
            held: Vec::new(),
            seen: false,
        }
    }

    fn update(&mut self, ctx: &Context) -> CaptureStep {
        let events = ctx.input(|input| input.events.clone());
        for event in &events {
            if let egui::Event::PointerButton {
                button,
                pressed,
                modifiers,
                ..
            } = event
            {
                let id = InputId::Mouse(mouse_code(*button));
                if *pressed {
                    self.add_modifiers(*modifiers);
                    self.press(id);
                } else {
                    self.held.retain(|held| held != &id);
                }
            }
        }
        self.finish()
    }

    /// Keys come from the compositor as raw evdev codes: egui only sees keysyms,
    /// which loses F-keys and every non-Latin layout. Escape stays with
    /// [`Editor::escape`], which also cancels the capture.
    fn key(&mut self, evdev: u32, pressed: bool, modifiers: egui::Modifiers) -> CaptureStep {
        if pressed {
            if let Some(code) = canonical_modifier(evdev) {
                let id = InputId::Key(code);
                if !self.chord.contains(&id) {
                    self.chord.push(id);
                }
            } else {
                self.add_modifiers(modifiers);
                self.press(InputId::Key(evdev));
            }
        } else {
            self.held.retain(|held| held != &InputId::Key(evdev));
        }
        self.finish()
    }

    fn finish(&self) -> CaptureStep {
        if self.seen && self.held.is_empty() {
            CaptureStep::Finished(InputBinding::from_buttons(self.chord.clone()))
        } else {
            CaptureStep::Pending
        }
    }

    fn press(&mut self, id: InputId) {
        if !self.chord.contains(&id) {
            self.chord.push(id.clone());
        }
        if !self.held.contains(&id) {
            self.held.push(id);
        }
        self.seen = true;
    }

    fn add_modifiers(&mut self, modifiers: egui::Modifiers) {
        let modifier_ids = [
            (modifiers.ctrl, InputId::Key(29)),
            (modifiers.shift, InputId::Key(42)),
            (modifiers.alt, InputId::Key(56)),
            (modifiers.mac_cmd, InputId::Key(125)),
        ];
        for (pressed, id) in modifier_ids {
            if pressed && !self.chord.contains(&id) {
                self.chord.push(id);
            }
        }
    }
}

pub struct Editor {
    pub language: Language,
    pub side: Side,
    /// Host pixels per UI point; the shell derives it from the window size.
    pub ui_scale: f32,
    pub profiles: Vec<ProfileChoice>,
    /// `default` or the package of the profile being edited.
    pub current: String,
    /// Foreground package, when the shell knows it, for the new-profile dialog.
    pub foreground: Option<String>,
    pub baseline: KeymapProfile,
    pub draft: KeymapProfile,
    pub selected: Option<usize>,
    /// The file changed underneath the draft; the shell sets this on save.
    pub conflict: bool,
    /// A failed save; the shell sets the message and draws it until changed.
    pub error: Option<String>,
    capture: Option<Capture>,
    confirm: Option<Confirm>,
    new_open: bool,
    new_package: String,
    drag: Option<Drag>,
}

impl Editor {
    pub fn new(profile: KeymapProfile, language: Language, side: Side) -> Self {
        Self {
            language,
            side,
            ui_scale: 1.0,
            profiles: Vec::new(),
            current: "default".to_owned(),
            foreground: None,
            baseline: profile.clone(),
            draft: profile,
            selected: None,
            conflict: false,
            error: None,
            capture: None,
            confirm: None,
            new_open: false,
            new_package: String::new(),
            drag: None,
        }
    }

    /// Replace the draft after a switch or reload. Discards the current draft;
    /// the caller confirms first.
    pub fn load(&mut self, id: String, profile: KeymapProfile) {
        self.current = id;
        self.baseline = profile.clone();
        self.draft = profile;
        self.selected = None;
        self.capture = None;
        self.confirm = None;
        self.new_open = false;
        self.drag = None;
        self.conflict = false;
        self.error = None;
    }

    pub fn dirty(&self) -> bool {
        self.draft != self.baseline
    }

    pub fn fail(&mut self, message: impl Into<String>) {
        self.error = Some(message.into());
    }

    /// Raw evdev keys from the shell while the editor is open. Escape is left
    /// alone so [`Self::escape`] can cancel the capture or close the editor.
    pub fn key_event(&mut self, evdev: u32, pressed: bool, modifiers: egui::Modifiers) {
        if evdev == KEY_ESCAPE {
            return;
        }
        let Some(capture) = self.capture.as_mut() else {
            return;
        };
        capture.key(evdev, pressed, modifiers);
    }

    pub fn show(&mut self, ctx: &Context, guest: GuestMap) -> Option<EditorEvent> {
        let scale = self.ui_scale;
        super::apply_editor_style(ctx, scale);
        let mut event = self.escape(ctx);
        if event.is_none() {
            event = self.capture_step(ctx);
        }
        if self.capture.is_none() {
            self.guest_input(ctx, &guest);
            self.palette_drop(ctx, &guest);
        }

        let language = self.language;
        let side = self.side;
        let panel = match side {
            Side::Left => SidePanel::left("bdroid.keymap.editor"),
            Side::Right => SidePanel::right("bdroid.keymap.editor"),
        };
        panel
            .exact_width(WIDTH * scale)
            .resizable(false)
            .frame(
                Frame::new()
                    .fill(theme::BACKGROUND)
                    .inner_margin(12.0 * scale)
                    .stroke(theme::stroke()),
            )
            .show(ctx, |ui| self.inspector(ui, &guest, &mut event));

        egui::CentralPanel::default()
            .frame(Frame::NONE)
            .show(ctx, |ui| {
                let painter = ui.painter_at(guest.rect());
                painter.rect_filled(guest.rect(), 0.0, DIM);
                let alpha = self.draft.overlay_opacity.max(EDITOR_MIN_ALPHA);
                for (index, mapping) in self.draft.mappings.iter().enumerate() {
                    markers::paint_mapping(
                        &painter,
                        &guest,
                        mapping,
                        alpha,
                        self.selected == Some(index),
                        language,
                    );
                }
                if self.capture.is_some() {
                    let scale = self.ui_scale;
                    let rect = Rect::from_center_size(
                        guest.rect().center() - Vec2::new(0.0, guest.rect().height() * 0.3),
                        Vec2::new(360.0 * scale, 34.0 * scale),
                    );
                    painter.rect(
                        rect,
                        8.0 * scale,
                        theme::CARD,
                        Stroke::new(1.0_f32, theme::ACCENT),
                        StrokeKind::Inside,
                    );
                    painter.text(
                        rect.center(),
                        Align2::CENTER_CENTER,
                        i18n::t(language, "editor.capture"),
                        egui::FontId::proportional(13.0 * scale),
                        theme::FOREGROUND,
                    );
                }
                if let Some(Drag::Palette(kind)) = self.drag
                    && let Some(pointer) = ctx.input(|input| input.pointer.interact_pos())
                {
                    markers::paint_drag_preview(ctx, pointer, kind.label(language));
                }
                let _ = ui.allocate_exact_size(ui.available_size(), Sense::hover());
            });

        if self.confirm.is_some() || self.new_open {
            event = self.dialogs(ctx).or(event);
        }
        event
    }

    fn escape(&mut self, ctx: &Context) -> Option<EditorEvent> {
        if !ctx.input(|input| input.key_pressed(Key::Escape)) {
            return None;
        }
        if self.capture.is_some() {
            self.capture = None;
            return None;
        }
        if self.confirm.is_some() {
            self.confirm = None;
            return None;
        }
        if self.new_open {
            self.new_open = false;
            return None;
        }
        self.close_request()
    }

    fn capture_step(&mut self, ctx: &Context) -> Option<EditorEvent> {
        let capture = self.capture.as_mut()?;
        match capture.update(ctx) {
            CaptureStep::Pending => None,
            CaptureStep::Finished(binding) => {
                let slot = capture.slot;
                self.capture = None;
                if let Some(mapping) = self
                    .selected
                    .and_then(|index| self.draft.mappings.get_mut(index))
                {
                    apply_binding(mapping, slot, binding);
                }
                None
            }
        }
    }

    fn guest_input(&mut self, ctx: &Context, guest: &GuestMap) {
        if self.drag.is_some() && !matches!(self.drag, Some(Drag::Point { .. })) {
            return;
        }
        let events = ctx.input(|input| input.events.clone());
        for event in events {
            match event {
                egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    ..
                } => {
                    if !guest.contains(pos) {
                        continue;
                    }
                    if !pressed {
                        self.drag = None;
                        continue;
                    }
                    if let Some((index, kind, center)) = self.hit(pos, guest) {
                        self.selected = Some(index);
                        self.drag = Some(Drag::Point {
                            mapping: index,
                            kind,
                            offset: pos - center,
                        });
                    } else {
                        self.selected = None;
                    }
                }
                egui::Event::PointerMoved(pos) => {
                    if let Some(Drag::Point {
                        mapping,
                        kind,
                        offset,
                    }) = &self.drag
                    {
                        let position = guest.original(pos - *offset);
                        if let Some(mapping) = self.draft.mappings.get_mut(*mapping) {
                            markers::set_point(mapping, *kind, position);
                        }
                    }
                }
                _ => {}
            }
        }
    }

    fn hit(&self, pos: Pos2, guest: &GuestMap) -> Option<(usize, PointKind, Pos2)> {
        let radius = markers::radius(guest) + 6.0;
        for (index, mapping) in self.draft.mappings.iter().enumerate().rev() {
            for (kind, position) in markers::points(mapping) {
                let center = guest.screen(position);
                if center.distance(pos) <= radius {
                    return Some((index, kind, center));
                }
            }
        }
        None
    }

    fn palette_drop(&mut self, ctx: &Context, guest: &GuestMap) {
        let Some(Drag::Palette(kind)) = self.drag else {
            return;
        };
        if !ctx.input(|input| input.pointer.any_released()) {
            return;
        }
        if let Some(pos) = ctx.input(|input| input.pointer.interact_pos())
            && guest.contains(pos)
        {
            self.add(kind, guest.original(pos));
        }
        self.drag = None;
    }

    fn add(&mut self, kind: MappingKind, position: Position) {
        let pointer_id = self.draft.next_pointer_id();
        let mut mapping = kind.create(position, pointer_id);
        let id = unique_id(&self.draft, kind.prefix());
        set_id(&mut mapping, id);
        self.draft.mappings.push(mapping);
        self.selected = Some(self.draft.mappings.len() - 1);
        self.error = None;
    }

    fn close_request(&mut self) -> Option<EditorEvent> {
        if self.dirty() {
            self.confirm = Some(Confirm::Discard(AfterDiscard::Close));
            None
        } else {
            Some(EditorEvent::Cancel)
        }
    }

    fn switch_request(&mut self, id: String) -> Option<EditorEvent> {
        if id == self.current {
            return None;
        }
        if self.dirty() {
            self.confirm = Some(Confirm::Discard(AfterDiscard::Switch(id)));
            None
        } else {
            Some(EditorEvent::Switch(id))
        }
    }

    fn create_request(&mut self, profile: NewProfile) -> Option<EditorEvent> {
        self.new_open = false;
        if self.dirty() {
            self.confirm = Some(Confirm::Discard(AfterDiscard::Create(profile)));
            None
        } else {
            Some(EditorEvent::Create(profile))
        }
    }

    fn inspector(&mut self, ui: &mut Ui, guest: &GuestMap, event: &mut Option<EditorEvent>) {
        let language = self.language;
        let scale = self.ui_scale;
        ui.spacing_mut().item_spacing.y = 6.0 * scale;
        ui.horizontal(|ui| {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if icon_button(
                    ui,
                    icons::Icon::X,
                    30.0 * scale,
                    theme::FOREGROUND,
                    i18n::t(language, "editor.close"),
                ) && let Some(request) = self.close_request()
                {
                    *event = Some(request);
                }
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    ui.add(
                        egui::Label::new(
                            RichText::new(i18n::t(language, "editor.title"))
                                .size(16.0 * scale)
                                .strong(),
                        )
                        .truncate(),
                    );
                });
            });
        });
        ui.add_space(2.0 * scale);
        if let Some(capture) = &self.capture {
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(i18n::t(language, "editor.capturing"))
                        .small()
                        .color(theme::ACCENT),
                );
                ui.label(
                    RichText::new(slot_label(language, capture.slot))
                        .small()
                        .strong(),
                );
            });
        }
        self.profile_row(ui, event);
        ui.separator();
        let mut opacity = self.draft.overlay_opacity * 100.0;
        if ui
            .add(
                Slider::new(&mut opacity, 0.0..=100.0)
                    .text(i18n::t(language, "editor.opacity"))
                    .suffix("%")
                    .max_decimals(0),
            )
            .changed()
        {
            self.draft.overlay_opacity = opacity / 100.0;
        }
        if opacity <= 0.0 {
            ui.add(
                egui::Label::new(
                    RichText::new(i18n::t(language, "editor.hud_hidden"))
                        .small()
                        .color(theme::MUTED),
                )
                .truncate(),
            );
        }
        ui.separator();

        if self.conflict {
            ui.colored_label(DANGER, i18n::t(language, "editor.conflict"));
            ui.horizontal(|ui| {
                if ui.button(i18n::t(language, "editor.reload")).clicked() {
                    *event = Some(EditorEvent::ConflictReload);
                }
                if ui.button(i18n::t(language, "editor.overwrite")).clicked() {
                    *event = Some(EditorEvent::ConflictOverwrite);
                }
            });
        }
        if let Some(error) = &self.error {
            ui.add(egui::Label::new(RichText::new(error).small().color(DANGER)).wrap());
        }
        if self.conflict || self.error.is_some() {
            ui.separator();
        }

        let footer = 56.0 * scale;
        let height = (ui.available_height() - footer).max(80.0 * scale);
        ScrollArea::vertical()
            .max_height(height)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                self.palette(ui);
                ui.separator();
                self.selected_fields(ui);
                ui.separator();
                let warnings = self.draft.diagnostics();
                if !warnings.is_empty() {
                    ui.collapsing(i18n::t(language, "editor.warnings"), |ui| {
                        for warning in warnings {
                            ui.label(RichText::new(warning.to_string()).small());
                        }
                    });
                }
            });

        ui.with_layout(Layout::bottom_up(Align::LEFT), |ui| {
            ui.horizontal(|ui| {
                let save = egui::Button::new(
                    RichText::new(i18n::t(language, "editor.save")).color(Color32::WHITE),
                )
                .fill(theme::ACCENT);
                if ui.add(save).clicked() {
                    *event = Some(EditorEvent::Save);
                }
                if ui.button(i18n::t(language, "editor.cancel")).clicked()
                    && let Some(request) = self.close_request()
                {
                    *event = Some(request);
                }
            });
            if self.dirty() {
                ui.add(
                    egui::Label::new(
                        RichText::new(i18n::t(language, "editor.unsaved"))
                            .small()
                            .color(theme::MUTED),
                    )
                    .truncate(),
                );
            }
            let _ = guest;
        });
    }

    fn profile_row(&mut self, ui: &mut Ui, event: &mut Option<EditorEvent>) {
        let language = self.language;
        let scale = self.ui_scale;
        let label = profile_label(language, &self.current);
        let mut switch = None;
        ui.horizontal(|ui| {
            ComboBox::from_id_salt("bdroid.keymap.profile")
                .width(150.0 * scale)
                .selected_text(label)
                .show_ui(ui, |ui| {
                    for profile in &self.profiles {
                        let text = profile_label(language, &profile.id);
                        let text = if profile.active {
                            format!("{text}  ·  {}", i18n::t(language, "editor.active"))
                        } else {
                            text
                        };
                        if ui
                            .selectable_label(profile.id == self.current, text)
                            .clicked()
                        {
                            switch = Some(profile.id.clone());
                        }
                    }
                });
            if icon_button(
                ui,
                icons::Icon::Plus,
                30.0 * scale,
                theme::FOREGROUND,
                i18n::t(language, "editor.new"),
            ) {
                self.new_open = true;
                self.new_package = self.foreground.clone().unwrap_or_default();
            }
            if icon_button(
                ui,
                icons::Icon::Trash,
                30.0 * scale,
                DANGER,
                i18n::t(language, "editor.delete"),
            ) {
                self.confirm = Some(Confirm::DeleteProfile(self.current.clone()));
            }
        });
        if let Some(id) = switch
            && let Some(request) = self.switch_request(id)
        {
            *event = Some(request);
        }
    }

    fn palette(&mut self, ui: &mut Ui) {
        let language = self.language;
        let scale = self.ui_scale;
        ui.label(RichText::new(i18n::t(language, "editor.palette")).strong());
        ui.label(RichText::new(i18n::t(language, "editor.palette_hint")).small());
        ui.add_space(4.0 * scale);
        let width = (ui.available_width() - 8.0 * scale) / 2.0;
        for chunk in MappingKind::ALL.chunks(2) {
            ui.horizontal(|ui| {
                for kind in chunk {
                    let (rect, response) = ui.allocate_exact_size(
                        Vec2::new(width, 28.0 * scale),
                        Sense::click_and_drag(),
                    );
                    let hovered = response.hovered() || response.dragged();
                    let fill = if hovered {
                        theme::ACCENT.gamma_multiply(0.22)
                    } else {
                        theme::CARD
                    };
                    ui.painter()
                        .rect(rect, 6.0 * scale, fill, theme::stroke(), StrokeKind::Inside);
                    ui.painter().text(
                        rect.center(),
                        Align2::CENTER_CENTER,
                        kind.label(language),
                        egui::FontId::proportional(12.0 * scale),
                        theme::FOREGROUND,
                    );
                    if response.drag_started() {
                        self.drag = Some(Drag::Palette(*kind));
                    }
                    if response.clicked() {
                        self.add(*kind, self.draft_center());
                    }
                }
            });
        }
    }

    fn draft_center(&self) -> Position {
        Position {
            x: (self.draft.original_size.width / 2) as i32,
            y: (self.draft.original_size.height / 2) as i32,
        }
    }

    fn selected_fields(&mut self, ui: &mut Ui) {
        let language = self.language;
        let Some(index) = self.selected else {
            ui.colored_label(theme::MUTED, i18n::t(language, "editor.empty"));
            return;
        };
        let Some(mapping) = self.draft.mappings.get_mut(index) else {
            self.selected = None;
            return;
        };
        let mut capture = None;
        let changed = fields::show(ui, mapping, language, &mut capture);
        if changed {
            self.error = None;
        }
        if let Some(slot) = capture {
            self.capture = Some(Capture::new(slot));
        }
        ui.add_space(6.0 * self.ui_scale);
        if ui
            .button(RichText::new(i18n::t(language, "editor.delete_mapping")).color(DANGER))
            .clicked()
        {
            self.confirm = Some(Confirm::DeleteMapping(index));
        }
    }

    fn dialogs(&mut self, ctx: &Context) -> Option<EditorEvent> {
        let language = self.language;
        let mut result = None;
        let confirm = self.confirm.clone();
        if let Some(confirm) = confirm {
            let mut confirmed = false;
            let mut keep = false;
            Modal::new(Id::new("bdroid.keymap.confirm")).show(ctx, |ui| {
                ui.set_min_width(260.0 * self.ui_scale);
                match &confirm {
                    Confirm::Discard(_) => {
                        ui.label(RichText::new(i18n::t(language, "editor.discard")).strong());
                        ui.label(i18n::t(language, "editor.discard_hint"));
                    }
                    Confirm::DeleteProfile(id) => {
                        ui.label(
                            RichText::new(i18n::t(language, "editor.delete_profile")).strong(),
                        );
                        ui.label(profile_label(language, id));
                        ui.label(
                            RichText::new(i18n::t(language, "editor.delete_profile_hint")).small(),
                        );
                    }
                    Confirm::DeleteMapping(_) => {
                        ui.label(
                            RichText::new(i18n::t(language, "editor.delete_mapping_confirm"))
                                .strong(),
                        );
                    }
                }
                ui.add_space(6.0 * self.ui_scale);
                ui.horizontal(|ui| {
                    let action = match &confirm {
                        Confirm::Discard(_) => i18n::t(language, "editor.discard_button"),
                        _ => i18n::t(language, "editor.delete"),
                    };
                    if ui.button(RichText::new(action).color(DANGER)).clicked() {
                        confirmed = true;
                    }
                    if ui.button(i18n::t(language, "editor.stay")).clicked() {
                        keep = true;
                    }
                });
            });
            if keep {
                self.confirm = None;
            } else if confirmed {
                self.confirm = None;
                result = match confirm {
                    Confirm::Discard(next) => match next {
                        AfterDiscard::Close => Some(EditorEvent::Cancel),
                        AfterDiscard::Switch(id) => Some(EditorEvent::Switch(id)),
                        AfterDiscard::Create(profile) => Some(EditorEvent::Create(profile)),
                    },
                    Confirm::DeleteProfile(id) => Some(EditorEvent::DeleteProfile(id)),
                    Confirm::DeleteMapping(index) => {
                        if index < self.draft.mappings.len() {
                            self.draft.mappings.remove(index);
                        }
                        self.selected = None;
                        self.error = None;
                        None
                    }
                };
            }
        }

        if self.new_open {
            let mut close = false;
            let mut create = None;
            let scale = self.ui_scale;
            Modal::new(Id::new("bdroid.keymap.new")).show(ctx, |ui| {
                ui.set_min_width(280.0 * scale);
                ui.label(RichText::new(i18n::t(language, "editor.new")).strong());
                let has_default = profile_exists(&self.profiles, "default");
                if ui
                    .add_enabled(
                        !has_default,
                        egui::Button::new(i18n::t(language, "editor.new_default")),
                    )
                    .clicked()
                {
                    create = Some(NewProfile::Default);
                }
                ui.separator();
                ui.label(i18n::t(language, "editor.new_package"));
                ui.add(
                    TextEdit::singleline(&mut self.new_package)
                        .hint_text(i18n::t(language, "editor.package_hint"))
                        .desired_width(ui.available_width()),
                );
                let id = self.new_package.trim();
                let valid = valid_package(id);
                let exists = profile_exists(&self.profiles, id);
                if !id.is_empty() && !valid {
                    ui.colored_label(DANGER, i18n::t(language, "editor.invalid_package"));
                } else if exists {
                    ui.colored_label(DANGER, i18n::t(language, "editor.profile_exists"));
                }
                ui.add_space(4.0 * scale);
                ui.horizontal(|ui| {
                    if ui
                        .add_enabled(
                            valid && !exists,
                            egui::Button::new(i18n::t(language, "editor.create")),
                        )
                        .clicked()
                    {
                        create = Some(NewProfile::App(id.to_owned()));
                    }
                    if ui.button(i18n::t(language, "editor.stay")).clicked() {
                        close = true;
                    }
                });
            });
            if close {
                self.new_open = false;
            } else if let Some(profile) = create
                && let Some(request) = self.create_request(profile)
            {
                result = Some(request);
            }
        }
        result
    }
}

fn unique_id(profile: &KeymapProfile, prefix: &str) -> String {
    let used = |id: &str| {
        profile
            .mappings
            .iter()
            .any(|mapping| mapping.id() == Some(id))
    };
    if !used(prefix) {
        return prefix.to_owned();
    }
    for number in 2..=u32::MAX {
        let id = format!("{prefix}{number}");
        if !used(&id) {
            return id;
        }
    }
    prefix.to_owned()
}

fn set_id(mapping: &mut Mapping, id: String) {
    match mapping {
        Mapping::SingleTap(m) => m.id = id,
        Mapping::RepeatTap(m) => m.id = id,
        Mapping::MultipleTap(m) => m.id = id,
        Mapping::Swipe(m) => m.id = id,
        Mapping::DirectionPad(m) => m.id = id,
        Mapping::MouseCastSpell(m) => m.id = id,
        Mapping::PadCastSpell(m) => m.id = id,
        Mapping::CancelCast(m) => m.id = id,
        Mapping::Fire(m) => m.id = id,
        Mapping::Fps(m) => m.id = id,
        Mapping::Observation(m) => m.id = id,
        Mapping::Unsupported { raw, .. } => {
            raw["id"] = serde_json::Value::String(id);
        }
    }
}

fn apply_binding(mapping: &mut Mapping, slot: BindSlot, binding: InputBinding) {
    match slot {
        BindSlot::Main => match mapping {
            Mapping::SingleTap(m) => m.bind = binding,
            Mapping::RepeatTap(m) => m.bind = binding,
            Mapping::MultipleTap(m) => m.bind = binding,
            Mapping::Swipe(m) => m.bind = binding,
            Mapping::MouseCastSpell(m) => m.bind = binding,
            Mapping::PadCastSpell(m) => m.bind = binding,
            Mapping::CancelCast(m) => m.bind = binding,
            Mapping::Fire(m) => m.bind = binding,
            Mapping::Fps(m) => m.bind = binding,
            Mapping::Observation(m) => m.bind = binding,
            _ => {}
        },
        BindSlot::UpBoost => {
            if let Mapping::DirectionPad(m) = mapping {
                m.up_boost_key = Some(binding);
            }
        }
        _ => {
            let (pad, index) = match slot {
                BindSlot::Up => (false, 0),
                BindSlot::Down => (false, 1),
                BindSlot::Left => (false, 2),
                BindSlot::Right => (false, 3),
                BindSlot::PadUp => (true, 0),
                BindSlot::PadDown => (true, 1),
                BindSlot::PadLeft => (true, 2),
                BindSlot::PadRight => (true, 3),
                _ => return,
            };
            let direction = match (mapping, pad) {
                (Mapping::DirectionPad(m), false) => Some(&mut m.bind),
                (Mapping::PadCastSpell(m), true) => Some(&mut m.pad_bind),
                _ => None,
            };
            if let Some(DirectionBinding::Button(bind)) = direction {
                match index {
                    0 => bind.up = binding,
                    1 => bind.down = binding,
                    2 => bind.left = binding,
                    _ => bind.right = binding,
                }
            }
        }
    }
}

fn profile_label(language: Language, id: &str) -> String {
    if id == "default" {
        i18n::t(language, "editor.default").to_owned()
    } else {
        id.to_owned()
    }
}

/// The inspector names the slot being captured, so a Bind press on one of
/// several rows is never ambiguous.
fn slot_label(language: Language, slot: BindSlot) -> &'static str {
    i18n::t(
        language,
        match slot {
            BindSlot::Main => "editor.binding",
            BindSlot::UpBoost => "editor.up_boost",
            BindSlot::Up | BindSlot::PadUp => "editor.up",
            BindSlot::Down | BindSlot::PadDown => "editor.down",
            BindSlot::Left | BindSlot::PadLeft => "editor.left",
            BindSlot::Right | BindSlot::PadRight => "editor.right",
        },
    )
}

fn profile_exists(profiles: &[ProfileChoice], id: &str) -> bool {
    profiles
        .iter()
        .any(|profile| profile.id == id && profile.exists)
}

fn icon_button(ui: &mut Ui, icon: icons::Icon, size: f32, color: Color32, tooltip: &str) -> bool {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(size), Sense::click());
    if response.hovered() || response.is_pointer_button_down_on() {
        ui.painter().rect_filled(rect, 6.0, theme::CARD);
    }
    icons::paint_color(ui.painter(), rect, icon, color);
    response.on_hover_text(tooltip).clicked()
}

fn mouse_code(button: egui::PointerButton) -> u32 {
    match button {
        egui::PointerButton::Primary => 0x110,
        egui::PointerButton::Secondary => 0x111,
        egui::PointerButton::Middle => 0x112,
        egui::PointerButton::Extra1 => 0x115,
        egui::PointerButton::Extra2 => 0x116,
    }
}

/// Escape is handled by the editor itself, not recorded as a binding.
const KEY_ESCAPE: u32 = 1;

/// Left and right variants bind as the left code: the keymap engine matches
/// physical keys, and a chord must not depend on which side was used.
fn canonical_modifier(evdev: u32) -> Option<u32> {
    Some(match evdev {
        29 | 97 => 29,
        42 | 54 => 42,
        56 | 100 => 56,
        125 | 126 => 125,
        _ => return None,
    })
}

/// Tests exercise capture without a window: feed synthetic events through the
/// same state machine the `Context` path uses.
#[cfg(test)]
mod tests {
    use super::*;

    fn capture(events: &[(u32, bool, egui::Modifiers)]) -> CaptureStep {
        let mut capture = Capture::new(BindSlot::Main);
        let mut step = CaptureStep::Pending;
        for &(evdev, pressed, modifiers) in events {
            step = capture.key(evdev, pressed, modifiers);
        }
        step
    }

    #[test]
    fn a_chord_commits_when_every_key_lifts() {
        let ctrl = egui::Modifiers {
            ctrl: true,
            ..Default::default()
        };
        let step = capture(&[(17, true, ctrl), (17, false, ctrl)]);
        let CaptureStep::Finished(binding) = step else {
            panic!("expected a finished capture");
        };
        assert_eq!(binding.buttons(), &[InputId::Key(29), InputId::Key(17)]);
    }

    #[test]
    fn right_modifiers_bind_as_the_left_code() {
        let ctrl = egui::Modifiers {
            ctrl: true,
            ..Default::default()
        };
        let step = capture(&[(97, true, ctrl), (17, true, ctrl), (17, false, ctrl)]);
        let CaptureStep::Finished(binding) = step else {
            panic!("expected a finished capture");
        };
        assert_eq!(binding.buttons(), &[InputId::Key(29), InputId::Key(17)]);
    }

    #[test]
    fn escape_is_left_to_the_editor() {
        let mut editor = Editor::new(KeymapProfile::empty(100, 100), Language::En, Side::Left);
        editor.capture = Some(Capture::new(BindSlot::Main));
        editor.key_event(KEY_ESCAPE, true, egui::Modifiers::NONE);
        assert!(editor.capture.is_some());

        let ctx = Context::default();
        let raw = egui::RawInput {
            events: vec![egui::Event::Key {
                key: Key::Escape,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
            ..Default::default()
        };
        let _ = ctx.run(raw, |ctx| {
            assert!(editor.escape(ctx).is_none());
        });
        assert!(editor.capture.is_none());
    }

    fn pointer(events: &[egui::Event]) -> CaptureStep {
        let ctx = Context::default();
        let raw = egui::RawInput {
            events: events.to_vec(),
            ..Default::default()
        };
        let mut result = CaptureStep::Pending;
        let _ = ctx.run(raw, |ctx| {
            let mut capture = Capture::new(BindSlot::Main);
            result = capture.update(ctx);
        });
        result
    }

    #[test]
    fn mouse_buttons_bind_and_lift() {
        let step = pointer(&[egui::Event::PointerButton {
            pos: Pos2::ZERO,
            button: egui::PointerButton::Secondary,
            pressed: true,
            modifiers: egui::Modifiers::NONE,
        }]);
        assert!(matches!(step, CaptureStep::Pending));
        let step = pointer(&[
            egui::Event::PointerButton {
                pos: Pos2::ZERO,
                button: egui::PointerButton::Secondary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            },
            egui::Event::PointerButton {
                pos: Pos2::ZERO,
                button: egui::PointerButton::Secondary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            },
        ]);
        let CaptureStep::Finished(binding) = step else {
            panic!("expected a finished capture");
        };
        assert_eq!(binding.buttons(), &[InputId::Mouse(0x111)]);
    }

    #[test]
    fn new_profile_ids_stay_unique() {
        let mut profile = KeymapProfile::empty(100, 100);
        profile
            .mappings
            .push(MappingKind::SingleTap.create(Position { x: 1, y: 1 }, 0));
        let id = unique_id(&profile, "tap");
        set_id(&mut profile.mappings[0], id);
        assert_eq!(profile.mappings[0].id(), Some("tap"));
        profile
            .mappings
            .push(MappingKind::SingleTap.create(Position { x: 2, y: 2 }, 1));
        let id = unique_id(&profile, "tap");
        set_id(&mut profile.mappings[1], id);
        assert_eq!(profile.mappings[1].id(), Some("tap2"));
    }

    #[test]
    fn an_app_profile_needs_no_foreground_package() {
        let mut editor = Editor::new(KeymapProfile::empty(100, 100), Language::En, Side::Left);
        editor.foreground = None;
        assert_eq!(
            editor.create_request(NewProfile::App("com.example.game".to_owned())),
            Some(EditorEvent::Create(NewProfile::App(
                "com.example.game".to_owned()
            )))
        );
    }

    #[test]
    fn only_an_existing_file_blocks_the_default_profile() {
        let missing = [ProfileChoice {
            id: "default".to_owned(),
            active: false,
            exists: false,
        }];
        assert!(!profile_exists(&missing, "default"));
        let present = [ProfileChoice {
            id: "default".to_owned(),
            active: false,
            exists: true,
        }];
        assert!(profile_exists(&present, "default"));
    }

    #[test]
    fn applying_a_captured_binding_reaches_direction_slots() {
        let mut mapping = MappingKind::PadCastSpell.create(Position { x: 1, y: 1 }, 0);
        apply_binding(
            &mut mapping,
            BindSlot::PadUp,
            InputBinding::from_buttons(vec![InputId::Key(17)]),
        );
        let Mapping::PadCastSpell(cast) = &mapping else {
            panic!("expected a pad cast");
        };
        let DirectionBinding::Button(bind) = &cast.pad_bind else {
            panic!("expected button directions");
        };
        assert_eq!(bind.up.buttons(), &[InputId::Key(17)]);

        let mut mapping = MappingKind::DirectionPad.create(Position { x: 1, y: 1 }, 0);
        apply_binding(
            &mut mapping,
            BindSlot::Up,
            InputBinding::from_buttons(vec![InputId::Key(30)]),
        );
        let Mapping::DirectionPad(pad) = &mapping else {
            panic!("expected a direction pad");
        };
        let DirectionBinding::Button(bind) = &pad.bind else {
            panic!("expected button directions");
        };
        assert_eq!(bind.up.buttons(), &[InputId::Key(30)]);
    }

    #[test]
    fn every_capture_slot_has_a_localized_label() {
        for slot in [
            BindSlot::Main,
            BindSlot::UpBoost,
            BindSlot::Up,
            BindSlot::Down,
            BindSlot::Left,
            BindSlot::Right,
            BindSlot::PadUp,
            BindSlot::PadDown,
            BindSlot::PadLeft,
            BindSlot::PadRight,
        ] {
            assert!(!slot_label(Language::En, slot).is_empty());
            assert!(!slot_label(Language::Ru, slot).is_empty());
        }
    }
}
