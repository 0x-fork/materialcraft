struct BoxNode { lo: vec4<f32>, hi: vec4<f32>, span: vec4<u32> }
struct Vertex { position: vec4<f32>, normal: vec4<f32>, tangent: vec4<f32>, uv: vec4<f32> }
struct Ray { origin: vec3<f32>, direction: vec3<f32> }
struct Hit { distance: f32, triangle: u32, weights: vec3<f32> }

@group(0) @binding(0) var<uniform> p: array<vec4<f32>, 39>;
@group(0) @binding(1) var<storage, read> boxes: array<BoxNode>;
@group(0) @binding(2) var<storage, read> vertices: array<Vertex>;
@group(0) @binding(3) var<storage, read> triangles: array<vec4<u32>>;
@group(0) @binding(4) var frame: texture_storage_2d<rgba8unorm, write>;
@group(0) @binding(5) var map_sampler: sampler;
@group(0) @binding(6) var env_sampler: sampler;
@group(0) @binding(7) var env_map: texture_2d<f32>;
@group(0) @binding(8) var base_map: texture_2d<f32>;
@group(0) @binding(9) var normal_map: texture_2d<f32>;
@group(0) @binding(10) var rough_map: texture_2d<f32>;
@group(0) @binding(11) var metal_map: texture_2d<f32>;
@group(0) @binding(12) var ao_map: texture_2d<f32>;
@group(0) @binding(13) var emissive_map: texture_2d<f32>;
@group(0) @binding(14) var opacity_map: texture_2d<f32>;
@group(0) @binding(15) var height_map: texture_2d<f32>;

const PI = 3.141592653589793;
const MISSED = 0xffffffffu;

fn flag(bit: u32) -> bool { return (u32(p[7].w) & (1u << bit)) != 0u; }
fn has_map(bit: u32) -> bool { return (u32(p[10].w) & (1u << bit)) != 0u; }
fn norm(value: vec3<f32>) -> vec3<f32> {
    let square = dot(value, value);
    if (square > 1e-20) { return value * inverseSqrt(square); }
    return vec3(0.0);
}
fn max_channel(c: vec3<f32>) -> f32 { return max(c.r, max(c.g, c.b)); }
fn gray(c: vec4<f32>) -> f32 { return dot(c.rgb, vec3(0.2126, 0.7152, 0.0722)); }

fn camera_ray(ndc: vec2<f32>) -> Ray {
    let inverse = mat4x4(p[0], p[1], p[2], p[3]);
    let a = inverse * vec4(ndc, 0.0, 1.0);
    let b = inverse * vec4(ndc, 1.0, 1.0);
    return Ray(a.xyz / a.w, norm(b.xyz / b.w - a.xyz / a.w));
}

/// The direction's reciprocal per axis; an axis the ray runs parallel to gets a huge value of its
/// sign, so a slab the ray starts inside spans everything and any other spans nothing
fn reciprocal(direction: vec3<f32>) -> vec3<f32> {
    let parallel = select(vec3(1e30), vec3(-1e30), direction < vec3(0.0));
    return select(1.0 / direction, parallel, abs(direction) < vec3(1e-12));
}

/// Where the ray enters the node's box within `reach`, or -1 where it misses it
fn enter(node: BoxNode, origin: vec3<f32>, inverse: vec3<f32>, reach: f32) -> f32 {
    let a = (node.lo.xyz - origin) * inverse;
    let b = (node.hi.xyz - origin) * inverse;
    let low = min(a, b);
    let high = max(a, b);
    let near = max(max(low.x, low.y), max(low.z, 0.0));
    let far = min(min(high.x, high.y), min(high.z, reach));
    return select(-1.0, near, near <= far);
}

/// The leaf's triangles tested against the ray, keeping the nearer of them and `hit`
fn leaf(node: BoxNode, ray: Ray, closest_so_far: Hit) -> Hit {
    var hit = closest_so_far;
    for (var t = node.span.x; t < node.span.y; t++) {
        let corner = triangles[t].xyz;
        let a = vertices[corner.x].position.xyz;
        let ab = vertices[corner.y].position.xyz - a;
        let ac = vertices[corner.z].position.xyz - a;
        let cross_dir = cross(ray.direction, ac);
        let det = dot(ab, cross_dir);
        if (abs(det) < 1e-12) { continue; }
        let away = ray.origin - a;
        let u = dot(away, cross_dir) / det;
        // Match the CPU ray test so adjacent triangles meet at a shared edge.
        let edge = 1e-5;
        if (u < -edge || u > 1.0 + edge) { continue; }
        let cross_away = cross(away, ab);
        let v = dot(ray.direction, cross_away) / det;
        if (v < -edge || u + v > 1.0 + edge) { continue; }
        let distance = dot(ac, cross_away) / det;
        if (distance > 0.0 && distance < hit.distance) {
            hit = Hit(distance, t, vec3(1.0 - u - v, u, v));
        }
    }
    return hit;
}

/// Boxes the nearer-first walk can hold back; a deeper tree takes the walk in stored order
const HELD = 48u;

