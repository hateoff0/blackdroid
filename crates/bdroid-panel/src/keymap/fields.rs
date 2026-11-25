// SPDX-License-Identifier: GPL-3.0-or-later
//! Inspector fields for every implemented mapping type. Unknown scrcpy-mask
//! fields are shown read-only and kept on save.

use bdroid_core::Language;
use bdroid_core::keymap::{
    DirectionBinding, FpsInteraction, FpsPointer, FpsTouchMode, InputBinding, Mapping,
    MouseCastReleaseMode, MultipleTapItem, PadCastReleaseMode, Position,
};
use egui::{DragValue, Grid, RichText, TextEdit, Ui};

use super::super::{i18n, theme};
use super::BindSlot;

/// Draw the selected mapping. Returns `true` when a field changed, and asks
/// for a capture through `capture` when a Bind button was pressed.
pub fn show(
    ui: &mut Ui,
    mapping: &mut Mapping,
    language: Language,
    capture: &mut Option<BindSlot>,
) -> bool {
    let mut changed = false;
    if let Mapping::Unsupported { kind, raw } = mapping {
        ui.label(RichText::new(kind.as_str()).strong());
        ui.label(RichText::new(i18n::t(language, "editor.read_only")).color(theme::MUTED));
        let text = serde_json::to_string_pretty(raw).unwrap_or_default();
        ui.add(
            egui::Label::new(RichText::new(text).monospace().small())
                .wrap()
                .selectable(true),
        );
        return false;
    }

    changed |= common(ui, mapping, language);
    ui.separator();
    changed |= match mapping {
        Mapping::SingleTap(m) => {
            changed |= duration(ui, language, &mut m.duration);
            changed |= ui
                .checkbox(&mut m.sync, i18n::t(language, "editor.sync"))
                .changed();
            changed |= binding_row(
                ui,
                language,
                i18n::t(language, "editor.binding"),
                &m.bind,
                BindSlot::Main,
                capture,
            );
            changed
        }
        Mapping::RepeatTap(m) => {
            changed |= duration(ui, language, &mut m.duration);
            changed |= number_u32(ui, i18n::t(language, "editor.interval"), &mut m.interval);
            changed |= binding_row(
                ui,
                language,
                i18n::t(language, "editor.binding"),
                &m.bind,
                BindSlot::Main,
                capture,
            );
            changed
        }
        Mapping::MultipleTap(m) => {
            changed |= binding_row(
                ui,
                language,
                i18n::t(language, "editor.binding"),
                &m.bind,
                BindSlot::Main,
                capture,
            );
            changed |= items(ui, language, &mut m.items);
            changed
        }
        Mapping::Swipe(m) => {
            changed |= duration(ui, language, &mut m.duration);
            changed |= binding_row(
                ui,
                language,
                i18n::t(language, "editor.binding"),
                &m.bind,
                BindSlot::Main,
                capture,
            );
            changed |= positions(ui, language, &mut m.positions);
            changed
        }
        Mapping::DirectionPad(m) => {
            changed |= duration(ui, language, &mut m.initial_duration);
            changed |= offset(ui, language, &mut m.max_offset_x, &mut m.max_offset_y);
            changed |= direction(ui, language, &mut m.bind, capture, false);
            changed |= optional_binding(
                ui,
                language,
                i18n::t(language, "editor.up_boost"),
                &mut m.up_boost_key,
                BindSlot::UpBoost,
                capture,
            );
            changed |= float(
                ui,
                i18n::t(language, "editor.up_boost"),
                &mut m.up_boost_scale,
                0.01,
                0.0..=10.0,
            );
            changed
        }
        Mapping::MouseCastSpell(m) => {
            changed |= text(ui, i18n::t(language, "editor.note"), &mut m.note);
            changed |= position(
                ui,
                language,
                i18n::t(language, "editor.center"),
                &mut m.center,
            );
            changed |= float(
                ui,
                i18n::t(language, "editor.drag_radius"),
                &mut m.drag_radius,
                1.0,
                0.0..=10_000.0,
            );
            changed |= float(
                ui,
                i18n::t(language, "editor.cast_radius"),
                &mut m.cast_radius,
                1.0,
                0.0..=10_000.0,
            );
            changed |= float(
                ui,
                i18n::t(language, "editor.scale"),
                &mut m.horizontal_scale_factor,
                0.01,
                0.01..=100.0,
            );
            changed |= float(
                ui,
                i18n::t(language, "editor.scale"),
                &mut m.vertical_scale_factor,
                0.01,
                0.01..=100.0,
            );
            changed |= duration(ui, language, &mut m.initial_duration);
            changed |= ui
                .checkbox(
                    &mut m.cast_no_direction,
                    i18n::t(language, "editor.no_direction"),
                )
                .changed();
            changed |= release_mode(ui, language, &mut m.release_mode);
            changed |= binding_row(
                ui,
                language,
                i18n::t(language, "editor.binding"),
                &m.bind,
                BindSlot::Main,
                capture,
            );
            changed |= preserved(ui, language, m.script_hooks.as_ref());
            changed
        }
        Mapping::PadCastSpell(m) => {
            changed |= text(ui, i18n::t(language, "editor.note"), &mut m.note);
            changed |= float(
                ui,
                i18n::t(language, "editor.drag_radius"),
                &mut m.drag_radius,
                1.0,
                0.0..=10_000.0,
            );
            changed |= ui
                .checkbox(
                    &mut m.block_direction_pad,
                    i18n::t(language, "editor.block_pads"),
                )
                .changed();
            changed |= pad_release_mode(ui, language, &mut m.release_mode);
            changed |= binding_row(
                ui,
                language,
                i18n::t(language, "editor.binding"),
                &m.bind,
                BindSlot::Main,
                capture,
            );
            changed |= direction(ui, language, &mut m.pad_bind, capture, true);
            changed |= preserved(ui, language, m.script_hooks.as_ref());
            changed
        }
        Mapping::CancelCast(m) => {
            changed |= text(ui, i18n::t(language, "editor.note"), &mut m.note);
            changed |= binding_row(
                ui,
                language,
                i18n::t(language, "editor.binding"),
                &m.bind,
                BindSlot::Main,
                capture,
            );
            changed |= preserved(ui, language, m.script_hooks.as_ref());
            changed
        }
        Mapping::Fire(m) => {
            changed |= ui
                .checkbox(
                    &mut m.preserve_fps_control,
                    i18n::t(language, "editor.preserve_fps"),
                )
                .changed();
            changed |= ui
                .checkbox(
                    &mut m.follow_fps_motion,
                    i18n::t(language, "editor.follow_fps"),
                )
                .changed();
            changed |= sensitivity(ui, language, &mut m.sensitivity_x, &mut m.sensitivity_y);
            changed |= binding_row(
                ui,
                language,
                i18n::t(language, "editor.binding"),
                &m.bind,
                BindSlot::Main,
                capture,
            );
            changed
        }
        Mapping::Fps(m) => {
            changed |= sensitivity(ui, language, &mut m.sensitivity_x, &mut m.sensitivity_y);
            changed |= float(
                ui,
                i18n::t(language, "editor.acceleration"),
                &mut m.acceleration,
                0.01,
                0.0..=100.0,
            );
            changed |= float(
                ui,
                i18n::t(language, "editor.knee"),
                &mut m.knee,
                10.0,
                0.0..=100_000.0,
            );
            changed |= offset(ui, language, &mut m.max_offset_x, &mut m.max_offset_y);
            changed |= touch_mode(ui, language, m);
            changed |= pointer_mode(ui, language, &mut m.pointer);
            changed |= interaction(ui, language, m);
            changed |= ui
                .checkbox(&mut m.recenter, i18n::t(language, "editor.recenter"))
                .changed();
            changed |= binding_row(
                ui,
                language,
                i18n::t(language, "editor.binding"),
                &m.bind,
                BindSlot::Main,
                capture,
            );
            changed
        }
        Mapping::Observation(m) => {
            changed |= sensitivity(ui, language, &mut m.sensitivity_x, &mut m.sensitivity_y);
            changed |= float(
                ui,
                i18n::t(language, "editor.max_radius"),
                &mut m.max_radius,
                1.0,
                0.0..=10_000.0,
            );
            changed |= binding_row(
                ui,
                language,
                i18n::t(language, "editor.binding"),
                &m.bind,
                BindSlot::Main,
                capture,
            );
            changed
        }
        Mapping::Unsupported { .. } => false,
    };
    changed
}

