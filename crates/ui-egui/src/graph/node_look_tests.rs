//! Node card layout, title ink, hover labels and picture overlays across graph types.

use egui::{Color32, Event, Key, Modifiers, Rect};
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

/// Every card on the canvas is a square and all are the same size; Dots are left out.
fn assert_same_squares(frames: &Frames, graph: &str) {
    let cards: Vec<Rect> = frames.app.graph.rects.iter().map(|(_, rect)| *rect).filter(|rect| rect.width() > 30.0).collect();
    assert!(!cards.is_empty(), "{graph}: cards show");
    for rect in &cards {
        assert!((rect.width() - rect.height()).abs() < 0.5, "{graph}: the card {rect:?} is square");
        assert!((rect.width() - cards[0].width()).abs() < 0.5, "{graph}: the card {rect:?} has the size of {:?}", cards[0]);
    }
}

/// Opens the selected node's embedded graph with Ctrl+E.
fn open_embedded(frames: &mut Frames, node: NodeId) {
    frames.app.run("graph.select", json!({"ids": [node.0]}));
    frames.run(Vec::new(), Modifiers::NONE);
    for pressed in [true, false] {
        frames.run(vec![Event::Key { key: Key::E, physical_key: Some(Key::E), pressed, repeat: false, modifiers: Modifiers::COMMAND }], Modifiers::COMMAND);
    }
    settle(frames);
}

/// A material graph, an FX-Map and a function graph, each laid out with a few cards; the material graph's output node
/// is the one that carried an icon in its header.
fn each_graph_type() -> Vec<(&'static str, Frames)> {
    let mut material = Frames::new(new_session());
    add(&mut material, "uniform", [0.0, 0.0]);
    add(&mut material, "input_value", [300.0, 0.0]);
    add(&mut material, "blend", [600.0, 0.0]);
    add(&mut material, "output", [900.0, 0.0]);
    add(&mut material, "pixel_processor", [0.0, 240.0]);
    material.app.ui.frame_all = true;
    settle(&mut material);

    // A new FX-Map opens with its root node; a processor's function graph draws the function cards checked below.
    let mut fx_map = Frames::new(new_session());
    let node = add(&mut fx_map, "fx_map", [0.0, 0.0]);
    open_embedded(&mut fx_map, node);

    let mut session = new_session();
    materialcraft_engine::execute(&mut session, "file.new", &json!({"kind": "function"})).unwrap();
    let mut function = materialcraft_engine::core::FunctionGraph::default();
    function.add_constant(materialcraft_engine::core::Value::Float3([1.0, 2.0, 3.0]));
    let multiply = function.add("mul", &[], None);
    function.nodes[1].pos = [256.0, 64.0];
    function.output = Some(multiply);
    materialcraft_engine::execute(&mut session, "graph.function.set", &json!({"function": function})).unwrap();
    let mut function = Frames::new(session);
    settle(&mut function);
    vec![("material", material), ("fx_map", fx_map), ("function", function)]
}

/// `card`'s header band on screen: 18 of the card's 100 units, from its top.
fn band_of(card: Rect) -> Rect {
    Rect::from_min_size(card.min, egui::vec2(card.width(), 18.0 * card.height() / 100.0))
}

#[test]
fn every_graph_type_draws_its_cards_as_one_square_size() {
    for (graph, frames) in each_graph_type() {
        assert_same_squares(&frames, graph);
    }
}

