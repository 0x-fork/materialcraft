use craft_sbs::xml::{child_element, child_value, children_named};
use materialcraft_core::{ComponentUsage, Package, Value};
use materialcraft_formats::{project, sbs};
use roxmltree::{Document, Node};

const PORTS: &[u8] = br#"<package><content><graph><identifier v="Channels"/><paraminputs>
    <paraminput><identifier v="secondary"/><uid v="10"/><type v="2"/></paraminput>
    <paraminput><identifier v="source"/><uid v="20"/><type v="1"/><usages/></paraminput>
    <paraminput><identifier v="scale"/><uid v="30"/><isConnectable v="1"/><type v="256"/>
        <defaultValue><constantValueFloat1 v="1"/></defaultValue>
        <defaultWidget><name v="slider"/><options><option><name v="step"/><value v="0.125"/></option></options></defaultWidget>
        <visibleIf v="input.enabled &amp;&amp; input.detail"/></paraminput>
    </paraminputs><primaryInput v="20"/><graphOutputs><graphoutput><identifier v="packed"/><uid v="40"/>
        <usages><usage><components v="R"/><name v="custom&amp;one"/><colorspace v="linear"/></usage>
        <usage><components v="RGBA"/><name v="diffuse"/><colorspace v="sRGB"/></usage></usages>
        <visibleIf v="input.enabled &amp;&amp; input.detail"/></graphoutput></graphOutputs>
    <compNodes>
        <compNode><uid v="11"/><compImplementation><compInputBridge><entry v="10"/></compInputBridge></compImplementation></compNode>
        <compNode><uid v="21"/><compImplementation><compInputBridge><entry v="20"/></compInputBridge></compImplementation></compNode>
        <compNode><uid v="31"/><compImplementation><compInputBridge><entry v="30"/></compInputBridge></compImplementation></compNode>
        <compNode><uid v="41"/><compImplementation><compOutputBridge><output v="40"/></compOutputBridge></compImplementation></compNode>
    </compNodes></graph></content></package>"#;

fn imported() -> Package {
    sbs::read_sbs(PORTS, "channels.sbs", &|_| None).unwrap().pkg
}

fn port<'a>(graph: Node<'a, 'a>, identifier: &str) -> Node<'a, 'a> {
    graph
        .descendants()
        .find(|item| (item.has_tag_name("paraminput") || item.has_tag_name("graphoutput")) && child_value(*item, "identifier") == Some(identifier))
        .unwrap()
}

#[test]
fn archive_then_sbs_preserves_the_graph_interface() {
    let archive = project::ProjectFiles::build(&imported(), "channels.mcraft", true).unwrap().zip().unwrap();
    let reopened = project::read(&archive, "channels.mcraft").unwrap().pkg;
    let xml = String::from_utf8(sbs::write_sbs(&reopened).unwrap()).unwrap();
    let document = Document::parse(&xml).unwrap();
    let graph = document.descendants().find(|node| node.has_tag_name("graph")).unwrap();
    let source = port(graph, "source");
    assert_eq!(child_value(graph, "primaryInput").unwrap(), child_value(source, "uid").unwrap());
    assert!(!source.descendants().any(|node| node.has_tag_name("usage")));
    let scale = port(graph, "scale");
    let widget = child_element(scale, "defaultWidget").unwrap();
    assert_eq!(child_value(widget, "name"), Some("slider"));
    assert!(
        widget
            .descendants()
            .any(|node| node.has_tag_name("option") && child_value(node, "name") == Some("step") && child_value(node, "value") == Some("0.125"))
    );
    let packed = port(graph, "packed");
    for entry in [scale, packed] {
        assert_eq!(child_value(entry, "visibleIf"), Some("input.enabled && input.detail"));
    }
    let rows: Vec<_> = children_named(child_element(packed, "usages").unwrap(), "usage")
        .map(|row| ["components", "name", "colorspace"].map(|key| child_value(row, key).unwrap()))
        .collect();
    assert_eq!(rows, [["R", "custom&one", "linear"], ["RGBA", "diffuse", "sRGB"]]);
}

