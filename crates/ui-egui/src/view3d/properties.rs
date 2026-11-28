//! The 3D view in the Properties panel: the material model and its parameters, the lights, the
//! camera, the environment or the renderer, whichever was last asked for from the view

use std::ops::RangeInclusive;

use craft_behavior::{IconId, Value as BoundValue};
use craft_color_ui::ui::{ColorPopover, PickedColor};
use craft_theme::Srgba;
use craft_ui::buttons::{Button, IconButton};
use craft_ui::choice::{Checkbox, Segmented, SegmentedLayout};
use craft_ui::contract::{Bind, Entry, LabelKind, Props as _, Show as _, ShowContainer as _, SideLabel};
use craft_ui::display::{Icon, Shade, Text};
use craft_ui::form::{Field, SliderField};
use craft_ui::layout_components::{Row, Stack};
use craft_ui::patterns::panels::Inspector;
use craft_ui::pickers::Select;
use craft_ui::primitives::IconSpec;
use craft_ui::style::TypeRole;
use craft_ui::text::NumberField;
use egui::Ui;
use materialcraft_engine::View3d;
use materialcraft_engine::geom::view::{
    Background, HeightTechnique, MaterialParameter, MaterialValue, MeshInfo, PARAMETERS, ParameterKind, PointLight, Projection, Shader,
};
use materialcraft_engine::image::{linear_to_srgb, srgb_to_linear};
use materialcraft_engine::view_cmds::ENVIRONMENTS;
use serde_json::{Value, json};

use super::Subject;
use crate::MaterialCraftApp;
use crate::i18n::{tr, trf};
use crate::properties::section;

/// The most repeats a tiling slider reaches; typing or a command goes further
const TILING_SLIDER_LIMIT: f32 = 16.0;
const SUBJECTS: [Subject; 5] = [Subject::Material, Subject::Lights, Subject::Camera, Subject::Environment, Subject::Renderer];

/// The panel's title while it shows a part of the 3D view
pub(crate) fn title(app: &MaterialCraftApp) -> Option<String> {
    Some(format!("{} - {}", tr(super::inspected(app)?.label()), tr("Properties")))
}

/// Draw the inspected part of the 3D view. Returns false when the panel shows something else
pub(crate) fn show(app: &mut MaterialCraftApp, ui: &mut Ui) -> bool {
    let Some(subject) = super::inspected(app) else { return false };

    let _ = Inspector::new(tr("Properties")).target(("view3d", subject.label())).header(tr("3D View")).show(ui, |ui, _| {
        header(app, ui, subject);
        match subject {
            Subject::Material => material(app, ui),
            Subject::Lights => lights(app, ui),
            Subject::Camera => camera(app, ui),
            Subject::Environment => environment(app, ui),
            Subject::Renderer => renderer(app, ui),
        }
    });
    true
}

/// The parts of the 3D view to switch between, and a button that gives the panel back to the graph
fn header(app: &mut MaterialCraftApp, ui: &mut Ui, subject: Subject) {
    let entries: Vec<Entry<Subject>> = SUBJECTS.iter().map(|&part| Entry::new(part, tr(part.label()))).collect();
    let mut picked = subject;
    let mut back = false;
    Row::new().show(ui, |ui, _| {
        let _ = Segmented::new(tr("3D view part"), Bind::bound(&mut picked), &entries).layout(SegmentedLayout::Wrap).show(ui);
        back = IconButton::new(IconId::new("close")).label(tr("Back to the selection's properties")).show(ui).clicked();
    });
    if picked != subject {
        super::inspect(app, picked);
    }
    if back {
        app.view3d.inspected = None;
    }
}

/// Change one `view.3d` setting
fn set(app: &mut MaterialCraftApp, parameter: &str, value: impl Into<Value>) {
    app.run("view.3d", json!({parameter: value.into()}));
}

/// A check box; the new state when the user changed it
fn checkbox(ui: &mut Ui, label: &'static str, on: bool, enabled: bool) -> Option<bool> {
    let mut shown = on;
    let _ = Checkbox::new(Bind::bound(&mut shown)).label(tr(label)).enabled(enabled).show(ui);
    (shown != on).then_some(shown)
}

