// Each depth-five subtree occupies 1 + 4 + ... + 1024 records.
// Preserve its internal traversal order while moving the whole child stream.
fn shallow_rank(index: u32) -> u32 {
    if settings.shallow_order.x == 0u { return index; }
    var start = index - 1u;
    if settings.shallow_order.y != 0u {
        // Skip the root and the extra parent before each quartet of grandchildren.
        start = index - 2u - (index - 2u) / (4u * 1365u + 1u);
    }
    let stream = start / 1365u;
    let packed = settings.shallow_order[stream / 4u];
    let rank = (packed >> (8u * (stream % 4u))) & 255u;
    return rank * 1365u + start % 1365u;
}
