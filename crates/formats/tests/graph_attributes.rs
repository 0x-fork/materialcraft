use materialcraft_formats::sbs::{read_sbs, write_sbs};
use serde_json::json;

#[test]
fn native_graph_attributes_load_and_survive_sbs_save() {
    for kind in ["graph", "function"] {
        let body = if kind == "function" { "<type v=\"256\"/><paramValue><dynamicValue><paramNodes/></dynamicValue></paramValue>" } else { "" };
        let xml = format!(
            r#"<package><content><{kind}><identifier v="Stable_identifier"/><attributes>
            <label v="Readable &amp; non-unique label"/><description v="First line&#10;&lt;p&gt;Second line&lt;/p&gt;"/>
            <category v="Tools/Math"/><author v="Example author"/><authorURL v="https://example.org/?a=1&amp;b=2"/>
            <tags v="math utility"/><hideInLibrary v="1"/><group v="Utilities"/><userdata v="pipeline=example"/>
            </attributes>{body}</{kind}></content></package>"#
        );
        let imported = read_sbs(xml.as_bytes(), "attributes.sbs", &|_| None).unwrap().pkg;
        let expected = json!({"label": "Readable & non-unique label", "description": "First line\n<p>Second line</p>",
            "category": "Tools/Math", "author": "Example author", "authorUrl": "https://example.org/?a=1&b=2",
            "tags": "math utility", "hideInLibrary": true, "group": "Utilities", "userData": "pipeline=example"});

        assert_eq!(serde_json::to_value(&imported.graphs[0].attributes).unwrap(), expected, "{kind} import");

        let bytes = write_sbs(&imported).unwrap();
        let saved = read_sbs(&bytes, "saved.sbs", &|_| None).unwrap().pkg;

        assert_eq!(saved.graphs[0].name, "Stable_identifier");
        assert_eq!(serde_json::to_value(&saved.graphs[0].attributes).unwrap(), expected, "{kind} save");

        let xml = String::from_utf8(bytes).unwrap();

        assert!(xml.contains("<authorURL v="));
        assert!(xml.contains("<userdata v="));
        assert!(xml.contains("<hideInLibrary v=\"1\"/>"));
    }
}

#[test]
fn output_description_group_and_user_data_survive_a_save() {
    let xml = br#"<package><content><graph><identifier v="Out"/>
        <graphOutputs><graphoutput><identifier v="basecolor"/><uid v="7"/><attributes><label v="Base"/><description v="Albedo of the surface"/></attributes>
        <group v="Surface"/></graphoutput></graphOutputs>
        <compNodes><compNode><uid v="9"/><compImplementation><compOutputBridge><output v="7"/></compOutputBridge></compImplementation></compNode></compNodes>
        <root><rootOutputs><rootOutput><output v="7"/><format v="0"/><usertag v="pipeline tag"/></rootOutput></rootOutputs></root>
        </graph></content></package>"#;
    let text = |package: &materialcraft_core::Package, name: &str| match package.graphs[0].nodes[0].params.get(name) {
        Some(materialcraft_core::Value::Text(text)) => text.clone(),
        _ => String::new(),
    };
    let imported = read_sbs(xml, "out.sbs", &|_| None).unwrap().pkg;
    let expected = ["Albedo of the surface", "Surface", "pipeline tag"];

    assert_eq!(["description", "group", "user_data"].map(|name| text(&imported, name)), expected);

    let saved = read_sbs(&write_sbs(&imported).unwrap(), "saved.sbs", &|_| None).unwrap().pkg;

    assert_eq!(["description", "group", "user_data"].map(|name| text(&saved, name)), expected);
}

#[test]
fn an_output_export_format_and_mipmaps_survive_a_save() {
    let xml = br#"<package><content><graph><identifier v="Out"/>
        <graphOutputs><graphoutput><identifier v="basecolor"/><uid v="7"/></graphoutput></graphOutputs>
        <compNodes><compNode><uid v="9"/><compImplementation><compOutputBridge><output v="7"/></compOutputBridge></compImplementation></compNode></compNodes>
        <root><rootOutputs><rootOutput><output v="7"/><format v="17"/><mipmaps v="3"/><usertag v=""/></rootOutput></rootOutputs></root>
        </graph></content></package>"#;
    let imported = read_sbs(xml, "out.sbs", &|_| None).unwrap().pkg;
    let bytes = write_sbs(&imported).unwrap();
    let text = String::from_utf8(bytes.clone()).unwrap();

    assert!(text.contains(r#"<format v="17"/>"#), "the stored format number survives");
    assert!(text.contains(r#"<mipmaps v="3"/>"#), "the mipmap levels survive");

    let saved = read_sbs(&bytes, "saved.sbs", &|_| None).unwrap().pkg;
    let node = &saved.graphs[0].nodes[0];

    assert_eq!(node.params.get("export_format"), imported.graphs[0].nodes[0].params.get("export_format"));
    assert_eq!(node.params.get("mipmaps"), imported.graphs[0].nodes[0].params.get("mipmaps"));
}
