//! The 3D view in the Properties panel: the material model and its parameters, the lights, the
//! camera, the environment or the renderer, whichever was last asked for from the view

use std::ops::RangeInclusive;

use super::property_colors::Channels;
use craft_behavior::value::EditEvents;
use craft_behavior::{IconId, Value as BoundValue};
use craft_theme::Srgba;
use craft_ui::buttons::Button;
use craft_ui::choice::Checkbox;
use craft_ui::contract::{Bind, Entry, FieldLayout, LabelKind, Props as _, Show as _, ShowContainer as _, SideLabel, Sizing};
use craft_ui::display::{Divider, Icon, Picture, PictureSize, Shade, Text};
use craft_ui::form::{Field, SliderField, SliderFieldLayout};
use craft_ui::layout_components::{Row, Stack};
use craft_ui::list::ThumbAspect;
use craft_ui::pickers::Select;
use craft_ui::primitives::IconSpec;
use craft_ui::sections::DropAction;
use craft_ui::style::TypeRole;
use craft_ui::text::NumberField;
use craft_ui::value_drag::{AngleDial, AngleOrientation};
use egui::Ui;
use materialcraft_engine::View3d;
use materialcraft_engine::geom::view::{
    Background, DiagnosticMode, HeightTechnique, MaterialParameter, MaterialValue, MeshInfo, PARAMETERS, ParameterKind, PointLight, Projection, Shader,
};
use materialcraft_engine::image::{linear_to_srgb, srgb_to_linear};
use serde_json::{Value, json};

use super::{Subject, color_target::ColorTarget, for_material};
use crate::MaterialCraftApp;
use crate::i18n::{tr, trf};
use crate::properties::section;

/// The most repeats a tiling slider reaches; typing or a command goes further
const TILING_SLIDER_LIMIT: f32 = 16.0;

/// The panel's title while it shows a part of the 3D view
pub(crate) fn title(app: &MaterialCraftApp) -> Option<String> {
    Some(format!("{} - {}", tr(super::inspected(app)?.properties_label(app)), tr("Properties")))
}

/// Draw the inspected part of the 3D view. Returns false when the panel shows something else
pub(crate) fn show(app: &mut MaterialCraftApp, ui: &mut Ui) -> bool {
    let Some(subject) = super::inspected(app) else { return false };
    show_subject(app, ui, subject);
    true
}

pub(crate) fn show_subject(app: &mut MaterialCraftApp, ui: &mut Ui, subject: Subject) {
    // Share the graph inspector inset across subjects
    crate::properties::inspect(app, ui, ("view3d", subject.label()), |app, ui| match subject {
        Subject::Mesh => {
            Text::new(super::scene_label(app)).role(TypeRole::BodyStrong).show(ui);
            if let Some(frame) = &app.view3d.shown_scene {
                let mesh = &frame.scene.mesh;
                Text::new(trf("Faces: {count}", &[("count", &mesh.triangle_count())])).show(ui);
                Text::new(trf("Vertices: {count}", &[("count", &mesh.vertex_count())])).show(ui);
            }
        }
        Subject::Material => material(app, ui),
        Subject::Lights => lights(app, ui),
        Subject::Camera => camera(app, ui),
        Subject::Environment => environment(app, ui),
        Subject::Renderer => renderer(app, ui),
    });
}

/// Sends a control's edits as `view.3d` commands, `params` building each from the edited value. Only what the user
/// edited is sent: a value shown again (a colour through its sRGB round trip) is no edit and renders nothing.
fn send<T>(app: &mut MaterialCraftApp, events: &EditEvents<T>, params: impl Fn(&T) -> Value) {
    let _ = crate::edit_commit::send(app, events, "view.3d", params);
}

/// Sends a control's edits of the one `view.3d` setting `parameter`
fn set<T: serde::Serialize>(app: &mut MaterialCraftApp, parameter: &str, events: &EditEvents<T>) {
    send(app, events, |value| json!({parameter: value}));
}

/// A check box and its edits
fn checkbox(ui: &mut Ui, label: &'static str, on: bool, enabled: bool) -> EditEvents<bool> {
    Checkbox::new(Bind::given(on)).label(tr(label)).enabled(enabled).show(ui).events
}

