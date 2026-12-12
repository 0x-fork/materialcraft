// Aligned PixelPlanes for positive sizes in a full power-of-two render window
// Keep the f32 plane origin before the CPU adds its f64 pixel-center adjustment
struct Projection {
    first: vec2u,
    origin_value: vec2f,
    gradient: vec2f,
}

fn axis_mantissa(value: f32) -> u32 {
    return (bitcast<u32>(value) & 0x7fffffu) | 0x800000u;
}

fn axis_exponent(value: f32) -> i32 {
    return i32(bitcast<u32>(abs(value)) >> 23u);
}

// Convert a positive integer times a power of two, truncating toward zero
fn axis_float(value: u32, power: i32) -> f32 {
    if value == 0u { return 0.0; }
    let zeros = countLeadingZeros(value);
    let exponent = power + 127 + 31 - i32(zeros);
    return bitcast<f32>((u32(exponent) << 23u) | (((value << zeros) >> 8u) & 0x7fffffu));
}

fn axis_wide_float(value: vec2u, power: i32) -> f32 {
    if value.y == 0u { return axis_float(value.x, power); }
    let zeros = countLeadingZeros(value.y);
    let upper = (value.y << zeros) | ((value.x >> 1u) >> (31u - zeros));
    return axis_float(upper, power + 32 - i32(zeros));
}

// Split a product of two 24-bit factors into low and high words
fn axis_product(a: u32, b: u32) -> vec2u {
    let low = (a & 65535u) * (b & 65535u);
    let middle = (a >> 16u) * (b & 65535u) + (b >> 16u) * (a & 65535u) + (low >> 16u);
    return vec2u(a * b, (a >> 16u) * (b >> 16u) + (middle >> 16u));
}

fn axis_add(a: vec2u, b: vec2u) -> vec2u {
    let low = a.x + b.x;
    return vec2u(low, a.y + b.y + u32(low < a.x));
}

fn axis_negate(a: vec2u) -> vec2u {
    return axis_add(~a, vec2u(1u, 0u));
}

// Floor 2^34 / denominator without overflowing the 32-bit dividend
fn area_sample(denominator: u32) -> i32 {
    let quotient = 0x80000000u / denominator;
    let remainder = 0x80000000u - quotient * denominator;
    return i32(quotient * 8u + remainder * 8u / denominator);
}

fn area_reciprocal(area: f32) -> f32 {
    let bits = bitcast<u32>(area);
    let start = 2u * (128u + ((bits >> 16u) & 127u));
    let a = area_sample(start);
    let b = area_sample(start + 1u);
    let c = area_sample(start + 2u);
    let t = bits & 65535u;
    let square = i32((t * t) >> 16u);
    let slope = 4 * b - 3 * a - c;
    let curve = 2 * a - 4 * b + 2 * c;

    // Split the slope at bit 12 to retain the low columns until rounding
    let low = (slope & 4095) * i32(t) + curve * square;
    let high = (a << 4u) + (slope >> 12u) * i32(t) + (low >> 12u);
    let significand = u32((high + 32) >> 6u);
    return bitcast<f32>(((252u - (bits >> 23u)) << 23u) + significand);
}

// Evaluate (high - low) / 2 with truncation before the gradient multiply
fn axis_span(high: f32, low: f32) -> f32 {
    if low == 0.0 { return high * 0.5; }
    let shift = min(u32(axis_exponent(high) - axis_exponent(low)), 25u);
    let upper = axis_mantissa(high) << 1u;
    let lower = axis_mantissa(low) << 1u;
    // Subtraction borrows one bit if any discarded column was set
    let borrow = u32((lower & ((1u << shift) - 1u)) != 0u);
    let span = select(upper - (lower >> shift) - borrow, upper + (lower >> shift), low < 0.0);
    return axis_float(span, axis_exponent(high) - 127 - 25);
}

// Round signed radix-four rows to multiples of 2^17 before accumulation
fn gradient_error(row: i32) -> i32 {
    let error = 65536 - ((abs(row) + 65536) & 131071);
    return select(error, -error, row < 0);
}

fn axis_gradient(basis: f32, span: f32) -> f32 {
    let a = axis_mantissa(span);
    let b = i32(axis_mantissa(basis));
    if a == 0x800000u || b == 0x800000 { return basis * span; }

    var error = gradient_error(i32(a & 1u) * b);
    var carry = 0;
    for (var bit = 1u; bit < 17u; bit += 2u) {
        let pair = i32((a >> bit) & 3u);
        let digit = (pair & 1) - 2 * (pair >> 1u) + carry;
        // Only the low columns affect rounding, keep the sign separately
        let row = ((abs(digit) * b) & (131071 >> bit)) << bit;
        error += gradient_error(select(row, -row, digit < 0));
        carry = pair >> 1u;
    }
    let product = axis_add(axis_product(a, u32(b)), vec2u(u32(error + (1 << 20u)), 0u));
    let top = (product.y << 9u) | (product.x >> 23u);
    return axis_float(top, axis_exponent(basis) + axis_exponent(span) - 254 - 23);
}

