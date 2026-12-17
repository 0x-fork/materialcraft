//! The strip of tools down the left side of the 3D view: the scene browser, the tools, what lights and raises the
//! mesh, and at the bottom the helpers drawn over it. A view too short for both groups folds the helpers behind a
//! button.

use std::num::NonZeroU8;
use std::ops::RangeInclusive;

use craft_behavior::IconId;
use craft_ui::bars::{Bar, BarKind};
use craft_ui::buttons::{ActiveLook, IconButton, ToggleButton};
use craft_ui::choice::Checkbox;
use craft_ui::contract::{Bind, BodyCx, Gap, PadEdges, PopupKind, Props as _, Remember as _, Scroll, Show as _, ShowContainer as _, Sizing};
use craft_ui::display::Divider;
use craft_ui::form::SliderField;
use craft_ui::layout_components::{Row, Stack};
use craft_ui::popover::Popover;
use craft_ui::primitives::IconSpec;
use craft_ui::runtime::env::Env;
use craft_ui::style::GlyphRole;
use egui::Ui;
use materialcraft_engine::View3d;
use materialcraft_engine::geom::view::Background;
use serde_json::json;

use super::{Subject, Tool, grip};
use crate::MaterialCraftApp;
use crate::i18n::tr;

const BUTTON_GAP_POINTS: f32 = 1.0;
const GRIP_TOP_PADDING_POINTS: f32 = 6.0;
const DIVIDER_SPAN_POINTS: f32 = 3.0;
const DIVIDER_STROKE_POINTS: f32 = 1.0;
const TOOL_BUTTON_COUNT: usize = 10;
const TOOL_DIVIDER_COUNT: usize = 2;
const HELPER_BUTTON_COUNT: usize = 6;
const MIN_GROUP_GAP_POINTS: f32 = 8.0;
const STRIP_BOTTOM_PADDING_POINTS: f32 = 4.0;
const STACKED_BAR_ROWS: NonZeroU8 = NonZeroU8::MIN.saturating_add(1);

/// The gap between the tool groups, or `None` when the lower group does not fit
fn group_gap(height_points: f32, button_pitch_points: f32) -> Option<f32> {
    let buttons = (TOOL_BUTTON_COUNT + HELPER_BUTTON_COUNT) as f32 * button_pitch_points;
    let dividers = TOOL_DIVIDER_COUNT as f32 * DIVIDER_SPAN_POINTS;
    let used = GRIP_TOP_PADDING_POINTS + grip::LENGTH + buttons + dividers + STRIP_BOTTOM_PADDING_POINTS;

    Some(height_points - used).filter(|gap| *gap >= MIN_GROUP_GAP_POINTS)
}

pub(super) fn show(app: &mut MaterialCraftApp, ui: &mut Ui) {
    let button_side = Env::of(ui).tokens.size.control.md;
    let gap = group_gap(ui.available_height(), button_side + BUTTON_GAP_POINTS).filter(|_| !app.view3d.display_tools_hidden);

    // A stacked bar keeps arrow-key focus moving between buttons in the column
    let bar = Bar::new(tr("3D view tools"), BarKind::Tool).rows(STACKED_BAR_ROWS).gap(Gap::None).pad_edges(PadEdges::Inline).sizing(Sizing::FillHeight);
    let _ = bar.show(ui, |ui, _| {
        let _ = Stack::new().gap(Gap::None).sizing(Sizing::FillHeight).scroll(Scroll::vertical().overlay()).show(ui, |ui, body| {
            ui.add_space(GRIP_TOP_PADDING_POINTS);
            grip::over(ui, button_side);
            tools(app, ui, body);
            match gap {
                Some(gap) => {
                    ui.add_space(gap);
                    helpers(app, ui);
                }
                None => folded_helpers(app, ui, body),
            }
        });
    });
}

