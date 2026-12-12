use crate::compute::NativeFilters;

use craft_texture::{Image, Kind};
use materialcraft_core::{FunctionGraph, OutputFormat, PatternGraph, PatternNodeKind, Value};
use materialcraft_nodes::{
    CookContext,
    atomic::{ComputedImage, MaterialImage},
    find, output_precision, resolve_params,
};
use std::{collections::BTreeMap, sync::Arc};

struct TestLog;
impl log::Log for TestLog {
    fn enabled(&self, _: &log::Metadata<'_>) -> bool {
        true
    }
    fn log(&self, record: &log::Record<'_>) {
        if record.level() <= log::Level::Warn || record.target().ends_with("function_device") {
            eprintln!("{}", record.args());
        }
    }
    fn flush(&self) {}
}
fn logs() {
    static LOG: TestLog = TestLog;
    static START: std::sync::Once = std::sync::Once::new();
    START.call_once(|| {
        let _ = log::set_logger(&LOG);
        log::set_max_level(log::LevelFilter::Debug);
    });
}

fn graph(pattern: i32, blend: i32, filtering: i32, premultiplied: bool) -> PatternGraph {
    let mut graph = PatternGraph::with_root(PatternNodeKind::Quadrant);
    graph.nodes[0].parameters = BTreeMap::from([
        ("patterntype".into(), Value::Int(pattern)),
        ("patternsize".into(), Value::Float2([0.63, -0.71])),
        ("frameoffset".into(), Value::Float2([0.21, -0.07])),
        ("patternrotation".into(), Value::Float(0.1375)),
        ("patternsuppl".into(), Value::Float(0.41)),
        ("blendingmode".into(), Value::Int(blend)),
        ("opacity".into(), Value::Float4([0.73, 0.39, 0.61, 0.67])),
        ("imagefiltering".into(), Value::Int(filtering)),
        ("imagepremul".into(), Value::Bool(premultiplied)),
    ]);
    graph
}

fn compare(actual: &Image, reference: &Image, format: OutputFormat, label: &str) {
    assert_eq!((actual.width(), actual.height(), actual.kind()), (reference.width(), reference.height(), reference.kind()), "{label}");
    let (index, maximum) = actual
        .data()
        .iter()
        .zip(reference.data())
        .enumerate()
        .map(|(index, (&a, &b))| {
            assert!(a.is_finite() && b.is_finite(), "{label}: non-finite channel at {index}");
            (index, (a - b).abs())
        })
        .max_by(|(_, a), (_, b)| a.total_cmp(b))
        .unwrap();
    let tolerance = match format {
        OutputFormat::U8 => 1.0 / 255.0,
        OutputFormat::F16 => 0.002,
        _ => 3.0 / 65535.0,
    };
    assert!(maximum <= tolerance, "{label}: maximum channel error {maximum} at {index}, GPU={} CPU={}", actual.data()[index], reference.data()[index]);
}

