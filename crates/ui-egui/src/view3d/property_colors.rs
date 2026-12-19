//! Shared property color controls, their floating editor, and the screen picker.
use craft_behavior::value::{EditEvent, EditEvents, Mixed};
use craft_behavior::{ColumnWidth, IconId, Proposal};
use craft_color_ui::ui::{
    AreaMode, ChannelRow, ChannelRule, ColorArea, ColorRamp, ColorStrip, RampKind, RampPick, ScreenColorPicker, ScreenPick, ScreenPickerWords,
};
use craft_theme::{ModelValues, Srgba, Variant};
use craft_ui::buttons::{ActiveLook, IconButton, ToggleButton};
use craft_ui::choice::{Swatch, SwatchFace};
use craft_ui::contract::{Bind, FieldLayout, Gap, Meta, Props as _, Show as _, ShowContainer as _, Sizing};
use craft_ui::dialog::Dialog;
use craft_ui::display::{Picture, PictureSize};
use craft_ui::form::Field;
use craft_ui::layout_components::{Grid, Row, Stack};
use craft_ui::list::{ThumbAspect, ThumbSize};
use craft_ui::runtime::commands::{ClipItem, ClipboardHandle};
use craft_ui::runtime::env::Env;
use craft_ui::text::TextField;
use egui::Ui;
use materialcraft_engine::image::{linear_to_srgb, srgb_to_linear};

use crate::{MaterialCraftApp, i18n::tr};

use super::{
    color_modes::{AreaEdit, ColorModes},
    color_target::ColorTarget,
};

const MAX_HUE_DEGREES: f32 = 359.0;

#[derive(Default)]
pub(super) struct PropertyColors {
    modes: [ColorModes; ColorTarget::ALL.len()],
    editor: Option<(u64, ColorTarget)>,
    pick: ScreenPick,
    material_editor: Option<egui::Id>,
}

pub(super) fn row(app: &mut MaterialCraftApp, ui: &mut Ui, target: ColorTarget) {
    let (enabled, color) = target.read(app);
    let mut modes = app.view3d.property_colors.modes[target as usize];
    let label = tr(if target == ColorTarget::CameraBackground { "Background Color" } else { "Color" });
    let mut control = Control::new(egui::Id::unique((app.session.document_id, target)), color, Channels::Swatch, false);
    Field::new(label).layout(FieldLayout::Above).id_salt(target.key()).enabled(enabled).show(ui, |ui, _| {
        if control.row(app, ui, label, &mut modes) {
            app.view3d.property_colors.editor = Some((app.session.document_id, target));
            app.view3d.property_colors.material_editor = None;
        }
    });
    target.edits(app, control.events);
    app.view3d.property_colors.modes[target as usize] = modes;
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Channels {
    /// A physically RGB light keeps its swatch opacity as a separate view setting.
    Swatch,
    Rgba,
    Rgb,
    Gray,
}

struct Control {
    id: egui::Id,
    color: Srgba,
    graph_channels: bool,
    channels: Channels,
    events: EditEvents<Srgba>,
}

impl Control {
    fn new(id: egui::Id, color: Srgba, channels: Channels, graph_channels: bool) -> Self {
        Self { id, color, channels, graph_channels, events: EditEvents::new() }
    }

    /// Graph values keep their stored RGB numbers in every mode. sRGB encodes their preview only.
    fn preview(&self, color: Srgba, modes: &ColorModes) -> Srgba {
        if self.graph_channels && modes.srgb { Srgba::from_rgb_array(color.to_rgb_array().map(linear_to_srgb)).with_alpha(color.a) } else { color }
    }

    fn sampled(&self, color: Srgba, modes: &ColorModes) -> Srgba {
        if self.graph_channels && modes.srgb { Srgba::from_rgb_array(color.to_rgb_array().map(srgb_to_linear)).with_alpha(color.a) } else { color }
    }

    fn set(&mut self, color: Srgba) {
        let color = match self.channels {
            Channels::Rgb => color.with_alpha(self.color.a),
            _ => color,
        };
        self.events.push(EditEvent::set(Mixed::Same(self.color), color, tr("Color").into(), None));
    }

    /// Returns whether the swatch opened the full editor.
    fn row(&mut self, app: &mut MaterialCraftApp, ui: &mut Ui, label: &str, modes: &mut ColorModes) -> bool {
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
                    mode_buttons(ui, modes, false);
                    gray_channel(self, ui, modes);
                    return;
                }
                mode_buttons(ui, modes, true);
                let hsv = modes.hsv;
                Stack::new().fill_width().gap(Gap::None).show(ui, |ui, _| channels(self, ui, modes, hsv, self.channels != Channels::Rgb));
            });
        });
        open
    }
}