/// A slider over `track` with its number, and its edits; typing may reach `typed`. Rows of whole numbers have
/// `decimals` 0.
fn slider(
    ui: &mut Ui,
    label: &'static str,
    value: f32,
    track: RangeInclusive<f32>,
    typed: Option<RangeInclusive<f32>>,
    decimals: usize,
    enabled: bool,
) -> EditEvents<f32> {
    let field = || {
        let mut field = SliderField::new(tr(label), Bind::given(f64::from(value)), f64::from(*track.start())..=f64::from(*track.end()))
            .typed_decimals(decimals)
            .enabled(enabled)
            .layout(SliderFieldLayout::Inline);
        if decimals == 0 {
            field = field.step(1.0);
        }
        if let Some(typed) = typed.clone() {
            field = field.typed_range(f64::from(*typed.start())..=f64::from(*typed.end()));
        }
        field
    };
    // The caption over the line, the track and then the number on it.
    Field::new(tr(label))
        .layout(FieldLayout::Above)
        .enabled(enabled)
        .show(ui, |ui, _| field().show(ui).edit.events)
        .inner
        .unwrap_or_default()
        .map(move |shown| if decimals == 0 { shown.round() as f32 } else { shown as f32 })
}

/// A repeat count: the track stops at `TILING_SLIDER_LIMIT` (or the value when higher) and typing reaches the engine's limit
fn repeats(ui: &mut Ui, label: &'static str, value: f32) -> EditEvents<f32> {
    slider(ui, label, value, *View3d::REPEATS.start()..=TILING_SLIDER_LIMIT.max(value), Some(View3d::REPEATS), 2, true)
}

/// A colour well for a linear colour, and its edits as linear colours
fn color_row(app: &mut MaterialCraftApp, ui: &mut Ui, index: usize, label: &'static str, color: [f32; 3], enabled: bool) -> EditEvents<[f32; 3]> {
    let displayed = color.map(linear_to_srgb);
    Field::new(tr(label))
        .layout(FieldLayout::Above)
        .enabled(enabled)
        .show(ui, |ui, _| {
            super::property_colors::display_input(app, ui, ("material", index, label), tr(label), Srgba::from_rgb_array(displayed), Channels::Rgb).map(
                |picked| {
                    let rgb = picked.to_rgb_array();

                    // Keep untouched linear channels exact through an sRGB round trip
                    std::array::from_fn(|channel| if rgb[channel] == displayed[channel] { color[channel] } else { srgb_to_linear(rgb[channel]) })
                },
            )
        })
        .inner
        .unwrap_or_default()
}

/// A labelled number field dragged `speed` per point, and its edits
fn number_row(ui: &mut Ui, label: &'static str, value: f32, range: RangeInclusive<f32>, speed: f32, enabled: bool) -> EditEvents<f32> {
    Field::new(tr(label))
        .layout(FieldLayout::Above)
        .enabled(enabled)
        .show(ui, |ui, _| {
            NumberField::named(tr(label), Bind::given(value))
                .enabled(enabled)
                .range(f64::from(*range.start())..=f64::from(*range.end()))
                .scrub_step(f64::from(speed))
                .commit_decimals(3)
                .show(ui)
                .edit
                .events
        })
        .inner
        .unwrap_or_default()
}

/// A drop-down over `entries`, and its picks. `placeholder` shows while the value is no entry
fn choice<T: BoundValue>(ui: &mut Ui, label: &'static str, current: &T, entries: Vec<Entry<T>>, placeholder: Option<String>, enabled: bool) -> EditEvents<T> {
    Field::new(tr(label))
        .layout(FieldLayout::Above)
        .enabled(enabled)
        .show(ui, |ui, _| {
            let mut select = Select::new(tr(label), Bind::given(current.clone()), &entries).enabled(enabled).sizing(Sizing::FillWidth);
            if let Some(placeholder) = placeholder.clone() {
                select = select.placeholder(placeholder);
            }
            select.show(ui).events
        })
        .inner
        .unwrap_or_default()
}

fn camera(app: &mut MaterialCraftApp, ui: &mut Ui) {
    let View3d {
        focal_length,
        projection,
        background,
        override_resolution,
        viewport_resolution,
        auto_clip,
        near_clip,
        far_clip,
        render_resolution,
        render_scale,
        ..
    } = app.session.view3d;

    section(ui, "view3d-camera-component", tr("Camera Component"), |ui| {
        set(app, "focalLength", &slider(ui, "Focal Length (mm)", focal_length, View3d::FOCAL_LENGTH, None, 2, true));
        let projections = Projection::ALL.iter().map(|&projection| Entry::new(projection, tr(projection.label()))).collect();
        set(app, "projection", &choice(ui, "Projection", &projection, projections, None, true).map(|projection| projection.id()));
        let backgrounds = Background::ALL.iter().map(|&background| Entry::new(background, tr(background.label()))).collect();
        set(app, "background", &choice(ui, "Background Type", &background, backgrounds, None, true).map(|background| background.id()));
        super::property_colors::row(app, ui, ColorTarget::CameraBackground);
        Divider::horizontal().show(ui);
        set(app, "overrideResolution", &checkbox(ui, "Override Render Resolution", override_resolution, true));
        set(app, "viewportResolution", &checkbox(ui, "Use viewport resolution", viewport_resolution, override_resolution));
        resolution_fields(app, ui, render_resolution, render_scale, override_resolution, override_resolution && !viewport_resolution);
        Divider::horizontal().show(ui);
        set(app, "autoClip", &checkbox(ui, "Automatic Clip Planes", auto_clip, true));
        set(app, "nearClip", &number_row(ui, "Near Clip Plane", near_clip, View3d::CLIP, 0.5, !auto_clip));
        set(app, "farClip", &number_row(ui, "Far Clip Plane", far_clip, View3d::CLIP, 5.0, !auto_clip));
    });
}