/// Material titles keep the preferred white on dark bands and contrast against light bands.
/// Every graph type centres the title and leaves the band free of icons.
#[test]
fn every_graph_type_centres_its_card_titles_and_material_ink_contrasts_with_its_band() {
    for (graph, frames) in each_graph_type() {
        let env = craft_ui::runtime::env::Env::of_root(&frames.ctx);
        let cx = craft_ui::style::StyleCx::of_env(&frames.ctx, &env);
        let palette = super::NodePalette::from_style(&cx);
        for &(id, card) in frames.app.graph.rects.iter().filter(|(_, rect)| rect.width() > 30.0) {
            let band = band_of(card);
            let titles: Vec<_> = frames.canvas_runs.iter().filter(|(_, run, _)| band.expand(1.0).contains(run.center())).collect();
            assert!(!titles.is_empty(), "{graph}: the card {card:?} shows a title in its band: {:?}", frames.canvas_runs);
            for (text, run, ink) in titles {
                if graph == "material" {
                    let node = frames.app.session.graph().unwrap().node(id).unwrap();
                    let tone = palette.tone(super::NodeType::Material(&node.def));
                    let painted = craft_theme::Rgba::from(*ink);
                    let minimum = craft_theme::text_contrast_min(cx.contrast());
                    assert!(craft_theme::contrast_ratio(painted, tone) >= minimum, "{}: title {painted:?} over {tone:?}", node.def);
                    if craft_theme::contrast_ratio(craft_theme::Rgba::WHITE, tone) >= minimum {
                        assert_eq!(*ink, Color32::WHITE, "white remains readable on {}", node.def);
                    }
                } else {
                    assert_eq!(*ink, Color32::WHITE, "{graph}: the title {text:?} on {card:?} is white");
                }
                assert!((run.center().x - card.center().x).abs() < 1.5, "{graph}: the title {text:?} {run:?} centres on the card {card:?}");
            }
            let icon = frames.textured.iter().find(|mark| mark.height() <= band.height() + 1.0 && band.intersects(**mark));
            assert!(icon.is_none(), "{graph}: no icon {icon:?} in the header band of {card:?}");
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
    function.output = Some(constant);
    materialcraft_engine::execute(&mut session, "graph.function.set", &json!({"function": function})).unwrap();
    let mut frames = Frames::new(session);
    settle(&mut frames);
    let view = frames.app.graph.view;
    let fields = frames.access.as_ref().map_or(0, |tree| {
        tree.keys()
            .into_iter()
            .filter(|key| {
                matches!(tree.role_of(*key), Some(craft_ui::runtime::access::Role::Node(egui::accesskit::Role::SpinButton | egui::accesskit::Role::TextInput)))
                    && tree.bounds_of(*key).is_some_and(|bounds| view.contains_rect(bounds))
            })
            .count()
    });
    assert_eq!(fields, 0, "no value field on the canvas");
    assert!(frames.canvas_text.iter().any(|text| text.contains("2.5")), "the value shows as text: {:?}", frames.canvas_text);
}

/// The text painted over the canvas whose text is `text`.
fn run_of(frames: &Frames, text: &str) -> Option<Rect> {
    frames.canvas_runs.iter().find(|(painted, _, _)| painted == text).map(|(_, rect, _)| *rect)
}

#[test]
fn a_hovered_node_names_its_pins_outside_and_its_size_shows_under_it() {
    let mut frames = Frames::new(new_session());
    let source = add(&mut frames, "uniform", [0.0, 0.0]);
    let blur = add(&mut frames, "blur", [320.0, 0.0]);
    frames.app.run("graph.connect", json!({"from": source.0, "to": blur.0})).unwrap();
    frames.app.run("graph.select", json!({"ids": []}));
    frames.app.ui.frame_all = true;
    frames.app.session.cook();
    settle(&mut frames);
    let card = frames.app.graph.rects.iter().find(|(id, _)| *id == blur).unwrap().1;

    let footer = frames.canvas_runs.iter().find(|(text, _, _)| text.contains('x') && text.chars().next().is_some_and(|c| c.is_ascii_digit()));
    let (_, footer, _) = footer.unwrap_or_else(|| panic!("the resolution shows: {:?}", frames.canvas_runs));
    assert!(footer.top() >= card.bottom() - 1.0, "the resolution {footer:?} lies under the card {card:?}");
    let (_, title, resting_ink) = frames.canvas_runs.iter().find(|(text, _, _)| text == "Blur").expect("the title shows at rest");
    let resting_ink = *resting_ink;
    assert!(title.top() >= card.top() - 1.0 && title.top() < card.top() + 18.0 * card.height() / 100.0, "the title band lies at the card's top");
    let env = craft_ui::runtime::env::Env::of_root(&frames.ctx);
    let cx = craft_ui::style::StyleCx::of_env(&frames.ctx, &env);
    let tone = super::NodePalette::from_style(&cx).tone(super::NodeType::Material("blur"));
    let minimum = craft_theme::text_contrast_min(cx.contrast());
    assert!(craft_theme::contrast_ratio(resting_ink.into(), tone) >= minimum, "the resting title reads over the Blur band");

    let (input, output) = {
        let ports: Vec<_> = frames.app.graph.ports.iter().filter(|port| port.node == blur).collect();
        let input = ports.iter().find(|port| !port.output).unwrap().label.clone();
        let output = ports.iter().find(|port| port.output).unwrap().label.clone();
        (input, output)
    };
    assert!(run_of(&frames, &input).is_none(), "no pin names with the pointer away");
    frames.time += 1.0;
    frames.run(vec![Event::PointerMoved(card.center())], Modifiers::NONE);
    settle(&mut frames);
    let named = |frames: &Frames, name: &str| run_of(frames, name).unwrap_or_else(|| panic!("{name} shows: {:?}", frames.canvas_runs));
    assert!(named(&frames, &input).right() <= card.left(), "the input's name lies left of the card");
    assert!(named(&frames, &output).left() >= card.right(), "the output's name lies right of the card");
    // When hover clears the band, the same title ink is painted last over a contrasting ring.
    let inks: Vec<Color32> = frames.canvas_runs.iter().filter(|(text, _, _)| text == "Blur").map(|(_, _, ink)| *ink).collect();
    assert_eq!(inks.last(), Some(&resting_ink), "the title keeps its readable ink while hovered: {inks:?}");
    let shadows = inks.iter().filter(|ink| craft_theme::contrast_ratio((**ink).into(), resting_ink.into()) >= minimum).count();
    assert!(shadows > 1, "a contrasting shadow rings the title while hovered: {inks:?}");
}