pub(crate) fn open(app: &mut MaterialCraftApp, ui: &Ui, owner: impl std::hash::Hash + std::fmt::Debug) {
    app.view3d.property_colors.material_editor = Some(ui.scope_id().with(("property-color", app.session.document_id, app.session.graph, owner)));
    app.view3d.property_colors.editor = None;
}

/// A color property. The document, owner and widget scope identify both its edit state and pending screen pick.
fn input(
    app: &mut MaterialCraftApp,
    ui: &mut Ui,
    owner: impl std::hash::Hash + std::fmt::Debug,
    label: &str,
    color: Srgba,
    channels: Channels,
    graph_channels: bool,
) -> EditEvents<Srgba> {
    let id = ui.scope_id().with(("property-color", app.session.document_id, app.session.graph, owner));
    let mut control = Control::new(id, color, channels, graph_channels);
    let mut modes = ui.ctx().data_mut(|data| data.get_temp::<ColorModes>(id).unwrap_or_else(|| ColorModes { float: true, hsv: true, ..ColorModes::default() }));
    ui.push_id(id, |ui| {
        if control.row(app, ui, label, &mut modes) {
            app.view3d.property_colors.material_editor = Some(id);
            app.view3d.property_colors.editor = None;
        }
        if let Some(sample) = app.view3d.property_colors.pick.take(id) {
            control.set(control.sampled(sample, &modes).with_alpha(color.a));
        }
        if app.view3d.property_colors.material_editor == Some(id) {
            let mut open = true;
            Dialog::new(tr("Color Editor")).id_salt(("property-color-editor", id)).modeless().resizable(true).opened(Bind::bound(&mut open)).show(
                ui,
                |ui, _| {
                    editor(app, ui, &mut control, &mut modes);
                },
            );
            if !open {
                app.view3d.property_colors.material_editor = None;
            }
        }
    });
    ui.ctx().data_mut(|data| data.insert_temp(id, modes));
    control.events
}

pub(crate) fn graph_input(
    app: &mut MaterialCraftApp,
    ui: &mut Ui,
    owner: impl std::hash::Hash + std::fmt::Debug,
    label: &str,
    value: [f32; 4],
    channels: Channels,
) -> EditEvents<[f32; 4]> {
    let color = Srgba::from_array(value);
    let color = if channels == Channels::Rgb { color.with_alpha(1.0) } else { color };
    input(app, ui, owner, label, color, channels, true).map(|color| color.to_array())
}

pub(crate) fn display_input(
    app: &mut MaterialCraftApp,
    ui: &mut Ui,
    owner: impl std::hash::Hash + std::fmt::Debug,
    label: &str,
    color: Srgba,
    channels: Channels,
) -> EditEvents<Srgba> {
    input(app, ui, owner, label, color, channels, false)
}

// The rectangular plate sits behind the shared toggle's label and keyboard focus ring
const COLOR_MODE_BUTTON: Variant =
    Variant::Custom(craft_theme::CustomVariant::new::<<ToggleButton<'static> as Meta>::StyleKey>("materialcraft.property-color-mode", |tokens| {
        let mut look = Variant::GHOST.resolve(tokens);
        let clear = craft_theme::Rgba::TRANSPARENT;
        look.fill = craft_theme::States::new(clear, clear, clear, clear);
        look.edge = None;
        look
    }));

fn mode_button<'a>(name: &'static str, value: Bind<'a, bool>) -> ToggleButton<'a> {
    ToggleButton::new(tr(name), value).variant(COLOR_MODE_BUTTON).active_look(ActiveLook::Bare)
}

fn mode_buttons(ui: &mut Ui, modes: &mut ColorModes, stacked: bool) {
    let width = ["sRGB", "Float", "HSV"].into_iter().map(|name| mode_button(name, Bind::given(false)).measure_in(ui, Proposal::Ideal).x).fold(0.0, f32::max);
    let columns = vec![ColumnWidth::Fixed(width.ceil()); if stacked { 1 } else { 2 }];
    Grid::of_columns(columns).gap(if stacked { Gap::None } else { Gap::Row }).show(ui, |ui, _| {
        toggle(ui, "sRGB", &mut modes.srgb);
        toggle(ui, "Float", &mut modes.float);
        if stacked {
            toggle(ui, "HSV", &mut modes.hsv);
        }
    });
}

