use crate::{Cache, NodeOutput, Options, cook};
use craft_texture::{Image, Kind};
use materialcraft_core::{FunctionGraph, Graph, OutputFormat, Package, Value};
use materialcraft_nodes::atomic::{BlurAxis, BlurExecution, BlurExecutor, MaterialInput, MaterialPass, MaterialPlane};
use std::any::Any;
use std::sync::{Arc, Mutex, atomic::AtomicBool};

#[derive(Default)]
struct TestExecutor {
    functions: bool,
    block_uniform_compaction: bool,
    pressure: AtomicBool,
}

impl BlurExecutor for TestExecutor {
    fn preview_memory(&self) -> Option<(u64, u64)> {
        let free = if self.pressure.load(std::sync::atomic::Ordering::Relaxed) { 0 } else { 3 << 30 };
        Some((4 << 30, free))
    }

    fn retain_host_fallback(&self) -> bool {
        false
    }

    fn execute(&self, _: &Image, _: &[BlurAxis], _: OutputFormat, _: Option<&AtomicBool>) -> Option<(Image, BlurExecution)> {
        None
    }

    fn gpu_function(
        &self,
        _: &materialcraft_nodes::function::GpuFunction,
        inputs: &[&dyn MaterialPlane],
        output: materialcraft_nodes::function::GpuFunctionOutput,
        _: Option<&AtomicBool>,
    ) -> Option<(Arc<dyn MaterialPlane>, BlurExecution)> {
        use materialcraft_nodes::function::GpuFunctionOutput;
        if !self.functions {
            return None;
        }
        assert_eq!(inputs.len(), 1);
        let plane: Arc<dyn MaterialPlane> = match output {
            GpuFunctionOutput::Value => Arc::new(TestValue),
            GpuFunctionOutput::Image { size, kind, .. } => {
                assert!(inputs[0].as_any().is::<TestValue>());
                Arc::new(TestPlane(Image::filled(size[0], size[1], kind, [0.0; 4]), false))
            }
        };
        Some((plane, device_stats()))
    }

    fn material_pass(
        &self,
        pass: &MaterialPass,
        inputs: &[Option<MaterialInput<'_>>],
        [width, height]: [u32; 2],
        kind: Kind,
        format: OutputFormat,
        _: Option<&AtomicBool>,
    ) -> Option<(Arc<dyn MaterialPlane>, BlurExecution)> {
        if let MaterialPass::Transform { tile, .. } = pass {
            let (pixels, source_format) = match inputs.first().copied().flatten()? {
                MaterialInput::Device(input) => (&input.plane.as_any().downcast_ref::<TestPlane>()?.0, input.format),
                MaterialInput::Host(input) => (input, format),
            };
            let image = materialcraft_nodes::resize_connected_image(pixels.clone(), (width, height), kind, source_format, format, *tile);
            return Some((Arc::new(TestPlane(image, false)), device_stats()));
        }
        let MaterialPass::Uniform { color } = pass else { return None };
        let image = materialcraft_nodes::output_precision::apply(Image::filled(width, height, kind, *color), format);
        Some((Arc::new(TestPlane(image, self.block_uniform_compaction)), device_stats()))
    }
}

fn device_stats() -> BlurExecution {
    BlurExecution {
        adapter: "test".into(),
        dispatches: 1,
        input_upload_bytes: 0,
        reused_input_bytes: 0,
        device_copy_bytes: 0,
        readback_bytes: 0,
        window_uploads: 0,
        setup_ms: 0.0,
        encode_ms: 0.0,
        submit_to_host_ms: 0.0,
        device_pass_ms: None,
    }
}

struct TestValue;

impl MaterialPlane for TestValue {
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn bytes(&self) -> u64 {
        16
    }
    fn download(&self) -> Option<Image> {
        panic!("a device value is not an image")
    }
    fn read_value(&self) -> Option<[f32; 4]> {
        panic!("the pixel consumer must not read the value to the CPU")
    }
}

struct TestPlane(Image, bool);

struct TestThumbnail {
    side: u32,
    rgba: Vec<u8>,
}

impl MaterialPlane for TestThumbnail {
    fn as_any(&self) -> &dyn Any {
        self
    }