fn common(ui: &mut Ui, mapping: &mut Mapping, language: Language) -> bool {
    let mut changed = false;
    Grid::new("bdroid.keymap.common")
        .num_columns(2)
        .show(ui, |ui| {
            ui.label(i18n::t(language, "editor.id"));
            let id = match mapping {
                Mapping::SingleTap(m) => &mut m.id,
                Mapping::RepeatTap(m) => &mut m.id,
                Mapping::MultipleTap(m) => &mut m.id,
                Mapping::Swipe(m) => &mut m.id,
                Mapping::DirectionPad(m) => &mut m.id,
                Mapping::MouseCastSpell(m) => &mut m.id,
                Mapping::PadCastSpell(m) => &mut m.id,
                Mapping::CancelCast(m) => &mut m.id,
                Mapping::Fire(m) => &mut m.id,
                Mapping::Fps(m) => &mut m.id,
                Mapping::Observation(m) => &mut m.id,
                Mapping::Unsupported { .. } => {
                    ui.end_row();
                    return;
                }
            };
            changed |= ui
                .add(TextEdit::singleline(id).desired_width(150.0 * ui_scale(ui)))
                .changed();
            ui.end_row();
            if let Some(pointer_id) = pointer_id(mapping) {
                ui.label(i18n::t(language, "editor.pointer_id"));
                changed |= ui.add(DragValue::new(pointer_id).range(0..=15)).changed();
                ui.end_row();
            }
            if let Some(position) = main_position(mapping) {
                ui.label(i18n::t(language, "editor.position"));
                ui.horizontal(|ui| {
                    changed |= ui.add(DragValue::new(&mut position.x)).changed();
                    changed |= ui.add(DragValue::new(&mut position.y)).changed();
                });
                ui.end_row();
            }
        });
    changed
}