#[test]
#[ignore = "requires an admitted compute adapter"]
fn gpu_traversal_branches_and_reads_resident_image_properties() {
    logs();
    let executor = NativeFilters::new(true, None);
    let definition = find("fx_map").unwrap();
    let format = OutputFormat::U16;
    let source_graph = graph(3, 0, 0, false);
    let source = resolve_params(definition, &BTreeMap::from([("pattern".into(), Value::PatternGraph(Box::new(source_graph)))]));
    let variables = BTreeMap::new();
    let context =
        CookContext { w: 64, h: 32, seed: 1, format, tile: true, inputs: &[], input_formats: &[], params: &source, vars: &variables, resource: &|_| None };
    let (rendered, _, _) = materialcraft_nodes::pattern::cook_with_executor(&context, &[], false, format, None, Some(&executor), None).unwrap();
    let ComputedImage::Device(plane) = rendered else { panic!("source must be resident") };
    let kind = if context.b("color_mode") { Kind::Color } else { Kind::Gray };
    let expected_source = plane.download().unwrap();
    let resident = MaterialImage::new([64, 32], kind, format, plane, || None);

    let mut pattern = PatternGraph::with_root(PatternNodeKind::Quadrant);
    let repeat = pattern.add(PatternNodeKind::Iterate).unwrap();
    let select = pattern.add(PatternNodeKind::Switch).unwrap();
    let draw = pattern.add(PatternNodeKind::Quadrant).unwrap();
    pattern.nodes[0].children[1] = Some(repeat);
    pattern.nodes[0].children[2] = Some(repeat);
    pattern.nodes[1].children[1] = Some(select);
    pattern.nodes[1].parameters.insert("numberadded".into(), Value::Int(3));
    pattern.nodes[2].children[1] = Some(draw);
    let mut branch = FunctionGraph::default();
    let pos = branch.add("get_float2", &[], Some(Value::Text("$pos".into())));
    let sample = branch.add("samplelum", &[pos], Some(Value::Int2([0, 0])));
    let threshold = branch.add("const_float1", &[], Some(Value::Float(0.125)));
    branch.output = Some(branch.add("gt", &[sample, threshold], None));
    pattern.nodes[2].parameters.insert("switch".into(), Value::Function(Box::new(branch)));
    let mut tint = FunctionGraph::default();
    let pos = tint.add("get_float2", &[], Some(Value::Text("$pos".into())));
    let sample = tint.add("samplecol", &[pos], Some(Value::Int2([0, 3])));
    let red = tint.add("swizzle1", &[sample], Some(Value::Int(0)));
    tint.output = Some(tint.add("rand", &[red], None));
    pattern.nodes[3].parameters = BTreeMap::from([
        ("patterntype".into(), Value::Int(2)),
        ("patternsize".into(), Value::Float2([0.75; 2])),
        ("opacity".into(), Value::Function(Box::new(tint))),
    ]);
    let parameters = resolve_params(definition, &BTreeMap::from([("pattern".into(), Value::PatternGraph(Box::new(pattern)))]));
    let host = CookContext { params: &parameters, inputs: &[None, Some(expected_source)], input_formats: &[format; 2], ..context };
    let device = CookContext { inputs: &[None, None], ..host };
    let expected = output_precision::apply((definition.cook)(&host).unwrap().remove(0), format);
    let (actual, _, stats) =
        materialcraft_nodes::pattern::cook_with_material_inputs(&device, &[], false, format, &[None, Some(&resident)], Some(&executor), None).unwrap();

    let stats = stats.expect("cook must publish a GPU result");
    assert!(stats.readback_bytes > 0 && stats.readback_bytes < resident.plane.bytes(), "read only compact traversal records");
    assert!(stats.dispatches >= 2 && stats.reused_input_bytes > 0);
    assert!(resident.ready_host().is_none(), "properties must sample the resident plane");
    let actual = actual.into_host().unwrap();
    assert!(actual.data().iter().any(|&value| value > 0.0));
    compare(&actual, &expected, format, "GPU switching, iteration, and resident property sampling");
}

