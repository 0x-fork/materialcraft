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
    let mut harness = Harness::builder().with_size(vec2(1600.0, 960.0)).with_pixels_per_point(1.0).build_eframe(|cc| {
        MaterialCraftApp::install_runtime(&cc.egui_ctx, None).expect("runtime");
        app
    });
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

/// The focused widget's id, if any.
fn focused(harness: &Harness<'static, MaterialCraftApp>) -> Option<egui::Id> {
    harness.ctx.memory(|memory| memory.focused())
}

fn press(harness: &mut Harness<'static, MaterialCraftApp>, modifiers: egui::Modifiers, key: Key) {
    harness.key_press_modifiers(modifiers, key);
    harness.run_steps(3);
}

fn search_open(harness: &Harness<'static, MaterialCraftApp>) -> bool {
    harness.query_by_label("Search nodes").is_some()
}

/// Main's canvas_focus trials (MaterialCraft main, before the port): Tab moves on from the canvas and Shift+Tab comes
/// back to it, without opening the node search.
#[test]
fn tab_walks_over_the_canvas_to_the_stops_after_it_and_back() {
    let mut harness = harness(materialcraft_engine::new_session());
    assert!(graph_focused(&harness), "an opened graph has the keyboard");
    press(&mut harness, egui::Modifiers::NONE, Key::Tab);
    assert!(!graph_focused(&harness) && focused(&harness).is_some(), "Tab moves on from the canvas");
    press(&mut harness, egui::Modifiers::SHIFT, Key::Tab);
    assert!(graph_focused(&harness), "Shift+Tab comes back to the canvas");
    assert!(!search_open(&harness), "walking over the canvas opens no search");
}

/// Escape releases the keyboard from the stops after the canvas (the dock's own controls), as main's did.
#[test]
fn escape_releases_the_keyboard_from_the_stops_after_the_canvas() {
    let mut harness = harness(materialcraft_engine::new_session());
    for stop in 1..=2 {
        let mut tabs = 0;
        while !graph_focused(&harness) && tabs < 40 {
            press(&mut harness, egui::Modifiers::SHIFT, Key::Tab);
            tabs += 1;
        }
        for _ in 0..stop {
            press(&mut harness, egui::Modifiers::NONE, Key::Tab);
        }
        assert!(focused(&harness).is_some() && !graph_focused(&harness), "Tab reaches stop {stop} after the canvas");
        press(&mut harness, egui::Modifiers::NONE, Key::Escape);
        assert_eq!(focused(&harness), None, "Escape releases stop {stop}");
        let pos = harness.state().graph.view.center();
        for pressed in [true, false] {
            harness.event(egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE });
            harness.run_steps(2);
        }
    }
}

/// A press in the canvas takes the keyboard from a focused toolbar button, and the canvas's keys then go to it.
#[test]
fn a_press_in_the_canvas_takes_the_keyboard_from_a_toolbar_button() {
    let mut harness = harness(materialcraft_engine::new_session());
    harness
        .query_all(By::new().role(Role::Button))
        .find(|button| button.accesskit_node().label().is_some_and(|label| label.starts_with("New graph")))
        .expect("the main toolbar has a New graph button")
        .focus();
    harness.run_steps(2);
    assert!(!graph_focused(&harness), "precondition: the button has the keyboard");
    let pos = harness.state().graph.view.center();
    harness.hover_at(pos);
    harness.run_steps(2);
    assert!(!graph_focused(&harness), "the pointer alone takes no focus from a widget");
    for pressed in [true, false] {
        harness.event(egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE });
        harness.run_steps(2);
    }
    assert!(graph_focused(&harness), "the press gave the canvas the keyboard");
    press(&mut harness, egui::Modifiers::NONE, Key::Space);
    assert!(search_open(&harness), "Space goes to the canvas");
    assert!(!harness.state().ui.windows.new_graph, "and not to the button");
}