fn pointer_id(mapping: &mut Mapping) -> Option<&mut u64> {
    match mapping {
        Mapping::SingleTap(m) => Some(&mut m.pointer_id),
        Mapping::RepeatTap(m) => Some(&mut m.pointer_id),
        Mapping::MultipleTap(m) => Some(&mut m.pointer_id),
        Mapping::Swipe(m) => Some(&mut m.pointer_id),
        Mapping::DirectionPad(m) => Some(&mut m.pointer_id),
        Mapping::MouseCastSpell(m) => Some(&mut m.pointer_id),
        Mapping::PadCastSpell(m) => Some(&mut m.pointer_id),
        Mapping::Fire(m) => Some(&mut m.pointer_id),
        Mapping::Fps(m) => Some(&mut m.pointer_id),
        Mapping::Observation(m) => Some(&mut m.pointer_id),
        Mapping::CancelCast(_) | Mapping::Unsupported { .. } => None,
    }
}

fn main_position(mapping: &mut Mapping) -> Option<&mut Position> {
    match mapping {
        Mapping::SingleTap(m) => Some(&mut m.position),
        Mapping::RepeatTap(m) => Some(&mut m.position),
        Mapping::DirectionPad(m) => Some(&mut m.position),
        Mapping::MouseCastSpell(m) => Some(&mut m.position),
        Mapping::PadCastSpell(m) => Some(&mut m.position),
        Mapping::CancelCast(m) => Some(&mut m.position),
        Mapping::Fire(m) => Some(&mut m.position),
        Mapping::Fps(m) => Some(&mut m.position),
        Mapping::Observation(m) => Some(&mut m.position),
        Mapping::MultipleTap(_) | Mapping::Swipe(_) | Mapping::Unsupported { .. } => None,
    }
}

