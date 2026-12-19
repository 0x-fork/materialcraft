//! Menu bar tests for engine controls and About credits.

use egui::accesskit::Role;
use egui::vec2;
use egui_kittest::Harness;
use egui_kittest::kittest::{By, NodeT, Queryable};
use materialcraft_ui_egui::{MaterialCraftApp, UiState, menus};

fn harness() -> Harness<'static, MaterialCraftApp> {
    let mut app = MaterialCraftApp::headless(materialcraft_engine::sample_session(), UiState::default());

    // Use a small graph to keep menu tests quick on busy runners
    app.session.graph_mut().unwrap().size = [4; 2];
    app.apply_prefs();
    app.ui.windows.home = false;

    let mut harness = Harness::builder().with_size(vec2(1600.0, 960.0)).with_pixels_per_point(1.0).build_eframe(move |cc| {
        MaterialCraftApp::install_headless_runtime(&cc.egui_ctx, None).expect("runtime");
        app
    });
    harness.run_steps(6);
    harness
}

/// Opens the menu titled `menu` and picks its row whose name holds `item`.
fn choose(harness: &mut Harness<'static, MaterialCraftApp>, menu: &str, item: &str) {
    harness.get(By::new().role(Role::MenuItem).label(menu)).click();
    harness.run_steps(3);

    let rows = [Role::MenuItem, Role::MenuItemCheckBox, Role::MenuItemRadio];
    harness.get_all(By::new().label_contains(item)).find(|node| rows.contains(&node.accesskit_node().role())).expect("the menu lists the item").click();
    harness.run_steps(3);
}

#[test]
fn a_suspended_engine_cooks_nothing_until_it_is_resumed() {
    let mut harness = harness();
    // Wait for the initial cook by its state, not a clock: a loaded runner may take any time, and a
    // cook that never settles is stopped by the test runner's own timeout.
    while harness.state().cooker.busy() || harness.state().session.dirty {
        harness.step();
        std::thread::sleep(std::time::Duration::from_millis(5));
    }

    choose(&mut harness, "Tools", "Suspend engine");
    assert!(harness.state().cooker.suspended);
    assert!(!menus::enabled(harness.state(), "graph.cook"));

    harness.state_mut().session.dirty = true;
    harness.run_steps(5);
    assert!(!harness.state().cooker.busy() && harness.state().session.dirty, "the edit waits");

    harness.key_press_modifiers(egui::Modifiers::SHIFT, egui::Key::Escape);
    harness.run_steps(2);
    assert!(!harness.state().cooker.suspended, "Shift+Esc resumes the engine");
    assert!(harness.state().cooker.busy() || !harness.state().session.dirty, "and what changed cooks");
}

#[test]
fn about_lists_the_contributor_missing_from_the_empty_credits() {
    let mut harness = harness();

    choose(&mut harness, "Help", "About MaterialCraft");
    harness.get_by_label("Contributors").click();
    harness.run_steps(4);

    assert!(harness.query_by_label("@dylanmtaylor").is_some());
}
