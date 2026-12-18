//! The per-operation pipelines Metal uses, run on Vulkan so CI with a Vulkan driver (Mesa's lavapipe in
//! coverage) builds and dispatches them. Without a Vulkan compute adapter these tests have nothing to run.

use super::super::super::NativeFilters;
use super::*;
use craft_texture::{Image, Kind};
use materialcraft_core::{OutputFormat, Value};
use materialcraft_nodes::atomic::{BlurExecutor, MaterialInput, MaterialPass};
use materialcraft_nodes::{CookContext, find, output_precision, resolve_params};
use std::collections::BTreeMap;

/// The adapter lock, as for the crate's other adapter tests: opening devices in parallel can crash the GL
/// driver loader.
fn adapter_test() -> std::sync::MutexGuard<'static, ()> {
    crate::NATIVE_ADAPTER_TEST.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// A forced executor whose material device uses per-operation pipelines, and its adapter's name, or
/// `None` without a Vulkan compute adapter.
fn partitioned() -> Option<(NativeFilters, String)> {
    let executor = NativeFilters::new(true, None);
    let name = {
        let mut slot = executor.device.state.lock().unwrap();
        let (active, _) = slot.acquire(true, false, None)?;
        if active.opened.info.backend != wgpu::Backend::Vulkan {
            return None;
        }

        active.material_device = Some(super::super::MaterialDevice::new(&active.opened.device, true));
        active.name.clone()
    };
    Some((executor, name))
}

#[test]
fn every_operation_builds_its_own_pipeline_once() {
    let _adapter_test = adapter_test();
    let executor = NativeFilters::new(true, None);
    let mut slot = executor.device.state.lock().unwrap();
    let Some((active, _)) = slot.acquire(true, false, None) else { return };
    if active.opened.info.backend != wgpu::Backend::Vulkan {
        return;
    }

    let mut pipelines = Pipelines::metal();
    for operation in 0..OPERATION_COUNT as u32 {
        let first = pipelines.for_operation(&active.opened.device, operation).unwrap().clone();
        assert_eq!(pipelines.for_operation(&active.opened.device, operation), Some(&first), "operation {operation} was rebuilt");
    }
    assert!(pipelines.for_operation(&active.opened.device, OPERATION_COUNT as u32).is_none());
    assert!(active.opened.health.is_ok(), "{:?}", active.opened.health.fault());
}

#[test]
fn normal_gradient_and_blend_match_the_cpu() {
    let _adapter_test = adapter_test();
    let Some((executor, adapter)) = partitioned() else { return };
    let size = [32, 16];
    let format = OutputFormat::U16;
    let height = Image::gray(size[0], size[1], |x, y| ((511 * x + 17 * x * y + 793 * y) % 65536) as f32 / 65535.0).with_integer_sampling(true);
    let inputs = [Some(MaterialInput::Host(&height))];

    // A non-Blend operation first, as when a graph reopens on a Normal
    let normal = MaterialPass::Normal { intensity: 1.7, directx: false, tile: false, height_alpha: true };
    let expected = output_precision::apply(materialcraft_nodes::atomic::height_to_normal(&height, 1.7, false, false, true), format);
    let (plane, stats) = executor.material_pass(&normal, &inputs, size, Kind::Color, format, None).unwrap();
    assert_eq!((stats.dispatches, &stats.adapter), (1, &adapter));
    assert_eq!(plane.download().unwrap().data(), expected.data());

    let table = Image::generate(256, 1, Kind::Color, |x, _| if x < 128 { [0.0, 0.0, 1.0, 1.0] } else { [1.0, 0.0, 0.0, 1.0] });
    let expected = output_precision::apply(
        Image::generate(size[0], size[1], Kind::Color, |x, y| {
            table.sample_stored((height.get(i64::from(x), i64::from(y), false)[0] * 255.0 + 0.5) / 256.0, 0.5, false)
        }),
        format,
    );
    let (plane, stats) = executor.material_pass(&MaterialPass::Gradient { table, tile: false }, &inputs, size, Kind::Color, format, None).unwrap();
    assert_eq!(stats.dispatches, 1);
    assert!(max_difference(&plane.download().unwrap(), &expected) <= 1.01 / 65535.0);

    // Every Blend mode and color interpretation, masked
    let definition = find("blend").unwrap();
    let field = |phase: u32| {
        Some(output_precision::apply(
            Image::generate(16, 8, Kind::Color, |x, y| {
                let v = ((x + 3 * y + phase) % 8) as f32 / 7.0;
                [v, 1.0 - v, 0.25, (y % 4) as f32 / 3.0]
            }),
            format,
        ))
    };
    let images = [field(0), field(2), field(3)];
    let sources = images.each_ref().map(|image| image.as_ref().map(MaterialInput::Host));
    let variables = BTreeMap::new();
    for mode in 0..=15 {
        for interpretation in 0..=3 {
            let values = BTreeMap::from([
                ("mode".into(), Value::Enum(mode)),
                ("color_blending".into(), Value::Enum(interpretation)),
                ("opacity".into(), Value::Float(0.73)),
            ]);
            let params = resolve_params(definition, &values);
            let context = CookContext {
                w: 16,
                h: 8,
                format,
                seed: 0,
                tile: true,
                inputs: &images,
                input_formats: &[format; 3],
                params: &params,
                resource: &|_| None,
                vars: &variables,
            };
            let expected = output_precision::apply((definition.cook)(&context).unwrap().remove(0), format);
            let (_, plane, stats) = MaterialPass::execute("blend", &context, &sources, &executor, None).unwrap();
            assert_eq!(stats.dispatches, 1);
            let delta = max_difference(&plane.download().unwrap(), &expected);
            assert!(delta <= 1.01 / 65535.0, "mode {mode}, interpretation {interpretation}: {delta}");
        }
    }
}