/// A slider over `track` with its number; typing may reach `typed`. Rows of whole numbers have `decimals` 0.
/// The new value when the user changed it
fn slider(
    ui: &mut Ui,
    label: &'static str,
    value: f32,
    track: RangeInclusive<f32>,
    typed: Option<RangeInclusive<f32>>,
    decimals: usize,
    enabled: bool,
) -> Option<f32> {
    let mut shown = f64::from(value);
    let mut field =
        SliderField::new(tr(label), Bind::bound(&mut shown), f64::from(*track.start())..=f64::from(*track.end())).typed_decimals(decimals).enabled(enabled);
    if decimals == 0 {
        field = field.step(1.0);
    }
    if let Some(typed) = typed {
        field = field.typed_range(f64::from(*typed.start())..=f64::from(*typed.end()));
    }
    let _ = field.show(ui);
    let new = if decimals == 0 { shown.round() as f32 } else { shown as f32 };
    (new != value).then_some(new)
}

/// A repeat count: the track stops at `TILING_SLIDER_LIMIT` (or the value when higher) and typing reaches the engine's limit
fn repeats(ui: &mut Ui, label: &'static str, value: f32) -> Option<f32> {
    slider(ui, label, value, *View3d::REPEATS.start()..=TILING_SLIDER_LIMIT.max(value), Some(View3d::REPEATS), 2, true)
}

/// A colour well for a linear colour; the new linear colour when the user changed it
fn color_row(ui: &mut Ui, label: &'static str, color: [f32; 3], enabled: bool) -> Option<[f32; 3]> {
    let [r, g, b] = color.map(linear_to_srgb);
    let mut picked = PickedColor::rgb(Srgba::rgb(r, g, b));
    Field::new(tr(label)).enabled(enabled).show(ui, |ui, _| {
        let _ = ColorPopover::new(tr(label), Bind::bound(&mut picked)).show(ui);
    });
    let new = picked.color.to_rgb_array();
    (new != [r, g, b]).then(|| new.map(srgb_to_linear))
}

/// A labelled number field dragged `speed` per point; the new number when the user changed it
fn number_row(ui: &mut Ui, label: &'static str, value: f32, range: RangeInclusive<f32>, speed: f32, enabled: bool) -> Option<f32> {
    let mut shown = value;
    Field::new(tr(label)).enabled(enabled).show(ui, |ui, _| {
        let _ = NumberField::named(tr(label), Bind::bound(&mut shown))
            .enabled(enabled)
            .range(f64::from(*range.start())..=f64::from(*range.end()))
            .scrub_step(f64::from(speed))
            .commit_decimals(3)
            .show(ui);
    });
    (shown != value).then_some(shown)
}

/// A drop-down over `entries`; the new pick when the user changed it. `placeholder` shows while the value is no entry
fn choice<T: BoundValue>(ui: &mut Ui, label: &'static str, current: &T, entries: Vec<Entry<T>>, placeholder: Option<String>, enabled: bool) -> Option<T> {
    let mut shown = current.clone();
    let mut select = Select::new(tr(label), Bind::bound(&mut shown), &entries).enabled(enabled);
    if let Some(placeholder) = placeholder {
        select = select.placeholder(placeholder);
    }
    let _ = select.show(ui);
    (shown != *current).then_some(shown)
}

