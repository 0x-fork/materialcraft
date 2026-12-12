use craft_texture::Image;

pub(super) enum BlurSource<'a> {
    Host(&'a Image),
    Device(&'a wgpu::Buffer),
    Resident(&'a wgpu::Buffer),
    Sheared { buffer: &'a wgpu::Buffer, uv_slope: f32 },
}
