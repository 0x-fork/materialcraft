use crate::compute::NativeFilters;
use craft_texture::Image;
use materialcraft_core::{FunctionGraph, OutputFormat, PatternGraph, PatternNodeKind, Value};
use materialcraft_nodes::{
    CookContext,
    atomic::{BlurAxis, BlurExecution, BlurExecutor, ComputedImage, MaterialPlane},
    find,
    pattern::{GpuRaster, GpuTraversal, TRAVERSAL_WORDS, cook_with_material_inputs},
    resolve_params,
};
use std::{
    collections::BTreeMap,
    sync::{Arc, OnceLock, atomic::AtomicBool},
};

type Record = [u32; TRAVERSAL_WORDS];

struct Capture<'a> {
    gpu: &'a NativeFilters,
    traversal: OnceLock<Vec<Record>>,
}

impl BlurExecutor for Capture<'_> {
    fn execute(&self, image: &Image, passes: &[BlurAxis], destination: OutputFormat, cancel: Option<&AtomicBool>) -> Option<(Image, BlurExecution)> {
        self.gpu.execute(image, passes, destination, cancel)
    }

    fn require_fx_map_gpu(&self) -> bool {
        true
    }

    fn fx_map_traversal(&self, job: &GpuTraversal<'_>, cancel: Option<&AtomicBool>) -> Option<(Vec<Record>, BlurExecution)> {
        let (records, stats) = self.gpu.fx_map_traversal(job, cancel)?;
        assert!(stats.dispatches > 1 && stats.readback_bytes > 0, "expected multiple GPU traversal dispatches");
        assert!(self.traversal.set(records.clone()).is_ok());
        Some((records, stats))
    }

    fn fx_map(&self, batch: &GpuRaster<'_>, format: OutputFormat, cancel: Option<&AtomicBool>) -> Option<(Arc<dyn MaterialPlane>, BlurExecution)> {
        self.gpu.fx_map(batch, format, cancel)
    }
}

fn iterations(gpu: &NativeFilters, seed: u32, columns: i32, rows: i32, first_child: bool) -> Vec<Record> {
    let mut pattern = PatternGraph::with_root(PatternNodeKind::Iterate);
    let leaf = pattern.add(PatternNodeKind::Quadrant).unwrap();
    pattern.nodes[0].children[0] = first_child.then_some(leaf);
    pattern.nodes[0].children[1] = Some(leaf);
    let mut count = FunctionGraph::default();
    let x = count.add("get_integer1", &[], Some(Value::Text("columns".into())));
    let y = count.add("get_integer1", &[], Some(Value::Text("rows".into())));
    count.output = Some(count.add("mul", &[x, y], None));
    pattern.nodes[0].parameters = BTreeMap::from([("numberadded".into(), Value::Function(Box::new(count))), ("randomseed".into(), Value::Int(37))]);

    let mut rotation = FunctionGraph::default();
    let number = rotation.add("get_float1", &[], Some(Value::Text("$number".into())));
    let step = rotation.add_constant(Value::Float(1.0 / 32768.0));
    rotation.output = Some(rotation.add("mul", &[number, step], None));
    let mut opacity = FunctionGraph::default();
    let gain = opacity.add("get_float1", &[], Some(Value::Text("gain".into())));
    opacity.output = Some(opacity.add("rand", &[gain], None));
    pattern.nodes[1].parameters = BTreeMap::from([
        ("patterntype".into(), Value::Int(2)),
        ("patternrotation".into(), Value::Function(Box::new(rotation))),
        ("opacity".into(), Value::Function(Box::new(opacity))),
        ("randomseed".into(), Value::Int(13)),
    ]);

    let params = resolve_params(
        find("fx_map").unwrap(),
        &BTreeMap::from([("pattern".into(), Value::PatternGraph(Box::new(pattern))), ("color_mode".into(), Value::Bool(false))]),
    );
    let vars = BTreeMap::from([("columns".into(), Value::Int(columns)), ("rows".into(), Value::Int(rows)), ("gain".into(), Value::Float(0.75))]);
    let format = OutputFormat::F32;
    let context = CookContext { w: 4, h: 4, seed, format, tile: false, inputs: &[], input_formats: &[], params: &params, vars: &vars, resource: &|_| None };
    let capture = Capture { gpu, traversal: OnceLock::new() };
    let (output, _, _) = cook_with_material_inputs(&context, &[], false, format, &[], Some(&capture), None).unwrap();
    assert!(matches!(output, ComputedImage::Device(_)));
    capture.traversal.into_inner().unwrap()
}

#[test]
#[cfg_attr(not(feature = "compute-adapter-tests"), ignore = "requires an admitted compute adapter")]
fn parallel_iterations_match_serial_draws_across_dispatches() {
    super::logs();
    let gpu = NativeFilters::new(true, None);
    // Cover a partial final workgroup and repeated dispatches with a changing seed
    for (seed, columns, rows) in [(17, 140, 120), (u32::MAX, 137, 65)] {
        let parallel = iterations(&gpu, seed, columns, rows, false);
        let serial = iterations(&gpu, seed, columns, rows, true);

        // The extra first child forces serial traversal without consuming an iteration seed
        let [header, root, draws @ ..] = parallel.as_slice() else { panic!("missing parallel root") };
        let [serial_header, serial_root, _, reference @ ..] = serial.as_slice() else { panic!("missing serial first child") };
        assert_eq!(&header[1..], &serial_header[1..]);
        assert_eq!(root, serial_root);
        assert_eq!(draws.len(), (columns * rows) as usize);
        assert_eq!(draws.len(), reference.len());
        for (index, (actual, expected)) in draws.iter().zip(reference).enumerate() {
            assert_eq!(actual, expected, "seed {seed}, iteration {index}");
        }
    }
}