fn binding_row(
    ui: &mut Ui,
    language: Language,
    label: &str,
    binding: &InputBinding,
    slot: BindSlot,
    capture: &mut Option<BindSlot>,
) -> bool {
    ui.horizontal(|ui| {
        ui.label(label);
        let text = binding
            .buttons()
            .iter()
            .map(|input| input.name())
            .collect::<Vec<_>>()
            .join("+");
        let text = if text.is_empty() {
            i18n::t(language, "editor.none").to_owned()
        } else {
            text
        };
        ui.label(RichText::new(text).monospace());
        if ui.button(i18n::t(language, "editor.bind")).clicked() {
            *capture = Some(slot);
        }
    });
    false
}

fn optional_binding(
    ui: &mut Ui,
    language: Language,
    label: &str,
    binding: &mut Option<InputBinding>,
    slot: BindSlot,
    capture: &mut Option<BindSlot>,
) -> bool {
    let mut changed = false;
    ui.horizontal(|ui| {
        ui.label(label);
        match binding {
            Some(current) => {
                let text = current
                    .buttons()
                    .iter()
                    .map(|input| input.name())
                    .collect::<Vec<_>>()
                    .join("+");
                ui.label(RichText::new(text).monospace());
                if ui.button(i18n::t(language, "editor.bind")).clicked() {
                    *capture = Some(slot);
                }
                if ui.button(i18n::t(language, "editor.clear")).clicked() {
                    *binding = None;
                    changed = true;
                }
            }
            None => {
                if ui.button(i18n::t(language, "editor.bind")).clicked() {
                    *capture = Some(slot);
                }
            }
        }
    });
    changed
}

fn direction(
    ui: &mut Ui,
    language: Language,
    binding: &mut DirectionBinding,
    capture: &mut Option<BindSlot>,
    pad: bool,
) -> bool {
    let mut changed = false;
    match binding {
        DirectionBinding::Button(bind) => {
            let slots = if pad {
                [
                    BindSlot::PadUp,
                    BindSlot::PadDown,
                    BindSlot::PadLeft,
                    BindSlot::PadRight,
                ]
            } else {
                [
                    BindSlot::Up,
                    BindSlot::Down,
                    BindSlot::Left,
                    BindSlot::Right,
                ]
            };
            for (label, slot, binding) in [
                (i18n::t(language, "editor.up"), slots[0], &bind.up),
                (i18n::t(language, "editor.down"), slots[1], &bind.down),
                (i18n::t(language, "editor.left"), slots[2], &bind.left),
                (i18n::t(language, "editor.right"), slots[3], &bind.right),
            ] {
                changed |= binding_row(ui, language, label, binding, slot, capture);
            }
        }
        DirectionBinding::JoyStick(bind) => {
            ui.horizontal(|ui| {
                ui.label(i18n::t(language, "editor.axis"));
                changed |= ui
                    .add(TextEdit::singleline(&mut bind.x).desired_width(100.0 * ui_scale(ui)))
                    .changed();
                changed |= ui
                    .add(TextEdit::singleline(&mut bind.y).desired_width(100.0 * ui_scale(ui)))
                    .changed();
            });
        }
    }
    changed
}

fn release_mode(ui: &mut Ui, language: Language, mode: &mut MouseCastReleaseMode) -> bool {
    let mut changed = false;
    ui.horizontal(|ui| {
        ui.label(i18n::t(language, "editor.release_mode"));
        egui::ComboBox::from_id_salt("bdroid.keymap.release.mouse")
            .selected_text(match mode {
                MouseCastReleaseMode::OnPress => i18n::t(language, "editor.on_press"),
                MouseCastReleaseMode::OnRelease => i18n::t(language, "editor.on_release"),
                MouseCastReleaseMode::OnSecondPress => i18n::t(language, "editor.on_second_press"),
            })
            .show_ui(ui, |ui| {
                for (value, text) in [
                    (MouseCastReleaseMode::OnPress, "editor.on_press"),
                    (MouseCastReleaseMode::OnRelease, "editor.on_release"),
                    (
                        MouseCastReleaseMode::OnSecondPress,
                        "editor.on_second_press",
                    ),
                ] {
                    changed |= ui
                        .selectable_value(mode, value, i18n::t(language, text))
                        .changed();
                }
            });
    });
    changed
}

