// SPDX-License-Identifier: GPL-3.0-or-later
//! Marker geometry and painting shared by the HUD and the editor. Guest
//! positions live in the profile's `original_size`; [`GuestMap`] converts them
//! to egui points inside the guest area.

use bdroid_core::Language;
use bdroid_core::keymap::{
    DirectionBinding, InputBinding, InputId, KeymapProfile, Mapping, Position,
};
use egui::{Color32, FontId, Id, LayerId, Order, Painter, Pos2, Rect, Stroke, StrokeKind, Vec2};

use super::super::{i18n, theme};

/// Host points per profile pixel plus the guest area's screen origin.
#[derive(Debug, Clone, Copy)]
pub struct GuestMap {
    pub origin: Pos2,
    pub scale: Vec2,
    pub size: Vec2,
}

impl GuestMap {
    /// `host_scale` is host pixels per guest pixel; `guest_size` is the fixed
    /// Android output and `original_size` the profile's coordinate space.
    pub fn new(
        origin: Pos2,
        host_scale: Vec2,
        guest_size: (i32, i32),
        original_size: (u32, u32),
    ) -> Self {
        let sx = host_scale.x * guest_size.0.max(1) as f32 / original_size.0.max(1) as f32;
        let sy = host_scale.y * guest_size.1.max(1) as f32 / original_size.1.max(1) as f32;
        Self {
            origin,
            scale: Vec2::new(sx, sy),
            size: Vec2::new(original_size.0.max(1) as f32, original_size.1.max(1) as f32),
        }
    }

    pub fn screen(&self, position: Position) -> Pos2 {
        self.origin
            + Vec2::new(
                position.x as f32 * self.scale.x,
                position.y as f32 * self.scale.y,
            )
    }

    pub fn original(&self, screen: Pos2) -> Position {
        let x = ((screen.x - self.origin.x) / self.scale.x).round();
        let y = ((screen.y - self.origin.y) / self.scale.y).round();
        Position {
            x: x.clamp(0.0, self.size.x - 1.0) as i32,
            y: y.clamp(0.0, self.size.y - 1.0) as i32,
        }
    }

    pub fn contains(&self, screen: Pos2) -> bool {
        self.rect().contains(screen)
    }

    pub fn rect(&self) -> Rect {
        Rect::from_min_size(self.origin, self.size * self.scale)
    }

    pub fn center(&self) -> Position {
        Position {
            x: (self.size.x / 2.0) as i32,
            y: (self.size.y / 2.0) as i32,
        }
    }
}

/// One draggable point of a mapping.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PointKind {
    Main,
    Item(usize),
    Position(usize),
    Center,
    InteractionOpen,
    InteractionClose,
}

pub fn points(mapping: &Mapping) -> Vec<(PointKind, Position)> {
    match mapping {
        Mapping::SingleTap(m) => vec![(PointKind::Main, m.position)],
        Mapping::RepeatTap(m) => vec![(PointKind::Main, m.position)],
        Mapping::MultipleTap(m) => m
            .items
            .iter()
            .enumerate()
            .map(|(index, item)| (PointKind::Item(index), item.position))
            .collect(),
        Mapping::Swipe(m) => m
            .positions
            .iter()
            .enumerate()
            .map(|(index, position)| (PointKind::Position(index), *position))
            .collect(),
        Mapping::DirectionPad(m) => vec![(PointKind::Main, m.position)],
        Mapping::MouseCastSpell(m) => {
            vec![(PointKind::Main, m.position), (PointKind::Center, m.center)]
        }
        Mapping::PadCastSpell(m) => vec![(PointKind::Main, m.position)],
        Mapping::CancelCast(m) => vec![(PointKind::Main, m.position)],
        Mapping::Fire(m) => vec![(PointKind::Main, m.position)],
        Mapping::Observation(m) => vec![(PointKind::Main, m.position)],
        Mapping::Fps(m) => {
            let mut points = vec![(PointKind::Main, m.position)];
            if let Some(interaction) = &m.interaction {
                points.push((PointKind::InteractionOpen, interaction.open_position));
                if let Some(close) = interaction.close_position {
                    points.push((PointKind::InteractionClose, close));
                }
            }
            points
        }
        Mapping::Unsupported { raw, .. } => raw
            .get("position")
            .and_then(|position| {
                Some(Position {
                    x: position.get("x")?.as_i64()?.try_into().ok()?,
                    y: position.get("y")?.as_i64()?.try_into().ok()?,
                })
            })
            .map(|position| vec![(PointKind::Main, position)])
            .unwrap_or_default(),
    }
}

