// SPDX-License-Identifier: GPL-3.0-or-later
//! The in-window sidebar strip. It only draws icons and reports the user's
//! intent; the shell owns the compositor, input routing and every action.

#![cfg_attr(
    not(test),
    deny(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::todo,
        clippy::dbg_macro
    )
)]

pub mod theme;

use egui::{
    Area, Context, Frame, Id, Order, Pos2, Rect, Sense, Shape, Stroke, StrokeKind, Ui, Vec2,
};

pub use theme::WIDTH;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Keymap,
    Back,
    Home,
    Recents,
}

#[derive(Debug, Clone, Copy)]
enum Icon {
    Keymap,
    Back,
    Home,
    Recents,
}

const MARGIN: f32 = 8.0;
const BUTTON: f32 = 40.0;
const GAP: f32 = 4.0;

/// The strip has no state, but the shell keeps one value across frames.
#[derive(Debug, Default)]
pub struct Panel;

impl Panel {
    /// Draw the sidebar. The caller decides when it is visible and owns the
    /// `EguiState`; this function only fills the strip area.
    pub fn show(&mut self, ctx: &Context) -> Option<Action> {
        apply_visuals(ctx);
        let screen = ctx.screen_rect();
        if screen.width() < 1.0 || screen.height() < 1.0 {
            return None;
        }
        let mut action = None;
        Area::new(Id::new("bdroid.panel"))
            .fixed_pos(Pos2::ZERO)
            .order(Order::Foreground)
            .show(ctx, |ui| {
                // Fill the whole texture: a frame margin here shows up as a light
                // edge above and below the strip.
                Frame::new()
                    .fill(theme::BACKGROUND)
                    .show(ui, |ui| {
                        ui.set_min_size(screen.size());
                        ui.vertical_centered(|ui| {
                            // The gaps below are explicit; egui's default item
                            // spacing would add 8 px to every one of them and
                            // push the navigation block past the bottom edge.
                            ui.spacing_mut().item_spacing = Vec2::ZERO;
                            ui.add_space(MARGIN);
                            action = button(ui, Icon::Keymap, "Keymapping (soon)");
                            // Navigation sits at the end of the strip like in
                            // BlueStacks, not next to the keymap button.
                            let nav = 3.0 * BUTTON + 2.0 * GAP + MARGIN;
                            ui.add_space((screen.height() - MARGIN - BUTTON - nav).max(0.0));
                            for (index, (icon, label)) in [
                                (Icon::Back, "Back"),
                                (Icon::Home, "Home"),
                                (Icon::Recents, "Recent apps"),
                            ]
                            .into_iter()
                            .enumerate()
                            {
                                if index > 0 {
                                    ui.add_space(GAP);
                                }
                                let clicked = button(ui, icon, label);
                                if action.is_none() {
                                    action = clicked;
                                }
                            }
                        });
                    });
            });
        action
    }
}

fn button(ui: &mut Ui, icon: Icon, label: &str) -> Option<Action> {
    let (rect, response) =
        ui.allocate_exact_size(Vec2::new(WIDTH - 2.0 * MARGIN, BUTTON), Sense::click());
    let response = response.on_hover_text(label);
    if response.hovered() || response.is_pointer_button_down_on() {
        ui.painter().rect_filled(rect, 6.0, theme::CARD);
    }
    paint_icon(ui, rect, icon);
    if response.clicked() {
        Some(match icon {
            Icon::Keymap => Action::Keymap,
            Icon::Back => Action::Back,
            Icon::Home => Action::Home,
            Icon::Recents => Action::Recents,
        })
    } else {
        None
    }
}

