//! A graph that opens takes the keyboard (q159, production's canvas_focus trials through `Canvas::focus_on_show`):
//! its keys work at once, also when a dialog made it.

use egui::accesskit::Role;
use egui::{Key, vec2};
use egui_kittest::Harness;
use egui_kittest::kittest::{By, NodeT as _, Queryable};
use materialcraft_ui_egui::{MaterialCraftApp, UiState, menus};

fn harness(session: materialcraft_engine::Session) -> Harness<'static, MaterialCraftApp> {
    let mut app = MaterialCraftApp::headless(session, UiState::default());
    app.ui.windows.home = false;
    let mut harness = Harness::builder()
        .with_size(vec2(1600.0, 960.0))
        .with_pixels_per_point(1.0)
        .with_context_setup(|ctx| {
            MaterialCraftApp::install_runtime(ctx, None).expect("runtime");
        })
        .build_ui_state(
            |ui, app: &mut MaterialCraftApp| {
                app.step(&ui.ctx().clone());
                app.draw(ui);
            },
            app,
        );
    harness.run_steps(8);
    harness
}

/// Whether a graph editor's canvas (a material or a function graph) has the keyboard.
fn graph_focused(harness: &Harness<'static, MaterialCraftApp>) -> bool {
    harness
        .query_all(By::new().role(Role::Canvas))
        .any(|canvas| canvas.is_focused() && matches!(canvas.accesskit_node().label().as_deref(), Some("Graph" | "Function Graph")))
}

#[test]
fn an_opened_graph_has_the_keyboard() {
    let harness = harness(materialcraft_engine::sample_session());
    assert!(graph_focused(&harness));
}

#[test]
fn a_graph_created_by_keyboard_in_a_dialog_gets_the_keyboard() {
    let mut harness = harness(materialcraft_engine::sample_session());
    let ctx = harness.ctx.clone();
    menus::invoke(harness.state_mut(), &ctx, "ui.newFunctionGraph");
    harness.run_steps(4);
    harness.state_mut().ui.new_graph_package = None;
    harness.get(By::new().role(Role::Button).label("Create")).focus();
    harness.run_steps(2);
    assert!(!graph_focused(&harness), "precondition: the dialog's button has the keyboard");

    harness.key_press(Key::Enter);
    harness.run_steps(6);
    assert!(harness.state().session.graph().unwrap().function.is_some(), "Enter created the function graph");
    assert!(graph_focused(&harness), "the new graph has the keyboard once the dialog closed");
}