fn axis_origin(vertex: f32, offset: i32, gradient: f32) -> f32 {
    if offset == 0 { return vertex; }
    let magnitude = u32(abs(offset));
    let leading = 31 - i32(countLeadingZeros(magnitude));
    let scale = max(axis_exponent(vertex), axis_exponent(gradient) + leading);
    let power = scale - 127 - 28;
    let unit_inverse = bitcast<f32>(u32(127 - power) << 23u);
    let fixed_vertex = i32(vertex * unit_inverse);

    // Discard low columns of each offset row before adding the rows
    let slope = axis_mantissa(gradient);
    let columns = u32(max(0, leading - 4));
    let mask = (1u << columns) - 1u;
    var discarded = 0u;
    for (var bit = 0u; bit < columns; bit++) {
        if (magnitude & (1u << bit)) != 0u {
            discarded += (slope & (mask >> bit)) << bit;
        }
    }
    let product = axis_add(axis_product(magnitude, slope), axis_negate(vec2u(discarded, 0u)));
    let shift = scale - axis_exponent(gradient) - 5;
    var aligned = product.x << u32(max(0, -shift));
    if shift > 0 { aligned = (product.x >> u32(shift)) | (product.y << (32u - u32(shift))); }
    let sum = fixed_vertex + select(i32(aligned), -i32(aligned), offset < 0);
    let value = axis_float(u32(abs(sum)), power);
    return select(value, -value, sum < 0);
}

fn project_stamp(center: vec2f, size: vec2f, dims: vec2u, scale: vec2f) -> Projection {
    let radius = size * 0.5;
    let pixels = vec2f(dims);
    let projected_low = (center - radius) * pixels - 0.5;
    let projected_high = (center + 3.0 * radius) * pixels - 0.5;
    let near = floor(projected_low) + 1.0;
    let far = floor(projected_high) + 2.0;
    let first = vec2u(max(near, vec2f(0.0)));
    let origin = vec2i(first & vec2u(0xfffffffcu));
    let near_offset = origin - vec2i(near);
    let far_offset = origin - vec2i(far);
    let prefer_far = countLeadingZeros(vec2u(abs(far_offset))) >= countLeadingZeros(vec2u(abs(near_offset)));
    let use_far = vec2<bool>(prefer_far.x && !prefer_far.y, prefer_far.y);
    let offset = select(near_offset, far_offset, use_far);

    let padded = (far - near) * 0.5;
    let reciprocal = area_reciprocal(padded.x * padded.y);
    let low = (((near + 0.5 - projected_low) - 1.0) / pixels - radius) * scale;
    let high = ((far - 0.5 - projected_high) / pixels + 3.0 * radius) * scale;
    let vertex = select(low, high, use_far);
    var projection: Projection;
    projection.first = first;
    for (var i = 0u; i < 2u; i++) {
        let product = axis_product(u32(far[1u - i] - near[1u - i]), axis_mantissa(reciprocal));
        // The integer triangle extent is twice the padded extent
        let basis = axis_wide_float(product, axis_exponent(reciprocal) - 127 - 24);
        let gradient = axis_gradient(basis, axis_span(high[i], low[i]));
        projection.gradient[i] = gradient;
        projection.origin_value[i] = axis_origin(vertex[i], offset[i], gradient);
    }
    return projection;
}

// Evaluate only pixels at or beyond first, so the half-step count is positive
fn axis_sample(base: f32, gradient: f32, distance: u32) -> f32 {
    // Keep 26 extra columns for cancellation near a clipped edge
    let product = axis_product(2u * distance + 1u, axis_mantissa(gradient));
    let delta = vec2u(product.x << 25u, (product.y << 25u) | (product.x >> 7u));
    let mantissa = select(axis_mantissa(base), 0u, base == 0.0);
    let shift = u32(max(0, 26 + axis_exponent(base) - axis_exponent(gradient)));
    var fixed_base = vec2u(0u, mantissa << (shift & 31u));
    if shift < 32u {
        fixed_base = vec2u(mantissa << shift, (mantissa >> 1u) >> (31u - shift));
    }
    if base < 0.0 { fixed_base = axis_negate(fixed_base); }
    var value = axis_add(fixed_base, delta);
    // Axis::sample biases negative values by one sixty-fourth of a gradient ulp
    if i32(value.y) < 0 { value = axis_add(value, vec2u(1u << 20u, 0u)); }
    let negative = i32(value.y) < 0;
    if negative { value = axis_negate(value); }
    let power = axis_exponent(gradient) - 127 - 23 - 26;
    let result = axis_wide_float(value, power);
    return select(result, -result, negative);
}

fn stamp_uv(proj: Projection, pixel: vec2u) -> vec2f {
    let distance = pixel - (proj.first & vec2u(0xfffffffcu));
    return vec2f(
        axis_sample(proj.origin_value.x, proj.gradient.x, distance.x),
        axis_sample(proj.origin_value.y, proj.gradient.y, distance.y),
    );
}
