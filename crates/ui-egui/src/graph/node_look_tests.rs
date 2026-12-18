//! Reading values and node titles on the graph canvas.

use egui::{Modifiers, Rect};
use materialcraft_engine::{core::NodeId, new_session};
use serde_json::json;

use super::frames::Frames;

fn add(frames: &mut Frames, def: &str, at: [f32; 2]) -> NodeId {
    NodeId(frames.app.run("graph.node.add", json!({"def": def, "at": at})).unwrap()["id"].as_u64().unwrap())
}

fn settle(frames: &mut Frames) {
    for _ in 0..4 {
        frames.run(Vec::new(), Modifiers::NONE);
    }
}

#[test]
fn material_node_titles_contrast_with_their_bands() {
    let mut frames = Frames::new(new_session());
    for (index, def) in ["uniform", "input_value", "blend", "output", "pixel_processor"].into_iter().enumerate() {
        add(&mut frames, def, [index as f32 * 300.0, 0.0]);
    }
    frames.app.ui.frame_all = true;
    settle(&mut frames);
    let env = craft_ui::runtime::env::Env::of_root(&frames.ctx);
    let cx = craft_ui::style::StyleCx::of_env(&frames.ctx, &env);
    let palette = super::NodePalette::from_style(&cx);
    let minimum = craft_theme::text_contrast_min(cx.contrast());
    let graph = frames.app.session.graph().unwrap();
    assert_eq!(frames.app.graph.rects.len(), graph.nodes.len());
    for &(id, card) in &frames.app.graph.rects {
        let node = graph.node(id).unwrap();
        let tone = palette.tone(super::NodeType::Material(&node.def));
        let band = Rect::from_min_size(card.min, egui::vec2(card.width(), 0.18 * card.height()));
        let mut titles = frames.canvas_runs.iter().filter(|(_, run, _)| band.expand(1.0).contains(run.center())).peekable();
        assert!(titles.peek().is_some(), "{} has no visible title", node.def);
        for (_, _, ink) in titles {
            let painted = craft_theme::Rgba::from(*ink);
            assert!(craft_theme::contrast_ratio(painted, tone) >= minimum, "{}: title {painted:?} over {tone:?}", node.def);
        }
    }
}

/// A function node shows its value as text and no field to edit it: values are edited in the Properties panel.
#[test]
fn function_nodes_show_their_values_without_fields() {
    let mut session = new_session();
    materialcraft_engine::execute(&mut session, "file.new", &json!({"kind": "function"})).unwrap();
    let mut function = materialcraft_engine::core::FunctionGraph::default();
    let constant = function.add_constant(materialcraft_engine::core::Value::Float(2.5));
    function.add_constant(materialcraft_engine::core::Value::Float4([1.0, 2.0, 3.0, 4.0]));
    function.nodes[1].pos = [256.0, 64.0];
    function.output = Some(constant);
    materialcraft_engine::execute(&mut session, "graph.function.set", &json!({"function": function})).unwrap();
    let mut frames = Frames::new(session);
    settle(&mut frames);
    let view = frames.app.graph.view;
    assert_eq!(frames.app.graph.rects.iter().filter(|(_, rect)| view.contains_rect(*rect)).count(), 2, "both scalar and vector cards are visible");
    let tree = frames.access.as_ref().expect("canvas accessibility tree");
    for key in tree.keys() {
        if matches!(tree.role_of(key), Some(craft_ui::runtime::access::Role::Node(egui::accesskit::Role::SpinButton | egui::accesskit::Role::TextInput))) {
            assert!(!tree.bounds_of(key).is_some_and(|bounds| view.contains_rect(bounds)), "no value field on the canvas");
        }
    }
    assert!(frames.canvas_text.iter().any(|text| text.contains("2.5")), "the value shows as text: {:?}", frames.canvas_text);
}