#[test]
#[ignore = "requires an admitted compute adapter"]
fn color_and_image_fx_maps_match_the_cpu_and_keep_connected_inputs_resident() {
    logs();
    let executor = NativeFilters::new(true, None);
    let definition = find("fx_map").unwrap();
    for kind in [Kind::Gray, Kind::Color] {
        for format in [OutputFormat::U8, OutputFormat::U16, OutputFormat::F16, OutputFormat::F32] {
            let image = output_precision::apply(
                Image::generate(32, 16, kind, |x, y| [x as f32 / 31.0, y as f32 / 15.0, ((x + y) % 7) as f32 / 6.0, ((x + 2 * y) % 5) as f32 / 4.0]),
                format,
            );
            let inputs = [Some(image.clone()), Some(image.clone())];
            let input_formats = [format; 2];
            for pattern in (2..=18).chain([256]) {
                for blend in 0..=2 {
                    for filtering in if pattern == 256 { 0..=2 } else { 1..=1 } {
                        for premultiplied in if pattern == 256 && kind == Kind::Color { vec![false, true] } else { vec![false] } {
                            let params = resolve_params(
                                definition,
                                &BTreeMap::from([
                                    ("pattern".into(), Value::PatternGraph(Box::new(graph(pattern, blend, filtering, premultiplied)))),
                                    ("color_mode".into(), Value::Bool(kind == Kind::Color)),
                                ]),
                            );
                            let vars = BTreeMap::new();
                            let context = CookContext {
                                w: 64,
                                h: 32,
                                seed: 1,
                                format,
                                tile: true,
                                inputs: &inputs,
                                input_formats: &input_formats,
                                params: &params,
                                vars: &vars,
                                resource: &|_| None,
                            };
                            let reference = output_precision::apply((definition.cook)(&context).unwrap().remove(0), format);
                            let (actual, _, stats) =
                                materialcraft_nodes::pattern::cook_with_executor(&context, &[], false, format, None, Some(&executor), None).unwrap();
                            let stats = stats.expect("FX-Map must use the GPU");
                            if kind == Kind::Gray && format == OutputFormat::U8 && pattern == 2 && blend == 0 {
                                eprintln!("FX-Map adapter: {}", stats.adapter);
                            }
                            assert_eq!(stats.readback_bytes, 0);
                            let ComputedImage::Device(plane) = actual else { panic!("FX-Map must publish a device plane") };
                            let label = format!("{kind:?}/{format:?}/{pattern}/{blend}/{filtering}/{premultiplied}");
                            compare(&plane.download().unwrap(), &reference, format, &label);
                            if pattern == 2 && blend == 0 {
                                let resident = MaterialImage::new([64, 32], kind, format, Arc::clone(&plane), || None);
                                let params = resolve_params(
                                    definition,
                                    &BTreeMap::from([
                                        ("pattern".into(), Value::PatternGraph(Box::new(graph(256, 1, 0, false)))),
                                        ("color_mode".into(), Value::Bool(kind == Kind::Color)),
                                    ]),
                                );
                                let host = reference.clone();
                                let host_context = CookContext { inputs: &[Some(host.clone()), Some(host)], params: &params, ..context };
                                let expected = output_precision::apply((definition.cook)(&host_context).unwrap().remove(0), format);
                                let device_context = CookContext { inputs: &[None, None], params: &params, ..context };
                                let (result, _, stats) = materialcraft_nodes::pattern::cook_with_material_inputs(
                                    &device_context,
                                    &[],
                                    false,
                                    format,
                                    &[Some(&resident), Some(&resident)],
                                    Some(&executor),
                                    None,
                                )
                                .unwrap();
                                let stats = stats.unwrap();
                                assert!(stats.reused_input_bytes > 0);
                                assert_eq!(stats.readback_bytes, 0);
                                assert!(resident.ready_host().is_none());
                                compare(&result.into_host().unwrap(), &expected, format, &label);
                            }
                        }
                    }
                }
            }
        }
    }
}

#[test]
#[ignore = "requires an admitted compute adapter"]
fn empty_and_rectangular_fx_maps_render_on_the_gpu() {
    logs();
    let executor = NativeFilters::new(true, None);
    let definition = find("fx_map").unwrap();
    for kind in [Kind::Gray, Kind::Color] {
        for pattern in [0, 9, 256] {
            let params = resolve_params(
                definition,
                &BTreeMap::from([
                    ("pattern".into(), Value::PatternGraph(Box::new(graph(pattern, 1, 1, false)))),
                    ("background".into(), Value::Float4([0.1, 0.4, 0.7, 0.9])),
                    ("color_mode".into(), Value::Bool(kind == Kind::Color)),
                ]),
            );
            let vars = BTreeMap::new();
            let context = CookContext {
                w: 73,
                h: 41,
                seed: 1,
                format: OutputFormat::U16,
                tile: true,
                inputs: &[],
                input_formats: &[],
                params: &params,
                vars: &vars,
                resource: &|_| None,
            };
            let reference = output_precision::apply((definition.cook)(&context).unwrap().remove(0), context.format);
            let (actual, _, stats) =
                materialcraft_nodes::pattern::cook_with_executor(&context, &[], false, context.format, None, Some(&executor), None).unwrap();
            assert!(stats.is_some());
            compare(&actual.into_host().unwrap(), &reference, context.format, "rectangular FX-Map");
        }
    }
}