fn camera(app: &mut MaterialCraftApp, ui: &mut Ui) {
    let view = app.session.view3d.clone();

    section(ui, "view3d-camera", &tr("Camera"), |ui| {
        if let Some(value) = slider(ui, "Focal Length (mm)", view.focal_length, View3d::FOCAL_LENGTH, None, 2, true) {
            set(app, "focalLength", value);
        }
        let projections = Projection::ALL.iter().map(|&projection| Entry::new(projection, tr(projection.label()))).collect();
        if let Some(projection) = choice(ui, "Projection", &view.projection, projections, None, true) {
            set(app, "projection", projection.id());
        }
        let backgrounds = Background::ALL.iter().map(|&background| Entry::new(background, tr(background.label()))).collect();
        if let Some(background) = choice(ui, "Background Type", &view.background, backgrounds, None, true) {
            set(app, "background", background.id());
        }
        if let Some(color) = color_row(ui, "Background Color", view.background_color, view.background == Background::Color) {
            set(app, "backgroundColor", json!(color));
        }
    });

    section(ui, "view3d-resolution", &tr("Render resolution"), |ui| {
        if let Some(on) = checkbox(ui, "Override Render Resolution", view.override_resolution, true) {
            set(app, "overrideResolution", on);
        }
        if let Some(on) = checkbox(ui, "Use viewport resolution", view.viewport_resolution, view.override_resolution) {
            set(app, "viewportResolution", on);
        }
        let sides = (View3d::MIN_RENDER_SIDE as f32)..=(View3d::MAX_RENDER_SIDE as f32);
        let editable = view.override_resolution && !view.viewport_resolution;
        let [width, height] = view.render_resolution;
        if let Some(width) = number_row(ui, "Render width", width as f32, sides.clone(), 4.0, editable) {
            set(app, "renderResolution", json!([width.round() as u32, height]));
        }
        if let Some(height) = number_row(ui, "Render height", height as f32, sides, 4.0, editable) {
            set(app, "renderResolution", json!([width, height.round() as u32]));
        }
        let scales = View3d::RENDER_SCALES.iter().map(|&scale| Entry::new(scale, trf("{scale} %", &[("scale", &scale)]))).collect();
        if let Some(scale) = choice(ui, "Render resolution scale", &view.render_scale, scales, None, view.override_resolution) {
            set(app, "renderScale", scale);
        }
    });

    section(ui, "view3d-clip", &tr("Clip planes"), |ui| {
        if let Some(on) = checkbox(ui, "Automatic Clip Planes", view.auto_clip, true) {
            set(app, "autoClip", on);
        }
        if let Some(near) = number_row(ui, "Near Clip Plane", view.near_clip, View3d::CLIP, 0.5, !view.auto_clip) {
            set(app, "nearClip", near);
        }
        if let Some(far) = number_row(ui, "Far Clip Plane", view.far_clip, View3d::CLIP, 5.0, !view.auto_clip) {
            set(app, "farClip", far);
        }
    });
}

fn lights(app: &mut MaterialCraftApp, ui: &mut Ui) {
    let view = app.session.view3d.clone();

    section(ui, "view3d-ambient", &tr("Ambient Light"), |ui| {
        if let Some(enabled) = checkbox(ui, "Enabled", view.ambient.enabled, true) {
            set(app, "ambient", json!({"enabled": enabled}));
        }
        if let Some(color) = color_row(ui, "Color", view.ambient.color, true) {
            set(app, "ambient", json!({"color": color}));
        }
    });

    for (light, parameter, title) in [(view.lights[0], "light1", "Point Light 1"), (view.lights[1], "light2", "Point Light 2")] {
        section(ui, parameter, &tr(title), |ui| point_light(app, ui, parameter, &light));
    }
}

/// The controls of one point light; `parameter` is its name in `view.3d`
fn point_light(app: &mut MaterialCraftApp, ui: &mut Ui, parameter: &str, light: &PointLight) {
    if let Some(enabled) = checkbox(ui, "Enabled", light.enabled, true) {
        set(app, parameter, json!({"enabled": enabled}));
    }
    if let Some(color) = color_row(ui, "Color", light.color, true) {
        set(app, parameter, json!({"color": color}));
    }

    let numbers = [
        ("Intensity", "intensity", light.intensity, 0.0..=PointLight::MAX_INTENSITY, 2),
        ("Angle around the scene", "yaw", light.yaw, 0.0..=360.0, 0),
        ("Angle above the horizon", "pitch", light.pitch, -89.0..=89.0, 0),
        ("Distance", "distance", light.distance, PointLight::DISTANCE, 2),
    ];
    for (label, field, value, range, decimals) in numbers {
        if let Some(value) = slider(ui, label, value, range, None, decimals, true) {
            set(app, parameter, json!({field: value}));
        }
    }
}

