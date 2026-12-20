//! Reading values and node titles on the graph canvas.

use egui::{Modifiers, Rect};
use materialcraft_engine::{core::NodeId, new_session};
use serde_json::json;

use super::{NodeType, frames::Frames};

fn add(frames: &mut Frames, def: &str, at: [f32; 2]) -> NodeId {
    NodeId(frames.app.run("graph.node.add", json!({"def": def, "at": at})).unwrap()["id"].as_u64().unwrap())
}

fn settle(frames: &mut Frames) {
    for _ in 0..4 {
        frames.run(Vec::new(), Modifiers::NONE);
    }
}

fn check_title_hover(frames: &mut Frames, id: NodeId, kind: NodeType<'_>) {
    let card = frames.app.graph.rects.iter().find(|(node, _)| *node == id).unwrap().1;
    let header = Rect::from_min_size(card.min, egui::vec2(card.width(), card.height() * super::node_kind::HEADER_HEIGHT / super::NODE_W));
    let (title, bounds, _, font) = frames.canvas_runs.iter().find(|(_, run, ..)| header.contains(run.center())).expect("visible title");

    assert_eq!(font, &egui::FontFamily::Name(craft_ui::fonts::SEMIBOLD.into()), "{title} should use the emphasis face");
    let title = title.clone();
    let left_gap = bounds.left() - card.left();

    assert!(left_gap > 0.0 && left_gap * 2.0 < card.right() - bounds.right(), "{title} should start inside the left edge of the header: {card:?}, {bounds:?}");

    let title_visible = |frames: &Frames| frames.canvas_runs.iter().any(|(text, run, ..)| *text == title && header.contains(run.center()));
    let visible_on_hover = matches!(kind, NodeType::Function(_) | NodeType::Pattern(_));

    assert!(frames.paints_node_tone(header, kind), "missing header band on {title}");
    for point in [header.center(), card.center()] {
        frames.run(vec![egui::Event::PointerMoved(point)], Modifiers::NONE);
        settle(frames);

        assert_eq!(frames.paints_node_tone(header, kind), visible_on_hover, "header band while hovering {title}");
        assert_eq!(title_visible(frames), visible_on_hover, "{title} while hovering {point:?}");
        let tree = frames.access.as_ref().unwrap();

        assert!(
            tree.keys()
                .into_iter()
                .any(|key| tree.name_of(key) == Some(title.as_str()) && tree.bounds_of(key).is_some_and(|rect| rect.contains(card.center()))),
            "the hovered card should retain its accessible name {title}"
        );
    }

    frames.run(vec![egui::Event::PointerGone], Modifiers::NONE);
    settle(frames);

    assert!(frames.paints_node_tone(header, kind), "the header band should return when the pointer leaves");
    assert!(title_visible(frames), "{title} should return when the pointer leaves");
}

#[test]
fn material_card_titles_clear_on_hover_with_or_without_a_thumbnail() {
    let mut frames = Frames::new(new_session());
    let image = add(&mut frames, "uniform", [0.0, 0.0]);
    let value = add(&mut frames, "input_value", [200.0, 0.0]);
    frames.app.run("graph.node.rename", json!({"id": image.0, "label": "Ink"})).unwrap();
    frames.app.run("graph.node.rename", json!({"id": value.0, "label": "Gain"})).unwrap();
    frames.app.ui.frame_all = true;
    settle(&mut frames);

    check_title_hover(&mut frames, image, NodeType::Material("uniform"));
    check_title_hover(&mut frames, value, NodeType::Material("input_value"));
}

#[test]
fn fx_map_card_title_stays_visible_on_hover() {
    use materialcraft_engine::core::{PatternGraph, PatternNodeKind};

    let mut frames = Frames::new(new_session());
    let owner = add(&mut frames, "fx_map", [0.0; 2]);
    let pattern = PatternGraph::with_root(PatternNodeKind::Quadrant);
    let node = NodeId(u64::from(pattern.nodes[0].id));
    frames.app.run("graph.pattern.set", json!({"id": owner.0, "pattern": pattern})).unwrap();
    frames.app.pattern_editor = Some(crate::pattern::PatternEditor::new(frames.app.session.graph, owner));
    frames.app.ui.frame_all = true;
    settle(&mut frames);

    check_title_hover(&mut frames, node, NodeType::Pattern(PatternNodeKind::Quadrant));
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
        let mut titles = frames.canvas_runs.iter().filter(|(_, run, ..)| band.expand(1.0).contains(run.center())).peekable();

        assert!(titles.peek().is_some(), "{} has no visible title", node.def);
        for (_, _, ink, _) in titles {
            let painted = craft_theme::Rgba::from(*ink);

            assert!(craft_theme::contrast_ratio(painted, tone) >= minimum, "{}: title {painted:?} over {tone:?}", node.def);
        }
    }
}

/// A function node shows its value as text and no field to edit it: values are edited in the Properties panel.
#[test]
fn function_cards_keep_their_titles_on_hover_and_show_values_without_fields() {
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
    check_title_hover(&mut frames, NodeId(u64::from(constant)), NodeType::Function("const_float1"));
}
