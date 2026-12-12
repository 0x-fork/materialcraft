// Ordered blocks hold up to 96 Ki physical copies including wraps
// Two summary levels skip empty ranges without changing F32 addition order
var<workgroup> visits: array<atomic<u32>, 3072>;
var<workgroup> ranges: array<atomic<u32>, 96>;
var<workgroup> pages: array<atomic<u32>, 3>;

fn paint(index: u32, pixel: vec2u, prior: f32) -> f32 {
    let first = select(index * 4u, index, settings.runs != 0u);
    let n = stamps[first].copies;
    for (var i = 0u; i < n; i++) {
        let stamp = stamps[first + i];
        if any(pixel < stamp.lower) || any(pixel >= stamp.upper) { continue; }
        let local = stamp_uv(stamp.projection, pixel);
        if (stamp.projection.first.x & ROTATED_PLANE) != 0u && any(abs(local) > vec2f(1.0)) { continue; }
        let uv = clamp(local, vec2f(-1.0), vec2f(1.0));
        let squared = fma(uv.y, uv.y, uv.x * uv.x);
        if circular_shape(settings.pattern) && squared > 1.0 { continue; }
        let coverage = shape_coverage(settings.pattern, uv.x, uv.y, squared, settings.variation, settings.extra, uv.x > 0.0);
        let value = flush(coverage * stamp.tint);
        if settings.mode != 0u { return max(prior, value); }
        if value != 0.0 { return prior + value; }
    }
    return prior;
}

@compute @workgroup_size(8, 8)
fn composite(@builtin(global_invocation_id) id: vec3u, @builtin(workgroup_id) group: vec3u, @builtin(local_invocation_index) lane: u32) {
    if lane < 8u && atomicLoad(&state.failed) == 0u {
        let tile = group.y * (settings.dimensions.x / 8u) + group.x;
        var link = atomicLoad(&state.heads[8u * tile + lane]);
        while link != 0u {
            let item = links[link - 1u];
            let index = item.x;
            atomicOr(&visits[index >> 5u], 1u << (index & 31u));
            atomicOr(&ranges[index >> 10u], 1u << ((index >> 5u) & 31u));
            atomicOr(&pages[index >> 15u], 1u << ((index >> 10u) & 31u));
            link = item.y;
        }
    }
    workgroupBarrier();
    if atomicLoad(&state.failed) != 0u { return; }
    let pixel = id.y * settings.dimensions.x + id.x;
    let block = atomicLoad(&state.block);
    var result = select(pixels[pixel], settings.background, block == 1u);
    for (var page = 0u; page < 3u; page++) {
        var occupied = atomicLoad(&pages[page]);
        while occupied != 0u {
            let range = page * 32u + firstTrailingBit(occupied);
            occupied &= occupied - 1u;
            var words = atomicLoad(&ranges[range]);
            while words != 0u {
                let word = range * 32u + firstTrailingBit(words);
                words &= words - 1u;
                var bits = atomicLoad(&visits[word]);
                while bits != 0u {
                    let index = word * 32u + firstTrailingBit(bits);
                    bits &= bits - 1u;
                    result = paint(index, id.xy, result);
                }
            }
        }
    }
    if (bitcast<u32>(result) & 0x7f800000u) == 0x7f800000u { atomicStore(&state.failed, 1u); }
    pixels[pixel] = result;
}

@compute @workgroup_size(8, 8)
fn finish(@builtin(global_invocation_id) id: vec3u) {
    let index = id.y * settings.dimensions.x + id.x;
    pixels[index] = fx_store(pixels[index], settings.maximum);
}