pub fn set_point(mapping: &mut Mapping, kind: PointKind, position: Position) {
    match (mapping, kind) {
        (Mapping::SingleTap(m), PointKind::Main) => m.position = position,
        (Mapping::RepeatTap(m), PointKind::Main) => m.position = position,
        (Mapping::MultipleTap(m), PointKind::Item(index)) => {
            if let Some(item) = m.items.get_mut(index) {
                item.position = position;
            }
        }
        (Mapping::Swipe(m), PointKind::Position(index)) => {
            if let Some(point) = m.positions.get_mut(index) {
                *point = position;
            }
        }
        (Mapping::DirectionPad(m), PointKind::Main) => m.position = position,
        (Mapping::MouseCastSpell(m), PointKind::Main) => m.position = position,
        (Mapping::MouseCastSpell(m), PointKind::Center) => m.center = position,
        (Mapping::PadCastSpell(m), PointKind::Main) => m.position = position,
        (Mapping::CancelCast(m), PointKind::Main) => m.position = position,
        (Mapping::Fire(m), PointKind::Main) => m.position = position,
        (Mapping::Observation(m), PointKind::Main) => m.position = position,
        (Mapping::Fps(m), PointKind::Main) => m.position = position,
        (Mapping::Fps(m), PointKind::InteractionOpen) => {
            if let Some(interaction) = &mut m.interaction {
                interaction.open_position = position;
            }
        }
        (Mapping::Fps(m), PointKind::InteractionClose) => {
            if let Some(interaction) = &mut m.interaction {
                interaction.close_position = Some(position);
            }
        }
        _ => {}
    }
}

pub fn main_binding(mapping: &Mapping) -> Option<&InputBinding> {
    match mapping {
        Mapping::SingleTap(m) => Some(&m.bind),
        Mapping::RepeatTap(m) => Some(&m.bind),
        Mapping::MultipleTap(m) => Some(&m.bind),
        Mapping::Swipe(m) => Some(&m.bind),
        Mapping::DirectionPad(_) => None,
        Mapping::MouseCastSpell(m) => Some(&m.bind),
        Mapping::PadCastSpell(m) => Some(&m.bind),
        Mapping::CancelCast(m) => Some(&m.bind),
        Mapping::Fire(m) => Some(&m.bind),
        Mapping::Fps(m) => Some(&m.bind),
        Mapping::Observation(m) => Some(&m.bind),
        Mapping::Unsupported { .. } => None,
    }
}

pub fn has_binding(mapping: &Mapping) -> bool {
    if main_binding(mapping).is_some_and(|binding| !binding.is_empty()) {
        return true;
    }
    match mapping {
        Mapping::DirectionPad(m) => direction_bound(&m.bind) || m.up_boost_key.is_some(),
        Mapping::PadCastSpell(m) => direction_bound(&m.pad_bind),
        _ => false,
    }
}

fn direction_bound(binding: &DirectionBinding) -> bool {
    match binding {
        DirectionBinding::Button(bind) => bind.buttons().iter().any(|binding| !binding.is_empty()),
        DirectionBinding::JoyStick(_) => true,
    }
}

fn binding_text(binding: &InputBinding) -> String {
    binding
        .buttons()
        .iter()
        .map(compact_input)
        .collect::<Vec<_>>()
        .join("+")
}