fn resolution_fields(app: &mut MaterialCraftApp, ui: &mut Ui, render_resolution: [u32; 2], render_scale: u32, enabled: bool, editable: bool) {
    let sides = (View3d::MIN_RENDER_SIDE as f32)..=(View3d::MAX_RENDER_SIDE as f32);
    let [width, height] = render_resolution;
    let widths = number_row(ui, "Render width", width as f32, sides.clone(), 4.0, editable);
    send(app, &widths, |width| json!({"renderResolution": [width.round() as u32, height]}));
    let heights = number_row(ui, "Render height", height as f32, sides, 4.0, editable);
    send(app, &heights, |height| json!({"renderResolution": [width, height.round() as u32]}));
    let scales = View3d::RENDER_SCALES.iter().map(|&scale| Entry::new(scale, trf("{scale} %", &[("scale", &scale)]))).collect();
    let scale = choice(ui, "Render resolution scale", &render_scale, scales, None, enabled);
    send(app, &scale, |value| json!({"renderScale": value, "overrideResolution": true}));
}

fn lights(app: &mut MaterialCraftApp, ui: &mut Ui) {
    let View3d { ambient, lights, .. } = app.session.view3d;

    section(ui, "view3d-ambient", tr("Ambient Light"), |ui| {
        light_properties(app, ui, ColorTarget::Ambient, ambient.enabled);
    });

    for (target, light, title) in [(ColorTarget::Point1, lights[0], "Point Light 1"), (ColorTarget::Point2, lights[1], "Point Light 2")] {
        let key = target.key();
        section(ui, key, tr(title), |ui| {
            light_properties(app, ui, target, light.enabled);
            Divider::horizontal().show(ui);
            send(
                app,
                &slider(ui, "Intensity", light.intensity, 0.0..=PointLight::MAX_INTENSITY, None, 2, light.enabled),
                |value| json!({key: {"intensity": value}}),
            );
        });
    }
}

fn light_properties(app: &mut MaterialCraftApp, ui: &mut Ui, light: ColorTarget, created: bool) {
    send(app, &checkbox(ui, "Created", created, true), |value| json!({light.key(): {"enabled": value}}));
    Divider::horizontal().show(ui);
    super::property_colors::row(app, ui, light);
}

fn environment(app: &mut MaterialCraftApp, ui: &mut Ui) {
    let View3d { env_enabled, exposure, env_rotation, .. } = app.session.view3d;

    set(app, "envEnabled", &checkbox(ui, "Enabled", env_enabled, true));
    Divider::horizontal().show(ui);
    set(app, "exposure", &slider(ui, "Exposure", exposure, View3d::EXPOSURE, None, 2, true));
    Divider::horizontal().show(ui);
    Text::new(tr("Rotation Angle")).show(ui);
    Row::new().show(ui, |ui, _| {
        // The panorama starts a quarter turn before the dial’s noon position
        let degrees = f64::from(env_rotation);
        let needle = (degrees - 90.0).rem_euclid(360.0);
        let dial = AngleDial::new(Bind::given(needle))
            .label(tr("Rotation Angle"))
            .orientation(AngleOrientation::Clockwise)
            .range(0.0..=360.0)
            .value_text(format!("{}°", env_rotation))
            .show(ui);
        set(app, "envRotation", &dial.events.map(|next| degrees + (next - needle + 180.0).rem_euclid(360.0) - 180.0));
        Stack::new().show(ui, |ui, _| {
            let turns = slider(ui, "Turns", env_rotation / 360.0, 0.0..=1.0, None, 3, true);
            send(app, &turns, |value| json!({"envRotation": f64::from(*value) * 360.0}));
            set(app, "envRotation", &slider(ui, "Degrees", env_rotation, 0.0..=360.0, None, 2, true));
        });
    });
    Divider::horizontal().show(ui);
    if let Some((_, file)) = materialcraft_engine::geom::view::environment_asset(&app.session.view3d.environment) {
        let store = app.thumbs.environment_previews(ui.ctx());
        let source = app.thumbs.library_source(&app.session.library);
        let key = crate::thumbs::LibraryThumb::Environment(file.into());
        let slot = DropAction::new(|_: &super::EnvironmentDrag| true).sizing(Sizing::FillWidth).show(ui, |ui, _| {
            Text::new(file).show(ui);
            Picture::painter(file, ThumbAspect::new(2, 1), |painter, rect| {
                store.paint_cell(painter, rect, &source, &key, None);
            })
            .extent(PictureSize::Fill)
            .description(tr("Drop an HDR environment here or onto the 3D view"))
            .show(ui);
        });
        if let Some(environment) = slot.output.dropped {
            app.run("view.3d", json!({"environment": environment.0}));
        }
    }
}