fn pad_release_mode(ui: &mut Ui, language: Language, mode: &mut PadCastReleaseMode) -> bool {
    let mut changed = false;
    ui.horizontal(|ui| {
        ui.label(i18n::t(language, "editor.release_mode"));
        egui::ComboBox::from_id_salt("bdroid.keymap.release.pad")
            .selected_text(match mode {
                PadCastReleaseMode::OnRelease => i18n::t(language, "editor.on_release"),
                PadCastReleaseMode::OnSecondPress => i18n::t(language, "editor.on_second_press"),
            })
            .show_ui(ui, |ui| {
                for (value, text) in [
                    (PadCastReleaseMode::OnRelease, "editor.on_release"),
                    (PadCastReleaseMode::OnSecondPress, "editor.on_second_press"),
                ] {
                    changed |= ui
                        .selectable_value(mode, value, i18n::t(language, text))
                        .changed();
                }
            });
    });
    changed
}

fn touch_mode(
    ui: &mut Ui,
    language: Language,
    mapping: &mut bdroid_core::keymap::FpsMapping,
) -> bool {
    let mut changed = false;
    let mut dual = matches!(mapping.touch_mode, FpsTouchMode::Dual { .. });
    ui.horizontal(|ui| {
        ui.label(i18n::t(language, "editor.touch_mode"));
        if ui
            .selectable_label(!dual, i18n::t(language, "editor.single"))
            .clicked()
            && dual
        {
            mapping.touch_mode = FpsTouchMode::Single { interval: 0 };
            dual = false;
            changed = true;
        }
        if ui
            .selectable_label(dual, i18n::t(language, "editor.dual"))
            .clicked()
            && !dual
        {
            mapping.touch_mode = FpsTouchMode::Dual {
                another_pointer_id: mapping.pointer_id.saturating_add(1) % 10,
                strategy: bdroid_core::keymap::FpsDualStrategy::Overlap,
            };
            dual = true;
            changed = true;
        }
    });
    match &mut mapping.touch_mode {
        FpsTouchMode::Single { interval } => {
            changed |= number_u64(ui, i18n::t(language, "editor.interval"), interval);
        }
        FpsTouchMode::Dual {
            another_pointer_id,
            strategy,
        } => {
            ui.horizontal(|ui| {
                ui.label(i18n::t(language, "editor.pointer_id"));
                changed |= ui
                    .add(DragValue::new(another_pointer_id).range(0..=15))
                    .changed();
            });
            ui.horizontal(|ui| {
                ui.label(i18n::t(language, "editor.mode"));
                egui::ComboBox::from_id_salt("bdroid.keymap.fps.strategy")
                    .selected_text(match strategy {
                        bdroid_core::keymap::FpsDualStrategy::Delay { .. } => "Delay",
                        bdroid_core::keymap::FpsDualStrategy::Overlap => "Overlap",
                    })
                    .show_ui(ui, |ui| {
                        if ui
                            .selectable_label(
                                matches!(strategy, bdroid_core::keymap::FpsDualStrategy::Overlap),
                                "Overlap",
                            )
                            .clicked()
                        {
                            *strategy = bdroid_core::keymap::FpsDualStrategy::Overlap;
                            changed = true;
                        }
                        if ui
                            .selectable_label(
                                matches!(
                                    strategy,
                                    bdroid_core::keymap::FpsDualStrategy::Delay { .. }
                                ),
                                "Delay",
                            )
                            .clicked()
                        {
                            *strategy =
                                bdroid_core::keymap::FpsDualStrategy::Delay { interval: 50 };
                            changed = true;
                        }
                    });
            });
            if let bdroid_core::keymap::FpsDualStrategy::Delay { interval } = strategy {
                changed |= number_u64(ui, i18n::t(language, "editor.interval"), interval);
            }
        }
    }
    changed
}

