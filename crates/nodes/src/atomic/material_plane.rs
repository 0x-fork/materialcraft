use craft_texture::{Image, Kind};
use materialcraft_core::OutputFormat;
use std::{
    any::Any,
    fmt,
    sync::{
        Arc, Mutex, OnceLock,
        atomic::{AtomicBool, Ordering},
    },
};

/// A compute result with a backend buffer and a host view created on demand.
pub trait MaterialPlane: Any + Send + Sync {
    fn as_any(&self) -> &dyn Any;
    fn download(&self) -> Option<Image>;
    fn read_value(&self) -> Option<[f32; 4]> {
        None
    }
    /// RGBA8 preview, reducing each axis to at most the requested side.
    fn thumbnail(&self, _side: u32) -> Option<Vec<u8>> {
        None
    }
    /// Keep a device preview for a later thumbnail request at this side.
    /// The returned plane cannot supply full-resolution image data.
    fn compact_thumbnail(&self, _side: u32) -> Option<Arc<dyn MaterialPlane>> {
        None
    }
    fn histogram(&self) -> Option<Vec<[u32; 256]>> {
        None
    }
    /// Read only the addressed texels and report the size of the device transfer.
    fn read_texels(&self, _texels: &[[u32; 2]], _pixels: &mut [[f32; 4]], _cancel: Option<&AtomicBool>) -> Option<u64> {
        None
    }
    fn bytes(&self) -> u64;
}

/// Image produced by a node before the evaluator attaches output metadata.
pub enum ComputedImage {
    Host(Image),
    Device(Arc<dyn MaterialPlane>),
}

