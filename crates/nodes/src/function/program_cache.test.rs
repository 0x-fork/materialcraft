use super::*;
use crate::function::{EvaluationContext, EvaluationState, FunctionScope, compile, compile::compile_program, compile_with_literal_inputs};
use materialcraft_core::{FunctionGraph, GraphInstance, GraphPort, Value, ValueType};
use std::collections::BTreeMap;

fn frame(variables: &BTreeMap<String, Value>) -> EvaluationContext<'_> {
    EvaluationContext { scope: FunctionScope::PixelProcessor, position: [0.25, 0.75], size: [8.0, 4.0], images: &[], image_formats: &[], tile: true, variables }
}

#[test]
fn shared_pixel_code_rebinds_seed_and_parameters() {
    let mut graph = FunctionGraph::input("sample_scale", ValueType::Float);
    let scale = graph.output.unwrap();
    let unit = graph.add_constant(Value::Float(1.0));
    let draw = graph.add("rand", &[unit], None);
    graph.output = Some(graph.add("mul", &[draw, scale], None));
    let full = BTreeMap::from([("sample_scale".into(), Value::Float(1.0))]);
    let first = frame(&full);
    let half = BTreeMap::from([("sample_scale".into(), Value::Float(0.5))]);
    let second = frame(&half);
    let original = compile_program(&graph, 18, &[], Some(&first)).unwrap();
    graph.nodes[0].pos = [20.0, 42.0];
    let edited = compile_program(&graph, 19, &[], Some(&second)).unwrap();

    assert!(Arc::ptr_eq(&original.code, &edited.code));
    let mut state = EvaluationState::default();
    let initial = original.evaluate_pixel(&first, &mut state).unwrap();
    let reseeded = edited.evaluate_pixel(&first, &mut state).unwrap();
    let scaled = edited.evaluate_pixel(&second, &mut state).unwrap();
    assert_ne!(initial, reseeded);
    assert_eq!(scaled, Value::Float(reseeded.as_f32().unwrap() * 0.5));
    assert_eq!(original.evaluate_pixel(&first, &mut state).unwrap(), initial);
}

#[test]
fn literal_bindings_and_resolved_call_edits_invalidate_code() {
    let source = FunctionGraph::input("amount", ValueType::Float);
    assert!(!compile(&source, 0).unwrap().output_is_literal());
    assert!(compile_with_literal_inputs(&source, 0, &["amount".into()]).unwrap().output_is_literal());

    let mut graph = FunctionGraph::default();
    graph.output = Some(graph.add("instance", &[], None));
    let node = &mut graph.nodes[0];
    node.inputs = vec![None];
    node.instance = Some(GraphInstance {
        graph: "sample".into(),
        label: String::new(),
        package: String::new(),
        inputs: vec![GraphPort { identifier: "amount".into(), type_code: ValueType::Float as u32 }],
        outputs: vec![],
        defaults: BTreeMap::from([("amount".into(), Value::Float(0.25))]),
    });
    node.source = Some(Ok(Arc::new(source)));

    let eval = |graph: &FunctionGraph| compile(graph, 0).unwrap().evaluate(&frame(&BTreeMap::new()), &mut EvaluationState::default()).unwrap();
    assert_eq!(eval(&graph), Value::Float(0.25));
    graph.nodes[0].instance.as_mut().unwrap().defaults.insert("amount".into(), Value::Float(0.75));
    assert_eq!(eval(&graph), Value::Float(0.75));
    graph.nodes[0].source = Some(Ok(Arc::new(FunctionGraph::constant(Value::Float(0.125)))));
    assert_eq!(eval(&graph), Value::Float(0.125));
    graph.nodes[0].source = None;
    assert!(compile(&graph, 0).is_err());
}

#[test]
fn eviction_releases_code_after_last_borrower_and_skips_oversize_fills() {
    let key = |n| ProgramKey::function(&FunctionGraph::constant(Value::Float(n)), &[], None).unwrap();
    let mut cache = ProgramCache::new(1024);
    let value = Arc::new(());
    let weak = Arc::downgrade(&value);
    cache.insert(key(0.0), value, 512);
    cache.insert(key(0.5), Arc::new(()), 2048);
    let borrowed = cache.get(&key(0.0)).unwrap();
    cache.insert(key(-0.0), Arc::new(()), 512);

    assert!(cache.get(&key(0.0)).is_none());
    assert!(cache.get(&key(-0.0)).is_some());
    assert!(weak.upgrade().is_some());
    drop(borrowed);
    assert!(weak.upgrade().is_none());
}
