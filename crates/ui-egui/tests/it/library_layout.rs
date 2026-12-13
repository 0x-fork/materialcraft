//! The Library panel in the default docking: its toolbar and its tiles beside the category tree, inside the panel

use egui::accesskit::Role;
use egui::vec2;
use egui_kittest::Harness;
use egui_kittest::kittest::{By, Queryable};
use materialcraft_ui_egui::{MaterialCraftApp, UiState};

fn harness() -> Harness<'static, MaterialCraftApp> {
    let app = MaterialCraftApp::headless(materialcraft_engine::sample_session(), UiState::default());
    let mut harness = Harness::builder().with_size(vec2(1440.0, 900.0)).with_pixels_per_point(1.0).build_eframe(|cc| {
        MaterialCraftApp::install_headless_runtime(&cc.egui_ctx, None).expect("runtime");
        app
    });
    harness.run_steps(6);
    harness
}

/// A toolbar wider than the panel widened the panel's content, which put the tiles past the panel's edge.
#[test]
fn the_library_toolbar_and_tiles_stay_inside_its_panel_beside_the_tree() {
    let harness = harness();
    let panel = harness.get(By::new().role(Role::TabPanel).label("Library")).rect();
    let tree = harness.get(By::new().label("Library categories")).rect();
    let tiles = harness.get(By::new().label("Library entries")).rect();

    assert!(tiles.left() >= tree.right(), "the tiles stand after the tree: {tiles:?} beside {tree:?}");
    assert!(tiles.right() <= panel.right() + 0.5, "the tiles stay in the panel: {tiles:?} in {panel:?}");
    assert!(tree.width() > tiles.width() / 2.0, "the tree keeps room for its names: {tree:?} beside {tiles:?}");
    for button in ["Search the library", "Filter", "Add To Favorites", "View modes", "Reload library"] {
        let rect = harness.get(By::new().label(button)).rect();
        assert!(panel.contains_rect(rect), "{button} stays in the panel: {rect:?} in {panel:?}");
    }
}

/// The search row heads the tiles beside the category tree, not the whole panel above both.
#[test]
fn the_search_row_stands_over_the_tiles_beside_the_tree() {
    let harness = harness();
    let tree = harness.get(By::new().label("Library categories")).rect();
    let tiles = harness.get(By::new().label("Library entries")).rect();
    for control in ["Search the library", "Filter", "Add To Favorites", "View modes"] {
        let rect = harness.get(By::new().label(control)).rect();
        assert!(rect.left() >= tree.right(), "{control} stands right of the tree: {rect:?} beside {tree:?}");
        assert!(rect.bottom() <= tiles.top() + 0.5, "{control} stands above the tiles: {rect:?} over {tiles:?}");
    }
}
