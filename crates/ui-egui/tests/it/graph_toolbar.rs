//! The graph toolbar's command items: its align and quick-node buttons, which a toolbar outside the canvas shows only
//! while their commands are app commands.

use craft_ui::runtime::commands::{CommandRef, resolve};
use egui::accesskit::Role;
use egui::vec2;
use egui_kittest::Harness;
use egui_kittest::kittest::{By, Queryable};
use materialcraft_ui_egui::{MaterialCraftApp, UiState, menus};
use serde_json::json;

fn harness(width: f32) -> Harness<'static, MaterialCraftApp> {
    let mut app = MaterialCraftApp::headless(materialcraft_engine::sample_session(), UiState::default());
    app.ui.windows.home = false;
    let mut harness = Harness::builder().with_size(vec2(width, 960.0)).with_pixels_per_point(1.0).build_eframe(move |cc| {
        MaterialCraftApp::install_headless_runtime(&cc.egui_ctx, None).expect("runtime");
        app
    });
    harness.run_steps(6);
    harness
}

/// Clicks the button named by `command`'s label inside the toolbar named `bar`.
fn click(harness: &mut Harness<'static, MaterialCraftApp>, bar: &str, command: CommandRef) {
    let label = resolve(&harness.ctx, command).label.clone();
    harness.get(By::new().role(Role::Toolbar).label(bar)).get(By::new().role(Role::Button).label(&label)).click();
    harness.run_steps(3);
}

#[test]
fn the_graph_toolbar_aligns_the_selection_and_adds_quick_nodes() {
    // Wide enough for the alignment tools to show whole
    let mut harness = harness(2400.0);
    let context = harness.ctx.clone();
    menus::invoke(harness.state_mut(), &context, "edit.selectAll");
    harness.run_steps(3);

    assert!(harness.state().session.selection.len() > 1, "the sample graph has nodes to align");

    click(&mut harness, "Quick nodes", CommandRef::with_params("graph.align", json!({"mode": "left"})));
    let graph = harness.state().session.graph().expect("graph");
    let lefts: Vec<f32> = harness.state().session.selection.iter().filter_map(|id| graph.node(*id).ok()).map(|node| node.pos[0]).collect();
    assert!(lefts.windows(2).all(|pair| pair[0] == pair[1]), "Align left lines the selection up: {lefts:?}");

    let before = harness.state().session.graph().expect("graph").nodes.len();
    click(&mut harness, "Quick nodes", CommandRef::with_params("ui.graph.quickAdd", json!({"def": "blur"})));
    assert!(harness.state().session.graph().expect("graph").nodes.len() > before, "the quick Blur button adds a node");
}

/// Guards the nodes a narrow toolbar has no room for: they stay within reach, in the menu of its More nodes button.
#[test]
fn a_narrow_graph_toolbar_lists_the_hidden_nodes_in_its_more_menu() {
    let mut harness = harness(1280.0);
    let output = resolve(&harness.ctx, CommandRef::with_params("ui.graph.quickAdd", json!({"def": "output"}))).label.clone();
    let button = |harness: &Harness<'static, MaterialCraftApp>| {
        harness.get(By::new().role(Role::Toolbar).label("Quick nodes")).query(By::new().role(Role::Button).label(&output)).is_some()
    };

    assert!(!button(&harness), "the last node has no room");

    let before = harness.state().session.graph().expect("graph").nodes.len();
    harness.get(By::new().role(Role::Button).label("More nodes")).click();
    harness.run_steps(3);
    harness.get(By::new().role(Role::MenuItem).label(&output)).click();
    harness.run_steps(3);

    assert!(harness.state().session.graph().expect("graph").nodes.len() > before, "the menu adds the node");
}

/// Guards Stack in the folded alignment panel: ticked, as it starts, aligning leaves the cards clear of each other;
/// unticked, they lie on top of each other. The panel stays open between the two.
#[test]
fn the_folded_alignment_panel_stacks_while_stack_is_ticked() {
    let mut harness = harness(1280.0);
    let mut ids = Vec::new();
    for at in [[2000, 0], [2200, 30]] {
        ids.push(harness.state_mut().run("graph.node.add", json!({"def": "uniform", "at": at})).unwrap()["id"].as_u64().unwrap());
    }
    harness.state_mut().run("graph.select", json!({"ids": ids})).unwrap();
    harness.run_steps(3);
    let apart = |harness: &Harness<'static, MaterialCraftApp>| {
        let graph = harness.state().session.graph().expect("graph");
        let tops: Vec<f32> = graph.nodes.iter().filter(|node| ids.contains(&node.id.0)).map(|node| node.pos[1]).collect();
        tops[1] - tops[0]
    };

    harness.get(By::new().role(Role::Button).label("More alignment tools")).click();
    harness.run_steps(3);
    harness.get(By::new().role(Role::Button).label("Align left")).click();
    harness.run_steps(3);

    assert!(apart(&harness) >= materialcraft_engine::NODE_CARD_SIDE);

    harness.state_mut().session.undo().unwrap();
    harness.get_all(By::new().role(Role::CheckBox).label("Stack")).last().expect("the panel's Stack").click();
    harness.run_steps(3);
    harness.get(By::new().role(Role::Button).label("Align left")).click();
    harness.run_steps(3);

    assert!(apart(&harness) < materialcraft_engine::NODE_CARD_SIDE);
}
