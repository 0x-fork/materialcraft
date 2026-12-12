// A workgroup owns a complete four-level subtree. Lane zero replays the
// ancestor path for the inherited seed and branch offsets. Each ancestor
// writes only in the first workgroup below it
const PARALLEL_QUADRANTS = true;
const PREFIX_DEPTH = TREE_DEPTH - 3u;
const SUBTREES = 1u << (2u * PREFIX_DEPTH);
var<workgroup> subtree: u32;
var<workgroup> parents: array<Visit, 21>;

// Each base-four digit selects a child. Its value counts the preceding
// siblings, whose whole subtrees precede the child in depth-first order
fn digit_sum(path: u32) -> u32 {
    return countOneBits(path) + countOneBits(path & 0xaaaaaaaau);
}

fn record_index(path: u32, depth: u32) -> u32 {
    let span = 1u << (2u * (TREE_DEPTH + 1u - depth));
    return depth + (path * span - digit_sum(path)) / 3u;
}

// Include each shared ancestor exactly once, in the block with its first child
fn block_start(first: u32) -> u32 {
    var offset = first * 85u;
    var ancestors = first;
    for (var i = 0u; i < PREFIX_DEPTH; i++) {
        ancestors = (ancestors + 3u) / 4u;
        offset += ancestors;
    }
    return offset;
}

fn descend(parent: Visit, slot: u32) -> Visit {
    let depth = parent.depth + 1u;
    let factors = constants[1u + (depth & 15u)];
    var seed = parent.seed;
    for (var i = 0u; i <= slot; i++) {
        seed = (seed * factors.x + factors.y) & 0xffffffu;
    }
    let centers = quadrant_centers(parent);
    return Visit(centers[slot], parent.extent * 0.5, depth, 0u, seed, parent.node, 0u);
}

@compute @workgroup_size(64)
fn traverse(@builtin(local_invocation_index) lane: u32, @builtin(workgroup_id) group: vec3u) {
    if lane == 0u {
        if SUBTREES == QUADRANT_GROUPS {
            subtree = group.x;
        } else {
            subtree = atomicAdd(&state.next_subtree, 1u);
        }
    }
    workgroupBarrier();

    let first = subtree - subtree % QUADRANT_GROUPS;
    let start = block_start(first);
    if lane == 0u && subtree == first {
        let end = first + QUADRANT_GROUPS;
        atomicStore(&state.header[0], block_start(end) - start);
        atomicOr(&state.header[1], select(1u, 2u, end < SUBTREES));
    }

    for (var depth = 0u; depth <= TREE_DEPTH; depth++) {
        let level = max(depth, PREFIX_DEPTH) - PREFIX_DEPTH;
        let width = 1u << (2u * level);
        if lane < width {
            let shift = 2u * (max(depth, PREFIX_DEPTH) - depth);
            let path = (subtree >> shift) * width + lane;
            if depth == 0u {
                visit = Visit(vec2f(0.5), 1.0, 0u, 0u, constants[0].x, ROOT, 0u);
            } else if depth <= PREFIX_DEPTH {
                visit = descend(visit, path & 3u);
            } else {
                let prior = (width / 4u - 1u) / 3u;
                visit = descend(parents[prior + lane / 4u], path & 3u);
            }

            let node = visit.node;
            let write = ((subtree >> shift) << shift) == subtree;
            count = 0u;
            if write {
                count = record_index(path, depth) - start + 1u;
                state.records[count - 1u] = DrawRecord();
                state.records[count - 1u].words[9] = depth;
            }
            step(false);
            if write {
                let pending = depth * 3u - digit_sum(path);
                state.records[count - 1u].words[14] |= pending << 2u;
                state.records[count - 1u].words[15] |= node << 1u;
            }
            if depth >= PREFIX_DEPTH && depth < TREE_DEPTH {
                parents[(width - 1u) / 3u + lane] = visit;
            }
        }
        workgroupBarrier();
    }
    if invalid { atomicOr(&state.header[1], 4u); }
    if runtime_selector { atomicOr(&state.header[2], 1u); }
}
