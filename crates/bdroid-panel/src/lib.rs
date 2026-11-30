// SPDX-License-Identifier: GPL-3.0-or-later
//! The in-window sidebar strip. It only draws icons and reports the user's
//! intent; the shell owns the compositor, input routing and every action.
//! Buttons that no longer fit the strip height collapse into an ellipsis;
//! the hidden ones are drawn by `show_popup` in a shell-owned mini-bar.

#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used, clippy::panic))]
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

mod i18n;
mod icons;
pub mod keymap;
pub mod theme;

use bdroid_core::Language;
use egui::{Area, Context, Frame, Id, Order, Pos2, Rect, Sense, Ui, Vec2};

pub use i18n::t;
pub use theme::WIDTH;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Keymap,
    Back,
    Home,
    Recents,
    /// The ellipsis was clicked: the shell shows or hides the mini-bar.
    Overflow,
}

/// Navigation buttons in strip order; the keymap button stays at the top.
const NAV: [Action; 3] = [Action::Back, Action::Home, Action::Recents];

impl Action {
    fn icon(self) -> icons::Icon {
        match self {
            Action::Keymap => icons::Icon::Keymap,
            Action::Back => icons::Icon::Back,
            Action::Home => icons::Icon::Home,
            Action::Recents => icons::Icon::Recents,
            Action::Overflow => icons::Icon::Overflow,
        }
    }

    fn label(self, language: Language) -> &'static str {
        i18n::t(
            language,
            match self {
                Action::Keymap => "keymap",
                Action::Back => "back",
                Action::Home => "home",
                Action::Recents => "recents",
                Action::Overflow => "overflow",
            },
        )
    }
}

pub const MARGIN: f32 = 8.0;
pub const BUTTON: f32 = 40.0;
pub const GAP: f32 = 4.0;

/// Split the navigation buttons for a strip of the given height. When they do
/// not all fit, the ellipsis takes one slot and the rest go to the mini-bar.
pub fn split(height: f32) -> (&'static [Action], &'static [Action]) {
    let block = |n: usize| MARGIN + n as f32 * BUTTON + n.saturating_sub(1) as f32 * GAP + MARGIN;
    let top = MARGIN + BUTTON; // the keymap button never collapses
    let mut n = NAV.len();
    while n > 0 {
        let ellipsis = if n < NAV.len() { GAP + BUTTON } else { 0.0 };
        if top + block(n) + ellipsis + MARGIN <= height {
            break;
        }
        n -= 1;
    }
    NAV.split_at(n)
}

/// The mini-bar height that fits `hidden` buttons.
pub fn popup_height(hidden: usize) -> f32 {
    if hidden == 0 {
        0.0
    } else {
        MARGIN * 2.0 + hidden as f32 * BUTTON + (hidden - 1) as f32 * GAP
    }
}

/// The strip has no state, but the shell keeps the language across frames.
#[derive(Debug, Default)]
pub struct Panel {
    /// Resolved UI language; the shell updates it when `config.toml` changes.
    pub language: Language,
}

impl Panel {
    /// Draw the sidebar. The caller decides when it is visible and owns the
    /// `EguiState`; this function only fills the strip area.
    pub fn show(&mut self, ctx: &Context) -> Option<Action> {
        apply_visuals(ctx);
        let language = self.language;
        let screen = ctx.screen_rect();
        if screen.width() < 1.0 || screen.height() < 1.0 {
            return None;
        }
        let (visible, hidden) = split(screen.height());
        let mut action = None;
        Self::show_area(ctx, screen, |ui| {
            ui.add_space(MARGIN);
            action = button(ui, Action::Keymap, language);
            // Navigation sits at the end of the strip like in BlueStacks, not
            // next to the keymap button; the ellipsis joins that bottom block.
            let nav = block_height(visible.len(), hidden.len());
            ui.add_space((screen.height() - MARGIN - BUTTON - nav).max(0.0));
            let ellipsis = hidden.first().map(|_| &Action::Overflow);
            for (index, item) in visible.iter().chain(ellipsis).enumerate() {
                if index > 0 {
                    ui.add_space(GAP);
                }
                let clicked = button(ui, *item, language);
                if action.is_none() {
                    action = clicked;
                }
            }
        });
        action
    }