fn paint_icon(ui: &Ui, rect: Rect, icon: Icon) {
    let painter = ui.painter();
    let center = rect.center();
    let stroke = Stroke::new(1.8_f32, theme::FOREGROUND);
    match icon {
        Icon::Keymap => {
            let body = Rect::from_center_size(center, Vec2::new(22.0, 16.0));
            painter.rect_stroke(body, 3.0, stroke, StrokeKind::Inside);
            for x in [-6.0, 0.0, 6.0] {
                painter.circle_filled(center + Vec2::new(x, -3.0), 1.3, theme::FOREGROUND);
            }
            painter.line_segment(
                [center + Vec2::new(-6.0, 4.0), center + Vec2::new(6.0, 4.0)],
                stroke,
            );
        }
        Icon::Back => {
            painter.line_segment(
                [
                    center + Vec2::new(-10.0, 0.0),
                    center + Vec2::new(9.0, 0.0),
                ],
                stroke,
            );
            painter.add(Shape::line(
                vec![
                    center + Vec2::new(-2.0, -7.0),
                    center + Vec2::new(-10.0, 0.0),
                    center + Vec2::new(-2.0, 7.0),
                ],
                stroke,
            ));
        }
        Icon::Home => {
            painter.add(Shape::line(
                vec![
                    center + Vec2::new(-10.0, -1.0),
                    center + Vec2::new(0.0, -10.0),
                    center + Vec2::new(10.0, -1.0),
                ],
                stroke,
            ));
            painter.rect_stroke(
                Rect::from_min_max(
                    center + Vec2::new(-7.0, 0.0),
                    center + Vec2::new(7.0, 9.0),
                ),
                0.0,
                stroke,
                StrokeKind::Inside,
            );
        }
        Icon::Recents => {
            painter.rect_stroke(
                Rect::from_min_size(center + Vec2::new(-10.0, -9.0), Vec2::new(13.0, 13.0)),
                2.0,
                stroke,
                StrokeKind::Inside,
            );
            let front =
                Rect::from_min_size(center + Vec2::new(-3.0, -3.0), Vec2::new(13.0, 13.0));
            painter.rect_filled(front, 2.0, theme::BACKGROUND);
            painter.rect_stroke(front, 2.0, stroke, StrokeKind::Inside);
        }
    }
}

fn apply_visuals(ctx: &Context) {
    let mut visuals = egui::Visuals::dark();
    visuals.override_text_color = Some(theme::FOREGROUND);
    visuals.panel_fill = theme::BACKGROUND;
    visuals.window_fill = theme::BACKGROUND;
    visuals.extreme_bg_color = theme::CARD;
    visuals.faint_bg_color = theme::CARD;
    visuals.widgets.noninteractive.bg_stroke = theme::stroke();
    visuals.widgets.inactive.bg_stroke = theme::stroke();
    visuals.widgets.hovered.bg_stroke = egui::Stroke::new(1.0_f32, theme::ACCENT);
    visuals.selection.bg_fill = theme::ACCENT.gamma_multiply(0.35);
    ctx.set_visuals(visuals);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Press and release at `at`, returning whatever the strip reports. egui
    /// matches clicks against earlier frames' hit maps, so the pointer must
    /// hover for two rendered frames before the press lands.
    fn click(ctx: &Context, panel: &mut Panel, at: Pos2) -> Option<Action> {
        let mut action = None;
        for pressed in [None, None, Some(true), Some(false)] {
            let mut input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(WIDTH, 720.0))),
                events: vec![egui::Event::PointerMoved(at)],
                ..Default::default()
            };
            if let Some(pressed) = pressed {
                input.events.push(egui::Event::PointerButton {
                    pos: at,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::default(),
                });
            }
            let _ = ctx.run(input, |ctx| {
                if let Some(clicked) = panel.show(ctx) {
                    action = Some(clicked);
                }
            });
        }
        action
    }

    #[test]
    fn the_keymap_is_at_the_top_and_navigation_at_the_bottom() {
        let ctx = Context::default();
        let mut panel = Panel;
        let center = WIDTH / 2.0;
        let bottom = 720.0 - MARGIN - BUTTON / 2.0;
        assert_eq!(click(&ctx, &mut panel, Pos2::new(center, MARGIN + BUTTON / 2.0)), Some(Action::Keymap));
        assert_eq!(click(&ctx, &mut panel, Pos2::new(center, bottom)), Some(Action::Recents));
        assert_eq!(click(&ctx, &mut panel, Pos2::new(center, bottom - BUTTON - GAP)), Some(Action::Home));
        assert_eq!(click(&ctx, &mut panel, Pos2::new(center, bottom - 2.0 * (BUTTON + GAP))), Some(Action::Back));
    }

    #[test]
    fn renders_a_full_strip_without_actions() {
        let ctx = Context::default();
        let mut panel = Panel;
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(
                Pos2::ZERO,
                Vec2::new(WIDTH, 720.0),
            )),
            ..Default::default()
        };
        let output = ctx.run(input, |ctx| {
            assert!(panel.show(ctx).is_none());
        });
        assert!(!output.shapes.is_empty());
    }
}
