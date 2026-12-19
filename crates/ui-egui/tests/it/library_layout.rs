//! Finding entries and organising folders and filters in the Library.

use egui::accesskit::Role;
use egui::vec2;
use egui_kittest::Harness;
use egui_kittest::kittest::{By, Queryable};
use materialcraft_ui_egui::docking::{Dock, default_workspace};
use materialcraft_ui_egui::{MaterialCraftApp, UiState};

fn harness_with(state: UiState) -> Harness<'static, MaterialCraftApp> {
    let app = MaterialCraftApp::headless(materialcraft_engine::new_session(), state);
    let mut harness = Harness::builder().with_size(vec2(1440.0, 900.0)).with_pixels_per_point(1.0).build_eframe(|cc| {
        MaterialCraftApp::install_headless_runtime(&cc.egui_ctx, None).expect("runtime");
        app
    });
    harness.run_steps(6);
    harness
}

/// Replaces the first number of `value` that is `from` with `to`.
fn retune(value: &mut serde_json::Value, from: f64, to: f64) -> bool {
    match value {
        serde_json::Value::Number(number) if number.as_f64().is_some_and(|v| (v - from).abs() < 1e-4) => {
            *value = serde_json::json!(to);
            true
        }
        serde_json::Value::Array(items) => items.iter_mut().any(|item| retune(item, from, to)),
        serde_json::Value::Object(map) => map.values_mut().any(|item| retune(item, from, to)),
        _ => false,
    }
}

/// The default docking with the left column widened to more than half the window, so the Library is as wide as the
/// reference's.
fn wide_harness() -> Harness<'static, MaterialCraftApp> {
    let mut layout = serde_json::to_value(default_workspace()).expect("workspace");

    assert!(retune(&mut layout, 0.15, 0.6), "the default left column ratio is 0.15");

    let mut state = UiState::default();
    state.dock = Dock::from_value(layout);
    harness_with(state)
}

/// Whether the library's tiles hold an entry whose name starts with `label` (a tile's name carries its badges).
fn shows(harness: &Harness<'static, MaterialCraftApp>, label: &str) -> bool {
    harness.get(By::new().label("Library entries")).query_all(By::new().label_contains(label)).next().is_some()
}

/// Add folder puts an open folder at the end of the tree, selected, with the editor strip showing it; Add a new
/// filter puts a filter in it whose one rule keeps every entry until a value narrows it; Remove in the row menu takes
/// the filter away and selects the row before it.
#[test]
fn the_tree_toolbar_adds_a_folder_and_a_filter_that_the_strip_edits() {
    let mut harness = wide_harness();

    harness.get(By::new().role(Role::Button).label("Add folder")).click();
    harness.run_steps(4);
    let folder = harness.state().ui.library_category.clone();

    assert!(folder.starts_with(materialcraft_ui_egui::library::USER_PREFIX), "the new folder is selected: {folder}");
    assert!(harness.query(By::new().role(Role::TreeItem).label("Folder 1")).is_some());
    assert!(harness.query(By::new().role(Role::Button).label("Close editor")).is_some(), "the strip shows the new folder");

    harness.get(By::new().role(Role::Button).label("Add a new filter")).click();
    harness.run_steps(4);

    let filter = harness.state().ui.library_category.clone();
    let parent = harness.state().ui.library_user.get(&filter).map(|item| item.parent.clone());

    assert_eq!(parent.as_deref(), Some(folder.as_str()), "the filter goes in the selected folder");
    assert!(shows(&harness, "Absolute"), "an empty rule keeps every entry");

    if let Some(rule) = harness.state_mut().ui.library_user.rules_mut(&filter).and_then(|rules| rules.first_mut()) {
        rule.value = "blur".into();
    }
    harness.run_steps(4);

    assert!(shows(&harness, "Blur"), "Base Name contains blur keeps Blur");
    assert!(!shows(&harness, "Absolute"), "and drops Absolute");

    let (row, tree) = (harness.get(By::new().role(Role::TreeItem).label("Filter")).rect(), harness.get(By::new().label("Library categories")).rect());
    assert!(tree.intersects(row), "the new filter is scrolled into view: {row:?} in {tree:?}");

    harness.get(By::new().role(Role::TreeItem).label("Filter")).scroll_to_me();
    harness.run_steps(2);
    harness.get(By::new().role(Role::TreeItem).label("Filter")).click_secondary();
    harness.run_steps(3);
    harness.get(By::new().role(Role::MenuItem).label("Remove")).click();
    harness.run_steps(4);

    assert!(harness.state().ui.library_user.get(&filter).is_none(), "Remove takes the filter away");
    assert_eq!(harness.state().ui.library_category, folder, "the row before it is selected");
}

/// Filter by type keeps the entries of the checked graph types from the whole library, leaving the category.
#[test]
fn filter_by_type_keeps_the_checked_graph_types() {
    let mut state = UiState::default();
    state.library_category = "Atomic nodes".into();
    let mut harness = harness_with(state);

    harness.get(By::new().role(Role::Button).label("Filter")).click();
    harness.run_steps(3);
    harness.get(By::new().role(Role::MenuItemCheckBox).label("Functions")).click();
    harness.run_steps(4);

    assert!(harness.state().ui.library_types.functions);
    assert_eq!(harness.state().ui.library_category, "", "a type shows its entries from the whole library");
    assert!(!shows(&harness, "Levels"), "a material node is not a function entry");
}

#[test]
fn the_strip_trims_folder_names_and_rejects_empty_edits() {
    let mut harness = wide_harness();

    harness.get(By::new().role(Role::Button).label("Add folder")).click();
    harness.run_steps(4);
    let folder = harness.state().ui.library_category.clone();
    let original = harness.state().ui.library_user.get(&folder).expect("folder").name.clone();

    for (text, expected) in [("   ", original.as_str()), ("  Patterns  ", "Patterns"), ("   ", "Patterns")] {
        harness.get(By::new().role(Role::TextInput).label("Name")).click();
        harness.step();
        harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
        harness.step();
        harness.event(egui::Event::Text(text.into()));
        harness.step();
        harness.key_press(egui::Key::Enter);
        harness.run_steps(4);

        assert_eq!(harness.state().ui.library_user.get(&folder).expect("folder").name, expected);
    }
}