#[test]
#[ignore = "requires an admitted compute adapter"]
fn streamed_fx_map_draws_preserve_unsaturated_accumulation_on_device() {
    logs();
    let executor = NativeFilters::new(true, None);
    let definition = find("fx_map").unwrap();
    let mut pattern = PatternGraph::with_root(PatternNodeKind::Quadrant);
    for _ in 0..7 {
        let parent = pattern.nodes.len() - 1;
        let child = pattern.add(PatternNodeKind::Quadrant).unwrap();
        pattern.nodes[parent].children[0] = Some(child);
    }
    let iterate = pattern.add(PatternNodeKind::Iterate).unwrap();
    pattern.nodes[7].children[0] = Some(iterate);
    pattern.nodes[8].parameters.insert("numberadded".into(), Value::Int(9000));
    let stamp = pattern.add(PatternNodeKind::Quadrant).unwrap();
    pattern.nodes[8].children[1] = Some(stamp);
    pattern.nodes[9].parameters =
        BTreeMap::from([("patterntype".into(), Value::Int(2)), ("patternsize".into(), Value::Float2([1024.0; 2])), ("opacity".into(), Value::Float(0.0002))]);
    for format in [OutputFormat::U16, OutputFormat::F32] {
        let params = resolve_params(
            definition,
            &BTreeMap::from([
                ("pattern".into(), Value::PatternGraph(Box::new(pattern.clone()))),
                ("roughness".into(), Value::Float(0.0)),
                ("color_mode".into(), Value::Bool(false)),
            ]),
        );
        let vars = BTreeMap::new();
        let context =
            CookContext { w: 4, h: 4, seed: 1, format, tile: false, inputs: &[], input_formats: &[], params: &params, vars: &vars, resource: &|_| None };
        let reference = output_precision::apply((definition.cook)(&context).unwrap().remove(0), format);
        let (actual, _, stats) = materialcraft_nodes::pattern::cook_with_executor(&context, &[], false, format, None, Some(&executor), None).unwrap();
        let stats = stats.unwrap();
        assert!(stats.dispatches > 1, "the fixture must cross a device batch boundary");
        assert_eq!(stats.readback_bytes, 0);
        let actual = actual.into_host().unwrap();
        compare(&actual, &reference, format, "streamed draws");
        let (device, _, traversal) = materialcraft_nodes::pattern::cook_with_material_inputs(&context, &[], false, format, &[], Some(&executor), None).unwrap();
        // This graph crosses a traversal dispatch boundary. It must still submit all raster chunks
        assert!(traversal.unwrap().dispatches >= stats.dispatches + 2);
        compare(&device.into_host().unwrap(), &reference, format, "streamed GPU records");
        if format == OutputFormat::F32 {
            assert!(actual.data().iter().all(|value| *value > 1.0));
        }
    }
}

#[test]
#[ignore = "requires an admitted compute adapter"]
fn fx_map_image_stamps_fit_four_storage_bindings() {
    use crate::compute::blur_device::{FilterGpu, filter_instance};
    use craft_gpu_device::{Preference, Request, open};
    logs();
    let request = Request { limits: Some(wgpu::Limits { max_storage_buffers_per_shader_stage: 4, ..Default::default() }), ..Default::default() };
    let opened = open(&filter_instance().unwrap(), None, &Preference::Auto, &request).unwrap();
    let gpu = FilterGpu { info: opened.adapter.get_info(), device: opened.device, queue: opened.queue, health: opened.health };
    let executor = NativeFilters::new(true, Some(gpu));
    let definition = find("fx_map").unwrap();
    let params = resolve_params(
        definition,
        &BTreeMap::from([("pattern".into(), Value::PatternGraph(Box::new(graph(256, 1, 0, false)))), ("color_mode".into(), Value::Bool(true))]),
    );
    let source = output_precision::apply(Image::generate(64, 32, Kind::Color, |x, y| [x as f32 / 63.0, y as f32 / 31.0, 0.3, 0.8]), OutputFormat::U16);
    let vars = BTreeMap::new();
    let context = CookContext {
        w: 32,
        h: 16,
        seed: 1,
        format: OutputFormat::U16,
        tile: false,
        inputs: &[None, Some(source)],
        input_formats: &[OutputFormat::U16; 2],
        params: &params,
        vars: &vars,
        resource: &|_| None,
    };
    let reference = output_precision::apply((definition.cook)(&context).unwrap().remove(0), context.format);
    let (actual, _, stats) = materialcraft_nodes::pattern::cook_with_executor(&context, &[], false, context.format, None, Some(&executor), None).unwrap();
    assert_eq!(stats.unwrap().readback_bytes, 0);
    compare(&actual.into_host().unwrap(), &reference, context.format, "four storage bindings");
}