fn renderer(app: &mut MaterialCraftApp, ui: &mut Ui) {
    // Keep drag ranges fine enough for common values while accepting the full range by keyboard
    const SLIDER_MAX_SIDE_PX: f64 = 2048.0;
    const SLIDER_MAX_PATH_SAMPLES: f32 = 1024.0;
    const SLIDER_GROUND_RANGE: std::ops::RangeInclusive<f32> = -100.0..=100.0;

    let View3d {
        path_tracer,
        renderer_resolution,
        samples,
        ambient_occlusion_opacity,
        displacement,
        backface_culling,
        diagnostic_mode,
        shadows,
        shadow_samples,
        shadow_opacity,
        sss,
        ambient_occlusion,
        transparency,
        ground_plane,
        ground_height,
        ground_shadow_intensity,
        ground_reflections,
        reflections_opacity,
        reflections_roughness,
        path_samples,
        ..
    } = app.session.view3d;
    let path_tracer = app.viewport_gpu_available() && path_tracer;

    section(ui, "view3d-render-resolution", tr("Resolution"), |ui| {
        let resolution = renderer_resolution;
        let change = checkbox(ui, "Use viewport resolution", resolution.viewport, true);
        send(app, &change, |value| json!({"rendererResolution": {"viewport": value}}));
        Divider::horizontal().show(ui);

        Field::new(tr("Render resolution")).layout(FieldLayout::Above).enabled(!resolution.viewport).show(ui, |ui, _| {
            Stack::new().fill_width().show(ui, |ui, _| {
                for (axis, label) in ["Render width", "Render height"].into_iter().enumerate() {
                    let min = f64::from(View3d::MIN_RENDER_SIDE);
                    let edit = SliderField::new(tr(label), Bind::given(f64::from(resolution.size[axis])), min..=SLIDER_MAX_SIDE_PX)
                        .layout(SliderFieldLayout::Inline)
                        .typed_range(min..=f64::from(View3d::MAX_RENDER_SIDE))
                        .typed_decimals(0)
                        .step(1.0)
                        .enabled(!resolution.viewport)
                        .show(ui);
                    send(app, &edit.edit.events, |value| {
                        let mut size = resolution.size;
                        size[axis] = value.round() as u32;
                        json!({"rendererResolution": {"size": size}})
                    });
                }
            });
        });
        Divider::horizontal().show(ui);
        let scales = View3d::RENDER_SCALES.iter().map(|&scale| Entry::new(scale, trf("{scale}%", &[("scale", &scale)]))).collect();
        let scale = choice(ui, "Render resolution scale", &resolution.scale, scales, None, true);
        send(app, &scale, |value| json!({"rendererResolution": {"scale": value}}));
    });
    crate::properties::section_closed(ui, "view3d-renderer", tr("Renderer"), |ui| {
        let samples = slider(ui, "Samples per pixel", samples as f32, 1.0..=View3d::MAX_SAMPLES as f32, None, 0, true);
        set(app, "samples", &samples.map(|samples| samples as u32));
        let opacity = slider(ui, "Ambient occlusion opacity", ambient_occlusion_opacity, 0.0..=1.0, None, 2, true);
        set(app, "ambientOcclusionOpacity", &opacity);
        set(app, "displacement", &checkbox(ui, "Enable displacement", displacement, true));
        set(app, "backfaceCulling", &checkbox(ui, "Enable backface culling", backface_culling, true));
        let modes = DiagnosticMode::ALL.iter().map(|&mode| Entry::new(mode, tr(mode.label()))).collect();
        set(app, "diagnosticMode", &choice(ui, "Diagnostic mode", &diagnostic_mode, modes, None, true).map(|mode| mode.id()));

        // The point lights' shadows: off, or traced toward each light on the GPU (the CPU fallback traces the same)
        let modes = [("none", "No shadows"), ("rayTraced", "Ray traced")].into_iter().map(|(id, label)| Entry::new(id.to_string(), tr(label))).collect();
        let mode = if shadows { "rayTraced" } else { "none" }.to_string();
        set(app, "shadows", &choice(ui, "Shadow mode", &mode, modes, None, true).map(|mode| mode == "rayTraced"));
        let shadow_rays = slider(ui, "Shadow sample count", shadow_samples as f32, 1.0..=View3d::MAX_SHADOW_SAMPLES as f32, None, 0, shadows);
        set(app, "shadowSamples", &shadow_rays.map(|rays| rays as u32));
        set(app, "shadowOpacity", &slider(ui, "Shadow opacity", shadow_opacity, 0.0..=1.0, None, 2, shadows));
        set(app, "sss", &checkbox(ui, "Enable SSS", sss, true));
        let rays = slider(ui, "Ambient occlusion rays (CPU)", ambient_occlusion as f32, 0.0..=View3d::MAX_AMBIENT_OCCLUSION as f32, None, 0, true);
        set(app, "ambientOcclusion", &rays.map(|rays| rays as u32));
        set(app, "transparency", &checkbox(ui, "Transparency (alpha)", transparency, true));
    });

    crate::properties::section_closed(ui, "view3d-ground", tr("Ground plane"), |ui| {
        let on = ground_plane;
        set(app, "groundPlane", &checkbox(ui, "Enabled", on, true));
        let height = slider(ui, "Height", ground_height, SLIDER_GROUND_RANGE, Some(View3d::GROUND_HEIGHT), 2, on);
        set(app, "groundHeight", &height);
        let shadow = slider(ui, "Shadow intensity", ground_shadow_intensity, 0.0..=1.0, None, 2, on);
        set(app, "groundShadowIntensity", &shadow);

        // The path tracer's ground also mirrors the scene
        if path_tracer {
            let mirrors = ground_reflections;
            set(app, "groundReflections", &checkbox(ui, "Enable reflections", mirrors, on));
            set(app, "reflectionsOpacity", &slider(ui, "Reflections opacity", reflections_opacity, 0.0..=1.0, None, 2, on && mirrors));
            set(app, "reflectionsRoughness", &slider(ui, "Reflections roughness", reflections_roughness, 0.0..=1.0, None, 2, on && mirrors));
        }
    });

    if path_tracer {
        section(ui, "view3d-path-tracer", tr("GPU path tracer"), |ui| {
            let samples = slider(
                ui,
                "Target samples per pixel",
                path_samples as f32,
                1.0..=SLIDER_MAX_PATH_SAMPLES,
                Some(1.0..=View3d::MAX_PATH_SAMPLES as f32),
                0,
                true,
            );
            set(app, "pathSamples", &samples.map(|samples| samples as u32));
        });
    }
}

