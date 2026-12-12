use std::sync::Arc;

use craft_texture::{Image, Kind, Limits};
use materialcraft_nodes::atomic::MaterialPlane;

use super::material_device::BufferPlane;

/// Full precision accumulation between stamp batches and floating point FX-Map outputs.
pub(super) struct FxMapFloatPlane {
    pub stored: Arc<dyn MaterialPlane>,
    pub size: [u32; 2],
    pub kind: Kind,
}

impl MaterialPlane for FxMapFloatPlane {
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn bytes(&self) -> u64 {
        self.stored.bytes()
    }

    fn download(&self) -> Option<Image> {
        let plane = self.stored.as_any().downcast_ref::<BufferPlane>()?;
        plane.read(plane.device.create_command_encoder(&Default::default()), &plane.buffer, |mapped| {
            Image::from_data(self.size[0], self.size[1], self.kind, bytemuck::try_cast_slice::<_, f32>(mapped).ok()?.to_vec(), &Limits::default()).ok()
        })
    }
}
