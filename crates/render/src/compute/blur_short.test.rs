use super::*;
use materialcraft_core::Value;

#[test]
#[ignore = "requires an admitted compute adapter"]
fn short_blur_matches_cpu_for_direct_and_fractional_taps() {
    let executor = NativeFilters::new(true, None);
    let definition = find("blur").unwrap();
    let source = Image::gray(128, 64, |x, y| ((x * 15737 + y * 23743 + x * y * 119) % 65536) as f32 / 65535.0).with_integer_sampling(true);
    let images = [Some(source.clone())];
    let inputs = [Some(MaterialInput::Host(&source))];

    // At 64 pixels the first case has the same 0.7 texel reach as intensity 0.3 at 1024
    for (intensity, tiling, pixel_size) in [(4.8, 3, [1.0; 2]), (7.5, 0, [1.0; 2]), (10.0, 1, [1.0, 0.6]), (8.0, 2, [2.0, 1.0])] {
        let params = resolve_params(definition, &BTreeMap::from([("intensity".into(), Value::Float(intensity))]));
        let vars = BTreeMap::from([("$tiling".into(), Value::Int(tiling)), ("$pixelsize".into(), Value::Float2(pixel_size))]);
        for format in [OutputFormat::U8, OutputFormat::U16] {
            let context = CookContext {
                w: 128,
                h: 64,
                seed: 0,
                format,
                tile: true,
                inputs: &images,
                input_formats: &[OutputFormat::U16],
                params: &params,
                vars: &vars,
                resource: &|_| None,
            };
            let expected = output_precision::apply((definition.cook)(&context).unwrap().remove(0), format);

            let (_, plane, stats) = MaterialPass::execute(definition.id, &context, &inputs, &executor, None).unwrap();

            assert_eq!(stats.readback_bytes, 0);
            if pixel_size == [1.0; 2] {
                assert_eq!(stats.dispatches, 2, "short passes need no reductions");
            }
            let actual = plane.download().unwrap();
            assert_eq!(actual.data().len(), expected.data().len());
            for (i, (actual, expected)) in actual.data().iter().zip(expected.data()).enumerate() {
                assert_eq!(actual, expected, "{format:?} intensity {intensity} tiling {tiling} sample {i}");
            }
        }
    }
}
