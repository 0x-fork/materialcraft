use super::ChannelRange;

pub struct LevelsCurve {
    pub(super) ranges: [ChannelRange; 4],
    pub(super) channels: usize,
    pub(super) clamp: bool,
}

impl LevelsCurve {
    pub fn table_bytes(&self) -> u64 {
        (u64::from(u16::MAX) + 1) * self.channels as u64 * size_of::<f32>() as u64
    }

    pub fn table(&self) -> Vec<f32> {
        (0..=u16::MAX)
            .flat_map(|level| self.ranges[..self.channels].iter().map(move |range| range.map(f32::from(level) / f32::from(u16::MAX), self.clamp)))
            .collect()
    }
}