fn material(app: &mut MaterialCraftApp, ui: &mut Ui) {
    // Edit the selected material through the same fields as the default
    let index = app.view3d.material_index;
    let Some(view) = app.session.view3d.as_material(index) else { return };

    if let Some(added) = index.checked_sub(1).and_then(|added| app.session.view3d.materials.get(added)) {
        let _ = Text::new(added.name.clone()).role(TypeRole::BodyStrong).show(ui);
    }

    let shaders = Shader::ALL.iter().map(|&shader| Entry::new(shader, tr(shader.label()))).collect();
    let shader = choice(ui, "Shader", &view.shader, shaders, None, true);
    send(app, &shader, |shader| for_material(index, json!({"shader": shader.id()})));
    if view.shader == Shader::MeshInfo {
        let shown = MeshInfo::ALL.iter().map(|&shown| Entry::new(shown, tr(shown.label()))).collect();
        set(app, "meshInfo", &choice(ui, "Shown on the mesh", &view.mesh_info, shown, None, true).map(|shown| shown.id()));
    }

    if view.shader.shows_height() {
        let techniques = HeightTechnique::ALL.iter().map(|&technique| Entry::new(technique, tr(technique.label()))).collect();
        set(app, "technique", &choice(ui, "Height technique", &view.technique, techniques, None, true).map(|technique| technique.id()));
    }

    if view.uses("geometryNormal") {
        set(app, "normalYFlip", &checkbox(ui, "Flip normal map Y (DirectX)", view.normal_y_flip, true));
    }

    section(ui, "view3d-uvs", tr("UVs"), |ui| {
        set(app, "tiling", &repeats(ui, "Tiling", view.tiling));
        set(app, "physicalSize", &checkbox(ui, "Enable physical size from graph", view.physical_size, true));
        let [across, down] = view.uv_scale;
        send(app, &repeats(ui, "UV scale U", across), |across_now| json!({"uvScale": [across_now, down]}));
        send(app, &repeats(ui, "UV scale V", down), |down_now| json!({"uvScale": [across, down_now]}));
    });

    // The assigned outputs, by usage: a parameter with one shows where its image comes from
    let assigned: Vec<&str> = super::pinned_material::outputs(&app.view3d.pinned, &app.session).into_iter().map(|(usage, _)| usage).collect();
    let listed: Vec<&MaterialParameter> = PARAMETERS.iter().filter(|parameter| parameter.applies_to(view.shader)).collect();
    let groups: Vec<&str> = listed.iter().map(|parameter| parameter.group).fold(Vec::new(), |mut groups, name| {
        if !groups.contains(&name) {
            groups.push(name);
        }
        groups
    });

    for name in groups {
        section(ui, &format!("view3d-material-{name}"), tr(name), |ui| {
            for parameter in listed.iter().filter(|parameter| parameter.group == name) {
                let from_graph = parameter.usage.is_some_and(|usage| assigned.contains(&usage));
                parameter_row(app, ui, &view, index, parameter, from_graph);
            }

            if name == "Height" {
                set(app, "heightScaleFactor", &slider(ui, "Height scale", view.height_scale_factor(), View3d::HEIGHT_SCALE_FACTOR, None, 3, true));
                set(app, "heightLevel", &slider(ui, "Height level", view.height_level, View3d::HEIGHT_LEVEL, None, 2, true));
                set(app, "tessellation", &slider(ui, "Tessellation factor", view.tessellation, View3d::TESSELLATION, None, 0, true));
            }
        });
    }

    if listed.is_empty() {
        let _ = Text::new(tr("This shader has no parameters")).shade(Shade::Muted).show(ui);
    }
    Row::new().show(ui, |ui, _| {
        if Button::new(tr("Reset Common Parameters")).show(ui).clicked() {
            app.run("view.3d.resetMaterial", for_material(index, json!({"common": true})));
        }

        if Button::new(tr("Reset Material")).show(ui).clicked() {
            app.run("view.3d.resetMaterial", for_material(index, json!({})));

            // Every material shares the assigned outputs: only the default's reset clears them
            if index == 0 {
                app.run("view.3d.clear", json!({}));
            }
        }
    });
}