#[test]
#[ignore = "requires an admitted compute adapter"]
fn deep_fx_map_keeps_scopes_and_draw_order_across_device_dispatches() {
    logs();
    let executor = NativeFilters::new(true, None);
    let definition = find("fx_map").unwrap();
    // Cross both the old node limit and the old visit limit. A single shared subtree
    // produces 65,536 different draws. Its root's local survives multiple dispatches.
    let mut pattern = PatternGraph::with_root(PatternNodeKind::Dot);
    for _ in 0..65 {
        let parent = pattern.nodes.len() - 1;
        pattern.nodes[parent].children[0] = Some(pattern.add(PatternNodeKind::Dot).unwrap());
    }
    let parent = pattern.nodes.len() - 1;
    pattern.nodes[parent].children[0] = Some(pattern.add(PatternNodeKind::Quadrant).unwrap());
    let mut offset = FunctionGraph::default();
    let pos = offset.add("get_float2", &[], Some(Value::Text("$pos".into())));
    let gain = offset.add("dot", &[pos, pos], None);
    let write = offset.add("set", &[gain], Some(Value::Text("gain".into())));
    let zero = offset.add_constant(Value::Float2([0.0; 2]));
    offset.output = Some(offset.add("sequence", &[write, zero], None));
    pattern.nodes.last_mut().unwrap().parameters.insert("branchoffset".into(), Value::Function(Box::new(offset)));
    // A background stamp pushes the ordered draw stream into a second raster batch.
    pattern.nodes.last_mut().unwrap().parameters.insert("patterntype".into(), Value::Int(2));
    pattern.nodes.last_mut().unwrap().parameters.insert("opacity".into(), Value::Float(0.125));
    for _ in 0..8 {
        let parent = pattern.nodes.len() - 1;
        let child = pattern.add(PatternNodeKind::Quadrant).unwrap();
        pattern.nodes[parent].children.fill(Some(child));
    }
    let mut opacity = FunctionGraph::default();
    let gain = opacity.add("get_float1", &[], Some(Value::Text("gain".into())));
    let pos = opacity.add("get_float2", &[], Some(Value::Text("$pos".into())));
    let r2 = opacity.add("dot", &[pos, pos], None);
    opacity.output = Some(opacity.add("mul", &[gain, r2], None));
    pattern.nodes.last_mut().unwrap().parameters =
        BTreeMap::from([("patterntype".into(), Value::Int(2)), ("opacity".into(), Value::Function(Box::new(opacity)))]);
    let stats = check_program(&executor, definition, pattern, 256);
    assert!(stats.dispatches > 2 && stats.reused_input_bytes > 0);
}

fn check_program(
    executor: &NativeFilters,
    definition: &materialcraft_nodes::NodeDefinition,
    pattern: PatternGraph,
    size: u32,
) -> materialcraft_nodes::atomic::BlurExecution {
    let params = resolve_params(
        definition,
        &BTreeMap::from([
            ("pattern".into(), Value::PatternGraph(Box::new(pattern))),
            ("roughness".into(), Value::Float(0.0)),
            ("color_mode".into(), Value::Bool(false)),
        ]),
    );
    let vars = BTreeMap::new();
    let context = CookContext {
        w: size,
        h: size,
        seed: 13,
        format: OutputFormat::F32,
        tile: false,
        inputs: &[],
        input_formats: &[],
        params: &params,
        vars: &vars,
        resource: &|_| None,
    };
    let expected = (definition.cook)(&context).unwrap().remove(0);
    let (actual, _, stats) = materialcraft_nodes::pattern::cook_with_material_inputs(&context, &[], false, context.format, &[], Some(executor), None).unwrap();
    let stats = stats.unwrap();
    assert!(stats.readback_bytes > 0 && stats.dispatches >= 2);
    assert!(matches!(actual, ComputedImage::Device(_)));
    let actual = actual.into_host().unwrap();
    assert!(actual.data().iter().any(|&v| v > 0.0));
    compare(&actual, &expected, context.format, "GPU traversal");
    stats
}

