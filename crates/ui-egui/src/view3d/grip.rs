//! The grips that start the 3D view's tool strip and its display bar: three dark lines

use craft_ui::runtime::env::Env;
use craft_ui::style::StyleCx;
use egui::{Rect, Sense, Ui, Vec2, vec2};

use crate::data_colors::{ViewportInk, color32};

/// What a grip takes of its bar's length: its three lines and the room after them
pub(super) const LENGTH: f32 = 10.0;

/// The grip over the strip's buttons, `across` wide
pub(super) fn over(ui: &mut Ui, across: f32) {
    lines(ui, vec2(across, LENGTH), vec2(0.0, 2.0), vec2(across, 1.0));
}

/// The grip before the bar's controls, `across` high
pub(super) fn before(ui: &mut Ui, across: f32) {
    lines(ui, vec2(LENGTH, across), vec2(2.0, 0.0), vec2(1.0, across));
}

fn lines(ui: &mut Ui, size: Vec2, step: Vec2, line: Vec2) {
    let ink = color32(StyleCx::of_env(ui.ctx(), &Env::of(ui)).token_group::<ViewportInk>().grip);
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    for at in 0..3 {
        ui.painter().rect_filled(Rect::from_min_size(rect.min + step * at as f32, line), 0.0, ink);
    }
}