/// Names inside a marker must stay short: `KeyW` becomes `W`, `Digit1` becomes
/// `1`, mouse buttons become `LMB`/`RMB`/`MMB`.
fn compact_input(input: &InputId) -> String {
    let name = input.name();
    match input {
        InputId::Key(_) => {
            let name = name.strip_prefix("Key").unwrap_or(&name);
            let name = name.strip_prefix("Digit").unwrap_or(name);
            match name {
                "Escape" => "Esc".to_owned(),
                "Backspace" => "Bksp".to_owned(),
                "ShiftLeft" | "ShiftRight" => "Shift".to_owned(),
                "ControlLeft" | "ControlRight" => "Ctrl".to_owned(),
                "AltLeft" | "AltRight" => "Alt".to_owned(),
                "MetaLeft" | "MetaRight" => "Meta".to_owned(),
                "ArrowUp" => "Up".to_owned(),
                "ArrowDown" => "Down".to_owned(),
                "ArrowLeft" => "Left".to_owned(),
                "ArrowRight" => "Right".to_owned(),
                other => other.to_owned(),
            }
        }
        InputId::Mouse(_) => match name.as_str() {
            "M-Left" => "LMB".to_owned(),
            "M-Right" => "RMB".to_owned(),
            "M-Middle" => "MMB".to_owned(),
            "M-Back" => "M4".to_owned(),
            "M-Forward" => "M5".to_owned(),
            other => other.to_owned(),
        },
        _ => name,
    }
}

pub fn binding_label(mapping: &Mapping) -> String {
    if let Some(binding) = main_binding(mapping)
        && !binding.is_empty()
    {
        let text = binding_text(binding);
        if !text.is_empty() {
            return text;
        }
    }
    match mapping {
        Mapping::DirectionPad(m) => direction_text(&m.bind),
        Mapping::PadCastSpell(m) => direction_text(&m.pad_bind),
        _ => String::new(),
    }
}

fn direction_text(binding: &DirectionBinding) -> String {
    match binding {
        DirectionBinding::Button(bind) => bind
            .buttons()
            .iter()
            .map(|binding| binding_text(binding))
            .filter(|text| !text.is_empty())
            .collect::<Vec<_>>()
            .join(" "),
        DirectionBinding::JoyStick(bind) => format!("{} {}", bind.x, bind.y),
    }
}

fn glyph(mapping: &Mapping) -> &'static str {
    match mapping {
        Mapping::SingleTap(_) => "T",
        Mapping::RepeatTap(_) => "R",
        Mapping::MultipleTap(_) => "M",
        Mapping::Swipe(_) => "S",
        Mapping::DirectionPad(_) => "D",
        Mapping::MouseCastSpell(_) => "C",
        Mapping::PadCastSpell(_) => "P",
        Mapping::CancelCast(_) => "X",
        Mapping::Fire(_) => "F",
        Mapping::Fps(_) => "L",
        Mapping::Observation(_) => "O",
        Mapping::Unsupported { .. } => "?",
    }
}

pub fn kind_label(mapping: &Mapping, language: Language) -> &'static str {
    i18n::t(
        language,
        match mapping {
            Mapping::SingleTap(_) => "editor.kind.single_tap",
            Mapping::RepeatTap(_) => "editor.kind.repeat_tap",
            Mapping::MultipleTap(_) => "editor.kind.multiple_tap",
            Mapping::Swipe(_) => "editor.kind.swipe",
            Mapping::DirectionPad(_) => "editor.kind.direction_pad",
            Mapping::MouseCastSpell(_) => "editor.kind.mouse_cast",
            Mapping::PadCastSpell(_) => "editor.kind.pad_cast",
            Mapping::CancelCast(_) => "editor.kind.cancel_cast",
            Mapping::Fire(_) => "editor.kind.fire",
            Mapping::Fps(_) => "editor.kind.fps",
            Mapping::Observation(_) => "editor.kind.observation",
            Mapping::Unsupported { .. } => "editor.read_only",
        },
    )
}

