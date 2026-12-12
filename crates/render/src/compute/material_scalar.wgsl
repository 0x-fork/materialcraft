@group(0) @binding(0) var<storage, read> parameters: array<vec4f>;
@group(0) @binding(1) var<storage, read_write> filter_settings: array<vec4u>;

// Keep the settings layout and operation selector aligned with material.wgsl
const OPERATION = 2u;
const FILTER_PARAMETERS = 3u;
const WARP = 9u;

@compute @workgroup_size(1)
fn material_scalar() {
    let value = evaluate_function(vec2f(0.5)).x;
    if filter_settings[OPERATION].x == WARP {
        let scale = filter_settings[FILTER_PARAMETERS];
        let displacement = bitcast<vec2f>(scale.xy) * value;
        filter_settings[FILTER_PARAMETERS] = vec4u(bitcast<vec2u>(displacement), scale.zw);
        return;
    }

    // Blend modes 0 through 8 clamp opacity before masking
    filter_settings[FILTER_PARAMETERS].x = bitcast<u32>(clamp(value, 0.0, 1.0));
}
