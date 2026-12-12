// Prefix the existing stamp buffer so validation still fits four storage bindings.
struct CheckedStamps {
    overflow: atomic<u32>,
    items: array<u32>,
}
@group(0) @binding(1) var<storage, read_write> metadata: CheckedStamps;

fn check_accumulator(value: vec4f, channels: u32) {
    for (var channel = 0u; channel < channels; channel++) {
        if (bitcast<u32>(value[channel]) & 0x7fffffffu) >= 0x7f800000u {
            atomicStore(&metadata.overflow, 1u);
        }
    }
}