fn white(alpha: f32) -> Color32 {
    Color32::from_white_alpha((alpha.clamp(0.0, 1.0) * 255.0) as u8)
}

fn dark(alpha: f32) -> Color32 {
    Color32::from_black_alpha((alpha.clamp(0.0, 1.0) * 255.0) as u8)
}

/// Marker radius in host points; hit-testing uses the same number so every
/// visible marker is clickable.
pub fn radius(map: &GuestMap) -> f32 {
    (map.scale.x.min(map.scale.y) * 16.0).clamp(10.0, 26.0)
}

/// Paint one mapping's guides and points. `alpha` is the HUD opacity; the
/// editor passes a usable minimum so markers never become un-clickable.
pub fn paint_mapping(
    painter: &Painter,
    map: &GuestMap,
    mapping: &Mapping,
    alpha: f32,
    selected: bool,
    language: Language,
) {
    let points = points(mapping);
    if points.is_empty() {
        return;
    }
    let radius = radius(map);
    let line = Stroke::new((radius * 0.14).max(1.0), white(alpha * 0.9));

    if let Mapping::Swipe(_) = mapping {
        let path = points
            .iter()
            .map(|(_, position)| map.screen(*position))
            .collect::<Vec<_>>();
        if path.len() > 1 {
            painter.add(egui::Shape::line(path, line));
        }
    }

    paint_radius(painter, map, mapping, alpha);

    let observation = matches!(mapping, Mapping::Observation(_));
    let label = binding_label(mapping);
    for (index, (_, position)) in points.iter().enumerate() {
        let center = map.screen(*position);
        let is_selected = selected && index == 0;
        if is_selected {
            if observation {
                painter.rect_stroke(
                    Rect::from_center_size(center, Vec2::splat(radius * 1.7 + 8.0)),
                    radius * 0.5 + 4.0,
                    Stroke::new(2.0_f32, theme::ACCENT),
                    StrokeKind::Outside,
                );
            } else {
                painter.circle_stroke(center, radius + 4.0, Stroke::new(2.0_f32, theme::ACCENT));
            }
        }
        // The look area is a rounded square so it cannot be mistaken for a
        // button; everything else is a disc.
        let (max_width, font_size) = if observation {
            let size = radius * 1.7;
            let rect = Rect::from_center_size(center, Vec2::splat(size));
            painter.rect_filled(rect, radius * 0.5, white(alpha));
            painter.rect_stroke(
                rect,
                radius * 0.5,
                Stroke::new(1.5_f32, dark(alpha * 0.55)),
                StrokeKind::Inside,
            );
            (radius * 1.45, radius * 0.8)
        } else {
            painter.circle_filled(center, radius, white(alpha));
            painter.circle_stroke(center, radius, Stroke::new(1.5_f32, dark(alpha * 0.55)));
            (radius * 1.7, radius * 0.85)
        };
        // The binding goes inside the first marker; extra points keep the
        // type glyph so the marker stays identifiable.
        let (text, size) = if index == 0 && !label.is_empty() {
            (label.as_str(), font_size)
        } else {
            (glyph(mapping), radius * 0.95)
        };
        paint_fitted(painter, center, text, max_width, size, dark(alpha));
    }

    if selected {
        painter.text(
            map.screen(points[0].1) + Vec2::new(0.0, -(radius + 16.0)),
            egui::Align2::CENTER_CENTER,
            kind_label(mapping, language),
            FontId::proportional(12.0),
            theme::FOREGROUND,
        );
    }
}

/// Center text in a marker, shrinking the font until it fits the shape.
fn paint_fitted(
    painter: &Painter,
    center: Pos2,
    text: &str,
    max_width: f32,
    size: f32,
    color: Color32,
) {
    let mut font = FontId::proportional(size);
    let mut galley = painter.layout_no_wrap(text.to_owned(), font.clone(), color);
    if galley.size().x > max_width && galley.size().x > 0.0 {
        let factor = (max_width / galley.size().x).min(1.0);
        font = FontId::proportional((size * factor).max(6.0));
        galley = painter.layout_no_wrap(text.to_owned(), font, color);
    }
    painter.galley(center - galley.size() / 2.0, galley, color);
}

