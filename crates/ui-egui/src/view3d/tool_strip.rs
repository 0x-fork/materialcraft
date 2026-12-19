//! The 3D view's tools and display helpers, in a single strip that scrolls when it runs out of room.

use std::num::NonZeroU8;
use std::ops::RangeInclusive;

use craft_behavior::IconId;
use craft_ui::bars::{Bar, BarKind};
use craft_ui::buttons::{ActiveLook, IconButton, ToggleButton};
use craft_ui::choice::Checkbox;
use craft_ui::contract::{Bind, BodyCx, Gap, PadEdges, PopupKind, Props as _, Remember as _, Scroll, Show as _, ShowContainer as _, Sizing};
use craft_ui::display::Divider;
use craft_ui::form::SliderField;
use craft_ui::layout::RowAlign;
use craft_ui::layout_components::{Row, Stack};
use craft_ui::popover::Popover;
use craft_ui::primitives::IconSpec;
use craft_ui::runtime::env::Env;
use craft_ui::style::GlyphRole;
use egui::Ui;
use materialcraft_engine::View3d;
use materialcraft_engine::geom::view::Background;
use serde_json::json;

use super::{Subject, Tool};
use crate::MaterialCraftApp;
use crate::i18n::tr;
use crate::viewport_toolbar::Toolbar;

const BUTTON_GAP_POINTS: f32 = 1.0;
const DIVIDER_SPAN_POINTS: f32 = 3.0;
const DIVIDER_STROKE_POINTS: f32 = 1.0;
const TOOL_BUTTON_COUNT: usize = 10;
const TOOL_DIVIDER_COUNT: usize = 2;
const HELPER_BUTTON_COUNT: usize = 6;
const MIN_GROUP_GAP_POINTS: f32 = 8.0;
const STRIP_BOTTOM_PADDING_POINTS: f32 = 4.0;
const STACKED_BAR_ROWS: NonZeroU8 = NonZeroU8::MIN.saturating_add(1);

/// Spare room pushes the display helpers to the far end of the strip.
fn group_gap(length_points: f32, button_pitch_points: f32, grip_side: f32) -> f32 {
    let buttons = (TOOL_BUTTON_COUNT + HELPER_BUTTON_COUNT) as f32 * button_pitch_points;
    let dividers = TOOL_DIVIDER_COUNT as f32 * DIVIDER_SPAN_POINTS;
    let used = grip_side + buttons + dividers + STRIP_BOTTOM_PADDING_POINTS;

    (length_points - used).max(MIN_GROUP_GAP_POINTS)
}

pub(super) fn floating_width(side: f32) -> f32 {
    (TOOL_BUTTON_COUNT + HELPER_BUTTON_COUNT + 2) as f32 * (side + BUTTON_GAP_POINTS)
}

pub(super) fn show(app: &mut MaterialCraftApp, ui: &mut Ui, vertical: bool) -> bool {
    let mut moving = false;
    let bar = Bar::new(tr("3D view tools"), BarKind::Tool).gap(Gap::None).pad_edges(PadEdges::Inline);
    let env = Env::of(ui);
    let pitch = env.tokens.size.control.md + BUTTON_GAP_POINTS;
    let length = if vertical { ui.available_height() } else { ui.available_width() - 2.0 * env.tokens.space.pad.control };
    let gap = group_gap(length, pitch, craft_ui::style::StyleCx::of_env(ui.ctx(), &env).control_of(craft_theme::ControlSize::Md).icon);
    if !vertical {
        let _ = bar.show(ui, |ui, body| {
            moving = Toolbar::Tools.grip(ui, &mut app.ui.view_toolbars);
            tools(app, ui, body);
            if !app.view3d.display_tools_hidden {
                ui.add_space(gap);
                helpers(app, ui);
            }
        });
        return moving;
    }

    // A stacked bar keeps arrow-key focus moving between buttons in the column
    let bar = bar.rows(STACKED_BAR_ROWS).sizing(Sizing::FillHeight);
    let _ = bar.show(ui, |ui, _| {
        Row::new().fill_width().align(RowAlign::Center).show(ui, |ui, _| {
            moving = Toolbar::Tools.grip(ui, &mut app.ui.view_toolbars);
        });
        let _ = Stack::new().gap(Gap::None).sizing(Sizing::FillHeight).scroll(Scroll::vertical().overlay()).show(ui, |ui, body| {
            tools(app, ui, body);
            if !app.view3d.display_tools_hidden {
                ui.add_space(gap);
                helpers(app, ui);
            }
        });
    });
    moving
}