    /// Draw the mini-bar with the hidden buttons, top to bottom in strip order.
    pub fn show_popup(ctx: &Context, hidden: &[Action], language: Language) -> Option<Action> {
        if hidden.is_empty() {
            return None;
        }
        apply_visuals(ctx);
        let screen = ctx.screen_rect();
        let mut action = None;
        Self::show_area(ctx, screen, |ui| {
            ui.add_space(MARGIN);
            for (index, item) in hidden.iter().enumerate() {
                if index > 0 {
                    ui.add_space(GAP);
                }
                let clicked = button(ui, *item, language);
                if action.is_none() {
                    action = clicked;
                }
            }
        });
        action
    }

    fn show_area(ctx: &Context, screen: Rect, mut draw: impl FnMut(&mut Ui)) {
        Area::new(Id::new("bdroid.panel"))
            .fixed_pos(Pos2::ZERO)
            .order(Order::Foreground)
            .show(ctx, |ui| {
                // Fill the whole texture: a frame margin here shows up as a light
                // edge above and below the strip.
                Frame::new().fill(theme::BACKGROUND).show(ui, |ui| {
                    ui.set_min_size(screen.size());
                    ui.vertical_centered(|ui| {
                        // The gaps are explicit; egui's default item spacing
                        // would add 8 px to every one of them and push the
                        // navigation block past the bottom edge.
                        ui.spacing_mut().item_spacing = Vec2::ZERO;
                        draw(ui);
                    });
                });
            });
    }
}

/// The bottom block: visible buttons, the gap, the ellipsis, plus one margin.
fn block_height(visible: usize, hidden: usize) -> f32 {
    let ellipsis = if hidden > 0 { GAP + BUTTON } else { 0.0 };
    MARGIN + visible as f32 * BUTTON + visible.saturating_sub(1) as f32 * GAP + ellipsis + MARGIN
}

fn button(ui: &mut Ui, action: Action, language: Language) -> Option<Action> {
    let (rect, response) =
        ui.allocate_exact_size(Vec2::new(WIDTH - 2.0 * MARGIN, BUTTON), Sense::click());
    let response = response.on_hover_text(action.label(language));
    if response.hovered() || response.is_pointer_button_down_on() {
        let fill = if response.is_pointer_button_down_on() {
            theme::ACCENT.gamma_multiply(0.28)
        } else {
            theme::CARD
        };
        ui.painter().rect_filled(rect, 6.0, fill);
    }
    icons::paint(ui.painter(), rect, action.icon());
    response.clicked().then_some(action)
}

fn visuals() -> egui::Visuals {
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
    visuals
}

fn apply_visuals(ctx: &Context) {
    ctx.set_visuals(visuals());
}