fn toggle(ui: &mut Ui, name: &'static str, on: &mut bool) {
    use craft_ui::style::rgba_color;
    let plate = ui.painter().add(egui::Shape::Noop);
    let button = mode_button(name, Bind::bound(on)).sizing(Sizing::FillWidth).show(ui);
    let env = Env::of(ui);
    let colors = &env.tokens.color;
    let (mut rest, mut pressed) = (colors.surface.control, colors.surface.sunken);
    if craft_theme::relative_luminance(pressed) > craft_theme::relative_luminance(rest) {
        std::mem::swap(&mut rest, &mut pressed);
    }
    let fill = if *on || button.response.is_pointer_button_down_on() { pressed } else { rest };
    let edge = if button.response.hovered() { colors.text.muted } else { colors.line.control_edge };
    ui.painter().set(plate, egui::Shape::rect_filled(button.response.rect, 0, rgba_color(fill)));
    ui.painter().rect_stroke(button.response.rect, 0, egui::Stroke::new(env.tokens.stroke.thin, rgba_color(edge)), egui::StrokeKind::Inside);
}

fn eyedropper(app: &mut MaterialCraftApp, ui: &mut Ui, target: egui::Id) {
    let pick = &mut app.view3d.property_colors.pick;
    let available = pick.available(Env::of(ui).view().shell().caps);
    if IconButton::new(IconId::new("eyedropper"))
        .label(tr("Pick color from screen"))
        .tooltip(tr("Pick color from screen"))
        .enabled(available && !pick.busy())
        .show(ui)
        .clicked()
    {
        pick.start(target);
    }
}

/// Change one normalized channel, leaving the others (including alpha) at their original precision.
fn replace(color: Srgba, modes: ColorModes, hsv: bool, index: usize, value: f32, hue_span: f32) -> Srgba {
    if index == 3 {
        return color.with_alpha(value);
    }

    if hsv {
        let mut model = modes.hsb(color);
        match index {
            0 => model.h = value * hue_span,
            1 => model.s = value,
            _ => model.b = value,
        }
        Srgba::from_hsb(model).with_alpha(color.a)
    } else {
        let mut rgb = color.to_rgb_array();
        rgb[index] = if modes.srgb { value } else { linear_to_srgb(value) };
        Srgba::from_rgb_array(rgb).with_alpha(color.a)
    }
}

/// A grayscale intensity uses the same byte/float field, gradient track and color-space switch as RGB.
fn gray_channel(control: &mut Control, ui: &mut Ui, modes: &ColorModes) {
    let mut rule = ChannelRule::ALPHA;
    let max = if modes.float { 1.0 } else { 255.0 };
    rule.range = 0.0..=max;
    rule.step = if modes.float { 0.001 } else { 1.0 };
    rule.decimals = if modes.float { 3 } else { 0 };
    if modes.float {
        rule.round_trip_f32 = true;
        rule.track_range = Some(0.0..=1.0);
        rule.range = f64::from(f32::MIN)..=f64::from(f32::MAX);
    }
    let shown = f64::from(if control.graph_channels || modes.srgb { control.color.r } else { srgb_to_linear(control.color.r) }) * max;
    let shown = if modes.float { shown } else { shown.round() };
    if let Some(row) = ChannelRow::new(tr("Grayscale"), Bind::given(shown), rule).short("L").track(vec![Srgba::BLACK, Srgba::WHITE]).show(ui) {
        control.events.extend(row.events.map(|v| {
            let level = (v / max) as f32;
            Srgba::from_rgb_array([if control.graph_channels || modes.srgb { level } else { linear_to_srgb(level) }; 3])
        }));
    }
}

pub(crate) fn grayscale(app: &mut MaterialCraftApp, ui: &mut Ui, owner: impl std::hash::Hash + std::fmt::Debug, label: &str, level: f32) -> EditEvents<f32> {
    graph_input(app, ui, owner, label, [level, level, level, 1.0], Channels::Gray).map(|[r, g, b, _]| if r == g && g == b { r } else { (r + g + b) / 3.0 })
}

