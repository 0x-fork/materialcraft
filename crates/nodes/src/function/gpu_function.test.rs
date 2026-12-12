use super::*;

#[test]
fn alternating_functions_reuse_source_with_current_image_and_value_bindings() {
    let mut graph = FunctionGraph::input("position", ValueType::Float2);
    let sample = graph.add("samplelum", &[graph.output.unwrap()], Some(Value::Int2([0, 1])));
    let gain = graph.add("get_float1", &[], Some(Value::Text("gain".into())));
    graph.output = Some(graph.add("mul", &[sample, gain], None));
    let cook = |size, kind, format, uv, gain| {
        let frame = EvaluationContext {
            scope: FunctionScope::ValueProcessor,
            position: [0.0; 2],
            size: [1.0; 2],
            images: &[],
            image_formats: &[format],
            tile: true,
            variables: &BTreeMap::from([("position".into(), Value::Float2(uv))]),
        };
        let resident = BTreeMap::from([("gain", (ValueType::Float, gain))]);
        compile_gpu_function(&graph, 0, &[], &frame, &[Some((size, kind))], &resident, None)
    };

    let first = cook([8, 4], Kind::Gray, OutputFormat::U8, [0.25; 2], 0.25).unwrap();
    let alternate = cook([8, 4], Kind::Color, OutputFormat::U8, [0.25; 2], 0.25).unwrap();
    assert_ne!(first.source, alternate.source);
    let before = COMPILES.with(std::cell::Cell::get);
    let next = cook([16, 8], Kind::Gray, OutputFormat::U16, [0.5; 2], 0.5).unwrap();

    assert_eq!(before, COMPILES.with(std::cell::Cell::get));
    assert_eq!(next.source, first.source);
    assert!(next.bindings == first.bindings);
    assert!(next.magnitude > first.magnitude);
    assert!(next.uniforms.iter().any(|v| v[..2] == [16.0, 8.0]));
    assert!(next.uniforms.iter().any(|v| v[..2] == [0.5; 2]));
    assert!(next.uniforms.iter().any(|v| v[0] == 65535.0));
    assert!(cook([17, 8], Kind::Gray, OutputFormat::U8, [0.5; 2], 0.5).is_none());
    assert!(cook([16, 8], Kind::Gray, OutputFormat::U8, [f32::MAX; 2], 0.5).is_none());
    assert!(cook([16, 8], Kind::Gray, OutputFormat::U8, [0.5; 2], f32::MAX).is_none());
}