    fn download(&self) -> Option<Image> {
        None
    }

    fn thumbnail(&self, side: u32) -> Option<Vec<u8>> {
        (side == self.side).then(|| self.rgba.clone())
    }

    fn bytes(&self) -> u64 {
        self.rgba.len() as u64
    }
}

impl MaterialPlane for TestPlane {
    fn as_any(&self) -> &dyn Any {
        self
    }

    fn download(&self) -> Option<Image> {
        Some(self.0.clone())
    }

    fn compact_thumbnail(&self, side: u32) -> Option<Arc<dyn MaterialPlane>> {
        if self.1 {
            return None;
        }
        // The preview graph uses constant colors throughout.
        let pixel = self.0.get(0, 0, false).map(|value| (value * 255.0).round() as u8);
        let count = self.0.width().min(side) * self.0.height().min(side);
        Some(Arc::new(TestThumbnail { side, rgba: pixel.repeat(count as usize) }))
    }

    fn read_texels(&self, texels: &[[u32; 2]], pixels: &mut [[f32; 4]], _: Option<&AtomicBool>) -> Option<u64> {
        for (&[x, y], pixel) in texels.iter().zip(pixels) {
            *pixel = self.0.get(i64::from(x), i64::from(y), false);
        }
        Some((texels.len() * self.0.channels() * size_of::<f32>()) as u64)
    }

