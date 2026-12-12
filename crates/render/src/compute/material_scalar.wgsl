@group(0) @binding(0) var<storage, read> parameters: array<vec4f>;
@group(0) @binding(1) var<storage, read_write> filter_settings: array<vec4u>;

// Keep the settings layout and operation selector aligned with material.wgsl
const OPERATION = 2u;
const FILTER_PARAMETERS = 3u;
const WARP = 9u;
const AFFINE_TRANSFORM = 16u;

@compute @workgroup_size(1)
fn material_scalar() {
    let result = evaluate_function(vec2f(0.5));
    let operation = filter_settings[OPERATION];
    if operation.x == AFFINE_TRANSFORM {
        let translation = bitcast<vec2f>(operation.yz) + result.xy;
        filter_settings[OPERATION] = vec4u(operation.x, bitcast<vec2u>(translation), operation.w);
        return;
    }

    let value = result.x;
    if operation.x == WARP {
        // A pending angle pass consumes the signed strength before writing both steps
        if operation.z != 0u && operation.w != 0u {
            filter_settings[FILTER_PARAMETERS].x = bitcast<u32>(value);
            return;
        }
        let scale = filter_settings[FILTER_PARAMETERS];
        let displacement = bitcast<vec2f>(scale.xy) * value;
        filter_settings[FILTER_PARAMETERS] = vec4u(bitcast<vec2u>(displacement), scale.zw);
        return;
    }

    // Blend modes 0 through 8 clamp opacity before masking
    filter_settings[FILTER_PARAMETERS].x = bitcast<u32>(clamp(value, 0.0, 1.0));
}
