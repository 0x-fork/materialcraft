//! Opening resource pickers from node properties.

use std::sync::Arc;

use crate::{MaterialCraftApp, UiState};
use craft_host::{PickKind, Picked, ScriptedFiles};
use egui::accesskit::Role;
use egui_kittest::Harness;
use egui_kittest::kittest::{By, Queryable};
use serde_json::json;

/// The panel's width, as narrow as a docked Properties panel usually is.
const WIDTH: f32 = 320.0;

/// The Properties panel showing what `app` inspects. Set `MC_SNAPSHOT_DIR` to also render it to `<dir>/properties-<name>.png`.
fn panel(app: MaterialCraftApp, name: &str) -> Harness<'static, MaterialCraftApp> {
    let mut harness = Harness::builder()
        .with_size(egui::vec2(WIDTH, 1600.0))
        .with_pixels_per_point(1.0)
        .with_context_setup(super::input::install_decimal_point_runtime)
        .build_ui_state(|ui, app: &mut MaterialCraftApp| super::show(app, ui), app);

    harness.run();

    if let Some(dir) = std::env::var_os("MC_SNAPSHOT_DIR") {
        let image = harness.render().expect("render");
        image.save(std::path::Path::new(&dir).join(format!("properties-{name}.png"))).expect("save");
    }

    harness
}

fn verify_resource_picker(node_definition: &str, import_label: &str, other_label: &str, expected_extension: &str, other_extension: &str) {
    let files = Arc::new(ScriptedFiles::held());
    let mut app = MaterialCraftApp::headless(materialcraft_engine::new_session(), UiState::default());
    app.host = Arc::new(app.host.with_files(files.clone()));
    let id = app.run("graph.node.add", json!({"def": node_definition})).unwrap()["id"].as_u64().unwrap();
    app.run("graph.select", json!({"ids": [id]})).unwrap();
    let mut harness = panel(app, node_definition);
    let button = |label| By::new().role(Role::Button).label(crate::i18n::tr(label));

    harness.get(button(import_label)).focus();
    harness.run();
    assert!(harness.get(button(import_label)).is_focused());
    assert!(harness.query(button(other_label)).is_none());

    harness.key_press(egui::Key::Enter);
    harness.run();

    let requests = files.requests();
    let [request] = requests.as_slice() else { panic!("expected one file picker, got {requests:?}") };

    let mut extensions = request.filters.iter().flat_map(|filter| &filter.extensions);
    assert_eq!(request.kind, PickKind::Open);
    assert!(extensions.clone().any(|extension| extension == expected_extension), "{request:?}");
    assert!(!extensions.any(|extension| extension == other_extension), "{request:?}");

    assert!(files.answer(Picked::Cancelled).is_some());
    crate::native_dialogs::poll(harness.state_mut());
    assert!(!crate::native_dialogs::pending(harness.state()));
}

#[test]
fn svg_resource_picker_opens_an_svg_file_dialog() {
    verify_resource_picker("svg", "Import SVG...", "Import bitmap...", "svg", "png");
}

#[test]
fn bitmap_resource_picker_opens_a_bitmap_file_dialog() {
    verify_resource_picker("bitmap", "Import bitmap...", "Import SVG...", "png", "svg");
}

/// The Properties panel for a node of `def` in a material graph.
fn node_of(def: &str) -> Harness<'static, MaterialCraftApp> {
    let mut app = MaterialCraftApp::headless(materialcraft_engine::new_session(), UiState::default());
    let id = app.run("graph.node.add", json!({"def": def})).unwrap()["id"].as_u64().unwrap();
    app.run("graph.select", json!({"ids": [id]})).unwrap();
    panel(app, def)
}

#[test]
fn the_value_input_shows_its_default_in_a_group_without_an_image_usage() {
    let harness = node_of("input_value");
    assert!(harness.query_all_by_label("Value").count() > 0, "the default value sits in a Value group");
    assert!(harness.query_all_by_label("Default value").count() > 0, "the default value row is shown");
    assert!(harness.query_all_by_label("Component Usage").count() == 0, "an image usage does not apply to a value");
    assert!(harness.query_all_by_label("Specific parameters").count() == 0, "the identifier sits in the Value group, not in a second one");
}

#[test]
fn a_value_input_shows_no_image_base_parameters() {
    assert!(node_of("transformation").query_all_by_label("Base parameters").count() > 0, "an image node shows its base parameters");
    assert!(node_of("input_value").query_all_by_label("Base parameters").count() == 0, "a value input makes no image");
}

/// The Properties panel for a node of `def` in a material graph.
fn node_of(def: &str) -> Harness<'static, MaterialCraftApp> {
    let mut app = MaterialCraftApp::headless(materialcraft_engine::new_session(), UiState::default());
    let id = app.run("graph.node.add", json!({"def": def})).unwrap()["id"].as_u64().unwrap();
    app.run("graph.select", json!({"ids": [id]})).unwrap();
    panel(app, def)
}

#[test]
fn a_dot_shows_no_image_base_parameters() {
    assert!(node_of("transformation").query_all_by_label("Base parameters").count() > 0, "an image node shows its base parameters");
    assert!(node_of("dot").query_all_by_label("Base parameters").count() == 0, "a reroute makes no image of its own");
}