fn pointer_mode(ui: &mut Ui, language: Language, pointer: &mut FpsPointer) -> bool {
    let mut changed = false;
    ui.horizontal(|ui| {
        ui.label(i18n::t(language, "editor.pointer_mode"));
        for (value, text) in [
            (FpsPointer::Touch, "editor.touch"),
            (FpsPointer::Mouse, "editor.mouse"),
        ] {
            changed |= ui
                .selectable_value(pointer, value, i18n::t(language, text))
                .changed();
        }
    });
    changed
}

fn interaction(
    ui: &mut Ui,
    language: Language,
    mapping: &mut bdroid_core::keymap::FpsMapping,
) -> bool {
    let mut changed = false;
    let mut mode = match &mapping.interaction {
        None => 0,
        Some(interaction) if interaction.close_position.is_none() => 1,
        Some(_) => 2,
    };
    ui.horizontal(|ui| {
        ui.label(i18n::t(language, "editor.interaction"));
        for (value, text) in [
            (0, "editor.none"),
            (1, "editor.open_only"),
            (2, "editor.open_close"),
        ] {
            if ui
                .selectable_label(mode == value, i18n::t(language, text))
                .clicked()
                && mode != value
            {
                mode = value;
                changed = true;
            }
        }
    });
    if changed {
        mapping.interaction = match mode {
            0 => None,
            1 => Some(FpsInteraction {
                pointer_id: mapping.pointer_id.saturating_add(1) % 10,
                open_position: mapping.position,
                close_position: None,
                extra: serde_json::Map::new(),
            }),
            _ => Some(FpsInteraction {
                pointer_id: mapping.pointer_id.saturating_add(1) % 10,
                open_position: mapping.position,
                close_position: Some(mapping.position),
                extra: serde_json::Map::new(),
            }),
        };
    }
    if let Some(interaction) = &mut mapping.interaction {
        ui.horizontal(|ui| {
            ui.label(i18n::t(language, "editor.pointer_id"));
            changed |= ui
                .add(DragValue::new(&mut interaction.pointer_id).range(0..=15))
                .changed();
        });
        changed |= position(
            ui,
            language,
            i18n::t(language, "editor.open_only"),
            &mut interaction.open_position,
        );
        if let Some(close) = &mut interaction.close_position {
            changed |= position(ui, language, i18n::t(language, "editor.close"), close);
        }
    }
    changed
}

fn items(ui: &mut Ui, language: Language, items: &mut Vec<MultipleTapItem>) -> bool {
    let mut changed = false;
    ui.label(i18n::t(language, "editor.items"));
    let mut remove = None;
    for (index, item) in items.iter_mut().enumerate() {
        ui.group(|ui| {
            ui.label(format!("#{}", index + 1));
            changed |= position(
                ui,
                language,
                i18n::t(language, "editor.position"),
                &mut item.position,
            );
            changed |= number_u64(ui, i18n::t(language, "editor.duration"), &mut item.duration);
            changed |= number_u64(ui, i18n::t(language, "editor.interval"), &mut item.wait);
            if ui.button(i18n::t(language, "editor.remove")).clicked() {
                remove = Some(index);
            }
        });
    }
    if let Some(index) = remove {
        items.remove(index);
        changed = true;
    }
    if ui.button(i18n::t(language, "editor.add_item")).clicked() {
        let position = items
            .last()
            .map_or(Position { x: 0, y: 0 }, |item| item.position);
        items.push(MultipleTapItem {
            position,
            duration: 0,
            wait: 0,
            extra: serde_json::Map::new(),
        });
        changed = true;
    }
    changed
}

fn positions(ui: &mut Ui, language: Language, positions: &mut Vec<Position>) -> bool {
    let mut changed = false;
    ui.label(i18n::t(language, "editor.points"));
    let mut remove = None;
    let removable = positions.len() > 1;
    for (index, point) in positions.iter_mut().enumerate() {
        ui.horizontal(|ui| {
            ui.label(format!("#{}", index + 1));
            changed |= ui.add(DragValue::new(&mut point.x)).changed();
            changed |= ui.add(DragValue::new(&mut point.y)).changed();
            if removable && ui.button(i18n::t(language, "editor.remove")).clicked() {
                remove = Some(index);
            }
        });
    }
    if let Some(index) = remove {
        positions.remove(index);
        changed = true;
    }
    if ui.button(i18n::t(language, "editor.add_point")).clicked() {
        let position = positions.last().copied().unwrap_or(Position { x: 0, y: 0 });
        positions.push(position);
        changed = true;
    }
    changed
}