/// One material parameter: a check box that switches it on and its control. One fed by a graph
/// output shows that in place of the control, since the image replaces the value
fn parameter_row(app: &mut MaterialCraftApp, ui: &mut Ui, view: &View3d, index: usize, parameter: &MaterialParameter, from_graph: bool) {
    let enabled = !view.disabled.contains(parameter.id);
    let value = view.value(parameter.id).unwrap_or_else(|| parameter.kind.default());
    let name = trf("Use {group} {label}", &[("group", &tr(parameter.group)), ("label", &tr(parameter.label))]);

    let mut switched = EditEvents::default();
    let mut changed = EditEvents::default();

    // Match the row layout so the control gets the space left by the checkbox
    Row::new().show(ui, |ui, _| {
        Field::new(name.clone()).side(SideLabel::new().kind(LabelKind::Hidden)).sizing(Sizing::Content).show(ui, |ui, _| {
            switched = Checkbox::new(Bind::given(enabled)).tooltip(tr("Use this parameter; off reads as if the material had none")).show(ui).events;
        });
        Stack::new().fill_width().show(ui, |ui, _| {
            if !parameter.rendered {
                let _ = Text::new(tr("Stored with the state; this renderer does not show it")).role(TypeRole::Caption).shade(Shade::Muted).show(ui);
            }
            if from_graph {
                Field::new(tr(parameter.label)).enabled(enabled).show(ui, |ui, _| {
                    let _ = Icon::new(IconSpec::svg(IconId::new("flow-arrow"))).show(ui);
                    let _ = Text::new(tr("Graph output")).shade(Shade::Muted).show(ui);
                });
            } else {
                changed = parameter_control(app, ui, index, parameter, value, enabled);
            }
        });
    });
    send(app, &switched, |on| for_material(index, json!({"channels": {parameter.id: on}})));
    send(app, &changed, |value| for_material(index, json!({"material": {parameter.id: value}})));
}

/// The control of a material parameter, and its edits
fn parameter_control(
    app: &mut MaterialCraftApp,
    ui: &mut Ui,
    index: usize,
    parameter: &MaterialParameter,
    value: MaterialValue,
    enabled: bool,
) -> EditEvents<MaterialValue> {
    match (parameter.kind, value) {
        (ParameterKind::Slider { min, max, .. }, MaterialValue::Number(number)) => {
            slider(ui, parameter.label, number, min..=max, None, 2, enabled).map(MaterialValue::Number)
        }
        (ParameterKind::Level { .. }, MaterialValue::Number(number)) => {
            slider(ui, parameter.label, number, 0.0..=1.0, None, 2, enabled).map(MaterialValue::Number)
        }
        (ParameterKind::Color { .. }, MaterialValue::Color(color)) => color_row(app, ui, index, parameter.label, color, enabled).map(MaterialValue::Color),
        (ParameterKind::Toggle { .. }, MaterialValue::Toggle(on)) => checkbox(ui, parameter.label, on, enabled).map(MaterialValue::Toggle),
        _ => EditEvents::default(),
    }
}

#[cfg(test)]
mod tests {
    use egui_kittest::Harness;
    use egui_kittest::kittest::Queryable;

    use serde_json::json;

    use super::Subject;
    use crate::{MaterialCraftApp, UiState};

