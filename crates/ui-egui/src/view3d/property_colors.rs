//! Inline 3D view property colors, their floating editor, and the screen picker.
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

use super::{color_modes::ColorModes, color_target::ColorTarget};

const MAX_HUE_DEGREES: f32 = 359.0;

#[derive(Default)]
pub(super) struct PropertyColors {
    modes: [ColorModes; ColorTarget::ALL.len()],
    editor: Option<(u64, ColorTarget)>,
    pick: ScreenPick,
}

pub(super) fn row(app: &mut MaterialCraftApp, ui: &mut Ui, target: ColorTarget) {
    let (enabled, color) = target.read(app);
    let mut modes = app.view3d.property_colors.modes[target as usize];
    modes.remember(color);
    let label = tr(if target == ColorTarget::CameraBackground { "Background Color" } else { "Color" });
    Field::new(label).layout(FieldLayout::Above).id_salt(target.key()).enabled(enabled).show(ui, |ui, _| {
        Stack::new().fill_width().show(ui, |ui, _| {
            Row::new().fill_width().gap(Gap::Tight).show(ui, |ui, _| {
                eyedropper(app, ui, target);
                if Swatch::new(label, color).show(ui).clicked {
                    app.view3d.property_colors.editor = Some((app.session.document_id, target));
                }
                let ramp = ColorRamp::new(tr("Color spectrum"), RampKind::Spectrum, Bind::given(RampPick::new(color, false)))
                    .sizing(Sizing::FillWidth)
                    .boxes(false)
                    .square_boxes(true);
                let picked = ramp.show(ui);
                target.edits(app, picked.edit.events.map(|pick| pick.color.with_alpha(color.a)));
            });
            Row::new().fill_width().gap(Gap::Tight).show(ui, |ui, _| {
                mode_buttons(ui, &mut modes, true);
                let hsv = modes.hsv;
                Stack::new().fill_width().gap(Gap::None).show(ui, |ui, _| channels(app, ui, target, color, &mut modes, hsv, true));
            });
        });
    });
    app.view3d.property_colors.modes[target as usize] = modes;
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

fn eyedropper(app: &mut MaterialCraftApp, ui: &mut Ui, target: ColorTarget) {
    let pick = &mut app.view3d.property_colors.pick;
    let available = pick.available(Env::of(ui).view().shell().caps);
    if IconButton::new(IconId::new("eyedropper"))
        .label(tr("Pick color from screen"))
        .tooltip(tr("Pick color from screen"))
        .enabled(available && !pick.busy())
        .show(ui)
        .clicked()
    {
        pick.start((app.session.document_id, target));
    }
}

/// Change one normalized channel, leaving the others (including alpha) at their original precision.
fn replace(color: Srgba, modes: ColorModes, hsv: bool, index: usize, value: f32) -> Srgba {
    if index == 3 {
        return color.with_alpha(value);
    }

    if hsv {
        let mut model = modes.hsb(color);
        match index {
            0 => model.h = value * MAX_HUE_DEGREES,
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

fn channels(app: &mut MaterialCraftApp, ui: &mut Ui, target: ColorTarget, color: Srgba, modes: &mut ColorModes, hsv: bool, alpha: bool) {
    let model = modes.hsb(color);
    let (names, values) = if hsv {
        (
            [("Hue", "H"), ("Saturation", "S"), ("Value", "V"), ("Alpha (swatch only)", "A")],
            [model.h.min(MAX_HUE_DEGREES) / MAX_HUE_DEGREES, model.s, model.b, color.a],
        )
    } else {
        // Only numeric RGB channels switch spaces, picker colors stay encoded
        let rgb = color.to_rgb_array();
        let [red, green, blue] = if modes.srgb { rgb } else { rgb.map(srgb_to_linear) };

        ([("Red", "R"), ("Green", "G"), ("Blue", "B"), ("Alpha (swatch only)", "A")], [red, green, blue, color.a])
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
        let shown = f64::from(values[index]) * max;
        let shown = if modes.float { shown } else { shown.round() };

        const HUE_SECTORS: usize = 6;
        let count = if hsv && index == 0 { HUE_SECTORS } else { 1 };
        let stops = (0..=count).map(|i| replace(color, *modes, hsv, index, i as f32 / count as f32)).collect();
        let row = ChannelRow::new(tr(name), Bind::given(shown), rule).short(short).track(stops).checker(index == 3);
        if let Some(edit) = row.show(ui) {
            let base = *modes;
            if let Some(value) = edit.events.value()
                && hsv
            {
                if index == 0 {
                    modes.hue = (*value / max) as f32 * MAX_HUE_DEGREES;
                }
                if index == 1 {
                    modes.saturation = (*value / max) as f32;
                }
            }
            target.edits(app, edit.events.map(|v| replace(color, base, hsv, index, (v / max) as f32)));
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
        if let Some(sample) = app.view3d.property_colors.pick.take((document, target)) {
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
    Dialog::new(tr("Color Editor")).id_salt(("property-color-editor", owner, target)).modeless().resizable(true).opened(Bind::bound(&mut open)).show(
        ui,
        |ui, _| {
            editor(app, ui, target, color, &mut modes);
        },
    );
    app.view3d.property_colors.modes[target as usize] = modes;
    if !open {
        app.view3d.property_colors.editor = None;
    }
}

fn editor(app: &mut MaterialCraftApp, ui: &mut Ui, target: ColorTarget, color: Srgba, modes: &mut ColorModes) {
    modes.remember(color);
    let hsv = modes.hsb(color);
    let values = ModelValues::new("hsb", &[hsv.h, hsv.s * 100.0, hsv.b * 100.0]);
    Row::new().show(ui, |ui, _| {
        let area = ColorArea::new(tr("Saturation and brightness"), AreaMode::Hue, Bind::given(values)).show(ui);
        let hue = ColorStrip::new(tr("Hue strip"), AreaMode::Hue, Bind::given(values)).show(ui);
        for edit in [area, hue] {
            if let Some(model) = edit.events.value() {
                modes.hue = model.values[0];
                modes.saturation = model.values[1] / 100.0;
            }
            target.edits(app, edit.events.map(|v| AreaMode::Hue.model().to_srgb(&v.values).with_alpha(color.a)));
        }
        let face = SwatchFace::new(color);
        Picture::painter(tr("Color preview"), ThumbAspect::new(1, 1), move |p, rect| face.paint(p, rect))
            .extent(PictureSize::Thumb(ThumbSize::Medium))
            .description(color.to_hex())
            .show(ui);
    });
    Row::new().show(ui, |ui, _| {
        eyedropper(app, ui, target);
        if icon(ui, "circle-half", "Invert") {
            target.set(app, Srgba::from_rgb_array(color.to_rgb_array().map(|v| 1.0 - v)).with_alpha(color.a));
        }
        if icon(ui, "circle-half-tilt", "Grayscale") {
            let y = 0.2126 * srgb_to_linear(color.r) + 0.7152 * srgb_to_linear(color.g) + 0.0722 * srgb_to_linear(color.b);
            target.set(app, Srgba::from_rgb_array([linear_to_srgb(y); 3]).with_alpha(color.a));
        }
        let clipboard = ClipboardHandle::of(ui.ctx());
        if icon(ui, "copy", "Copy color") && clipboard.offer(&[ClipItem::Text(color.to_hex().into())]).is_err() {
            app.toast(tr("Could not copy the color"), true);
        }
        if icon(ui, "clipboard", "Paste color") {
            match clipboard.read_text().ok().flatten().and_then(|s| Srgba::from_hex(&s)) {
                Some(paste) => target.set(app, paste),
                None => app.toast(tr("The clipboard contains no hex color"), true),
            }
        }
        mode_buttons(ui, modes, false);
    });
    channels(app, ui, target, color, modes, false, true);
    channels(app, ui, target, color, modes, true, false);
    craft_ui::display::Text::new(tr("Alpha is saved with the swatch only. It does not affect the render.")).show(ui);

    let hex = TextField::new(tr("Hex color"), Bind::given(color.to_hex())).show(ui);
    if let Some(text) = hex.events.committed() {
        if let Some(chosen) = Srgba::from_hex(text) {
            target.set(app, chosen);
        } else {
            app.toast(tr("Enter a hex RGB or RGBA color"), true);
        }
    }
}

fn icon(ui: &mut Ui, glyph: &'static str, name: &'static str) -> bool {
    IconButton::new(IconId::new(glyph)).label(tr(name)).tooltip(tr(name)).show(ui).clicked()
}