    fn bytes(&self) -> u64 {
        std::mem::size_of_val(self.0.data()) as u64
    }
}

#[test]
fn editor_replays_caller_images_and_invalidates_changed_arguments() {
    let mut graph = Graph::new("Preview");
    graph.size = [7; 2];
    let input = graph.add_node("input_color", [0.0; 2]);
    graph.node_mut(input).unwrap().params.insert("identifier".into(), Value::Text("source".into()));
    let transform = graph.add_node("transformation", [0.0; 2]);
    graph.connect(input, "output", transform, "input").unwrap();
    let ink = graph.add_node("uniform", [0.0; 2]);
    graph.node_mut(ink).unwrap().functions.insert("color".into(), FunctionGraph::input("ink", materialcraft_core::ValueType::Float4));
    let mut package = Package::new("Preview");
    package.graphs.push(graph);
    let executor = Arc::new(TestExecutor::default());
    let cache = Arc::new(Mutex::new(Cache::default()));
    let preview = |image: &Image, level, previous| {
        let mut options = Options::new(&|_| None);
        options.blur_executor = Some(executor.as_ref());
        options.keep_device_outputs = true;
        options.inputs.insert("source".into(), image.clone());
        options.overrides.insert("ink".into(), Value::Float4([level; 4]));
        options.enable_editor_preview(&package, 0, Arc::new(|_| None), executor.clone(), &cache, previous, [ink].into());
        cook(&package, 0, &options, &cache)
    };
    let a = Image::filled(128, 128, Kind::Color, [0.25; 4]);
    let b = Image::filled(128, 128, Kind::Color, [0.75; 4]);
    let first = preview(&a, 0.25, None);
    assert!(first.nodes[&transform].outputs[0].is_thumbnail());
    let held = first.nodes[&transform].outputs.clone();
    let old = first.image(ink, 0).unwrap().clone();
    let second = preview(&a, 0.75, Some(first));
    assert_ne!(second.image(ink, 0), Some(&old));
    let third = preview(&b, 0.75, Some(second));
    assert!(held[0].as_image().unwrap().mean()[0] < third.image(transform, 0).unwrap().mean()[0]);
}

#[test]
fn failed_compaction_stays_charged_and_other_images_can_still_retire() {
    let mut graph = Graph::new("Preview");
    graph.size = [7; 2];
    let source = graph.add_node("uniform", [0.0; 2]);
    let other = graph.add_node("transformation", [0.0; 2]);
    graph.connect(source, "output", other, "input").unwrap();
    // Two consumers make both images candidates when the initial budget permits.
    for from in [source, other, other] {
        let target = graph.add_node("transformation", [0.0; 2]);
        graph.connect(from, "output", target, "input").unwrap();
    }
    let mut package = Package::new("Preview");
    package.graphs.push(graph);
    for initially_full in [false, true] {
        let executor = Arc::new(TestExecutor { block_uniform_compaction: true, pressure: AtomicBool::new(initially_full), ..Default::default() });
        let cache = Arc::new(Mutex::new(Cache::default()));
        let mut options = Options::new(&|_| None);
        options.blur_executor = Some(executor.as_ref());
        options.keep_device_outputs = true;
        options.enable_editor_preview(&package, 0, Arc::new(|_| None), executor.clone(), &cache, None, Default::default());
        let mut result = cook(&package, 0, &options, &cache);
        assert_eq!(result.nodes[&other].outputs[0].is_thumbnail(), initially_full);
        executor.pressure.store(true, std::sync::atomic::Ordering::Relaxed);
        result.trim_preview_cache();
        let NodeOutput::Device(image) = &result.nodes[&source].outputs[0] else { panic!("missing device image") };
        assert_eq!(result.preview_cache.bytes(), image.plane.bytes());
        assert!(result.preview_cache.bytes() > result.preview_cache.budget());
        assert!(result.nodes[&other].outputs[0].is_thumbnail());
    }
}

#[test]
fn memory_pressure_evicts_shared_images_and_keeps_the_selected_output() {
    let mut graph = Graph::new("Preview");
    graph.size = [8; 2];
    let source = graph.add_node("uniform", [0.0; 2]);
    let first = graph.add_node("transformation", [0.0; 2]);
    let second = graph.add_node("transformation", [0.0; 2]);
    for target in [first, second] {
        graph.connect(source, "output", target, "input").unwrap();
    }
    let mut package = Package::new("Preview");
    package.graphs.push(graph);
    let executor = Arc::new(TestExecutor::default());
    let cache = Arc::new(Mutex::new(Cache::default()));
    let mut options = Options::new(&|_| None);
    options.blur_executor = Some(executor.as_ref());
    options.keep_device_outputs = true;
    options.enable_editor_preview(&package, 0, Arc::new(|_| None), executor.clone(), &cache, None, [first].into());
    let mut result = cook(&package, 0, &options, &cache);
    assert!(result.preview_cache.bytes() > 0);
    assert!(!result.nodes[&source].outputs[0].is_thumbnail());
    executor.pressure.store(true, std::sync::atomic::Ordering::Relaxed);
    result.trim_preview_cache();
    assert!(result.preview_cache.is_empty());
    assert!(result.nodes[&source].outputs[0].is_thumbnail());
    assert!(!result.nodes[&first].outputs[0].is_thumbnail());
    assert_eq!(result.image(first, 0).unwrap(), result.image(source, 0).unwrap());
}

#[test]
fn editor_reuses_compact_intermediates_and_restores_full_pixels_on_selection() {
    let mut graph = Graph::new("Preview");
    graph.size = [8; 2];
    let source = graph.add_node("uniform", [0.0; 2]);
    graph.node_mut(source).unwrap().params.insert("color".into(), Value::Color([0.123, 0.456, 0.789, 1.0]));
    let first = graph.add_node("transformation", [0.0; 2]);
    let second = graph.add_node("transformation", [0.0; 2]);
    let output = graph.add_node("output", [0.0; 2]);
    let other = graph.add_node("uniform", [0.0; 2]);
    for (from, to) in [(source, first), (first, second), (second, output)] {
        graph.connect(from, "output", to, "input").unwrap();
    }
    let mut package = Package::new("Preview");
    package.graphs.push(graph);
    let executor: Arc<dyn BlurExecutor> = Arc::new(TestExecutor::default());
    let cache = Arc::new(Mutex::new(Cache::default()));
    let preview = |package: &Package, previous, pinned| {
        let mut options = Options::new(&|_| None);
        options.blur_executor = Some(executor.as_ref());
        options.keep_device_outputs = true;
        options.enable_editor_preview(package, 0, Arc::new(|_| None), executor.clone(), &cache, previous, pinned);
        cook(package, 0, &options, &cache)
    };

    let initial = preview(&package, None, [source].into());
    assert!(initial.nodes[&first].outputs[0].is_thumbnail());
    assert!(!initial.nodes[&source].outputs[0].is_thumbnail());
    assert!(matches!(initial.nodes[&source].outputs[0], NodeOutput::Device(_)));
    assert!(initial.nodes[&first].outputs[0].ready_image().is_none());
    let expected = initial.image(output, 0).unwrap().clone();

    package.graphs[0].node_mut(other).unwrap().params.insert("color".into(), Value::Color([0.25; 4]));
    let edited = preview(&package, Some(initial), [source].into());
    assert!(edited.nodes[&first].outputs[0].is_thumbnail());
    assert!(edited.nodes[&first].cached);
    assert!(!edited.gpu_work.operations.contains_key("transformation"));
    let compact = edited.nodes[&first].outputs.clone();

    let selected = preview(&package, Some(edited), [first].into());
    assert!(!selected.nodes[&first].outputs[0].is_thumbnail());
    assert!(matches!(selected.nodes[&first].outputs[0], NodeOutput::Device(_)));
    assert_eq!(selected.image(first, 0), Some(&expected));
    assert_eq!(selected.image(output, 0), Some(&expected));

    // A held preview must replay its own snapshot even after its source changes.
    package.graphs[0].node_mut(source).unwrap().params.insert("color".into(), Value::Color([0.75; 4]));
    let changed = preview(&package, Some(selected), [first].into());
    assert_ne!(changed.image(output, 0).unwrap(), &expected);
    assert_eq!(compact[0].as_image(), Some(&expected));
}

#[test]
fn unwired_image_bridges_stay_resident_and_keep_their_declared_defaults() {
    let mut graph = Graph::new("Defaults");
    graph.size = [4; 2];
    let color = graph.add_node("input_color", [0.0; 2]);
    let gray = graph.add_node("input_grayscale", [0.0; 2]);
    let dot = graph.add_node("dot", [0.0; 2]);
    let output = graph.add_node("output", [0.0; 2]);
    for (node, id) in [(color, "paint"), (gray, "height")] {
        let params = &mut graph.node_mut(node).unwrap().params;
        params.insert("identifier".into(), Value::Text(id.into()));
        params.insert("default".into(), Value::Color([0.3, 0.6, 0.9, 0.75]));
    }
    let mut package = Package::new("Defaults");
    package.graphs.push(graph);
    let mut options = Options::new(&|_| None);
    let oracle = cook(&package, 0, &options, &Mutex::new(Cache::default()));
    let executor = TestExecutor::default();
    options.blur_executor = Some(&executor);
    options.keep_device_outputs = true;
    let device = cook(&package, 0, &options, &Mutex::new(Cache::default()));
    for id in [color, gray, dot, output] {
        let NodeOutput::Device(plane) = &device.nodes[&id].outputs[0] else { panic!("host allocation for {id:?}") };
        assert!(plane.ready_host().is_none());
        assert_eq!(device.image(id, 0), oracle.image(id, 0));
    }
}

#[test]
fn preview_work_distinguishes_a_nested_host_filter_from_device_aliases() {
    let (parent, _) = super::instancing("Material", "Nested");
    let mut child = Graph::new("Nested");
    child.size = parent.size;
    let field = child.add_node("uniform", [0.0; 2]);
    let dot = child.add_node("dot", [0.0; 2]);
    let levels = child.add_node("levels", [0.0; 2]);
    let output = child.add_node("output", [0.0; 2]);
    child.connect(field, "output", dot, "input").unwrap();
    child.connect(dot, "output", levels, "input").unwrap();
    child.connect(levels, "output", output, "input").unwrap();
    let mut package = Package::new("Material");
    package.graphs.extend([parent, child]);
    // The test device accepts Uniform and passes the reroute through, but rejects Levels.
    let executor = TestExecutor::default();
    let mut options = Options::new(&|_| None);
    options.blur_executor = Some(&executor);
    options.keep_device_outputs = true;
    let result = cook(&package, 0, &options, &Mutex::new(Cache::default()));
    assert_eq!(result.gpu_work.operations.get("uniform"), Some(&1));
    assert_eq!(result.gpu_work.host_images.get("levels"), Some(&1));
    assert!(!result.gpu_work.host_images.contains_key("dot"));
    assert!(!result.gpu_work.host_images.contains_key("graph_instance"));
}

#[test]
fn desktop_material_output_keeps_the_device_plane_when_headless_uses_the_same_cache() {
    let mut graph = Graph::new("Material");
    graph.size = [4; 2];
    let source = graph.add_node("uniform", [0.0; 2]);
    let output = graph.add_node("output", [0.0; 2]);
    graph.connect(source, "output", output, "input").unwrap();
    let mut package = Package::new("Material");
    package.graphs.push(graph);
    let mut options = Options::new(&|_| None);
    let executor = TestExecutor::default();
    options.blur_executor = Some(&executor);
    let cache = Mutex::new(Cache::default());

    options.keep_device_outputs = true;
    let preview = cook(&package, 0, &options, &cache);
    let NodeOutput::Device(plane) = &preview.nodes[&output].outputs[0] else { panic!("viewport output was read back") };
    assert!(plane.ready_host().is_none());
    assert_eq!(preview.gpu_work.readback_bytes, 0);

    options.keep_device_outputs = false;
    let headless = cook(&package, 0, &options, &cache);
    assert!(headless.nodes[&source].cached);
    assert!(matches!(headless.nodes[&output].outputs[0], NodeOutput::Image(_)));
    assert_eq!(headless.image(output, 0), plane.ready_host());

    options.keep_device_outputs = true;
    let preview = cook(&package, 0, &options, &cache);
    assert!(matches!(&preview.nodes[&output].outputs[0], NodeOutput::Device(reused) if Arc::ptr_eq(plane, reused)));
}

#[test]
fn compact_instance_replays_with_and_without_editor_sampling() {
    let mut parent = Graph::new("Material");
    parent.size = [7; 2];
    let instance = parent.add_node("graph_instance", [0.0; 2]);
    parent.node_mut(instance).unwrap().params.insert("graph".into(), Value::Text("Nested".into()));
    let mut child = Graph::new("Nested");
    child.size = parent.size;
    let uniform = child.add_node("uniform", [0.0; 2]);
    let output = child.add_node("output", [0.0; 2]);
    child.connect(uniform, "output", output, "input").unwrap();
    let mut package = Package::new("Material");
    package.graphs.extend([parent, child]);

    let executor = Arc::new(TestExecutor { pressure: AtomicBool::new(true), ..Default::default() });
    let cache = Arc::new(Mutex::new(Cache::default()));
    let sampling = crate::PreviewSampling::default();
    let mut previous = None;
    for history in [None, Some(&sampling), None] {
        let mut options = Options::new(&|_| None);
        options.blur_executor = Some(executor.as_ref());
        options.keep_device_outputs = true;
        options.previous_sampling = history;
        let reference = cook(&package, 0, &options, &Mutex::new(Cache::new(0)));
        let expected = reference.image(instance, 0).unwrap();
        // PreviewCook::run sets the effective mode on a clone after editor setup.
        options.previous_sampling = None;
        options.enable_editor_preview(&package, 0, Arc::new(|_| None), executor.clone(), &cache, previous, Default::default());
        let mut effective = options.clone();
        effective.previous_sampling = history;
        let cooked = cook(&package, 0, &effective, &cache);
        assert!(cooked.nodes[&instance].outputs[0].is_thumbnail());
        assert_eq!(cooked.nodes[&instance].key, reference.nodes[&instance].key);
        assert_eq!(cooked.image(instance, 0).unwrap(), expected);
        previous = Some(cooked);
    }
}

#[test]
fn graph_instances_preserve_a_matching_device_input_and_its_cache_key() {
    let (mut parent, instance) = super::instancing("Material", "Nested");
    let source = parent.add_node("uniform", [0.0; 2]);
    parent.node_mut(source).unwrap().params.insert("color_mode".into(), Value::Bool(false));
    parent.connect(source, "output", instance, "field").unwrap();
    let mut child = Graph::new("Nested");
    child.size = parent.size;
    let input = child.add_node("input_grayscale", [0.0; 2]);
    child.node_mut(input).unwrap().params.insert("identifier".into(), Value::Text("field".into()));
    let output = child.add_node("output", [0.0; 2]);
    // The instance also runs the scalar Switch probe before its image traversal
    let switch = child.add_node("blend", [0.0; 2]);
    child.node_mut(switch).unwrap().params.insert("mode".into(), Value::Enum(materialcraft_nodes::ops::SWITCH_BLEND_MODE as u32));
    child.connect(input, "output", output, "input").unwrap();
    let mut package = Package::new("Material");
    package.graphs.extend([parent, child]);

    let mut options = Options::new(&|_| None);
    let executor = TestExecutor::default();
    options.blur_executor = Some(&executor);
    options.keep_device_outputs = true;
    let cache = Mutex::new(Cache::default());
    let mut previous = None;

    for value in [0.23, 0.75] {
        package.graphs[0].node_mut(source).unwrap().params.insert("color".into(), Value::Color([value; 4]));
        let result = cook(&package, 0, &options, &cache);
        assert!(result.nodes[&instance].error.is_none(), "{:?}", result.nodes[&instance].error);
        let NodeOutput::Device(producer) = &result.nodes[&source].outputs[0] else { panic!("source was not on the device") };
        let NodeOutput::Device(consumer) = &result.nodes[&instance].outputs[0] else { panic!("instance materialized a compatible device image") };
        assert!(Arc::ptr_eq(producer, consumer));
        assert!(producer.ready_host().is_none());
        assert_eq!(result.gpu_work.readback_bytes, 0);
        if let Some(previous) = previous {
            assert_ne!(previous, result.nodes[&instance].key);
        }
        previous = Some(result.nodes[&instance].key);
    }
}

#[test]
fn value_processor_reads_only_texels_reached_by_its_function() {
    let mut graph = Graph::new("Material");
    graph.size = [7; 2];
    let source = graph.add_node("uniform", [0.0; 2]);
    let processor = graph.add_node("value_processor", [0.0; 2]);
    graph.connect(source, "output", processor, "input0").unwrap();
    let mut package = Package::new("Material");
    package.graphs.push(graph);
    let mut options = Options::new(&|_| None);
    let executor = TestExecutor::default();
    options.blur_executor = Some(&executor);
    let cache = Mutex::new(Cache::default());

    let position = Value::Float2([-0.25, 0.6]);
    let mut sample = FunctionGraph::constant(position);
    sample.output = Some(sample.add("samplecol", &[sample.output.unwrap()], Some(Value::Int2([0, 1]))));

    for (function, bytes) in [(FunctionGraph::constant(Value::Float(0.5)), 0), (sample, 64)] {
        package.graphs[0].node_mut(processor).unwrap().params.insert("function".into(), Value::Function(Box::new(function)));
        let result = cook(&package, 0, &options, &cache);
        let reference = cook(&package, 0, &Options::new(&|_| None), &Mutex::new(Cache::default()));
        let NodeOutput::Device(plane) = &result.nodes[&source].outputs[0] else { panic!("source was not on the device") };
        assert!(reference.value(processor, 0).is_some());
        assert_eq!(result.value(processor, 0), reference.value(processor, 0));
        assert!(plane.ready_host().is_none());
        assert_eq!(result.gpu_work.readback_bytes, bytes);
    }
}

#[test]
fn value_processor_passes_a_device_value_to_a_pixel_processor_without_mapping_it() {
    let mut graph = Graph::new("Material");
    graph.size = [7; 2];
    let source = graph.add_node("uniform", [0.0; 2]);
    let value = graph.add_node("value_processor", [0.0; 2]);
    let pixel = graph.add_node("pixel_processor", [0.0; 2]);
    graph.connect(source, "output", value, "input0").unwrap();
    graph.node_mut(pixel).unwrap().input_values.insert("level".into(), materialcraft_core::ValueType::Float);
    graph.connect(value, "output", pixel, "level").unwrap();
    let mut function = FunctionGraph::constant(Value::Float2([0.23, -0.7]));
    let a = function.add("samplelum", &[function.output.unwrap()], Some(Value::Int2([0, 1])));
    let uv = function.add_constant(Value::Float2([0.63, 0.28]));
    let b = function.add("samplelum", &[uv], Some(Value::Int2([0, 3])));
    function.output = Some(function.add("add", &[a, b], None));
    graph.node_mut(value).unwrap().params.insert("function".into(), Value::Function(Box::new(function)));
    let pixel_function = FunctionGraph::input("level", materialcraft_core::ValueType::Float);
    graph.node_mut(pixel).unwrap().params.insert("function".into(), Value::Function(Box::new(pixel_function)));
    let mut package = Package::new("Material");
    package.graphs.push(graph);
    let mut options = Options::new(&|_| None);
    let executor = TestExecutor { functions: true, ..Default::default() };
    options.blur_executor = Some(&executor);
    let result = cook(&package, 0, &options, &Mutex::new(Cache::default()));

    let NodeOutput::DeviceValue(device_value) = &result.nodes[&value].outputs[0] else { panic!("value was not on the device") };
    let NodeOutput::Device(source_image) = &result.nodes[&source].outputs[0] else { panic!("source was not on the device") };
    assert!(matches!(result.nodes[&pixel].outputs[0], NodeOutput::Device(_)));
    assert!(source_image.ready_host().is_none());
    assert!(device_value.ready_host().is_none());
    let sampled = Arc::downgrade(&source_image.plane);
    let held = device_value.clone();
    assert_eq!(result.gpu_work.readback_bytes, 0);
    drop(result);
    assert!(sampled.upgrade().is_none(), "a resident scalar must not pin its sampled texture");
    assert!(held.ready_host().is_none());
}

#[test]
fn resized_instance_cache_hit_does_not_read_an_equivalent_device_argument() {
    use materialcraft_nodes::atomic::MaterialImage;
    let mut graph = Graph::new("Nested");
    graph.size = [4, 4];
    let input = graph.add_node("input_grayscale", [0.0; 2]);
    graph.node_mut(input).unwrap().params.insert("identifier".into(), Value::Text("field".into()));
    let mut package = Package::new("Material");
    package.graphs.push(graph);
    let mut options = Options::new(&|_| None);
    options.depth = 1;
    options.input_formats.insert("field".into(), OutputFormat::U16);
    let cache = Mutex::new(Cache::default());
    for (key, value, hit) in [(11, 0.25, false), (11, 0.25, true), (12, 0.75, false)] {
        let plane = Arc::new(TestPlane(Image::filled(8, 8, Kind::Gray, [value; 4]).with_integer_sampling(true), false));
        let image = Arc::new(MaterialImage::new([8, 8], Kind::Gray, OutputFormat::U16, plane, || None));
        options.device_inputs.insert("field".into(), (NodeOutput::Device(image.clone()), key));
        let result = cook(&package, 0, &options, &cache);
        assert_eq!(result.nodes[&input].cached, hit);
        assert_eq!(image.ready_host().is_none(), hit);
        assert!((result.image(input, 0).unwrap().get_gray(0, 0, false) - value).abs() < 0.005);
    }
}

#[test]
fn nested_pattern_samples_original_argument_when_the_bridge_resizes_on_device() {
    use materialcraft_nodes::atomic::MaterialImage;
    let (graph, input, stamp) = super::bitmap_impulse_graph();
    let mut package = Package::new("Wired pattern");
    package.graphs.push(graph);
    let source = Image::gray(32, 16, |x, y| f32::from(x == 10 && y == 8)).with_integer_sampling(true);
    let mut options = Options::new(&|_| None);
    options.depth = 1;
    options.input_formats.insert("input".into(), OutputFormat::U8);
    options.inputs.insert("input".into(), source.clone());
    let reference = cook(&package, 0, &options, &Mutex::new(Cache::default()));
    options.inputs.clear();
    let executor = TestExecutor::default();
    options.blur_executor = Some(&executor);
    let device = MaterialImage::new([32, 16], Kind::Gray, OutputFormat::U8, Arc::new(TestPlane(source, false)), || None);
    options.device_inputs.insert("input".into(), (NodeOutput::Device(Arc::new(device)), 13));
    let actual = cook(&package, 0, &options, &Mutex::new(Cache::default()));
    let NodeOutput::Device(bridge) = &actual.nodes[&input].outputs[0] else { panic!("bridge downloaded the device input") };
    assert_ne!(bridge.size, [32, 16]);
    assert!(bridge.ready_host().is_none());
    assert_eq!(actual.image(stamp, 0).unwrap().data(), reference.image(stamp, 0).unwrap().data());
}

#[test]
fn nested_device_source_survives_both_consumers_and_retires_from_the_result() {
    let mut graph = Graph::new("Nested");
    graph.size = [4; 2];
    let source = graph.add_node("uniform", [0.0; 2]);
    let outputs = [graph.add_node("output", [0.0; 2]), graph.add_node("output", [0.0; 2])];
    for output in outputs {
        graph.connect(source, "output", output, "input").unwrap();
    }
    let mut package = Package::new("Material");
    package.graphs.push(graph);
    let mut options = Options::new(&|_| None);
    options.depth = 1;
    options.only = Some(outputs.to_vec());
    let executor = TestExecutor::default();
    options.blur_executor = Some(&executor);
    options.keep_device_outputs = true;
    let cache = Mutex::new(Cache::default());
    let nested = cook(&package, 0, &options, &cache);
    for id in outputs {
        let result = &nested.nodes[&id];
        assert!(result.error.is_none());
        assert!(matches!(result.outputs.first(), Some(NodeOutput::Device(_))));
    }
    assert!(!nested.nodes.contains_key(&source));
    options.depth = 0;
    let editor = cook(&package, 0, &options, &cache);
    assert!(matches!(editor.nodes[&source].outputs.first(), Some(NodeOutput::Device(_))));
}

#[test]
fn a_declined_bitmap_pass_reuses_the_decode_and_preserves_missing_resource_errors() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    let mut graph = Graph::new("Bitmap");
    graph.size = [5, 5];
    graph.format = OutputFormat::U16;
    let bitmap = graph.add_node("bitmap", [0.0; 2]);
    graph.node_mut(bitmap).unwrap().params.insert("resource".into(), Value::Text("field".into()));
    let mut package = Package::new("Bitmap");
    package.graphs.push(graph);
    let executor = TestExecutor::default();
    let requests = AtomicUsize::new(0);
    let decode = |_: &str| {
        requests.fetch_add(1, Ordering::Relaxed);
        Some(Image::gray(8, 8, |_, _| 1.0).with_integer_sampling(true))
    };
    let mut options = Options::new(&decode);
    options.blur_executor = Some(&executor);
    let result = cook(&package, 0, &options, &Mutex::new(Cache::default()));

    assert_eq!(requests.load(Ordering::Relaxed), 1);
    let image = result.image(bitmap, 0).unwrap();
    assert_eq!(image.kind(), Kind::Color);
    assert_eq!(image.get(0, 0, false), [1.0; 4]);

    let mut missing = Options::new(&|_| None);
    missing.blur_executor = Some(&executor);
    let failed = cook(&package, 0, &missing, &Mutex::new(Cache::default()));
    assert!(failed.nodes[&bitmap].error.as_ref().is_some_and(|error| error.contains("field")));
}
