struct Visit {
    center: vec2f,
    extent: f32,
    depth: u32,
    number: u32,
    seed: u32,
    node: u32,
    repeats: u32,
}

struct DrawRecord {
    words: array<u32, 16>,
}

@group(0) @binding(0) var<storage, read> constants: array<vec4u>;
// Only the prefix of this buffer is read back. Stack and local variables stay on device.
struct TraversalState {
    records: array<DrawRecord, RECORDS>,
    pending: array<Visit, STACK_SIZE>,
    remaining: u32,
    started: u32,
    // SCOPE_FIELDS
}

@group(0) @binding(1) var<storage, read_write> state: TraversalState;
@group(0) @binding(2) var<storage, read> atlas: array<u32>;
@group(0) @binding(3) var<storage, read> descriptors: array<vec4u>;

var<private> pending_count: u32;
var<private> visit: Visit;
var<private> count: u32;
var<private> invalid: bool;
var<private> shared_random: u32;
var<private> random_state: u32;
var<private> random_parameters: vec3u;

fn finite1(value: f32) -> bool {
    return (bitcast<u32>(value) & 0x7fffffffu) < 0x7f800000u;
}

fn finite2(value: vec2f) -> bool {
    return finite1(value.x) && finite1(value.y);
}

fn finite4(value: vec4f) -> bool {
    return finite2(value.xy) && finite2(value.zw);
}

fn begin_random(seed: u32, a: u32, b: u32, uniform_scope: u32) {
    random_state = seed;
    random_parameters = vec3u(a, b, uniform_scope);
}

fn restore_shared_random() {
    begin_random(shared_random, 3626811u, 51137u, 0u);
}

fn pattern_rand() -> f32 {
    random_state = (random_state * random_parameters.x + random_parameters.y) & 0xffffffu;
    if random_parameters.z != 0u { return f32(random_state) / 16777216.0; }
    return f32(random_state >> 1u) / 8388608.0;
}

fn pattern_trig(angle: f32, cosine: bool) -> f32 {
    let turns = fma(angle, 0.15915494, 0.0) + select(0.25, 0.5, cosine);
    let x = fma(4.0, abs(turns - round(turns)), -1.0);
    let square = x * x;
    let cube = x * square;
    let fifth = cube * square;
    let seventh = fifth * square;
    let first = fma(x, 1.5707964, 0.0);
    let third = fma(cube, -0.6459641, 0.0);
    let fifth_term = fma(fifth, 0.079692625, 0.0);
    let seventh_term = fma(seventh, -0.0045249746, 0.0);
    return ((first + third) + fifth_term) + seventh_term;
}

// One bit of error before floor or modulo can change a whole tile
fn pattern_divide(a: f32, b: f32) -> f32 {
    const FRACTION_BITS = 23u;
    const EXPONENT_BIAS = 127;
    const EXPONENT_MASK = 255u;
    const IMPLICIT_BIT = 1u << FRACTION_BITS;
    const SIGN_BIT = 0x80000000u;
    // A 24-bit remainder leaves room for one more byte in a u32
    const DIGIT_BITS = 8u;
    const DIGITS = (FRACTION_BITS + 1u) / DIGIT_BITS;

    let bits = bitcast<vec2u>(vec2f(a, b));
    let powers = (bits >> vec2u(FRACTION_BITS)) & vec2u(EXPONENT_MASK);
    let mantissa = (bits & vec2u(IMPLICIT_BIT - 1u)) | vec2u(IMPLICIT_BIT);
    let normalize = u32(mantissa.x < mantissa.y);
    let exponent = i32(powers.x) - i32(powers.y) + EXPONENT_BIAS - i32(normalize);
    if any(powers == vec2u(0u)) || any(powers == vec2u(EXPONENT_MASK)) || exponent <= 0 || exponent >= i32(EXPONENT_MASK) {
        return a / b;
    }

    // The leading digit includes the implicit bit of the quotient
    var remainder = mantissa.x << (DIGIT_BITS - 1u + normalize);
    var quotient = 0u;
    for (var i = 0u; i < DIGITS; i++) {
        let digit = remainder / mantissa.y;
        quotient = (quotient << DIGIT_BITS) | digit;
        remainder = (remainder - digit * mantissa.y) << DIGIT_BITS;
    }

    // The last remainder is already shifted by one digit
    let midpoint = mantissa.y << (DIGIT_BITS - 1u);
    quotient += u32(remainder > midpoint || (remainder == midpoint && (quotient & 1u) != 0u));
    let sign = (bits.x ^ bits.y) & SIGN_BIT;
    return bitcast<f32>(sign | ((u32(exponent - 1) << FRACTION_BITS) + quotient));
}