fn duration(ui: &mut Ui, language: Language, value: &mut u64) -> bool {
    number_u64(ui, i18n::t(language, "editor.duration"), value)
}

fn number_u64(ui: &mut Ui, label: &str, value: &mut u64) -> bool {
    let mut changed = false;
    ui.horizontal(|ui| {
        ui.label(label);
        changed = ui.add(DragValue::new(value).range(0..=600_000)).changed();
    });
    changed
}

fn number_u32(ui: &mut Ui, label: &str, value: &mut u32) -> bool {
    let mut changed = false;
    ui.horizontal(|ui| {
        ui.label(label);
        changed = ui.add(DragValue::new(value).range(0..=600_000)).changed();
    });
    changed
}

fn float(
    ui: &mut Ui,
    label: &str,
    value: &mut f32,
    speed: f32,
    range: std::ops::RangeInclusive<f32>,
) -> bool {
    let mut changed = false;
    ui.horizontal(|ui| {
        ui.label(label);
        changed = ui
            .add(DragValue::new(value).speed(speed).range(range))
            .changed();
    });
    changed
}

fn offset(ui: &mut Ui, language: Language, x: &mut f32, y: &mut f32) -> bool {
    let mut changed = false;
    ui.horizontal(|ui| {
        ui.label(i18n::t(language, "editor.max_offset"));
        changed |= ui.add(DragValue::new(x).speed(1.0)).changed();
        changed |= ui.add(DragValue::new(y).speed(1.0)).changed();
    });
    changed
}

fn sensitivity(ui: &mut Ui, language: Language, x: &mut f32, y: &mut f32) -> bool {
    let mut changed = false;
    ui.horizontal(|ui| {
        ui.label(i18n::t(language, "editor.sensitivity"));
        changed |= ui
            .add(DragValue::new(x).speed(0.01).range(0.0..=100.0))
            .changed();
        changed |= ui
            .add(DragValue::new(y).speed(0.01).range(0.0..=100.0))
            .changed();
    });
    changed
}

fn position(ui: &mut Ui, _language: Language, label: &str, position: &mut Position) -> bool {
    let mut changed = false;
    ui.horizontal(|ui| {
        ui.label(label);
        changed |= ui.add(DragValue::new(&mut position.x)).changed();
        changed |= ui.add(DragValue::new(&mut position.y)).changed();
    });
    changed
}

fn text(ui: &mut Ui, label: &str, value: &mut String) -> bool {
    let mut changed = false;
    ui.horizontal(|ui| {
        ui.label(label);
        changed = ui
            .add(TextEdit::singleline(value).desired_width(170.0 * ui_scale(ui)))
            .changed();
    });
    changed
}

/// Text edits are sized in points; the editor style scales the fonts, so the
/// fixed widths have to follow the same factor.
fn ui_scale(ui: &Ui) -> f32 {
    let base = egui::Style::default()
        .text_styles
        .get(&egui::TextStyle::Body)
        .map_or(1.0, |font| font.size);
    ui.style()
        .text_styles
        .get(&egui::TextStyle::Body)
        .map_or(1.0, |font| font.size / base)
}

fn preserved(ui: &mut Ui, language: Language, hooks: Option<&serde_json::Value>) -> bool {
    if let Some(hooks) = hooks {
        ui.collapsing(i18n::t(language, "editor.preserved"), |ui| {
            ui.add(
                egui::Label::new(
                    RichText::new(serde_json::to_string_pretty(hooks).unwrap_or_default())
                        .monospace()
                        .small(),
                )
                .wrap(),
            );
        });
    }
    false
}
