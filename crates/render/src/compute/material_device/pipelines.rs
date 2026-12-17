use std::borrow::Cow;

use super::super::function_device::scoped;

pub(super) const SOURCE: &str = concat!(
    include_str!("../material.wgsl"),
    include_str!("../text.wgsl"),
    include_str!("../material_adjust.wgsl"),
    include_str!("../pixel_math.wgsl"),
    include_str!("../distance.wgsl"),
    include_str!("../normalized_address.wgsl"),
    include_str!("../normalized.wgsl"),
);

const LABEL: &str = "Material blend, gradient and normal";
const BLEND: u32 = 0;
const UNIFORM: u32 = 4;
const OPERATION_COUNT: usize = 22;
const DISPATCH: &str = "    var pixel: vec4<f32>;\n    switch settings.operation.x {\n";
const PACK: &str = "    let maximum = settings.size.z;\n    if settings.size.w == 1u {\n";

const WARP: u32 = 9;
// Warp's resampled-gradient branch as written in material_adjust.wgsl (three bilinear lookups)
const WARP_RESAMPLED: &str = "        let center = sample_gradient(uv, gradient_size, repeat);\n        amount = vec2f(center);\n        if settings.operation.z == 0u {\n            let step = vec2f(1.0) / vec2f(gradient_size);\n            amount -= vec2f(sample_gradient(uv - vec2f(step.x, 0.0), gradient_size, repeat),\n                            sample_gradient(uv - vec2f(0.0, step.y), gradient_size, repeat));\n        }";
// The same lookups at one call site. Apple's compiler service stops on the three inlined copies
// (M5, Dec 2026); the loop gives the same values in the same order.
const WARP_RESAMPLED_LOOP: &str = "        // One bilinear lookup site in a loop instead of three inlined copies; same values in the same order.\n        var taps: array<f32, 3>;\n        let step = vec2f(1.0) / vec2f(gradient_size);\n        let count = select(1u, 3u, settings.operation.z == 0u);\n        for (var k = 0u; k < count; k++) {\n            let offset = select(select(vec2f(0.0), vec2f(step.x, 0.0), k == 1u), vec2f(0.0, step.y), k == 2u);\n            taps[k] = sample_gradient(uv - offset, gradient_size, repeat);\n        }\n        amount = vec2f(taps[0]);\n        if settings.operation.z == 0u {\n            amount -= vec2f(taps[1], taps[2]);\n        }";

pub(super) enum Pipelines {
    Fused(wgpu::ComputePipeline),
    Metal(Box<Partitions>),
}

#[derive(Default)]
pub(super) struct Partitions {
    // One entry per built-in operation, never keyed by graph, parameters or source image.
    operations: [Option<wgpu::ComputePipeline>; OPERATION_COUNT],
    layout: Option<wgpu::PipelineLayout>,
}

pub(super) fn module(device: &wgpu::Device, source: Cow<'_, str>) -> wgpu::ShaderModule {
    device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some(LABEL), source: wgpu::ShaderSource::Wgsl(source) })
}

fn pipeline(device: &wgpu::Device, module: &wgpu::ShaderModule, layout: Option<&wgpu::PipelineLayout>) -> wgpu::ComputePipeline {
    device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
        label: Some(LABEL),
        layout,
        module,
        entry_point: Some("material"),
        compilation_options: Default::default(),
        cache: None,
    })
}

impl Pipelines {
    pub(super) fn fused(device: &wgpu::Device, module: &wgpu::ShaderModule) -> Self {
        Self::Fused(pipeline(device, module, None))
    }

    pub(super) fn metal() -> Self {
        Self::Metal(Box::default())
    }

    pub(super) fn for_operation(&mut self, device: &wgpu::Device, operation: u32) -> Option<&wgpu::ComputePipeline> {
        let partitions = match self {
            Self::Fused(fused) => return Some(fused),
            Self::Metal(partitions) => &mut **partitions,
        };
        let slot = partitions.operations.get_mut(operation as usize)?;
        if slot.is_none() {
            // Blend keeps the inferred layout used by the measured Metal witness. Some other
            // operations don't read every binding; an explicit layout keeps their host bindings stable.
            if operation != BLEND && partitions.layout.is_none() {
                partitions.layout = Some(scoped(device, || Some(material_layout(device)))?);
            }
            let layout = partitions.layout.as_ref().filter(|_| operation != BLEND);

            // A failed creation is not cached and leaves the device healthy, so this operation
            // cooks on the CPU and the others keep the GPU
            *slot = Some(scoped(device, || Some(pipeline(device, &module(device, metal_source(operation)?.into()), layout)))?);
        }
        slot.as_ref()
    }
}

fn material_layout(device: &wgpu::Device) -> wgpu::PipelineLayout {
    let bind_group = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("Material input bindings"),
        entries: &std::array::from_fn::<_, 7, _>(|slot| wgpu::BindGroupLayoutEntry {
            binding: slot as u32,
            visibility: wgpu::ShaderStages::COMPUTE,
            ty: wgpu::BindingType::Buffer {
                ty: match slot {
                    0 | 6 => wgpu::BufferBindingType::Uniform,
                    4 => wgpu::BufferBindingType::Storage { read_only: false },
                    _ => wgpu::BufferBindingType::Storage { read_only: true },
                },
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        }),
    });
    device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("Metal material pipeline layout"),
        bind_group_layouts: &[Some(&bind_group)],
        immediate_size: 0,
    })
}