/// The upper group: the scene browser, the tools, and what lights and raises the mesh
fn tools(app: &mut MaterialCraftApp, ui: &mut Ui, body: &mut BodyCx<'_>) {
    let browser = app.view3d.scene_browser;
    if toggle(ui, "tree-view-fill", "Scene browser", browser) {
        app.view3d.scene_browser = !browser;
    }

    rule(ui);

    tool(app, ui, "cursor-fill", "Select: click the mesh (Shift+click with any tool)", Tool::Select);
    tool(app, ui, "video-camera-fill", "Camera: drag to orbit, pan and zoom", Tool::Camera);
    let environment_shown = app.session.view3d.background == Background::Environment;
    if toggle(ui, "image-fill", "Show environment as background", environment_shown) {
        let background = if environment_shown { View3d::default().background } else { Background::Environment };
        app.run("view.3d", json!({"background": background.id()}));
    }

    tool(app, ui, "lightbulb-fill", "Light: drag to move the first point light, which switches it on", Tool::Light);
    rule(ui);

    if action(ui, "gear-bold", "Edit the Renderer properties", None).clicked() {
        super::inspect(app, Subject::Renderer);
    }

    setting(app, ui, "gradient-fill", "Enable path tracer", "pathTracer", |view| view.path_tracer);
    setting(app, ui, "subtract-fill", "Enable shadows", "shadows", |view| view.shadows);
    setting(app, ui, "ball-on-ground", "Enable ground plane", "groundPlane", |view| view.ground_plane);
    displacement(app, ui, body);
}

/// The lower group: the helpers drawn over the mesh
fn helpers(app: &mut MaterialCraftApp, ui: &mut Ui) {
    setting(app, ui, "wire-quad", "Wireframe", "wireframe", |view| view.wireframe);
    setting(app, ui, "boxed-cube", "Bounding box", "boundingBox", |view| view.bounding_box);
    setting(app, ui, "clear-cube", "Backface culling", "backfaceCulling", |view| view.backface_culling);
    setting(app, ui, "floor-grid", "Grid", "grid", |view| view.show_grid);
    setting(app, ui, "vector-three-bold", "Axis", "axis", |view| view.show_axis);
    setting(app, ui, "chart-bar-fill", "Scene stats", "sceneStats", |view| view.scene_stats);
}

/// The lower group folded to a button that opens it beside the strip, where it stays open while it is used
fn folded_helpers(app: &mut MaterialCraftApp, ui: &mut Ui, body: &mut BodyCx<'_>) {
    let mut open = *body.memory_at::<bool>("helpers");
    let button = action(ui, "caret-double-right-bold", "Display settings", Some(PopupKind::Dialog));
    if button.clicked() {
        open = !open;
    }
    let _ = Popover::new(tr("Display settings"), Bind::bound(&mut open)).opened_by(&button).show(ui, |ui, _| {
        let _ = Row::new().gap(Gap::Tight).show(ui, |ui, _| helpers(app, ui));
    });
    *body.memory_at::<bool>("helpers") = open;
}