fn environment(app: &mut MaterialCraftApp, ui: &mut Ui) {
    let view = app.session.view3d.clone();

    section(ui, "view3d-environment", &tr("Environment"), |ui| {
        if let Some(on) = checkbox(ui, "Enabled", view.env_enabled, true) {
            set(app, "envEnabled", on);
        }
        if let Some(value) = slider(ui, "Exposure", view.exposure, View3d::EXPOSURE, None, 2, true) {
            set(app, "exposure", value);
        }
        if let Some(value) = slider(ui, "Rotation Angle", view.env_rotation, 0.0..=360.0, None, 0, true) {
            set(app, "envRotation", value);
        }
        let images = ENVIRONMENTS.iter().map(|(id, label)| Entry::new((*id).to_string(), tr(label))).collect();
        if let Some(id) = choice(ui, "Environment image", &view.environment, images, Some(view.environment.clone()), true) {
            set(app, "environment", id);
        }
    });
}

fn renderer(app: &mut MaterialCraftApp, ui: &mut Ui) {
    let view = app.session.view3d.clone();

    section(ui, "view3d-renderer", &tr("Renderer"), |ui| {
        if let Some(samples) = slider(ui, "Samples per pixel side", view.samples as f32, 1.0..=View3d::MAX_SAMPLES as f32, None, 0, true) {
            set(app, "samples", samples as u32);
        }
        if let Some(rays) = slider(ui, "Ambient occlusion rays", view.ambient_occlusion as f32, 0.0..=View3d::MAX_AMBIENT_OCCLUSION as f32, None, 0, true) {
            set(app, "ambientOcclusion", rays as u32);
        }
        if let Some(on) = checkbox(ui, "Shadows", view.shadows, true) {
            set(app, "shadows", on);
        }
        if let Some(on) = checkbox(ui, "Transparency (alpha)", view.transparency, true) {
            set(app, "transparency", on);
        }
        if let Some(on) = checkbox(ui, "Raise the mesh by the height output", view.displacement, true) {
            set(app, "displacement", on);
        }
    });

    section(ui, "view3d-preview", &tr("Preview resolution"), |ui| crate::preview_resolution::show(app, ui));
}

fn material(app: &mut MaterialCraftApp, ui: &mut Ui) {
    let view = app.session.view3d.clone();

    let shaders = Shader::ALL.iter().map(|&shader| Entry::new(shader, tr(shader.label()))).collect();
    if let Some(shader) = choice(ui, "Shader", &view.shader, shaders, None, true) {
        set(app, "shader", shader.id());
    }
    if view.shader == Shader::MeshInfo {
        let shown = MeshInfo::ALL.iter().map(|&shown| Entry::new(shown, tr(shown.label()))).collect();
        if let Some(shown) = choice(ui, "Shown on the mesh", &view.mesh_info, shown, None, true) {
            set(app, "meshInfo", shown.id());
        }
    }
    if view.shader.shows_height() {
        let techniques = HeightTechnique::ALL.iter().map(|&technique| Entry::new(technique, tr(technique.label()))).collect();
        if let Some(technique) = choice(ui, "Height technique", &view.technique, techniques, None, true) {
            set(app, "technique", technique.id());
        }
    }
    if view.uses("geometryNormal") {
        if let Some(on) = checkbox(ui, "Flip normal map Y (DirectX)", view.normal_y_flip, true) {
            set(app, "normalYFlip", on);
        }
    }

    section(ui, "view3d-uvs", &tr("UVs"), |ui| {
        if let Some(tiling) = repeats(ui, "Tiling", view.tiling) {
            set(app, "tiling", tiling);
        }
        if let Some(on) = checkbox(ui, "Enable physical size from graph", view.physical_size, true) {
            set(app, "physicalSize", on);
        }
        let [across, down] = view.uv_scale;
        if let Some(across_now) = repeats(ui, "UV scale U", across) {
            set(app, "uvScale", json!([across_now, down]));
        }
        if let Some(down_now) = repeats(ui, "UV scale V", down) {
            set(app, "uvScale", json!([across, down_now]));
        }
    });

    // The assigned outputs, by usage: a parameter with one shows where its image comes from
    let assigned: Vec<&str> = app.session.material_maps().into_iter().map(|(usage, _)| usage).collect();
    let listed: Vec<&MaterialParameter> = PARAMETERS.iter().filter(|parameter| parameter.applies_to(view.shader)).collect();
    let groups: Vec<&str> = listed.iter().map(|parameter| parameter.group).fold(Vec::new(), |mut groups, name| {
        if !groups.contains(&name) {
            groups.push(name);
        }
        groups
    });

    for name in groups {
        section(ui, &format!("view3d-material-{name}"), &tr(name), |ui| {
            for parameter in listed.iter().filter(|parameter| parameter.group == name) {
                let from_graph = parameter.usage.is_some_and(|usage| assigned.contains(&usage));
                parameter_row(app, ui, &view, parameter, from_graph);
            }
            if name == "Height" {
                if let Some(value) = slider(ui, "Height scale", view.height_scale, View3d::HEIGHT_SCALE, None, 3, true) {
                    set(app, "heightScale", value);
                }
                if let Some(value) = slider(ui, "Height level", view.height_level, 0.0..=1.0, None, 2, true) {
                    set(app, "heightLevel", value);
                }
                if let Some(value) = slider(ui, "Tessellation", view.tessellation, View3d::TESSELLATION, None, 0, true) {
                    set(app, "tessellation", value);
                }
            }
        });
    }

    if listed.is_empty() {
        let _ = Text::new(tr("This shader has no parameters")).shade(Shade::Muted).show(ui);
    }
    Row::new().show(ui, |ui, _| {
        if Button::new(tr("Reset Common Parameters")).show(ui).clicked() {
            app.run("view.3d.resetMaterial", json!({"common": true}));
        }
        if Button::new(tr("Reset Material")).show(ui).clicked() {
            app.run("view.3d.resetMaterial", json!({}));
            app.run("view.3d.clear", json!({}));
        }
    });
}

