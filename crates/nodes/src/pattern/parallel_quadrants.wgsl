// A workgroup owns a four-level subtree. Lane zero replays the
// ancestor path for the inherited seed and branch offsets. Each ancestor
// writes only in the first workgroup below it
const PARALLEL_QUADRANTS = true;
const LEAVES = countOneBits(LEAF_MASK);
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
    // Subtract the missing leaves under every preceding parent.
    let omitted = (path * (span / 16u)) * (4u - LEAVES);
    return depth + (path * span - digit_sum(path)) / 3u - omitted;
}

// Include each shared ancestor exactly once, in the block with its first child
fn block_start(first: u32) -> u32 {
    var offset = first * (21u + 16u * LEAVES);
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
    return Visit(centers[slot], parent.extent * 0.5, depth, 0u, seed, select(parent.node, ROOT_CHILDREN[slot], depth == 1u), 0u);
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
        let partial_leaf = LEAVES < 4u && depth == TREE_DEPTH;
        if lane < select(width, 16u * LEAVES, partial_leaf) {
            let shift = 2u * (max(depth, PREFIX_DEPTH) - depth);
            let path = (subtree >> shift) * width + lane;
            var ordinal = record_index(path, depth);
            var pending = depth * 3u - digit_sum(path);
            if depth == 0u {
                visit = Visit(vec2f(0.5), 1.0, 0u, 0u, constants[0].x, ROOT, 0u);
            } else if depth <= PREFIX_DEPTH {
                visit = descend(visit, path & 3u);
            } else if partial_leaf {
                let parent = subtree * 16u + lane / LEAVES;
                let child = lane % LEAVES;
                // Skip disconnected slots for record order, but preserve their seed steps.
                var slots = LEAF_MASK;
                for (var i = 0u; i < child; i++) { slots &= slots - 1u; }
                visit = descend(parents[5u + lane / LEAVES], firstTrailingBit(slots));
                ordinal = record_index(parent, depth - 1u) + 1u + child;
                pending = (depth - 1u) * 3u - digit_sum(parent) + LEAVES - 1u - child;
            } else {
                let prior = (width / 4u - 1u) / 3u;
                visit = descend(parents[prior + lane / 4u], path & 3u);
            }

            let node = visit.node;
            let write = ((subtree >> shift) << shift) == subtree;
            count = 0u;
            if write {
                count = ordinal - start + 1u;
                state.records[count - 1u] = DrawRecord();
                state.records[count - 1u].words[9] = depth;
            }
            step(false);
            if write {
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