fn metal_source(operation: u32) -> Option<String> {
    // The Metal compiler service can interrupt creation of the combined entry point.
    // Keep the original operation bodies and packing, but make other bodies unreachable
    // without relying on backend constant folding. The non-Metal module stays byte-identical.
    let (beginning, dispatch) = SOURCE.split_once(DISPATCH)?;
    let (cases, packing) = dispatch.split_once(PACK)?;
    let cases = cases.strip_suffix("    }\n")?;
    let head = if operation == UNIFORM { "        default: ".to_owned() } else { format!("        case {operation}u: ") };
    let mut arms = cases.split_inclusive('\n');
    let first = arms.find_map(|line| line.strip_prefix(&head))?;
    let mut source = String::with_capacity(SOURCE.len());
    source.push_str(beginning);
    if operation == BLEND {
        // Match the exact single-statement Blend arm that dispatched successfully on Metal.
        source.push_str("    let pixel = ");
        source.push_str(first.strip_prefix("{ pixel = ")?.strip_suffix(" }\n")?);
        source.push('\n');
    } else {
        source.push_str("    var pixel: vec4<f32>;\n        ");
        source.push_str(first);
        for line in arms.take_while(|line| !line.starts_with("        case ") && !line.starts_with("        default: ")) {
            source.push_str(line);
        }
    }
    source.push_str(PACK);
    source.push_str(packing);
    if operation == WARP {
        if source.matches(WARP_RESAMPLED).count() != 1 {
            return None;
        }

        source = source.replacen(WARP_RESAMPLED, WARP_RESAMPLED_LOOP, 1);
    }
    Some(source)
}

#[cfg(test)]
#[test]
fn metal_warp_uses_one_lookup_site_and_other_backends_keep_the_original() {
    let source = metal_source(WARP).unwrap();

    assert!(!source.contains(WARP_RESAMPLED) && source.contains(WARP_RESAMPLED_LOOP));
    assert!(SOURCE.contains(WARP_RESAMPLED) && !SOURCE.contains(WARP_RESAMPLED_LOOP));
}

#[cfg(test)]
#[test]
fn metal_material_partitions_are_valid_and_keep_blend_packing() {
    use wgpu::naga::{
        front::wgsl,
        valid::{Capabilities, ValidationFlags, Validator},
    };
    let (beginning, tail) = SOURCE.split_once(DISPATCH).unwrap();
    let (_, packing) = tail.split_once(PACK).unwrap();
    assert_eq!(metal_source(BLEND).unwrap(), format!("{beginning}    let pixel = blend_pixel(i);\n{PACK}{packing}"));
    for operation in 0..OPERATION_COUNT as u32 {
        let source = metal_source(operation).unwrap_or_else(|| panic!("missing material operation {operation}"));
        assert!(!source.contains("switch settings.operation.x"), "operation {operation} kept the fused dispatch");
        let module = wgsl::parse_str(&source).unwrap_or_else(|e| panic!("operation {operation}: {}", e.emit_to_string(&source)));
        Validator::new(ValidationFlags::all(), Capabilities::all()).validate(&module).unwrap_or_else(|e| panic!("operation {operation}: {e}"));
    }
    assert!(metal_source(OPERATION_COUNT as u32).is_none());
}

#[cfg(test)]
#[test]
fn a_failed_operation_is_not_cached_and_leaves_the_device_usable() {
    use std::sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    };
    use std::task::{Context, Poll, Waker};

    fn ready<F: Future>(future: F) -> F::Output {
        match std::pin::pin!(future).poll(&mut Context::from_waker(Waker::noop())) {
            Poll::Ready(output) => output,
            Poll::Pending => panic!("the noop backend answers at once"),
        }
    }

    let mut descriptor = wgpu::InstanceDescriptor::new_without_display_handle();
    descriptor.backends = wgpu::Backends::NOOP;
    descriptor.backend_options.noop = wgpu::NoopBackendOptions::enabled();
    let instance = wgpu::Instance::new(descriptor);
    let adapter = ready(instance.request_adapter(&wgpu::RequestAdapterOptions::default())).unwrap();
    // Below the five storage buffers of the explicit material layout; the noop adapter's own limits are
    // unbounded, which wgpu-core can't use for inferred layouts
    let required_limits = wgpu::Limits { max_storage_buffers_per_shader_stage: 4, ..wgpu::Limits::default() };
    let (device, _queue) = ready(adapter.request_device(&wgpu::DeviceDescriptor { required_limits, ..Default::default() })).unwrap();
    let uncaptured = Arc::new(AtomicBool::new(false));
    let seen = uncaptured.clone();
    device.on_uncaptured_error(Arc::new(move |_: wgpu::Error| seen.store(true, Ordering::Relaxed)));
    let mut pipelines = Pipelines::metal();

    assert!(pipelines.for_operation(&device, UNIFORM).is_none());
    assert!(pipelines.for_operation(&device, UNIFORM).is_none(), "a failed operation was cached");
    assert!(!uncaptured.load(Ordering::Relaxed), "a creation failure reached the device as an uncaptured error");

    // The device keeps working for pipelines within its limits
    let small = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: None,
        source: wgpu::ShaderSource::Wgsl("@compute @workgroup_size(1) fn material() {}".into()),
    });
    let _ = pipeline(&device, &small, None);
    assert!(!uncaptured.load(Ordering::Relaxed), "the device stopped accepting valid pipelines");
}

#[cfg(test)]
#[path = "pipelines.test.rs"]
mod tests;