/// Graph shortcuts run while the canvas has the keyboard: select all, delete, undo.
#[test]
fn shortcuts_run_with_the_canvas_focused() {
    let mut harness = harness(materialcraft_engine::sample_session());
    assert!(graph_focused(&harness));
    let nodes = |harness: &Harness<'static, MaterialCraftApp>| harness.state().session.graph().unwrap().nodes.len();
    let before = nodes(&harness);
    press(&mut harness, egui::Modifiers::COMMAND, Key::A);
    assert_eq!(harness.state().session.selection.len(), before, "Ctrl+A selects every node");
    press(&mut harness, egui::Modifiers::NONE, Key::Delete);
    assert_eq!(nodes(&harness), 0, "Delete deletes them");
    press(&mut harness, egui::Modifiers::COMMAND, Key::Z);
    assert_eq!(nodes(&harness), before, "Ctrl+Z brings them back");
    assert!(graph_focused(&harness), "the canvas keeps the keyboard");
}

/// Ctrl+Q quits from a focused text field, as main's runtime Quit did (da7c19d8): the quit is asked, not typed.
#[test]
fn ctrl_q_quits_from_a_text_field() {
    let mut harness = harness(materialcraft_engine::sample_session());
    // An edit, so the quit asks about the unsaved package rather than closing the test's window at once.
    harness.state_mut().run("graph.node.add", serde_json::json!({"def": "uniform", "at": [0, 0]})).expect("a node is added");
    harness.run_steps(3);
    harness.query_all(By::new().role(Role::TextInput)).next().expect("a text field shows").focus();
    harness.run_steps(2);
    press(&mut harness, egui::Modifiers::COMMAND, Key::Q);
    harness.run_steps(3);
    let held = materialcraft_ui_egui::unsaved::held(harness.state()).map(|held| format!("{held:?}"));
    assert_eq!(held.as_deref(), Some("Quit"), "Ctrl+Q in a text field asks to quit");
}

/// With nothing focused, the canvas under the pointer takes the keyboard; Tab there opens the node search, and
/// closing it gives the keyboard back (main's trial).
#[test]
fn tab_with_the_pointer_over_the_canvas_opens_the_search() {
    let mut harness = harness(materialcraft_engine::new_session());
    let pos = harness.state().graph.view.center();
    harness.hover_at(pos);
    harness.run_steps(2);
    if let Some(id) = focused(&harness) {
        harness.ctx.memory_mut(|memory| memory.surrender_focus(id));
    }
    harness.run_steps(2);
    assert!(graph_focused(&harness), "with nothing focused, the canvas under the pointer takes the keyboard");
    press(&mut harness, egui::Modifiers::NONE, Key::Tab);
    assert!(search_open(&harness), "Tab opens the search");
    press(&mut harness, egui::Modifiers::NONE, Key::Escape);
    assert!(!search_open(&harness));
    assert!(graph_focused(&harness), "closing it gives the keyboard back");
}

/// A letter typed in the canvas's context menu filters it, and Enter adds the node it picks (main's trial).
#[test]
fn enter_in_the_canvas_menu_adds_the_node_its_letter_filters() {
    let mut harness = harness(materialcraft_engine::new_session());
    let pos = harness.state().graph.view.center();
    harness.hover_at(pos);
    harness.run_steps(2);
    for pressed in [true, false] {
        harness.event(egui::Event::PointerButton { pos, button: egui::PointerButton::Secondary, pressed, modifiers: egui::Modifiers::NONE });
    }
    harness.run_steps(3);
    harness.get_by_label("Add node").hover();
    harness.run_steps(3);
    press(&mut harness, egui::Modifiers::NONE, Key::L);
    press(&mut harness, egui::Modifiers::NONE, Key::Enter);
    assert_eq!(harness.state().session.graph().unwrap().nodes.len(), 1, "Enter added the node");
    assert!(harness.query_by_label("Add node").is_none(), "and the menu closes");
}
