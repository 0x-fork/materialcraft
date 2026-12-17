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

/// The clear line between two buttons, in points
const SEAM: f32 = 1.0;
/// The room above the grip
const HEAD: f32 = 6.0;
/// The rule between two groups with the clear line on each side of it
const RULE: f32 = 3.0;
/// The buttons and the rules of the upper group, which always shows
const TOOLS: (usize, usize) = (10, 2);
/// The buttons of the lower group
const HELPERS: usize = 6;
/// The least room that parts the two groups, and the room under the lower one
const PART: f32 = 8.0;
const FOOT: f32 = 4.0;

/// The room between the two groups of a strip `height` high whose buttons stand `pitch` apart, or `None` when the
/// lower group does not fit under the upper one
fn parting(height: f32, pitch: f32) -> Option<f32> {
    let used = HEAD + grip::LENGTH + (TOOLS.0 + HELPERS) as f32 * pitch + TOOLS.1 as f32 * RULE + FOOT;
    Some(height - used).filter(|room| *room >= PART)
}

pub(super) fn show(app: &mut MaterialCraftApp, ui: &mut Ui) {
    let side = Env::of(ui).tokens.size.control.md;
    let parting = parting(ui.available_height(), side + SEAM).filter(|_| !app.view3d.display_tools_hidden);

    // A bar of several rows stands its members one under another, and keeps the arrow keys moving between them
    let rows = NonZeroU8::MIN.saturating_add(1);
    let bar = Bar::new(tr("3D view tools"), BarKind::Tool).rows(rows).gap(Gap::None).pad_edges(PadEdges::Inline).sizing(Sizing::FillHeight);
    let _ = bar.show(ui, |ui, _| {
        let _ = Stack::new().gap(Gap::None).sizing(Sizing::FillHeight).scroll(Scroll::vertical().overlay()).show(ui, |ui, body| {
            ui.add_space(HEAD);
            grip::over(ui, side);
            tools(app, ui, body);
            match parting {
                Some(room) => {
                    ui.add_space(room);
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
    let view = app.session.view3d.clone();
    let environment_shown = view.background == Background::Environment;
    if toggle(ui, "image-fill", "Show environment as background", environment_shown) {
        let background = if environment_shown { View3d::default().background } else { Background::Environment };
        app.run("view.3d", json!({"background": background.id()}));
    }
    tool(app, ui, "lightbulb-fill", "Light: drag to move the first point light, which switches it on", Tool::Light);
    rule(ui);

    if action(ui, "gear-bold", "Edit the Renderer properties", None).clicked() {
        super::inspect(app, Subject::Renderer);
    }
    setting(app, ui, "gradient-fill", "Enable path tracer", "pathTracer", view.path_tracer);
    setting(app, ui, "subtract-fill", "Enable shadows", "shadows", view.shadows);
    setting(app, ui, "ball-on-ground", "Enable ground plane", "groundPlane", view.ground_plane);
    displacement(app, ui, body, &view);
}

/// The lower group: the helpers drawn over the mesh
fn helpers(app: &mut MaterialCraftApp, ui: &mut Ui) {
    let view = app.session.view3d.clone();
    setting(app, ui, "wire-quad", "Wireframe", "wireframe", view.wireframe);
    setting(app, ui, "boxed-cube", "Bounding box", "boundingBox", view.bounding_box);
    setting(app, ui, "clear-cube", "Backface culling", "backfaceCulling", view.backface_culling);
    setting(app, ui, "floor-grid", "Grid", "grid", view.show_grid);
    setting(app, ui, "vector-three-bold", "Axis", "axis", view.show_axis);
    setting(app, ui, "chart-bar-fill", "Scene stats", "sceneStats", view.scene_stats);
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
    ui.add_space(RULE - 1.0);
}

/// A button that acts or opens a popup, named and tooltipped `name`
fn action(ui: &mut Ui, glyph: &'static str, name: &'static str, popup: Option<PopupKind>) -> egui::Response {
    let mut button = IconButton::new(icon(glyph)).label(tr(name)).tooltip(tr(name)).glyphs(GlyphRole::ToolRail);
    if let Some(popup) = popup {
        button = button.popup(popup);
    }
    let response = button.show(ui).response;
    ui.add_space(SEAM);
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
    ui.add_space(SEAM);
    value != on
}

/// A button that makes `tool` the one dragging uses
fn tool(app: &mut MaterialCraftApp, ui: &mut Ui, glyph: &'static str, name: &'static str, tool: Tool) {
    if toggle(ui, glyph, name, app.view3d.tool == tool) {
        app.view3d.tool = tool;
    }
}

/// A toggle button for one boolean `view.3d` setting
fn setting(app: &mut MaterialCraftApp, ui: &mut Ui, glyph: &'static str, name: &'static str, parameter: &str, on: bool) {
    if toggle(ui, glyph, name, on) {
        app.run("view.3d", json!({parameter: !on}));
    }
}

fn wide(range: RangeInclusive<f32>) -> RangeInclusive<f64> {
    f64::from(*range.start())..=f64::from(*range.end())
}

/// The button that opens the displacement sliders: how far the height output raises the mesh,
/// which height stays on the surface and how finely the mesh is subdivided
fn displacement(app: &mut MaterialCraftApp, ui: &mut Ui, body: &mut BodyCx<'_>, view: &View3d) {
    let mut open = *body.memory_at::<bool>("displacement");
    let button = action(ui, "seal-bold", "Displacement", Some(PopupKind::Dialog));
    if button.clicked() {
        open = !open;
    }
    let _ = Popover::new(tr("Displacement"), Bind::bound(&mut open)).opened_by(&button).show(ui, |ui, _| {
        let raise = Checkbox::new(Bind::given(view.displacement)).label(tr("Raise the mesh by the height output")).show(ui);
        if let Some(&enabled) = raise.events.value() {
            app.run("view.3d", json!({"displacement": enabled}));
        }
        let scale = SliderField::new(tr("Height scale"), Bind::given(f64::from(view.height_scale)), wide(View3d::HEIGHT_SCALE)).typed_decimals(3).show(ui);
        if let Some(&value) = scale.events.value() {
            app.run("view.3d", json!({"heightScale": value as f32}));
        }
        let level = SliderField::new(tr("Height level"), Bind::given(f64::from(view.height_level)), 0.0..=1.0).typed_decimals(2).show(ui);
        if let Some(&value) = level.events.value() {
            app.run("view.3d", json!({"heightLevel": value as f32}));
        }
        let tessellation =
            SliderField::new(tr("Tessellation"), Bind::given(f64::from(view.tessellation)), wide(View3d::TESSELLATION)).step(1.0).typed_decimals(0).show(ui);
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
        let pitch = 25.0;
        let buttons = (TOOLS.0 + HELPERS) as f32 * pitch;
        assert_eq!(parting(buttons, pitch), None);

        let (tall, taller) = (parting(600.0, pitch).unwrap(), parting(700.0, pitch).unwrap());
        assert_eq!(taller - tall, 100.0, "the room between the groups takes what the buttons leave");
        assert!(buttons + tall < 600.0);
    }
}
