pub(super) struct FxMapPipelines {
    pub draw: wgpu::ComputePipeline,
    checked_draw: Option<wgpu::ComputePipeline>,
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

const DRAW: &str =
    concat!(include_str!("fx_map.wgsl"), include_str!("fx_map_texture.wgsl"), include_str!("fx_map_shape.wgsl"), include_str!("normalized.wgsl"));

impl FxMapPipelines {
    pub fn raster(&mut self, device: &wgpu::Device, checked: bool) -> &wgpu::ComputePipeline {
        if !checked {
            return &self.draw;
        }

        self.checked_draw.get_or_insert_with(|| {
            let code = [DRAW, include_str!("fx_map_check.wgsl")].concat();
            pipeline(device, &code, "cook_fx_map")
        })
    }

    pub fn new(device: &wgpu::Device) -> Self {
        let draw = [
            DRAW,
            "
            struct Stamps { items: array<u32>, }
            @group(0) @binding(1) var<storage, read> metadata: Stamps;
            fn check_accumulator(previous: vec4f, value: vec4f, channels: u32) -> vec4f { return value; }
        ",
        ]
        .concat();
        let prepare = concat!(include_str!("fx_map_prepare.wgsl"), include_str!("fx_map_texture.wgsl"), include_str!("normalized.wgsl"));
        Self {
            draw: pipeline(device, &draw, "cook_fx_map"),
            checked_draw: None,
            upload: pipeline(device, prepare, "unpack_input"),
            reduce: pipeline(device, prepare, "reduce_input"),
        }
    }
}
