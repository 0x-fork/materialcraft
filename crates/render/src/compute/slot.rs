use super::filter_device_state::FilterDeviceState;
use std::sync::{Mutex, PoisonError};

#[derive(Default)]
pub(super) struct Slot {
    pub state: Mutex<FilterDeviceState>,
    storage_limit: Mutex<Option<u64>>,
}

impl Slot {
    pub fn set_storage_limit(&self, bytes: u64) {
        let mut limit = self.storage_limit.lock().unwrap_or_else(PoisonError::into_inner);
        *limit = Some(bytes);
        if let Ok(state) = self.state.try_lock() {
            drop(limit);
            self.release(state);
        }
    }

    pub fn with_state<T>(&self, mut state: std::sync::MutexGuard<'_, FilterDeviceState>, run: impl FnOnce(&mut FilterDeviceState) -> T) -> T {
        let result = run(&mut state);
        self.release(state);
        result
    }

    fn release(&self, mut state: std::sync::MutexGuard<'_, FilterDeviceState>) {
        // Release the limit lock before trimming so setters never wait for eviction
        let mut limit = self.storage_limit.lock().unwrap_or_else(PoisonError::into_inner);
        while let (Some(bytes), FilterDeviceState::Ready(device)) = (*limit, &mut *state) {
            drop(limit);
            device.trim_storage(bytes);
            limit = self.storage_limit.lock().unwrap_or_else(PoisonError::into_inner);
            if *limit == Some(bytes) {
                break;
            }
        }

        // A setter either handed us its change above or can now acquire the idle device
        drop(state);
    }
}