fn paint_radius(painter: &Painter, map: &GuestMap, mapping: &Mapping, alpha: f32) {
    let stroke = Stroke::new(1.0_f32, white(alpha * 0.45));
    let scale = map.scale.x.min(map.scale.y);
    match mapping {
        Mapping::MouseCastSpell(m) => {
            painter.circle_stroke(
                map.screen(m.position),
                (m.cast_radius * scale).max(1.0),
                stroke,
            );
            painter.circle_stroke(
                map.screen(m.center),
                (m.drag_radius * scale).max(1.0),
                stroke,
            );
        }
        Mapping::PadCastSpell(m) => {
            painter.circle_stroke(
                map.screen(m.position),
                (m.drag_radius * scale).max(1.0),
                stroke,
            );
        }
        Mapping::Observation(m) if m.max_radius > 0.0 => {
            painter.circle_stroke(
                map.screen(m.position),
                (m.max_radius * scale).max(1.0),
                stroke,
            );
        }
        Mapping::DirectionPad(m) => {
            let radius = Vec2::new(
                (m.max_offset_x * scale).abs().max(1.0),
                (m.max_offset_y * scale).abs().max(1.0),
            );
            let center = map.screen(m.position);
            for delta in [Vec2::new(radius.x, 0.0), Vec2::new(0.0, radius.y)] {
                painter.line_segment([center - delta, center + delta], stroke);
            }
        }
        Mapping::Fps(m) => {
            let center = map.screen(m.position);
            for delta in [Vec2::splat(10.0), Vec2::new(10.0, -10.0)] {
                painter.line_segment([center - delta, center + delta], stroke);
            }
        }
        _ => {}
    }
}

/// Input-transparent HUD. It never registers widgets or reads input, so every
/// click and key still reaches the guest.
pub fn show_hud(ctx: &egui::Context, profile: &KeymapProfile, map: &GuestMap, language: Language) {
    let alpha = profile.overlay_opacity.clamp(0.0, 1.0);
    if alpha <= 0.0 {
        return;
    }
    let mut painter = ctx.layer_painter(LayerId::new(Order::Middle, Id::new("bdroid.keymap.hud")));
    painter.set_clip_rect(ctx.screen_rect());
    for (index, mapping) in profile.mappings.iter().enumerate() {
        if has_binding(mapping) {
            paint_mapping(&painter, map, mapping, alpha, false, language);
            let _ = index;
        }
    }
}

/// Draw a small drop preview while a palette controller is dragged.
pub fn paint_drag_preview(ctx: &egui::Context, pointer: Pos2, label: &str) {
    let painter = ctx.layer_painter(LayerId::new(Order::Tooltip, Id::new("bdroid.keymap.drag")));
    let galley = painter.layout_no_wrap(
        label.to_owned(),
        FontId::proportional(13.0),
        theme::FOREGROUND,
    );
    let rect = Rect::from_min_size(
        pointer + Vec2::new(12.0, 12.0),
        galley.size() + Vec2::new(12.0, 8.0),
    );
    painter.rect(
        rect,
        6.0,
        theme::CARD,
        Stroke::new(1.0_f32, theme::ACCENT),
        StrokeKind::Inside,
    );
    painter.galley(rect.min + Vec2::new(6.0, 4.0), galley, theme::FOREGROUND);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn marker_labels_stay_short() {
        assert_eq!(compact_input(&InputId::Key(17)), "W");
        assert_eq!(compact_input(&InputId::Key(2)), "1");
        assert_eq!(compact_input(&InputId::Key(42)), "Shift");
        assert_eq!(compact_input(&InputId::Mouse(0x110)), "LMB");
    }
}
