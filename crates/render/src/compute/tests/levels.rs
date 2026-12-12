use super::*;
use materialcraft_core::Value;

#[test]
#[cfg_attr(not(feature = "compute-adapter-tests"), ignore = "requires an admitted compute adapter")]
fn levels_reuse_curves_across_sources_and_drop_them_under_storage_pressure() {
    let executor = NativeFilters::new(true, None);
    let definition = find("levels").unwrap();
    let size = [64, 32];
    let gray = |code: u16| Image::gray(size[0], size[1], |_, _| f32::from(code) / 65535.0).with_integer_sampling(true);
    let first = gray(10000);
    let second = gray(20000);
    let run = |source: &Image, midpoint| {
        let params = resolve_params(definition, &BTreeMap::from([("in_mid".into(), Value::Float4([midpoint; 4]))]));
        let context = CookContext {
            w: size[0],
            h: size[1],
            seed: 0,
            format: OutputFormat::U16,
            tile: false,
            inputs: &[Some(source.clone())],
            input_formats: &[OutputFormat::U16],
            params: &params,
            vars: &BTreeMap::new(),
            resource: &|_| None,
        };
        let inputs = [Some(MaterialInput::Host(source))];
        let (pass, kind) = MaterialPass::prepare(definition.id, &context, &inputs).unwrap();
        let (plane, execution) = executor.material_pass(&pass, &inputs, size, kind, context.format, None).unwrap();
        (plane.download().unwrap(), execution)
    };

    let (a, cold) = run(&first, 0.3);
    let (b, shared) = run(&second, 0.3);
    let (changed, edited) = run(&second, 0.7);
    let (revisited, warm) = run(&second, 0.3);
    executor.set_preview_storage_limit(0);
    let (rebuilt, evicted) = run(&second, 0.3);

    assert_ne!(a, b);
    assert_ne!(b, changed);
    assert_eq!(b, revisited);
    assert_eq!(b, rebuilt);
    assert!(cold.input_upload_bytes > shared.input_upload_bytes);
    assert_eq!(edited.input_upload_bytes, shared.reused_input_bytes);
    assert_eq!(warm.input_upload_bytes, 0);
    assert_eq!(evicted.input_upload_bytes, cold.input_upload_bytes);
}
