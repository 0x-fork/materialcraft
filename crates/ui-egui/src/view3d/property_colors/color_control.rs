use super::{Channels, ColorModes, channels, eyedropper, gray_channel, mode_checkboxes};
use crate::{MaterialCraftApp, i18n::tr};
use craft_behavior::value::{EditEvent, EditEvents, Mixed};
use craft_color_ui::ui::{ColorRamp, RampKind, RampPick};
use craft_theme::Srgba;
use craft_ui::choice::Swatch;
use craft_ui::contract::{Bind, Gap, Props as _, Show as _, ShowContainer as _, Sizing};
use craft_ui::layout_components::{Row, Stack};
use craft_ui::runtime::env::Env;
use egui::Ui;
use materialcraft_engine::image::{linear_to_srgb, srgb_to_linear};

pub(super) struct ColorControl {
    pub(super) id: egui::Id,
    pub(super) color: Srgba,
    pub(super) graph_channels: bool,
    pub(super) channels: Channels,
    pub(super) events: EditEvents<Srgba>,
}

impl ColorControl {
    pub(super) fn new(id: egui::Id, color: Srgba, channels: Channels, graph_channels: bool) -> Self {
        Self { id, color, channels, graph_channels, events: EditEvents::new() }
    }

    /// Graph values keep their stored RGB numbers in every mode. sRGB encodes their preview only.
    pub(super) fn preview(&self, color: Srgba, modes: &ColorModes) -> Srgba {
        if self.graph_channels && modes.srgb { Srgba::from_rgb_array(color.to_rgb_array().map(linear_to_srgb)).with_alpha(color.a) } else { color }
    }

    pub(super) fn sampled(&self, color: Srgba, modes: &ColorModes) -> Srgba {
        if self.graph_channels && modes.srgb { Srgba::from_rgb_array(color.to_rgb_array().map(srgb_to_linear)).with_alpha(color.a) } else { color }
    }

    pub(super) fn set(&mut self, color: Srgba) {
        let color = match self.channels {
            Channels::Rgb => color.with_alpha(self.color.a),
            _ => color,
        };
        self.events.push(EditEvent::set(Mixed::Same(self.color), color, tr("Color").into(), None));
    }

    /// Returns whether the swatch opened the full editor.
    pub(super) fn row(&mut self, app: &mut MaterialCraftApp, ui: &mut Ui, label: &str, modes: &mut ColorModes) -> bool {
        let mut open = false;
        let color = self.color;
        modes.remember(color);
        Stack::new().fill_width().show(ui, |ui, _| {
            Row::new().fill_width().gap(Gap::Tight).show(ui, |ui, _| {
                eyedropper(app, ui, self.id);
                open = Swatch::new(label.to_owned(), self.preview(color, modes)).show(ui).clicked;
                let (name, kind) = if self.channels == Channels::Gray { ("Grayscale ramp", RampKind::Between) } else { ("Color spectrum", RampKind::Spectrum) };
                let ramp = ColorRamp::new(tr(name), kind, Bind::given(RampPick::new(color, false))).sizing(Sizing::FillWidth).boxes(false).square_boxes(true);
                let picked = ramp.show(ui);
                if self.channels == Channels::Gray {
                    let rect = picked.edit.response.rect;
                    let x = egui::lerp(rect.x_range(), color.r.clamp(0.0, 1.0));
                    let env = Env::of(ui);
                    let edge = craft_ui::style::rgba_color(env.tokens.color.text.normal);
                    let fill = craft_ui::style::rgba_color(env.tokens.color.surface.control);
                    let h = (rect.height() * 0.25).max(env.tokens.stroke.thin);
                    let tip = egui::pos2(x, rect.bottom() - h);
                    ui.painter().add(egui::Shape::convex_polygon(
                        vec![tip, egui::pos2(x - h, rect.bottom()), egui::pos2(x + h, rect.bottom())],
                        fill,
                        egui::Stroke::new(env.tokens.stroke.thin, edge),
                    ));
                }
                self.events.extend(picked.edit.events.map(|pick| pick.color.with_alpha(color.a)));
            });
            Row::new().fill_width().gap(Gap::Tight).show(ui, |ui, _| {
                if self.channels == Channels::Gray {
                    mode_checkboxes(ui, modes, false);
                    gray_channel(self, ui, modes);
                    return;
                }

                mode_checkboxes(ui, modes, true);
                let hsv = modes.hsv;
                Stack::new().fill_width().gap(Gap::None).show(ui, |ui, _| channels(self, ui, modes, hsv, self.channels != Channels::Rgb));
            });
        });
        open
    }
}