#[test]
#[ignore = "requires an admitted compute adapter"]
fn fx_map_loop_carries_local_values_into_a_later_property() {
    logs();
    let executor = NativeFilters::new(true, None);
    let mut pattern = PatternGraph::with_root(PatternNodeKind::Quadrant);
    let mut offset = FunctionGraph::default();
    let zero = offset.add_constant(Value::Float(0.0));
    let init = offset.add("set", &[zero], Some(Value::Text("alpha".into())));
    let done = offset.add_constant(Value::Bool(false));
    let old = offset.add("get_float1", &[], Some(Value::Text("alpha".into())));
    let increment = offset.add_constant(Value::Float(0.125));
    let plus = offset.add("add", &[old, increment], None);
    let step = offset.add("set", &[plus], Some(Value::Text("alpha".into())));
    offset.output = Some(offset.add("while", &[init, done, step], Some(Value::Int(3))));
    let mut color = FunctionGraph::default();
    color.output = Some(color.add("get_float1", &[], Some(Value::Text("alpha".into()))));
    let child = pattern.add(PatternNodeKind::Quadrant).unwrap();
    pattern.nodes[0].children[0] = Some(child);
    pattern.nodes[0].parameters = BTreeMap::from([("patterntype".into(), Value::Int(2)), ("opacity".into(), Value::Function(Box::new(offset)))]);
    pattern.nodes[1].parameters = BTreeMap::from([("patterntype".into(), Value::Int(2)), ("opacity".into(), Value::Function(Box::new(color)))]);
    check_program(&executor, find("fx_map").unwrap(), pattern, 32);
}

#[test]
#[ignore = "requires an admitted compute adapter"]
fn six_level_fx_map_preserves_overlapping_branches_and_shared_random_draws() {
    logs();
    let executor = NativeFilters::new(true, None);
    let mut pattern = PatternGraph::with_root(PatternNodeKind::Quadrant);
    let branch = pattern.add(PatternNodeKind::Quadrant).unwrap();
    pattern.nodes[0].children.fill(Some(branch));
    let mut opacity = FunctionGraph::default();
    let pos = opacity.add("get_float2", &[], Some(Value::Text("$pos".into())));
    let x = opacity.add("swizzle1", &[pos], Some(Value::Int(0)));
    let half = opacity.add_constant(Value::Float(0.5));
    let left = opacity.add("lr", &[x, half], None);
    let noise = opacity.add("rand", &[half], None);
    let raised = opacity.add("add", &[noise, half], None);
    let selected = opacity.add("ifelse", &[left, noise, raised], None);
    opacity.output = Some(opacity.add("mul", &[selected, noise], None));
    pattern.nodes[1].parameters = BTreeMap::from([
        ("patterntype".into(), Value::Int(2)),
        ("patternsize".into(), Value::Float2([3.0; 2])),
        ("blendingmode".into(), Value::Int(1)),
        ("opacity".into(), Value::Function(Box::new(opacity))),
    ]);
    for _ in 1..6 {
        let parent = pattern.nodes.len() - 1;
        pattern.nodes[parent].children[0] = Some(pattern.add(PatternNodeKind::Quadrant).unwrap());
    }
    check_program(&executor, find("fx_map").unwrap(), pattern, 32);
}

#[test]
#[ignore = "requires an admitted compute adapter"]
fn fixed_empty_switch_skips_nested_repetitions_and_unreachable_properties() {
    logs();
    let executor = NativeFilters::new(true, None);
    let definition = find("fx_map").unwrap();
    let mut pattern = PatternGraph::with_root(PatternNodeKind::Iterate);
    let inner = pattern.add(PatternNodeKind::Iterate).unwrap();
    let switch = pattern.add(PatternNodeKind::Switch).unwrap();
    pattern.nodes[0].children[1] = Some(inner);
    pattern.nodes[0].parameters.insert("numberadded".into(), Value::Int(300));
    pattern.nodes[1].children[1] = Some(switch);
    pattern.nodes[1].parameters.insert("numberadded".into(), Value::Int(10_000));
    pattern.nodes[2].parameters.insert("switch".into(), Value::Bool(false));
    pattern.add(PatternNodeKind::Quadrant).unwrap();
    let mut wrong_type = FunctionGraph::default();
    wrong_type.output = Some(wrong_type.add("const_int1", &[], Some(Value::Int(1))));
    pattern.nodes[3].parameters.insert("frameoffset".into(), Value::Function(Box::new(wrong_type)));
    let params = resolve_params(
        definition,
        &BTreeMap::from([("pattern".into(), Value::PatternGraph(Box::new(pattern))), ("background".into(), Value::Float4([0.75; 4]))]),
    );
    let vars = BTreeMap::new();
    let format = OutputFormat::F32;
    let context = CookContext { w: 4, h: 4, seed: 1, format, tile: false, inputs: &[], input_formats: &[], params: &params, vars: &vars, resource: &|_| None };

    let expected = (definition.cook)(&context).unwrap().remove(0);
    let (actual, _, stats) = materialcraft_nodes::pattern::cook_with_material_inputs(&context, &[], false, format, &[], Some(&executor), None).unwrap();

    assert!(stats.is_some());
    compare(&actual.into_host().unwrap(), &expected, format, "empty switch");
}