impl ComputedImage {
    pub fn into_host(self) -> Option<Image> {
        match self {
            Self::Host(image) => Some(image),
            Self::Device(plane) => plane.download(),
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
type Wake = Box<dyn FnOnce() + Send>;

/// The first waiting view starts the worker. Other views share its result.
#[cfg(not(target_arch = "wasm32"))]
#[derive(Default)]
struct Waiters(Mutex<Vec<Wake>>);

#[cfg(not(target_arch = "wasm32"))]
impl Waiters {
    fn request(&self, ready: impl FnOnce() -> bool, wake: Wake) -> bool {
        let mut waiting = self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if ready() {
            return false;
        }
        waiting.push(wake);
        waiting.len() == 1
    }

    fn finish(&self) {
        let waiting = std::mem::take(&mut *self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner));
        for wake in waiting {
            wake();
        }
    }
}

type HostFallback = Box<dyn FnOnce() -> Option<Image> + Send>;

/// Material intermediate backed by the compute device until a CPU consumer requests pixels.
pub struct MaterialImage {
    pub size: [u32; 2],
    pub kind: Kind,
    pub format: OutputFormat,
    pub plane: Arc<dyn MaterialPlane>,
    host: OnceLock<Option<Image>>,
    unstored: bool,
    download_unreported: AtomicBool,
    #[cfg(not(target_arch = "wasm32"))]
    host_requested: Waiters,
    histogram: OnceLock<Option<Vec<[u32; 256]>>>,
    #[cfg(not(target_arch = "wasm32"))]
    histogram_requested: Waiters,
    fallback: Mutex<Option<HostFallback>>,
}

impl MaterialImage {
    /// Keeping a retry closure also pins the input planes of every upstream filter.
    pub fn from_compute(
        executor: Option<&dyn super::BlurExecutor>,
        size: [u32; 2],
        kind: Kind,
        format: OutputFormat,
        plane: Arc<dyn MaterialPlane>,
        fallback: impl FnOnce() -> Option<Image> + Send + 'static,
    ) -> Self {
        if executor.is_some_and(|executor| !executor.retain_host_fallback()) {
            Self::device_only(size, kind, format, plane)
        } else {
            Self::new(size, kind, format, plane, fallback)
        }
    }

    pub fn new(
        size: [u32; 2],
        kind: Kind,
        format: OutputFormat,
        plane: Arc<dyn MaterialPlane>,
        fallback: impl FnOnce() -> Option<Image> + Send + 'static,
    ) -> Self {
        Self { fallback: Mutex::new(Some(Box::new(fallback))), ..Self::device_only(size, kind, format, plane) }
    }

    fn device_only(size: [u32; 2], kind: Kind, format: OutputFormat, plane: Arc<dyn MaterialPlane>) -> Self {
        Self {
            size,
            kind,
            format,
            plane,
            host: OnceLock::new(),
            unstored: false,
            download_unreported: AtomicBool::new(false),
            #[cfg(not(target_arch = "wasm32"))]
            host_requested: Waiters::default(),
            histogram: OnceLock::new(),
            #[cfg(not(target_arch = "wasm32"))]
            histogram_requested: Waiters::default(),
            fallback: Mutex::new(None),
        }
    }

    /// A blank reroute or output has no upstream storage precision. Preserve the
    /// sampling tag of its zero-filled CPU image if a host consumer requests it.
    pub fn unstored_bridge(mut self) -> Self {
        self.unstored = true;
        self
    }

    pub fn host(&self) -> Option<&Image> {
        self.host
            .get_or_init(|| {
                let fallback = self.fallback.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take();
                if let Some(image) = self.plane.download() {
                    self.download_unreported.store(true, Ordering::Release);
                    Some(if self.unstored { image.with_integer_sampling(false) } else { image })
                } else {
                    fallback.and_then(|retry| retry())
                }
            })
            .as_ref()
    }

    /// Match the function sampler without creating a host copy of the full plane.
    pub fn sample_uniform(&self, uv: [f32; 2], format: OutputFormat, bilinear: bool, repeat: bool, cancel: Option<&AtomicBool>) -> Option<([f32; 4], u64)> {
        use crate::texture_sampler::{UniformSample, sample_uniform};
        if let Some(host) = self.ready_host() {
            return Some((sample_uniform(host, uv, format, bilinear, repeat), 0));
        }
        let Some(sample) = UniformSample::new(self.size, uv, bilinear, repeat) else {
            return Some(([0.0, 0.0, 0.0, 1.0], 0));
        };
        let mut pixels = [[0.0; 4]; 4];
        let count = sample.texels().len();
        let bytes = self.plane.read_texels(sample.texels(), &mut pixels[..count], cancel)?;
        Some((sample.filter(pixels, format), bytes))
    }

    pub fn take_download_bytes(&self) -> u64 {
        if self.download_unreported.swap(false, Ordering::AcqRel) { self.plane.bytes() } else { 0 }
    }

    /// Queue a wake while pixels are pending. True if this request started the download.
    pub fn request_host(self: &Arc<Self>, wake: impl FnOnce() + Send + 'static) -> bool {
        #[cfg(target_arch = "wasm32")]
        drop(wake);
        #[cfg(not(target_arch = "wasm32"))]
        if self.host_requested.request(|| self.host.get().is_some(), Box::new(wake)) {
            let image = Arc::clone(self);
            if std::thread::Builder::new()
                .name("material-host-view".into())
                .spawn(move || {
                    image.host();
                    image.host_requested.finish();
                })
                .is_err()
            {
                self.host_requested.finish();
                return false;
            }
            return true;
        }
        false
    }

    pub fn request_histogram(self: &Arc<Self>, wake: impl FnOnce() + Send + 'static) {
        #[cfg(target_arch = "wasm32")]
        drop(wake);
        #[cfg(not(target_arch = "wasm32"))]
        if self.histogram_requested.request(|| self.histogram.get().is_some(), Box::new(wake)) {
            let image = Arc::clone(self);
            if std::thread::Builder::new()
                .name("material-histogram".into())
                .spawn(move || {
                    image.histogram.get_or_init(|| image.plane.histogram());
                    image.histogram_requested.finish();
                })
                .is_err()
            {
                self.histogram_requested.finish();
            }
        }
    }

    pub fn ready_histogram(&self) -> Option<&[[u32; 256]]> {
        self.histogram.get()?.as_deref()
    }

    pub fn histogram_unavailable(&self) -> bool {
        matches!(self.histogram.get(), Some(None))
    }

    pub fn host_pending(&self) -> bool {
        self.host.get().is_none()
    }

    pub fn ready_host(&self) -> Option<&Image> {
        self.host.get().and_then(Option::as_ref)
    }
}

impl fmt::Debug for MaterialImage {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("MaterialImage").field("size", &self.size).field("kind", &self.kind).finish_non_exhaustive()
    }
}

#[derive(Clone, Copy)]
pub enum MaterialInput<'a> {
    Host(&'a Image),
    Device(&'a MaterialImage),
}

impl MaterialInput<'_> {
    pub fn size(self) -> [u32; 2] {
        match self {
            Self::Host(image) => [image.width(), image.height()],
            Self::Device(image) => image.size,
        }
    }

    pub fn kind(self) -> Kind {
        match self {
            Self::Host(image) => image.kind(),
            Self::Device(image) => image.kind,
        }
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;
    use std::sync::{Barrier, mpsc};

    struct Delayed(Barrier);
    impl MaterialPlane for Delayed {
        fn as_any(&self) -> &dyn Any {
            self
        }
        fn download(&self) -> Option<Image> {
            self.0.wait();
            Some(Image::filled(1, 1, Kind::Gray, [0.5; 4]))
        }
        fn bytes(&self) -> u64 {
            4
        }
    }

    #[test]
    fn one_download_wakes_all_waiting_views() {
        let plane = Arc::new(Delayed(Barrier::new(2)));
        let image = Arc::new(MaterialImage::device_only([1; 2], Kind::Gray, OutputFormat::F32, plane.clone()));
        let (send, receive) = mpsc::channel();
        for view in 0..2 {
            let sender = send.clone();
            let pending = image.clone();
            image.request_host(move || sender.send((view, pending.ready_host().is_some())).unwrap());
        }
        drop(send);
        plane.0.wait();
        let mut answers: Vec<_> = receive.into_iter().collect();
        answers.sort();
        assert_eq!(answers, [(0, true), (1, true)]);
    }
}