#[test]
fn warp_matches_the_cpu_with_its_lookups_at_one_site() {
    let _adapter_test = adapter_test();
    let Some((executor, adapter)) = partitioned() else { return };
    // Map scale, directional, nearest, kind, tiling, intensity, format, larger source
    let cases = [
        ([2, 2], false, false, Kind::Color, [true, false], 11.13, OutputFormat::U16, true),
        ([1, 1], false, true, Kind::Gray, [false, true], -0.125, OutputFormat::U16, false),
        ([2, 2], true, false, Kind::Gray, [false, false], -13.25, OutputFormat::U16, false),
        ([1, 2], false, false, Kind::Gray, [false, true], -13.25, OutputFormat::U8, false),
    ];
    for (case, (map_scale, directional, nearest, kind, tile, intensity, format, larger_source)) in cases.into_iter().enumerate() {
        let size: [u32; 2] = [64, 32];
        let source_size = size.map(|side| side * if larger_source { 2 } else { 1 });
        let code = |n: u32| (n & 65535) as f32 / 65535.0;
        let source = output_precision::apply(
            Image::generate(source_size[0], source_size[1], kind, |x, y| {
                let v = x * 271 + y * 1189 + x * y * 113;
                [code(v), code(2 * v + 997), code(4 * v + 311), code(15 * v + 13)]
            }),
            format,
        );
        let gradient =
            output_precision::apply(Image::gray(size[0] * map_scale[0], size[1] * map_scale[1], |x, y| code(x * 719 + y * 1543 + x * y * 373)), format);
        let name = if directional { "directional_warp" } else { "warp" };
        let definition = find(name).unwrap();
        let values =
            BTreeMap::from([("intensity".into(), Value::Float(intensity)), ("angle".into(), Value::Float(-0.2)), ("nearest".into(), Value::Bool(nearest))]);
        let params = resolve_params(definition, &values);
        let vars = BTreeMap::from([("$tiling".into(), Value::Int(i32::from(tile[0]) | (i32::from(tile[1]) << 1))), ("$pixelratio".into(), Value::Int(0))]);
        let images = [Some(source), Some(gradient)];
        let context = CookContext {
            w: size[0],
            h: size[1],
            seed: 0,
            format,
            tile: false,
            inputs: &images,
            input_formats: &[format; 2],
            params: &params,
            resource: &|_| None,
            vars: &vars,
        };
        let expected = output_precision::apply((definition.cook)(&context).unwrap().remove(0), format);
        let inputs = images.each_ref().map(|image| image.as_ref().map(MaterialInput::Host));
        let (pass, _) = MaterialPass::prepare(name, &context, &inputs).unwrap();
        assert!(matches!(pass, MaterialPass::Warp { .. }));

        // Twice: the second dispatch reuses the operation's pipeline
        for _ in 0..2 {
            let (plane, stats) = executor.material_pass(&pass, &inputs, size, kind, format, None).unwrap();
            assert_eq!((stats.dispatches, &stats.adapter), (1, &adapter));
            let delta = max_difference(&plane.download().unwrap(), &expected);
            assert!(delta <= 1.01 / if format == OutputFormat::U8 { 255.0 } else { 65535.0 }, "Warp case {case} differs from the CPU: {delta}");
        }
    }
}

fn max_difference(actual: &Image, expected: &Image) -> f32 {
    assert_eq!((actual.kind(), actual.width(), actual.height()), (expected.kind(), expected.width(), expected.height()));
    actual.data().iter().zip(expected.data()).map(|(&a, &b)| (a - b).abs()).fold(0.0, f32::max)
}
