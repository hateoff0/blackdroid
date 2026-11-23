// SPDX-License-Identifier: GPL-3.0-or-later
//! The in-window sidebar. It only draws a snapshot and reports the user's intent;
//! the shell owns the compositor, input routing and every action.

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
    Align, Area, Button, Context, Frame, Grid, Id, Layout, Margin, Order, Pos2, RichText, Ui, Vec2,
};

pub use theme::WIDTH;

/// Values the shell refreshes when something changes, not on every frame.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Snapshot {
    pub instance: String,
    pub window: String,
    pub display: String,
    pub keymap: String,
    pub pointer: String,
    pub fps: Option<u32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Close,
}

#[derive(Debug, Default)]
pub struct Panel {
    snapshot: Snapshot,
}

impl Panel {
    pub fn set_snapshot(&mut self, snapshot: Snapshot) {
        self.snapshot = snapshot;
    }

    /// Draw the sidebar. The caller decides when it is visible and owns the
    /// `EguiState`; this function only fills the panel area.
    pub fn show(&mut self, ctx: &Context) -> Option<Action> {
        apply_visuals(ctx);
        let height = ctx.screen_rect().height();
        let mut action = None;
        let margin = 16.0;

        Area::new(Id::new("bdroid.panel"))
            .fixed_pos(Pos2::ZERO)
            .order(Order::Foreground)
            .show(ctx, |ui| {
                Frame::new()
                    .fill(theme::BACKGROUND)
                    .stroke(theme::stroke())
                    .inner_margin(Margin::same(16))
                    .show(ui, |ui| {
                        ui.set_width(WIDTH - 2.0 * margin);
                        ui.set_min_height((height - 2.0 * margin).max(0.0));
                        header(ui, &self.snapshot, &mut action);
                        ui.add_space(18.0);
                        status(ui, &self.snapshot);
                        ui.add_space(18.0);

                        section(
                            ui,
                            "SESSION",
                            &[
                                ("Instance", &self.snapshot.instance),
                                ("Window", &self.snapshot.window),
                                ("Display", &self.snapshot.display),
                            ],
                        );
                        ui.add_space(18.0);
                        let fps = self
                            .snapshot
                            .fps
                            .map_or_else(|| "—".to_owned(), |fps| fps.to_string());
                        section(
                            ui,
                            "INPUT",
                            &[
                                ("Keymap", &self.snapshot.keymap),
                                ("Pointer", &self.snapshot.pointer),
                                ("FPS", &fps),
                            ],
                        );

                        ui.with_layout(Layout::bottom_up(Align::LEFT), |ui| {
                            ui.add_space(4.0);
                            ui.label(
                                RichText::new("F10  Toggle panel")
                                    .size(11.0)
                                    .color(theme::MUTED),
                            );
                        });
                    });
            });

        action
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

fn header(ui: &mut Ui, snapshot: &Snapshot, action: &mut Option<Action>) {
    ui.horizontal(|ui| {
        ui.vertical(|ui| {
            ui.label(RichText::new("BLACKDROID").size(10.0).color(theme::MUTED));
            let name = if snapshot.instance.is_empty() {
                "instance"
            } else {
                &snapshot.instance
            };
            ui.label(RichText::new(name).size(18.0).strong());
        });
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let close = Button::new(RichText::new("×").size(20.0).color(theme::MUTED))
                .frame(false)
                .min_size(Vec2::splat(28.0));
            if ui.add(close).on_hover_text("Close panel").clicked() {
                *action = Some(Action::Close);
            }
        });
    });
}

fn status(ui: &mut Ui, snapshot: &Snapshot) {
    ui.horizontal(|ui| {
        let (rect, _) = ui.allocate_exact_size(Vec2::splat(10.0), egui::Sense::hover());
        ui.painter().circle_filled(rect.center(), 3.5, theme::OK);
        let text = if snapshot.window.is_empty() {
            "unknown"
        } else {
            &snapshot.window
        };
        ui.label(RichText::new(text).size(13.0).color(theme::FOREGROUND));
    });
}

fn section(ui: &mut Ui, title: &str, rows: &[(&str, &str)]) {
    ui.label(RichText::new(title).size(10.0).color(theme::MUTED));
    ui.add_space(8.0);
    Grid::new(("bdroid.panel.rows", title))
        .num_columns(2)
        .spacing([12.0, 7.0])
        .show(ui, |ui| {
            for (label, value) in rows {
                ui.label(RichText::new(*label).size(12.0).color(theme::MUTED));
                ui.label(RichText::new(*value).size(12.0).color(theme::FOREGROUND));
                ui.end_row();
            }
        });
    ui.add_space(2.0);
    ui.separator();
}

#[cfg(test)]
mod tests {
    use super::*;

    fn snapshot() -> Snapshot {
        Snapshot {
            instance: "demo".into(),
            window: "open".into(),
            display: "1280×720 · 240 Hz".into(),
            keymap: "game.json".into(),
            pointer: "mouse".into(),
            fps: Some(240),
        }
    }

    #[test]
    fn renders_a_snapshot_without_actions() {
        let ctx = Context::default();
        let mut panel = Panel::default();
        panel.set_snapshot(snapshot());
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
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
