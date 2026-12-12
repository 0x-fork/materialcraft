pub(super) struct FxMapPipelines {
    pub draw: wgpu::ComputePipeline,
    pub upload: wgpu::ComputePipeline,
    pub reduce: wgpu::ComputePipeline,
}

fn pipeline(device: &wgpu::Device, code: &str, entry: &str) -> wgpu::ComputePipeline {
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("FX-Map"), source: wgpu::ShaderSource::Wgsl(code.into()) });
    device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
        label: Some("FX-Map"),
        layout: None,
        module: &module,
        entry_point: Some(entry),
        compilation_options: Default::default(),
        cache: None,
    })
}

impl FxMapPipelines {
    pub fn new(device: &wgpu::Device) -> Self {
        let draw =
            concat!(include_str!("fx_map.wgsl"), include_str!("fx_map_texture.wgsl"), include_str!("fx_map_shape.wgsl"), include_str!("normalized.wgsl"));
        let prepare = concat!(include_str!("fx_map_prepare.wgsl"), include_str!("fx_map_texture.wgsl"), include_str!("normalized.wgsl"));
        Self {
            draw: pipeline(device, draw, "cook_fx_map"),
            upload: pipeline(device, prepare, "unpack_input"),
            reduce: pipeline(device, prepare, "reduce_input"),
        }
    }
}