/// The upper group: the scene browser, the tools, and what lights and raises the mesh
fn tools(app: &mut MaterialCraftApp, ui: &mut Ui, body: &mut BodyCx<'_>) {
    let browser = app.view3d.scene_browser;
    if toggle(ui, "tree-view-fill", "Scene browser", browser) {
        app.view3d.scene_browser = !browser;
    }

    rule(ui);

    if toggle(ui, "cursor-fill", "Select: click the mesh (Shift+click with any tool)", app.view3d.selection_tool) {
        super::fired(app, ui.ctx(), "view3d.tool.select");
    }
    tool(app, ui, "video-camera-fill", "Camera: drag to orbit, pan and zoom", Tool::Camera);
    let environment_shown = app.session.view3d.background == Background::Environment;
    if toggle(ui, "image-fill", "Show environment as background", environment_shown) {
        let background = if environment_shown {
            app.view3d.previous_background
        } else {
            app.view3d.previous_background = app.session.view3d.background;
            Background::Environment
        };
        app.run("view.3d", json!({"background": background.id()}));
    }

    let light_tool = if app.view3d.active_light() == 1 { "Light: drag to move Point Light 2" } else { "Light: drag to move Point Light 1 once created" };
    tool(app, ui, "lightbulb-fill", light_tool, Tool::Light);

    rule(ui);
    if action(ui, "gear-bold", "Edit the Renderer properties", None).clicked() {
        super::inspect(app, Subject::Renderer);
    }

    let gpu = app.viewport_gpu_available();
    if toggle_available(ui, "gradient-fill", "Enable path tracer", gpu && app.session.view3d.path_tracer, gpu) {
        app.run("view.3d", json!({"pathTracer": !app.session.view3d.path_tracer}));
    }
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

fn icon(name: &'static str) -> IconSpec<'static> {
    IconSpec::svg(IconId::new(name))
}

/// The rule between two groups of the strip
fn rule(ui: &mut Ui) {
    let divider = if ui.layout().main_dir().is_horizontal() { Divider::vertical() } else { Divider::horizontal() };
    divider.show(ui);
    ui.add_space(DIVIDER_SPAN_POINTS - DIVIDER_STROKE_POINTS);
}

/// A button that acts or opens a popup, named and tooltipped `name`
fn action(ui: &mut Ui, glyph: &'static str, name: &'static str, dialog_open: Option<bool>) -> egui::Response {
    let mut button = IconButton::new(icon(glyph)).label(tr(name)).tooltip(tr(name)).glyphs(GlyphRole::ToolRail);
    if let Some(open) = dialog_open {
        button = button.popup(PopupKind::Dialog).expanded(open);
    }
    let response = button.show(ui).response;
    ui.add_space(BUTTON_GAP_POINTS);
    response
}

/// A button that is on or off, named and tooltipped `name`; true when this pass switched it
fn toggle(ui: &mut Ui, glyph: &'static str, name: &'static str, on: bool) -> bool {
    toggle_available(ui, glyph, name, on, true)
}

fn toggle_available(ui: &mut Ui, glyph: &'static str, name: &'static str, on: bool, available: bool) -> bool {
    let mut value = on;
    ToggleButton::new(tr(name), Bind::bound(&mut value))
        .icon(icon(glyph))
        .icon_only()
        .active_look(ActiveLook::Pressed)
        .enabled(available)
        .tooltip(tr(if available { name } else { "Requires GPU viewport rendering" }))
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
    let button = action(ui, "seal-bold", "Displacement", Some(open));
    if button.clicked() {
        open = !open;
    }
    ui.input(|input| {
        if input.has_accesskit_action_request(button.id, egui::accesskit::Action::Expand) {
            open = true;
        } else if input.has_accesskit_action_request(button.id, egui::accesskit::Action::Collapse) {
            open = false;
        }
    });

    let _ = Popover::new(tr("Displacement"), Bind::bound(&mut open)).opened_by(&button).show(ui, |ui, _| {
        let view = &app.session.view3d;
        let raise = Checkbox::new(Bind::given(view.displacement)).label(tr("Raise the mesh by the height output")).show(ui);
        if let Some(&enabled) = raise.events.value() {
            app.run("view.3d", json!({"displacement": enabled}));
        }

        let height_scale = f64::from(app.session.view3d.height_scale_factor());
        let scale = SliderField::new(tr("Height scale"), Bind::given(height_scale), wide(View3d::HEIGHT_SCALE_FACTOR)).typed_decimals(3).show(ui);
        if let Some(&value) = scale.events.value() {
            app.run("view.3d", json!({"heightScaleFactor": value as f32}));
        }

        let height_level = f64::from(app.session.view3d.height_level);
        let level = SliderField::new(tr("Height level"), Bind::given(height_level), wide(View3d::HEIGHT_LEVEL)).typed_decimals(2).show(ui);
        if let Some(&value) = level.events.value() {
            app.run("view.3d", json!({"heightLevel": value as f32}));
        }

        let subdivisions = f64::from(app.session.view3d.tessellation);
        let tessellation =
            SliderField::new(tr("Tessellation factor"), Bind::given(subdivisions), wide(View3d::TESSELLATION)).step(1.0).typed_decimals(0).show(ui);
        if let Some(&value) = tessellation.events.value() {
            app.run("view.3d", json!({"tessellation": value.round() as f32}));
        }
    });
    *body.memory_at::<bool>("displacement") = open;
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A short rail scrolls with a small gap. A tall rail leaves extra room between the two groups.
    #[test]
    fn the_gap_grows_only_when_both_groups_fit() {
        let pitch = 25.0;
        let grip = 16.0;
        assert_eq!(group_gap(150.0, pitch, grip), group_gap(300.0, pitch, grip));
        assert!(group_gap(600.0, pitch, grip) > group_gap(300.0, pitch, grip));
        assert_eq!(group_gap(700.0, pitch, grip) - group_gap(600.0, pitch, grip), 100.0);
    }
}