    #[test]
    fn material_color_hex_edits_store_linear_rgb() {
        use egui::{Event, Key, Modifiers, accesskit::Role};

        let mut app = MaterialCraftApp::headless(materialcraft_engine::new_session(), UiState::default());
        app.run("view.3d", json!({"material": {"baseColor": [0.1, 0.2, 0.3]}})).unwrap();
        let mut harness = Harness::builder()
            .with_size(egui::vec2(640.0, 800.0))
            .with_context_setup(|ctx| {
                MaterialCraftApp::install_headless_runtime(ctx, None).unwrap();
            })
            .build_ui_state(
                |ui, app: &mut MaterialCraftApp| {
                    let color = app.session.view3d.color("baseColor");
                    let events = super::color_row(app, ui, 0, "Color", color, true);
                    super::send(app, &events, |color| json!({"material": {"baseColor": color}}));
                },
                app,
            );
        harness.run();

        harness.get_by_role_and_label(Role::ColorWell, "Color").click();
        harness.run_steps(4);
        harness.get_by_label("Hex color").click();
        harness.run_steps(2);
        harness.key_press_modifiers(Modifiers::COMMAND, Key::A);
        harness.run_steps(2);
        harness.event(Event::Text("#808080".into()));
        harness.run_steps(2);
        harness.key_press(Key::Enter);
        harness.run_steps(4);

        let expected = materialcraft_engine::image::srgb_to_linear(128.0 / 255.0);

        assert!(harness.state().session.view3d.color("baseColor").iter().all(|value| (value - expected).abs() < 1e-6));
    }