fn pattern_mod(a: f32, b: f32, literal: bool) -> f32 {
    let result = a - stored_scalar(b * floor(pattern_divide(a, b)));
    return select(result, 0.0, !literal && result == b);
}

fn pattern_sqrt(a: f32, literal: bool) -> f32 {
    return select(0.0, sqrt(a), a >= select(1.17549435e-38, 0.0, literal));
}

fn checked_add(a: i32, b: i32) -> i32 {
    let result = a + b;
    invalid = invalid || ((a ^ result) & (b ^ result)) < 0;
    return result;
}

fn checked_sub(a: i32, b: i32) -> i32 {
    let result = a - b;
    invalid = invalid || ((a ^ b) & (a ^ result)) < 0;
    return result;
}

fn checked_neg(a: i32) -> i32 {
    return checked_sub(0, a);
}

fn checked_abs(a: i32) -> i32 {
    if a < 0 { return checked_neg(a); }
    return a;
}

fn checked_div(a: i32, b: i32) -> i32 {
    if b == 0 || (a == bitcast<i32>(0x80000000u) && b == -1) { invalid = true; return 0; }
    return a / b;
}

fn checked_mod(a: i32, b: i32) -> i32 {
    return a - checked_div(a, b) * b;
}

fn checked_mul(a: i32, b: i32) -> i32 {
    let result = a * b;
    if b != 0 { invalid = invalid || checked_div(result, b) != a; }
    return result;
}

fn checked_to_int(a: f32) -> i32 {
    if !(a >= -2147483648.0 && a < 2147483648.0) { invalid = true; return 0; }
    return i32(floor(a));
}

fn pattern_axis(uv: f32, extent: f32, mode: u32) -> vec3f {
    let bilinear = (mode & 1u) != 0u;
    let repeat = (mode & 2u) != 0u;
    let offset = select(0.0, 0.5, bilinear);
    let scaled = fma(uv, extent, 0.0);
    var texel = scaled - offset;
    if !finite1(scaled) {
        texel = select(sign(scaled) * extent, -offset, repeat);
    }
    let whole = floor(texel);
    if !repeat {
        let first = clamp(whole, -1.0, extent);
        return vec3f(clamp(first, 0.0, extent - 1.0), clamp(first + 1.0, 0.0, extent - 1.0), texel - whole);
    }
    let width = i32(extent);
    let first = i32(whole % extent) - i32(!bilinear && texel < 0.0 && texel == whole);
    return vec3f(f32((first + width) % width), f32((first + width + 1) % width), texel - whole);
}

fn pattern_texel(desc: vec4u, p: vec2u) -> vec4f {
    let channels = desc.w & 7u;
    let base = desc.x + (p.y * desc.y + p.x) * channels;
    if channels == 1u { return vec4f(vec3f(bitcast<f32>(atlas[base])), 1.0); }
    return bitcast<vec4f>(vec4u(atlas[base], atlas[base + 1u], atlas[base + 2u], atlas[base + 3u]));
}

fn pattern_sample(slot: u32, uv: vec2f, mode: u32) -> vec4f {
    let desc = descriptors[slot];
    if desc.y == 0u { return vec4f(0.0); }
    if !finite2(uv) { return vec4f(0.0, 0.0, 0.0, 1.0); }
    let x = pattern_axis(uv.x, f32(desc.y), mode);
    let y = pattern_axis(uv.y, f32(desc.z), mode);
    let maximum = f32(desc.w >> 3u);
    let scale = vec2f(maximum, select(0.0, 1.0 / maximum, maximum != 0.0));
    let a = value_levels(pattern_texel(desc, vec2u(vec2f(x.x, y.x))), maximum);
    if (mode & 1u) == 0u { return value_from_levels(a, scale); }
    let b = value_levels(pattern_texel(desc, vec2u(vec2f(x.y, y.x))), maximum);
    let c = value_levels(pattern_texel(desc, vec2u(vec2f(x.x, y.y))), maximum);
    let d = value_levels(pattern_texel(desc, vec2u(vec2f(x.y, y.y))), maximum);
    return value_from_levels(value_lerp(value_lerp(a, b, x.z), value_lerp(c, d, x.z), y.z), scale);
}

