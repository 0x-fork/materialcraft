use super::map_texture::{COLOR_TEXEL_BYTES, SCALAR_TEXEL_BYTES};

/// What a channel without a current texture adds on the device before the frame is submitted
#[derive(Clone, Copy)]
pub(super) struct MissingMap {
    pub size: [u32; 2],
    pub scalar: bool,
    /// False when the channel refills its previous texture of the same size
    pub allocate: bool,
    pub host: bool,
}

impl MissingMap {
    pub(super) fn texel_bytes(self) -> u64 {
        if self.scalar { SCALAR_TEXEL_BYTES } else { COLOR_TEXEL_BYTES }
    }

    // Host uploads and the scalar unpack both stage the whole map with 256-byte-aligned rows
    pub(super) fn staged(self) -> bool {
        self.host || self.scalar
    }
}
