use super::*;

#[test]
#[cfg_attr(not(feature = "compute-adapter-tests"), ignore = "requires an admitted compute adapter")]
fn resident_sparse_quadrants_preserve_wrapped_parent_and_leaf_order() {
    super::super::logs();
    let gpu = NativeFilters::new(true, None);
    let mut pattern = overlapping_quadrants(8);
    let mut params = pattern.nodes[7].parameters.clone();
    params.remove("frameoffset");
    params.insert("patterntype".into(), Value::Int(4));
    params.insert("patternsize".into(), Value::Float2([2.0; 2]));
    for node in &mut pattern.nodes[2..] {
        node.parameters = params.clone();
    }

    // Keep twelve of each subtree's 32 leaf columns. The resulting copy
    // batches split inside subtrees, with additional wraps at the image edges
    let mut opacity = FunctionGraph::default();
    let pos = opacity.add("get_float2", &[], Some(Value::Text("$pos".into())));
    let x = opacity.add("swizzle1", &[pos], Some(Value::Int(0)));
    let groups = opacity.add_constant(Value::Float(8.0));
    let scaled = opacity.add("mul", &[x, groups], None);
    let group = opacity.add("floor", &[scaled], None);
    let local = opacity.add("sub", &[scaled, group], None);
    let fraction = opacity.add_constant(Value::Float(0.375));
    let visible = opacity.add("lr", &[local, fraction], None);
    let on = opacity.add_constant(Value::Float(0.7));
    let off = opacity.add_constant(Value::Float(0.0));
    opacity.output = Some(opacity.add("ifelse", &[visible, on, off], None));
    pattern.nodes[8].parameters.insert("opacity".into(), Value::Function(Box::new(opacity)));

    check(&gpu, pattern, OutputFormat::F32, [256, 256]);
}