fn pattern_gray(slot: u32, uv: vec2f, mode: u32) -> f32 {
    let pixel = pattern_sample(slot, uv, mode);
    if (descriptors[slot].w & 7u) == 1u { return pixel.x; }
    return value_gray(pixel);
}

fn iteration_seed(seed: u32) -> u32 {
    return (seed * 8532665u + 14533u) & 0xffffffu;
}

fn push(next: Visit) {
    if next.node == 0u { return; }
    if pending_count >= STACK_SIZE { invalid = true; return; }
    state.pending[pending_count] = next;
    pending_count += 1u;
}

// Observe the rounded bits before a driver can fuse or cancel successive operations
// The runtime zero mask preserves signed zeros
fn stored_scalar(value: f32) -> f32 {
    return bitcast<f32>(bitcast<u32>(value) ^ constants[0].y);
}

fn stored_position(value: vec2f) -> vec2f {
    return vec2f(stored_scalar(value.x), stored_scalar(value.y));
}

fn quadrants(children: vec4u) {
    if all(children == vec4u(0u)) { return; }
    let child_extent = visit.extent * 0.5;
    let origin = visit.center - vec2f(visit.extent * 0.25);
    let right = stored_scalar(origin.x + child_extent);
    let lower_left = stored_scalar(right - child_extent);
    let bottom = origin.y + child_extent;
    let centers = array(vec2f(origin.x, origin.y), vec2f(right, origin.y), vec2f(lower_left, bottom), vec2f(lower_left + child_extent, bottom));
    let depth = visit.depth + 1u;
    let factors = constants[1u + (depth & 15u)];
    var seeds: array<u32, 4>;
    var seed = visit.seed;
    for (var i = 0u; i < 4u; i += 1u) {
        seed = (seed * factors.x + factors.y) & 0xffffffu;
        seeds[i] = seed;
    }
    for (var i = 4u; i > 0u; i -= 1u) {
        let slot = i - 1u;
        push(Visit(centers[slot], child_extent, depth, visit.number, seeds[slot], children[slot], 0u));
    }
}

fn stamp(center: vec2f, size: vec2f, angle: f32, tint: vec4f, shape: i32, variation: f32, blend: i32, filtering: i32, premul: bool, literal: bool) {
    state.records[count].words = array(
        bitcast<u32>(center.x), bitcast<u32>(center.y), bitcast<u32>(size.x), bitcast<u32>(size.y),
        bitcast<u32>(angle), bitcast<u32>(tint.x), bitcast<u32>(tint.y), bitcast<u32>(tint.z),
        bitcast<u32>(tint.w), visit.depth, bitcast<u32>(shape), bitcast<u32>(variation),
        bitcast<u32>(blend), bitcast<u32>(filtering), u32(premul), u32(literal)
    );
}

@compute @workgroup_size(1)
fn traverse() {
    if state.started == 0u {
        push(Visit(vec2f(0.5), 1.0, 0u, 0u, constants[0].x, ROOT, 0u));
        state.started = 1u;
    } else {
        pending_count = state.remaining;
    }
    for (var i = 1u; i < RECORDS; i += 1u) {
        if pending_count == 0u || invalid { break; }
        pending_count -= 1u;
        visit = state.pending[pending_count];
        resume_scopes();
        let siblings = pending_count;
        let repeating = visit.repeats != 0u;
        let node = visit.node;
        if repeating {
            var next = visit;
            next.repeats -= 1u;
            next.number += 1u;
            next.seed = iteration_seed(next.seed);
            push(next);
            visit.repeats = 0u;
        }
        count = i;
        // Routing visits carry no shape. They delimit compositing runs even when a subtree emits no stamps.
        state.records[i].words[9] = visit.depth;
        state.records[i].words[10] = 0u;
        state.records[i].words[14] = 0u;
        state.records[i].words[15] = 0u;
        step(repeating);
        state.records[i].words[14] |= (siblings << 2u) | (u32(repeating) << 1u);
        state.records[i].words[15] |= node << 1u;
    }
    state.remaining = pending_count;
    state.records[0].words[0] = count;
    state.records[0].words[1] = select(select(1u, 2u, pending_count != 0u), 0u, invalid);
}