/// The editor is laid out in host pixels, so a HiDPI or resized window needs
/// its text and controls scaled explicitly. Build the style from scratch each
/// frame: scaling the current style again would compound.
pub(crate) fn apply_editor_style(ctx: &Context, scale: f32) {
    let scale = scale.max(0.5);
    let mut style = egui::Style::default();
    for font in style.text_styles.values_mut() {
        font.size *= scale;
    }
    style.spacing.item_spacing *= scale;
    style.spacing.button_padding *= scale;
    style.spacing.interact_size *= scale;
    style.spacing.slider_width *= scale;
    style.spacing.slider_rail_height *= scale;
    style.spacing.combo_width *= scale;
    style.spacing.combo_height *= scale;
    style.spacing.text_edit_width *= scale;
    style.spacing.icon_width *= scale;
    style.spacing.icon_width_inner *= scale;
    style.spacing.icon_spacing *= scale;
    style.spacing.indent *= scale;
    style.spacing.menu_width *= scale;
    style.spacing.default_area_size *= scale;
    style.visuals = visuals();
    ctx.set_style(style);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Press and release a strip button at `at`, returning whatever the strip
    /// reports. egui matches clicks against earlier frames' hit maps, so the
    /// pointer must hover for two rendered frames before the press lands.
    fn strip_click(height: f32, at: Pos2) -> Option<Action> {
        let ctx = Context::default();
        let mut panel = Panel::default();
        let mut result = None;
        for pressed in [None, None, Some(true), Some(false)] {
            let mut input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(WIDTH, height))),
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
                    result = Some(clicked);
                }
            });
        }
        result
    }

    fn popup_click(height: f32, at: Pos2, hidden: &[Action]) -> Option<Action> {
        let ctx = Context::default();
        let mut result = None;
        for pressed in [None, None, Some(true), Some(false)] {
            let mut input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(WIDTH, height))),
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
                if let Some(clicked) = Panel::show_popup(ctx, hidden, Language::En) {
                    result = Some(clicked);
                }
            });
        }
        result
    }

    #[test]
    fn the_keymap_is_at_the_top_and_navigation_at_the_bottom() {
        let center = WIDTH / 2.0;
        let bottom = 720.0 - MARGIN - BUTTON / 2.0;
        assert_eq!(
            strip_click(720.0, Pos2::new(center, MARGIN + BUTTON / 2.0)),
            Some(Action::Keymap)
        );
        assert_eq!(
            strip_click(720.0, Pos2::new(center, bottom)),
            Some(Action::Recents)
        );
        assert_eq!(
            strip_click(720.0, Pos2::new(center, bottom - BUTTON - GAP)),
            Some(Action::Home)
        );
        assert_eq!(
            strip_click(720.0, Pos2::new(center, bottom - 2.0 * (BUTTON + GAP))),
            Some(Action::Back)
        );
    }

    #[test]
    fn a_short_strip_collapses_navigation_into_the_ellipsis() {
        // The top button plus back plus the ellipsis fit; home and recents do not.
        let (visible, hidden) = split(190.0);
        assert_eq!(visible, &NAV[..1]);
        assert_eq!(hidden, &NAV[1..]);
        let (visible, hidden) = split(720.0);
        assert_eq!(visible, &NAV);
        assert!(hidden.is_empty());
    }

    #[test]
    fn the_ellipsis_is_the_bottommost_button_when_navigation_collapses() {
        // Bottom block: ellipsis at the very bottom, back above it.
        let center = WIDTH / 2.0;
        let bottom = 190.0 - MARGIN - BUTTON / 2.0;
        assert_eq!(
            strip_click(190.0, Pos2::new(center, bottom)),
            Some(Action::Overflow)
        );
        assert_eq!(
            strip_click(190.0, Pos2::new(center, bottom - BUTTON - GAP)),
            Some(Action::Back)
        );
    }

    #[test]
    fn the_popup_reports_its_hidden_buttons() {
        let h = popup_height(2);
        assert_eq!(h, MARGIN * 2.0 + 2.0 * BUTTON + GAP);
        let center = WIDTH / 2.0;
        let hidden = [Action::Home, Action::Recents];
        assert_eq!(
            popup_click(h, Pos2::new(center, h - MARGIN - BUTTON / 2.0), &hidden),
            Some(Action::Recents)
        );
        assert_eq!(
            popup_click(h, Pos2::new(center, MARGIN + BUTTON / 2.0), &hidden),
            Some(Action::Home)
        );
    }

    #[test]
    fn renders_a_full_strip_without_actions() {
        let ctx = Context::default();
        let mut panel = Panel::default();
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(WIDTH, 720.0))),
            ..Default::default()
        };
        let output = ctx.run(input, |ctx| {
            assert!(panel.show(ctx).is_none());
        });
        assert!(!output.shapes.is_empty());
    }

    #[test]
    fn the_editor_style_scales_once() {
        let ctx = Context::default();
        let base = egui::Style::default().text_styles[&egui::TextStyle::Body].size;
        apply_editor_style(&ctx, 2.0);
        let first = ctx.style().text_styles[&egui::TextStyle::Body].size;
        apply_editor_style(&ctx, 2.0);
        let second = ctx.style().text_styles[&egui::TextStyle::Body].size;
        assert!((first - base * 2.0).abs() < 0.01);
        assert!((second - first).abs() < 0.01);
    }
}
