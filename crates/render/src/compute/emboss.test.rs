use super::*;
use materialcraft_core::Value;
use materialcraft_nodes::atomic::MaterialImage;

#[test]
#[ignore = "requires an admitted compute adapter"]
fn emboss_matches_cpu_with_resident_color_and_gray_inputs() {
    let executor = NativeFilters::new(true, None);
    let size = [64, 32];
    let relief = Image::gray(size[0], size[1], |x, y| ((x * 15737 + y * 23743) % 65536) as f32 / 65535.0).with_integer_sampling(true);
    let definition = find("emboss").unwrap();
    let params = resolve_params(
        definition,
        &BTreeMap::from([
            ("intensity".into(), Value::Float(3.2)),
            ("light_angle".into(), Value::Float(0.125)),
            ("highlight".into(), Value::Color([0.34902, 0.305882, 0.262745, 0.815686])),
            ("shadow".into(), Value::Color([0.0509804, 0.0627451, 0.0705882, 0.0])),
        ]),
    );
    for (kind, tiling, pixel_size) in [(Kind::Color, 3, [1.0; 2]), (Kind::Gray, 1, [0.75, 1.5]), (Kind::Color, 2, [1.25, 0.5])] {
        let uniform = MaterialPass::Uniform { color: [0.52, 0.38, 0.27, 0.41] };
        let (source, _) = executor.material_pass(&uniform, &[], size, kind, OutputFormat::U16, None).unwrap();
        let images = [Some(source.download().unwrap()), Some(relief.clone())];
        let resident = MaterialImage::new(size, kind, OutputFormat::U16, source, || None);
        let inputs = [Some(MaterialInput::Device(&resident)), Some(MaterialInput::Host(&relief))];
        let vars = BTreeMap::from([("$tiling".into(), Value::Int(tiling)), ("$pixelsize".into(), Value::Float2(pixel_size))]);
        for format in [OutputFormat::U8, OutputFormat::U16] {
            let context = CookContext {
                w: size[0],
                h: size[1],
                seed: 0,
                format,
                tile: true,
                inputs: &images,
                input_formats: &[OutputFormat::U16; 2],
                params: &params,
                vars: &vars,
                resource: &|_| None,
            };
            let expected = output_precision::apply((definition.cook)(&context).unwrap().remove(0), format);

            let (output_kind, plane, stats) = MaterialPass::execute(definition.id, &context, &inputs, &executor, None).unwrap();

            assert_eq!(output_kind, kind);
            assert_eq!((stats.dispatches, stats.readback_bytes), (1, 0));
            assert!(resident.ready_host().is_none());
            let actual = plane.download().unwrap();
            assert_eq!(actual.data().len(), expected.data().len());
            for (i, (actual, expected)) in actual.data().iter().zip(expected.data()).enumerate() {
                assert_eq!(actual, expected, "{format:?} {kind:?} tiling {tiling} sample {i}");
            }
        }
    }
}