#[test]
fn port_edits_update_the_correct_declarations() {
    let mut package = imported();
    let graph = &mut package.graphs[0];
    let primary = graph.primary_input.unwrap();
    graph.remove_nodes(&[primary]);
    let output = graph.nodes.iter_mut().find(|node| node.def == "output").unwrap();
    output.params.insert("usage".into(), Value::Enum(ComponentUsage::index("roughness")));
    output.params.insert("usage_color_space".into(), Value::Text("raw".into()));
    let scale = graph.nodes.iter_mut().find(|node| node.def == "input_value").unwrap();
    scale.params.insert("default".into(), Value::Bool(true));
    let secondary = graph.nodes.iter_mut().find(|node| node.def == "input_grayscale").unwrap();
    secondary.params.insert("usage".into(), Value::Enum(ComponentUsage::index("height")));

    let xml = String::from_utf8(sbs::write_sbs(&package).unwrap()).unwrap();
    let document = Document::parse(&xml).unwrap();
    let graph = document.descendants().find(|node| node.has_tag_name("graph")).unwrap();
    assert!(child_element(graph, "primaryInput").is_none());
    let scale = port(graph, "scale");
    assert_eq!(child_value(scale, "type"), Some("4"));
    assert_eq!(child_value(child_element(scale, "defaultWidget").unwrap(), "name"), Some(""));
    let secondary = port(graph, "secondary").descendants().find(|node| node.has_tag_name("usage")).unwrap();
    assert_eq!(child_value(secondary, "name"), Some("height"));
    let rows: Vec<_> = port(graph, "packed")
        .descendants()
        .filter(|node| node.has_tag_name("usage"))
        .map(|row| ["components", "name", "colorspace"].map(|key| child_value(row, key).unwrap()))
        .collect();
    assert_eq!(rows, [["R", "roughness", "raw"], ["RGBA", "diffuse", "sRGB"]]);
}

#[test]
fn exposed_user_data_and_valid_slider_bounds_survive_archive_and_sbs() {
    let xml = br#"<package><content><graph><identifier v="Controls"/><paraminputs><paraminput>
        <identifier v="gain"/><uid v="101"/><type v="256"/><attributes><usertags v="Review &amp; QA"/></attributes>
        <defaultValue><constantValueFloat1 v="3"/></defaultValue><materialcraftValue><constantValueFloat1 v="-3"/></materialcraftValue>
        <defaultWidget><name v="slider"/><options><option><name v="min"/><value v="1"/></option>
        <option><name v="max"/><value v="0"/></option><option><name v="clamp"/><value v="1"/></option></options></defaultWidget>
        </paraminput></paraminputs></graph></content></package>"#;
    let initial = sbs::read_sbs(xml, "controls.sbs", &|_| None).unwrap().pkg;
    let input = &initial.graphs[0].exposed[0];
    assert_eq!((input.min, input.max), (0.0, 1.0));
    assert_eq!(input.default, Value::Float(input.max));
    assert_eq!(initial.graphs[0].inputs.get("gain"), Some(&Value::Float(input.min)));

    let archive = project::ProjectFiles::build(&initial, "controls.mcraft", true).unwrap().zip().unwrap();
    let restored = project::read(&archive, "controls.mcraft").unwrap().pkg;
    let xml = String::from_utf8(sbs::write_sbs(&restored).unwrap()).unwrap();
    let document = Document::parse(&xml).unwrap();
    let param = document.descendants().find(|n| n.has_tag_name("paraminput")).unwrap();
    assert_eq!(child_value(child_element(param, "attributes").unwrap(), "usertags"), Some("Review & QA"));
    let final_input = &sbs::read_sbs(xml.as_bytes(), "final.sbs", &|_| None).unwrap().pkg.graphs[0].exposed[0];
    assert_eq!(input, final_input);
}
