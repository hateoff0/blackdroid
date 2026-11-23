// SPDX-License-Identifier: GPL-3.0-or-later
//! Tokens shared with the launcher's dark theme (`apps/desktop/src/index.css`).

use egui::{Color32, Stroke};

pub const WIDTH: f32 = 320.0;

pub const BACKGROUND: Color32 = Color32::from_rgb(24, 24, 27);
pub const CARD: Color32 = Color32::from_rgb(39, 39, 42);
pub const FOREGROUND: Color32 = Color32::from_rgb(250, 250, 250);
pub const MUTED: Color32 = Color32::from_rgb(161, 161, 170);
pub const BORDER: Color32 = Color32::from_rgba_premultiplied(255, 255, 255, 26);
pub const ACCENT: Color32 = Color32::from_rgb(59, 130, 246);
pub const OK: Color32 = Color32::from_rgb(16, 185, 129);

pub fn stroke() -> Stroke {
    Stroke::new(1.0_f32, BORDER)
}
