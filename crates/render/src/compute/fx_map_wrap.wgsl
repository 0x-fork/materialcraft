struct WrappedSpan {
    outer: vec2f,
    count: vec2u,
}

// A copy touching either boundary contributes no pixels. Compare distances
// to whole periods before rounding the translated center to stored precision.
fn wrapped_span(center: vec2f, radius: vec2f, enabled: vec2<bool>) -> WrappedSpan {
    var result = WrappedSpan(center, vec2u(1u));
    for (var axis = 0u; axis < 2u; axis++) {
        if !enabled[axis] { continue; }
        let anchor = floor(center[axis]);
        let fraction = center[axis] - anchor;
        let whole = floor(radius[axis]);
        let tail = radius[axis] - whole;
        let positive = whole + f32(fraction < tail);
        let negative = whole + f32(anchor + 1.0 - center[axis] < tail);
        result.outer[axis] = center[axis] + (positive - anchor);
        result.count[axis] = 1u + u32(positive + negative);
    }
    return result;
}

// Match the repeated subtraction used by Region::repeats.
fn wrapped_center(outer: vec2f, offset: vec2u) -> vec2f {
    var point = outer;
    for (var i = 0u; i < max(offset.x, offset.y); i++) {
        point -= vec2f(vec2u(i) < offset);
    }
    return point;
}