#[test]
#[ignore = "requires an admitted compute adapter"]
fn fx_map_float_background_filter_handles_cancellation_and_infinity() {
    logs();
    let executor = NativeFilters::new(true, None);
    let definition = find("fx_map").unwrap();
    let params = resolve_params(
        definition,
        &BTreeMap::from([("pattern".into(), Value::PatternGraph(Box::new(graph(0, 0, 0, false)))), ("color_mode".into(), Value::Bool(false))]),
    );
    let vars = BTreeMap::new();
    let large = (1_u32 << 30) as f32;
    for (format, values) in [(OutputFormat::F32, [large, -large, 1.0, 1.0]), (OutputFormat::F16, [f32::INFINITY, 1.0, 0.0, 0.0])] {
        let source = Image::gray(2, 2, |x, y| values[(x + 2 * y) as usize]);
        let context = CookContext {
            w: 1,
            h: 1,
            seed: 1,
            format,
            tile: false,
            inputs: &[Some(source)],
            input_formats: &[format],
            params: &params,
            vars: &vars,
            resource: &|_| None,
        };

        let expected = (definition.cook)(&context).unwrap().remove(0);
        let (actual, _, stats) = materialcraft_nodes::pattern::cook_with_executor(&context, &[], false, format, None, Some(&executor), None).unwrap();

        assert!(stats.is_some());
        assert_eq!(actual.into_host().unwrap().data(), expected.data());
    }
}

#[test]
#[ignore = "requires an admitted compute adapter"]
fn fx_map_rejects_an_overflow_before_output_quantization() {
    logs();
    let executor = NativeFilters::new(true, None);
    let definition = find("fx_map").unwrap();
    let mut pattern = PatternGraph::with_root(PatternNodeKind::Quadrant);
    pattern.nodes[0].parameters.insert("patterntype".into(), Value::Int(2));
    pattern.nodes[0].parameters.insert("opacity".into(), Value::Float(3.0e38));
    let params = resolve_params(
        definition,
        &BTreeMap::from([
            ("pattern".into(), Value::PatternGraph(Box::new(pattern))),
            ("color_mode".into(), Value::Bool(false)),
            ("opacity".into(), Value::Float(1.0)),
        ]),
    );
    let vars = BTreeMap::new();
    let format = OutputFormat::F32;
    let context = CookContext {
        w: 4,
        h: 4,
        seed: 1,
        format,
        tile: false,
        inputs: &[Some(Image::gray(4, 4, |_, _| 3.0e38))],
        input_formats: &[format],
        params: &params,
        vars: &vars,
        resource: &|_| None,
    };

    assert!((definition.cook)(&context).is_err());
    let result = materialcraft_nodes::pattern::cook_with_executor(&context, &[], false, format, None, Some(&executor), None);
    assert!(result.is_err());
}

#[test]
#[ignore = "requires an admitted compute adapter"]
fn fx_map_preserves_undefined_background_channels() {
    logs();
    let executor = NativeFilters::new(true, None);
    let definition = find("fx_map").unwrap();
    let mut pattern = PatternGraph::with_root(PatternNodeKind::Quadrant);
    pattern.nodes[0].parameters =
        BTreeMap::from([("patterntype".into(), Value::Int(17)), ("opacity".into(), Value::Float(0.0)), ("patternsuppl".into(), Value::Float(0.0))]);
    let params =
        resolve_params(definition, &BTreeMap::from([("pattern".into(), Value::PatternGraph(Box::new(pattern))), ("color_mode".into(), Value::Bool(false))]));
    let vars = BTreeMap::new();
    let format = OutputFormat::F32;
    let inputs = [Some(Image::gray(4, 4, |x, _| if x == 2 { f32::NAN } else { 0.25 }))];
    let context =
        CookContext { w: 4, h: 4, seed: 1, format, tile: false, inputs: &inputs, input_formats: &[format], params: &params, vars: &vars, resource: &|_| None };

    let expected = (definition.cook)(&context).unwrap().remove(0);
    let (actual, _, stats) = materialcraft_nodes::pattern::cook_with_material_inputs(&context, &[], false, format, &[], Some(&executor), None).unwrap();
    let actual = actual.into_host().unwrap();

    assert!(stats.unwrap().readback_bytes > 0);
    assert!(expected.data().iter().any(|v| v.is_nan()));
    assert!(actual.data().iter().zip(expected.data()).all(|(a, b)| a.to_bits() == b.to_bits()));
}