fn channels(control: &mut Control, ui: &mut Ui, modes: &mut ColorModes, hsv: bool, alpha: bool) {
    let color = control.color;
    let alpha_name = if control.channels == Channels::Swatch { "Alpha (swatch only)" } else { "Alpha" };
    let model = modes.hsb(color);
    let hue_span = if control.graph_channels && modes.float { 360.0 } else { MAX_HUE_DEGREES };
    let (names, values) = if hsv {
        ([("Hue", "H"), ("Saturation", "S"), ("Value", "V"), (alpha_name, "A")], [model.h.min(hue_span) / hue_span, model.s, model.b, color.a])
    } else {
        // Only numeric RGB channels switch spaces, picker colors stay encoded
        let rgb = color.to_rgb_array();
        let [red, green, blue] = if control.graph_channels || modes.srgb { rgb } else { rgb.map(srgb_to_linear) };

        ([("Red", "R"), ("Green", "G"), ("Blue", "B"), (alpha_name, "A")], [red, green, blue, color.a])
    };

    for (index, &(name, short)) in names.iter().take(if alpha { 4 } else { 3 }).enumerate() {
        let max = if modes.float {
            1.0
        } else if hsv && index == 0 {
            f64::from(MAX_HUE_DEGREES)
        } else {
            255.0
        };

        let mut rule = ChannelRule::ALPHA;
        rule.range = 0.0..=max;
        rule.step = if modes.float { 0.001 } else { 1.0 };
        rule.decimals = if modes.float { 3 } else { 0 };
        rule.round_trip_f32 = control.graph_channels && modes.float;
        if modes.float && !hsv && index < 3 && control.channels != Channels::Swatch {
            rule.round_trip_f32 = true;
            rule.track_range = Some(0.0..=1.0);
            rule.range = f64::from(f32::MIN)..=f64::from(f32::MAX);
        }
        let shown = f64::from(values[index]) * max;
        let shown = if modes.float { shown } else { shown.round() };

        const HUE_SECTORS: usize = 6;
        let count = if hsv && index == 0 { HUE_SECTORS } else { 1 };
        let base = ColorModes { srgb: control.graph_channels || modes.srgb, ..*modes };
        let stops = (0..=count).map(|i| control.preview(replace(color, base, hsv, index, i as f32 / count as f32, hue_span), modes)).collect();
        let row = ChannelRow::new(tr(name), Bind::given(shown), rule).short(short).track(stops).checker(index == 3);
        if let Some(edit) = row.show(ui) {
            if let Some(value) = edit.events.value()
                && hsv
            {
                if index == 0 {
                    modes.hue = (*value / max) as f32 * hue_span;
                }
                if index == 1 {
                    modes.saturation = (*value / max) as f32;
                }
            }
            control.events.extend(edit.events.map(|v| replace(color, base, hsv, index, (v / max) as f32, hue_span)));
        }
    }
}

pub(crate) fn windows(app: &mut MaterialCraftApp, ui: &mut Ui) {
    let document = app.session.document_id;
    let state = &mut app.view3d.property_colors;
    state.pick.tick(ui.ctx(), document);
    ScreenColorPicker::new(&mut state.pick, "MaterialCraft").show(ui);
    let env = Env::of(ui);
    if let Some(message) = state.pick.take_status(&env.words::<ScreenPickerWords>()) {
        app.toast(env.view().resolve(&message.text).as_str(), true);
    }
    for target in ColorTarget::ALL {
        if let Some(sample) = app.view3d.property_colors.pick.take(egui::Id::unique((document, target))) {
            let (enabled, current) = target.read(app);
            if enabled {
                target.set(app, sample.with_alpha(current.a));
            }
        }
    }
    let Some((owner, target)) = app.view3d.property_colors.editor else { return };
    let (enabled, color) = target.read(app);
    if document != owner || !enabled {
        app.view3d.property_colors.editor = None;
        return;
    }

    let mut open = true;
    let mut modes = app.view3d.property_colors.modes[target as usize];
    let mut control = Control::new(egui::Id::unique((owner, target)), color, Channels::Swatch, false);
    Dialog::new(tr("Color Editor")).id_salt(("property-color-editor", owner, target)).modeless().resizable(true).opened(Bind::bound(&mut open)).show(
        ui,
        |ui, _| {
            editor(app, ui, &mut control, &mut modes);
        },
    );
    app.view3d.property_colors.modes[target as usize] = modes;
    target.edits(app, control.events);
    if !open {
        app.view3d.property_colors.editor = None;
    }
}