    #[test]
    fn removing_or_replacing_an_inspected_material_does_not_select_its_successor() {
        use serde_json::json;

        let mut app = MaterialCraftApp::headless(materialcraft_engine::new_session(), UiState::default());
        let ctx = egui::Context::default();
        for name in ["Clay", "Metal", "Paint"] {
            app.run("view.3d.material.add", json!({"name": name})).unwrap();
        }
        app.view3d.material_index = 1;
        let remove = |index: usize| json!({"id": "view.3d.material.remove", "params": {"materialIndex": index}});

        let rejected = crate::control::handle(&mut app, &ctx, "command.run", &remove(9));

        assert!(rejected.get("error").is_some());
        assert_eq!(app.view3d.material_index, 1);

        let removed = crate::control::handle(&mut app, &ctx, "command.run", &remove(1));
        let edit = super::for_material(app.view3d.material_index, json!({"shader": "unlit"}));
        app.run("view.3d", edit).unwrap();

        assert!(removed.get("result").is_some());
        assert_eq!(app.session.view3d.shader, materialcraft_engine::geom::view::Shader::Unlit);
        assert_ne!(app.session.view3d.materials[0].shader, app.session.view3d.shader);

        app.view3d.material_index = 2;
        app.run("view.3d.material.remove", json!({"materialIndex": 1})).unwrap();

        assert_eq!(app.view3d.material_index, 0);

        app.run("view.3d.saveDefault", json!({})).unwrap();
        app.view3d.material_index = 1;
        app.run("view.3d.reset", json!({})).unwrap();

        assert_eq!(app.view3d.material_index, 0);
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn check_material_selection_after_activation(use_control: bool) {
        use serde_json::json;

        let mut app = MaterialCraftApp::headless(materialcraft_engine::new_session(), UiState::default());
        let other = app.session.document_id;
        app.run("view.3d.material.add", json!({"name": "Other paint"})).unwrap();
        app.run("file.newPackage", json!({"name": "Second"})).unwrap();
        app.run("view.3d.material.add", json!({"name": "Paint"})).unwrap();
        let active = app.session.document_id;
        app.view3d.material_index = 1;
        let ctx = egui::Context::default();

        let activate = |app: &mut MaterialCraftApp, document| {
            let params = json!({"document": document});
            if use_control {
                let reply = crate::control::handle(app, &ctx, "command.run", &json!({"id": "package.activate", "params": params}));
                assert_eq!(reply["ok"], true, "{reply}");
            } else {
                assert!(app.run("package.activate", params).is_some());
            }
        };

        activate(&mut app, active);
        assert_eq!(app.view3d.material_index, 1, "the active package still owns the selected material");

        activate(&mut app, other);
        assert_eq!(app.session.document_id, other);
        assert_eq!(app.session.view3d.materials.len(), 1);
        assert_eq!(app.view3d.material_index, 0, "the same slot now belongs to another material");
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn activating_the_active_package_keeps_the_selected_material() {
        check_material_selection_after_activation(false);
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn control_activation_of_the_active_package_keeps_the_selected_material() {
        check_material_selection_after_activation(true);
    }

    #[test]
    fn opening_a_graph_resets_material_selection_only_across_documents() {
        let mut app = app_with_selected_material();
        let first = app.session.document_id;
        app.run("file.newPackage", json!({"name":"Second"})).unwrap();
        app.run("view.3d.material.add", json!({"name": "Clay"})).unwrap();
        app.view3d.material_index = 1;

        app.run("graph.open", json!({"document": app.session.document_id, "graph": 0})).unwrap();

        assert_eq!(app.view3d.material_index, 1);

        app.run("graph.open", json!({"document": first, "graph": 0})).unwrap();

        assert_eq!(app.session.document_id, first);
        assert_eq!(app.session.view3d.materials.len(), 1);
        assert_eq!(app.view3d.material_index, 0);
    }

    fn app_with_selected_material() -> MaterialCraftApp {
        let mut app = MaterialCraftApp::headless(materialcraft_engine::new_session(), UiState::default());
        app.run("view.3d.material.add", json!({"name": "Paint"})).unwrap();
        app.view3d.material_index = 1;
        app
    }

    fn check_background_close_keeps_the_selected_material(close: impl FnOnce(&mut MaterialCraftApp, serde_json::Value)) {
        let mut app = MaterialCraftApp::headless(materialcraft_engine::new_session(), UiState::default());
        let background = app.session.document_id;
        app.run("file.newPackage", json!({"name": "Second"})).unwrap();
        app.run("view.3d.material.add", json!({"name": "Paint"})).unwrap();
        app.view3d.material_index = 1;
        let active = app.session.document_id;
        let default_shader = app.session.view3d.shader;

        close(&mut app, json!({"document": background, "discard": true}));
        let edit = super::for_material(app.view3d.material_index, json!({"shader": "unlit"}));
        app.run("view.3d", edit).unwrap();

        assert!(app.session.package(background).is_err());
        assert_eq!(app.session.document_id, active);
        assert_eq!(app.session.view3d.shader, default_shader, "the edit should leave the default material alone");
        assert_eq!(app.session.view3d.materials[0].shader, super::Shader::Unlit);
    }

    #[test]
    fn control_background_close_keeps_the_selected_material() {
        check_background_close_keeps_the_selected_material(|app, params| {
            let reply = crate::control::handle(app, &egui::Context::default(), "command.run", &json!({"id": "package.close", "params": params}));
            assert_eq!(reply["ok"], true, "{reply}");
        });
    }

    #[test]
    fn app_background_close_keeps_the_selected_material() {
        check_background_close_keeps_the_selected_material(|app, params| {
            app.run("package.close", params).unwrap();
        });
    }

    #[test]
    fn closing_the_active_package_clears_the_selected_material_when_a_package_takes_over() {
        let mut app = app_with_selected_material();
        let background = app.session.document_id;
        app.run("file.newPackage", json!({"name": "Second"})).unwrap();
        app.run("view.3d.material.add", json!({"name": "Clay"})).unwrap();
        app.view3d.material_index = 1;

        app.run("package.close", json!({"discard": true})).unwrap();

        assert_eq!(app.session.document_id, background);
        assert_eq!(app.view3d.material_index, 0, "the same slot belongs to another material");
    }

    #[test]
    fn closing_the_last_package_clears_the_selected_material() {
        let mut app = app_with_selected_material();

        app.run("package.close", json!({"discard": true})).unwrap();

        assert!(!app.session.has_package());
        assert_eq!(app.view3d.material_index, 0);
    }

    /// The 3D view's Camera page lays out inside the window: its part switcher, values and dropdown labels all show, each
    /// caption above its control.
    #[test]
    fn the_camera_page_fits_its_panel_and_labels_its_dropdowns() {
        let size = egui::vec2(1440.0, 900.0);
        let mut app = MaterialCraftApp::headless(materialcraft_engine::sample_session(), UiState::default());
        crate::view3d::inspect(&mut app, Subject::Camera);
        let mut harness = Harness::builder().with_size(size).build_eframe(|cc| {
            MaterialCraftApp::install_headless_runtime(&cc.egui_ctx, None).expect("runtime");
            app
        });
        harness.run_steps(6);
        for label in ["Renderer", "Focal Length (mm)", "Near Clip Plane", "Far Clip Plane", "Render width"] {
            for node in harness.query_all_by_label(label) {
                assert!(node.rect().max.x <= size.x, "{label} ends inside the window: {:?}", node.rect());
            }
        }
        // A dropdown's caption is painted above it (review on #347), so the box starts at the panel's edge with the
        // sliders, not past a caption beside it.
        let left = harness.query_all_by_label("Focal Length (mm)").map(|node| node.rect().min.x).fold(f32::INFINITY, f32::min);
        for label in ["Projection", "Background Type"] {
            let dropdown = harness.get_by_label(label).rect();
            assert!((dropdown.min.x - left).abs() < 2.0, "{label} starts at the panel's edge under its caption: {dropdown:?} from {left}");
        }
    }
}