#[test]
#[ignore = "requires an admitted compute adapter"]
fn fx_map_validates_grayscale_tint_only_for_a_selected_image() {
    use materialcraft_core::ValueType;

    logs();
    let executor = NativeFilters::new(true, None);
    let definition = find("fx_map").unwrap();
    let tint = Value::Float4([f32::INFINITY, 0.0, 0.0, 1.0]);
    for expression in [FunctionGraph::input("tint", ValueType::Float4), FunctionGraph::constant(tint.clone())] {
        let mut pattern = PatternGraph::with_root(PatternNodeKind::Quadrant);
        pattern.nodes[0].parameters = BTreeMap::from([
            ("patterntype".into(), Value::Int(1)),
            ("imageindex".into(), Value::Function(Box::new(FunctionGraph::input("slot", ValueType::Integer)))),
            ("opacity".into(), Value::Function(Box::new(expression))),
        ]);
        let params = resolve_params(
            definition,
            &BTreeMap::from([("pattern".into(), Value::PatternGraph(Box::new(pattern))), ("color_mode".into(), Value::Bool(false))]),
        );
        let vars = BTreeMap::from([("slot".into(), Value::Int(0)), ("tint".into(), tint.clone())]);
        let format = OutputFormat::F32;
        let context =
            CookContext { w: 4, h: 4, seed: 1, format, tile: false, inputs: &[], input_formats: &[], params: &params, vars: &vars, resource: &|_| None };
        let cook = |context: &CookContext| materialcraft_nodes::pattern::cook_with_material_inputs(context, &[], false, format, &[], Some(&executor), None);

        let expected = (definition.cook)(&context).unwrap().remove(0);
        let (actual, _, stats) = cook(&context).unwrap();
        assert!(stats.is_some());
        compare(&actual.into_host().unwrap(), &expected, format, "no image selected");

        let wired = CookContext { inputs: &[None, Some(Image::gray(4, 4, |_, _| 1.0))], ..context };
        assert!((definition.cook)(&wired).is_err());
        assert!(cook(&wired).is_err());
    }
}

#[test]
#[ignore = "requires an admitted compute adapter"]
fn fx_map_bounded_bells_stay_asynchronous_across_float_batches() {
    logs();
    let executor = NativeFilters::new(true, None);
    let definition = find("fx_map").unwrap();
    let mut pattern = PatternGraph::with_root(PatternNodeKind::Iterate);
    pattern.nodes[0].children[1] = Some(pattern.add(PatternNodeKind::Quadrant).unwrap());
    pattern.nodes[0].parameters.insert("numberadded".into(), Value::Int(64));
    pattern.nodes[1].parameters =
        BTreeMap::from([("patterntype".into(), Value::Int(5)), ("blendingmode".into(), Value::Int(0)), ("opacity".into(), Value::Float4([1.0; 4]))]);
    let params = resolve_params(
        definition,
        &BTreeMap::from([
            ("pattern".into(), Value::PatternGraph(Box::new(pattern))),
            ("color_mode".into(), Value::Bool(true)),
            ("roughness".into(), Value::Float(0.0)),
        ]),
    );
    let vars = BTreeMap::new();
    let format = OutputFormat::F32;
    let context = CookContext { w: 4, h: 4, seed: 1, format, tile: false, inputs: &[], input_formats: &[], params: &params, vars: &vars, resource: &|_| None };
    let mut previous = None;
    for _ in 0..2 {
        let (actual, _, stats) =
            materialcraft_nodes::pattern::cook_with_executor(&context, &[], false, format, previous.as_ref(), Some(&executor), None).unwrap();
        let ComputedImage::Device(plane) = actual else { panic!("expected resident result") };
        assert_eq!(stats.unwrap().readback_bytes, 0);
        previous = Some(MaterialImage::new([4, 4], Kind::Color, format, plane, || None));
    }

    let result = previous.unwrap();
    assert!(result.host().unwrap().data().iter().any(|&v| v > 1.0));
}