fn editor(app: &mut MaterialCraftApp, ui: &mut Ui, control: &mut Control, modes: &mut ColorModes) {
    let color = control.color;
    modes.remember(color);
    let hsv = modes.hsb(color);
    let old = modes.area_edit.filter(|edit| edit.before == color || edit.after == color);
    let values = old.map_or_else(|| ModelValues::new(AreaMode::Hue.model().id(), &[hsv.h, hsv.s * 100.0, hsv.b * 100.0]), |edit| edit.values);
    Row::new().show(ui, |ui, _| {
        let area = ColorArea::new(tr("Saturation and brightness"), AreaMode::Hue, Bind::given(values)).show(ui);
        let hue = ColorStrip::new(tr("Hue strip"), AreaMode::Hue, Bind::given(values)).show(ui);
        for edit in [area, hue] {
            if let Some(model) = edit.events.value() {
                modes.hue = model.values[0];
                modes.saturation = model.values[1] / 100.0;
                let picked = AreaMode::Hue.model().to_srgb(&model.values).with_alpha(color.a);
                let after = match control.channels {
                    Channels::Gray => Srgba::from_rgb_array([(picked.r + picked.g + picked.b) / 3.0; 3]),
                    Channels::Swatch => Srgba::from_rgb_array(picked.to_rgb_array().map(|v| linear_to_srgb(srgb_to_linear(v)))).with_alpha(picked.a),
                    _ => picked,
                };
                modes.area_edit = Some(AreaEdit { values: *model, before: color, after });
            }
            if edit.events.ended().is_some() {
                modes.area_edit = None;
            }
            control.events.extend(edit.events.map(|v| AreaMode::Hue.model().to_srgb(&v.values).with_alpha(color.a)));
        }
        Stack::new().show(ui, |ui, _| {
            let face = SwatchFace::new(control.preview(color, modes));
            Picture::painter(tr("Color preview"), ThumbAspect::new(1, 1), move |p, rect| face.paint(p, rect))
                .extent(PictureSize::Thumb(ThumbSize::Medium))
                .description(color.to_hex())
                .show(ui);
            Row::new().show(ui, |ui, _| {
                eyedropper(app, ui, control.id);
                if icon(ui, "circle-half", "Invert") {
                    control.set(Srgba::from_rgb_array(color.to_rgb_array().map(|v| 1.0 - v)).with_alpha(color.a));
                }
                if icon(ui, "circle-half-tilt", "Grayscale") {
                    let y = if control.graph_channels {
                        (color.r + color.g + color.b) / 3.0
                    } else {
                        linear_to_srgb(0.2126 * srgb_to_linear(color.r) + 0.7152 * srgb_to_linear(color.g) + 0.0722 * srgb_to_linear(color.b))
                    };
                    control.set(Srgba::from_rgb_array([y; 3]).with_alpha(color.a));
                }
                let clipboard = ClipboardHandle::of(ui.ctx());
                if icon(ui, "copy", "Copy color") && clipboard.offer(&[ClipItem::Text(color.to_hex().into())]).is_err() {
                    app.toast(tr("Could not copy the color"), true);
                }
                if icon(ui, "clipboard", "Paste color") {
                    match clipboard.read_text().ok().flatten().and_then(|s| Srgba::from_hex(&s)) {
                        Some(paste) => control.set(paste),
                        None => app.toast(tr("The clipboard contains no hex color"), true),
                    }
                }
            });
            mode_buttons(ui, modes, false);
        });
        Stack::new().fill_width().show(ui, |ui, _| {
            channels(control, ui, modes, false, control.channels != Channels::Rgb);
            channels(control, ui, modes, true, false);
            if control.channels == Channels::Swatch {
                craft_ui::display::Text::new(tr("Alpha is saved with the swatch only. It does not affect the render.")).show(ui);
            }

            let hex = TextField::new(tr("Hex color"), Bind::given(color.to_hex())).show(ui);
            if let Some(text) = hex.events.committed() {
                if let Some(chosen) = Srgba::from_hex(text) {
                    control.set(chosen);
                } else {
                    app.toast(tr("Enter a hex RGB or RGBA color"), true);
                }
            }
        });
    });
}

fn icon(ui: &mut Ui, glyph: &'static str, name: &'static str) -> bool {
    IconButton::new(IconId::new(glyph)).label(tr(name)).tooltip(tr(name)).show(ui).clicked()
}