fn icon(name: &'static str) -> IconSpec<'static> {
    IconSpec::svg(IconId::new(name))
}

/// The rule between two groups of the strip
fn rule(ui: &mut Ui) {
    Divider::horizontal().show(ui);
    ui.add_space(DIVIDER_SPAN_POINTS - DIVIDER_STROKE_POINTS);
}

/// A button that acts or opens a popup, named and tooltipped `name`
fn action(ui: &mut Ui, glyph: &'static str, name: &'static str, popup: Option<PopupKind>) -> egui::Response {
    let mut button = IconButton::new(icon(glyph)).label(tr(name)).tooltip(tr(name)).glyphs(GlyphRole::ToolRail);
    if let Some(popup) = popup {
        button = button.popup(popup);
    }
    let response = button.show(ui).response;
    ui.add_space(BUTTON_GAP_POINTS);
    response
}

/// A button that is on or off, named and tooltipped `name`; true when this pass switched it
fn toggle(ui: &mut Ui, glyph: &'static str, name: &'static str, on: bool) -> bool {
    let mut value = on;
    ToggleButton::new(tr(name), Bind::bound(&mut value))
        .icon(icon(glyph))
        .icon_only()
        .active_look(ActiveLook::Pressed)
        .tooltip(tr(name))
        .glyphs(GlyphRole::ToolRail)
        .show(ui);
    ui.add_space(BUTTON_GAP_POINTS);
    value != on
}

/// A button that makes `tool` the one dragging uses
fn tool(app: &mut MaterialCraftApp, ui: &mut Ui, glyph: &'static str, name: &'static str, tool: Tool) {
    if toggle(ui, glyph, name, app.view3d.tool == tool) {
        app.view3d.tool = tool;
    }
}

/// A toggle button for one boolean `view.3d` setting
fn setting(app: &mut MaterialCraftApp, ui: &mut Ui, glyph: &'static str, name: &'static str, parameter: &str, enabled: impl FnOnce(&View3d) -> bool) {
    let on = enabled(&app.session.view3d);
    if toggle(ui, glyph, name, on) {
        app.run("view.3d", json!({parameter: !on}));
    }
}

fn wide(range: RangeInclusive<f32>) -> RangeInclusive<f64> {
    f64::from(*range.start())..=f64::from(*range.end())
}

/// The button that opens the displacement sliders: how far the height output raises the mesh,
/// which height stays on the surface and how finely the mesh is subdivided
fn displacement(app: &mut MaterialCraftApp, ui: &mut Ui, body: &mut BodyCx<'_>) {
    let mut open = *body.memory_at::<bool>("displacement");
    let button = action(ui, "seal-bold", "Displacement", Some(PopupKind::Dialog));
    if button.clicked() {
        open = !open;
    }

    let _ = Popover::new(tr("Displacement"), Bind::bound(&mut open)).opened_by(&button).show(ui, |ui, _| {
        let view = &app.session.view3d;
        let raise = Checkbox::new(Bind::given(view.displacement)).label(tr("Raise the mesh by the height output")).show(ui);
        if let Some(&enabled) = raise.events.value() {
            app.run("view.3d", json!({"displacement": enabled}));
        }

        let height_scale = f64::from(app.session.view3d.height_scale);
        let scale = SliderField::new(tr("Height scale"), Bind::given(height_scale), wide(View3d::HEIGHT_SCALE)).typed_decimals(3).show(ui);
        if let Some(&value) = scale.events.value() {
            app.run("view.3d", json!({"heightScale": value as f32}));
        }

        let height_level = f64::from(app.session.view3d.height_level);
        let level = SliderField::new(tr("Height level"), Bind::given(height_level), 0.0..=1.0).typed_decimals(2).show(ui);
        if let Some(&value) = level.events.value() {
            app.run("view.3d", json!({"heightLevel": value as f32}));
        }

        let subdivisions = f64::from(app.session.view3d.tessellation);
        let tessellation = SliderField::new(tr("Tessellation"), Bind::given(subdivisions), wide(View3d::TESSELLATION)).step(1.0).typed_decimals(0).show(ui);
        if let Some(&value) = tessellation.events.value() {
            app.run("view.3d", json!({"tessellation": value.round() as f32}));
        }
    });
    *body.memory_at::<bool>("displacement") = open;
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Guards that the lower group shows only where the whole strip fits, pushed to the bottom
    #[test]
    fn a_short_strip_folds_its_lower_group() {
        let button_pitch = 25.0;
        let buttons = (TOOL_BUTTON_COUNT + HELPER_BUTTON_COUNT) as f32 * button_pitch;
        assert_eq!(group_gap(buttons, button_pitch), None);

        let (tall, taller) = (group_gap(600.0, button_pitch).unwrap(), group_gap(700.0, button_pitch).unwrap());
        assert_eq!(taller - tall, 100.0, "the room between the groups takes what the buttons leave");
        assert!(buttons + tall < 600.0);
    }
}