fn closest(ray: Ray, reach: f32) -> Hit {
    var hit = Hit(reach, MISSED, vec3(0.0));
    let count = u32(p[31].z);
    let inverse = reciprocal(ray.direction);
    if (count == 0u || enter(boxes[0], ray.origin, inverse, reach) < 0.0) { return hit; }

    // A tree too deep for the held boxes: every box in stored order, skipping missed subtrees
    if (boxes[0].span.w == 0u) {
        var i = 0u;
        while (i < count) {
            let node = boxes[i];
            if (enter(node, ray.origin, inverse, hit.distance) < 0.0) {
                i = node.span.z;
                continue;
            }
            i += 1u;
            hit = leaf(node, ray, hit);
        }
        return hit;
    }

    // Nearer child first: once a hit is found, farther boxes beyond it are skipped. An inner
    // box's children are the next box and the box after that one's subtree
    var held: array<u32, HELD>;
    var depth = 0u;
    var i = 0u;
    loop {
        let node = boxes[i];
        if (node.span.x < node.span.y) {
            hit = leaf(node, ray, hit);
        } else {
            let first = i + 1u;
            let second = boxes[first].span.z;
            let to_first = enter(boxes[first], ray.origin, inverse, hit.distance);
            let to_second = enter(boxes[second], ray.origin, inverse, hit.distance);
            if (to_first >= 0.0 && to_second >= 0.0) {
                let first_nearer = to_first <= to_second;
                held[depth] = select(first, second, first_nearer);
                depth += 1u;
                i = select(second, first, first_nearer);
                continue;
            }
            if (to_first >= 0.0) { i = first; continue; }
            if (to_second >= 0.0) { i = second; continue; }
        }

        // The nearest held box the ray still reaches before the hit so far
        var next = MISSED;
        while (depth > 0u) {
            depth -= 1u;
            let candidate = held[depth];
            if (enter(boxes[candidate], ray.origin, inverse, hit.distance) >= 0.0) {
                next = candidate;
                break;
            }
        }
        if (next == MISSED) { break; }
        i = next;
    }
    return hit;
}

fn tone(x: vec3<f32>) -> vec3<f32> {
    if (!flag(5u)) { return clamp(x, vec3(0.0), vec3(1.0)); }
    let y = x * 0.6;
    return clamp((y * (y * 2.51 + 0.03)) / (y * (y * 2.43 + 0.59) + 0.14), vec3(0.0), vec3(1.0));
}

fn srgb(x: vec3<f32>) -> vec3<f32> {
    let c = clamp(x, vec3(0.0), vec3(1.0));
    return select(1.055 * pow(c, vec3(1.0 / 2.4)) - 0.055, 12.92 * c, c <= vec3(0.0031308));
}

fn background(ndc: vec2<f32>, ray: Ray) -> vec3<f32> {
    if (p[15].w == 1.0) { return p[15].rgb; }
    var color = vec3(0.0);
    if (p[15].w == 0.0) {
        let edge = clamp(length(ndc) * 0.75, 0.0, 1.0);
        color = vec3(mix(p[16].x, p[16].y, edge * edge * (3.0 - 2.0 * edge)));
    } else if (flag(6u)) {
        color = environment(ray.direction, 0.0) * p[4].w;
    }
    if (flag(0u)) { return srgb(tone(color)); }
    if (p[16].w == 1.0) { return tone(color); }
    return color;
}

fn trace(ndc: vec2<f32>) -> vec3<f32> {
    var ray = camera_ray(ndc);
    let miss = background(ndc, ray);
    let exposure = select(p[4].w, 1.0, flag(0u) || p[16].w == 1.0);
    var reach = 3.4e38;
    if (flag(4u)) {
        let near = max(0.0, p[6].z);
        let far = max(near, p[6].w);
        if (flag(3u)) {
            let forward = p[5].xyz;
            ray.origin += forward * (near - dot(ray.origin - p[4].xyz, forward));
            reach = far - near;
        } else {
            let along = max(dot(ray.direction, p[5].xyz), 1e-4);
            ray.origin = p[4].xyz + ray.direction * (near / along);
            reach = (far - near) / along;
        }
    }
    let step = p[5].w * 1e-4;
    var accumulated = vec3(0.0);
    var through = vec3(1.0);
    var layers = 0u;
    for (var visit = 0u; visit < 96u; visit++) {
        let hit = closest(ray, reach);
        if (hit.triangle == MISSED) { break; }
        let shaded = shade(hit, ray);
        accumulated += shaded.color * exposure * shaded.opacity * through;
        through *= shaded.through;
        if (max_channel(through) < 1e-3) { return accumulated; }
        if (shaded.opacity > 0.0) {
            layers += 1u;
            if (layers >= 8u) { break; }
        }
        ray.origin += ray.direction * (hit.distance + step);
        reach -= hit.distance + step;
    }
    return accumulated + miss * through;
}

@compute @workgroup_size(8, 8)
fn render_viewport(@builtin(global_invocation_id) id: vec3<u32>) {
    let size = p[7].xy;
    if (any(id.xy >= vec2<u32>(size))) { return; }
    // A square count of rays fills a grid in rows; any other count follows a Hammersley set
    let samples = max(u32(p[7].z), 1u);
    let side = u32(round(sqrt(f32(samples))));
    let grid = side * side == samples;
    var accumulated = vec3(0.0);
    for (var sample = 0u; sample < samples; sample++) {
        var subpixel = vec2((f32(sample) + 0.5) / f32(samples), f32(reverseBits(sample)) * 2.3283064e-10);
        if (grid) { subpixel = (vec2<f32>(f32(sample % side), f32(sample / side)) + 0.5) / f32(side); }
        let ndc = ((vec2<f32>(id.xy) + subpixel) / size * 2.0 - 1.0) * vec2(1.0, -1.0);
        accumulated += trace(ndc);
    }
    var color = accumulated / f32(samples);
    if (!flag(0u)) {
        if (p[16].w != 1.0) { color = tone(color); }
        color = srgb(color);
    }
    let channel = u32(p[16].z);
    if (channel != 0u) { color = vec3(color[channel - 1u]); }
    textureStore(frame, vec2<i32>(id.xy), vec4(color, 1.0));
}