/// One material parameter: a check box that switches it on and its control. One fed by a graph
/// output shows that in place of the control, since the image replaces the value
fn parameter_row(app: &mut MaterialCraftApp, ui: &mut Ui, view: &View3d, parameter: &MaterialParameter, from_graph: bool) {
    let enabled = !view.disabled.contains(parameter.id);
    let value = view.value(parameter.id).unwrap_or_else(|| parameter.kind.default());
    let name = trf("Use {group} {label}", &[("group", &tr(parameter.group)), ("label", &tr(parameter.label))]);

    let mut switched = enabled;
    let mut changed = None;
    Row::new().show(ui, |ui, _| {
        Field::new(name.clone()).side(SideLabel::new().kind(LabelKind::Hidden)).show(ui, |ui, _| {
            let _ = Checkbox::new(Bind::bound(&mut switched)).tooltip(tr("Use this parameter; off reads as if the material had none")).show(ui);
        });
        Stack::new().show(ui, |ui, _| {
            if !parameter.rendered {
                let _ = Text::new(tr("Stored with the state; this renderer does not show it")).role(TypeRole::Caption).shade(Shade::Muted).show(ui);
            }
            if from_graph {
                Field::new(tr(parameter.label)).enabled(enabled).show(ui, |ui, _| {
                    let _ = Icon::new(IconSpec::svg(IconId::new("flow-arrow"))).show(ui);
                    let _ = Text::new(tr("Graph output")).shade(Shade::Muted).show(ui);
                });
            } else {
                changed = parameter_control(ui, parameter, value, enabled);
            }
        });
    });
    if switched != enabled {
        app.run("view.3d", json!({"channels": {parameter.id: switched}}));
    }
    if let Some(changed) = changed {
        app.run("view.3d", json!({"material": {parameter.id: changed}}));
    }
}

/// The control of a material parameter. Returns its new value when it was changed
fn parameter_control(ui: &mut Ui, parameter: &MaterialParameter, value: MaterialValue, enabled: bool) -> Option<MaterialValue> {
    match (parameter.kind, value) {
        (ParameterKind::Slider { min, max, .. }, MaterialValue::Number(number)) => {
            slider(ui, parameter.label, number, min..=max, None, 2, enabled).map(MaterialValue::Number)
        }
        (ParameterKind::Level { .. }, MaterialValue::Number(number)) => {
            slider(ui, parameter.label, number, 0.0..=1.0, None, 2, enabled).map(MaterialValue::Number)
        }
        (ParameterKind::Color { .. }, MaterialValue::Color(color)) => color_row(ui, parameter.label, color, enabled).map(MaterialValue::Color),
        (ParameterKind::Toggle { .. }, MaterialValue::Toggle(on)) => checkbox(ui, parameter.label, on, enabled).map(MaterialValue::Toggle),
        _ => None,
    }
}
