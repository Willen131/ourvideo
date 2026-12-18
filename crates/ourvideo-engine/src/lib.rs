//! OurVideo compositing and native preview.
pub use ourvideo_core::*;
use parking_lot::Mutex;
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::Arc,
};
mod animation;
mod audio;
mod effects;
mod index;
mod lottie;
mod lru;
mod media_path;
mod output;
mod preview;
mod raster;
mod scene_hash;
mod scene_render;
pub use animation::*;
mod cpu;
mod gpu;
mod ofx;
pub use gpu::ViewportSurface;
use gpu::{Backend, Gpu, Surface};
use preview::FrameKey;

/// CPU submission latency. GPU execution continues asynchronously.
#[derive(Clone, Copy, Debug)]
pub struct ViewportFrameStats {
    pub width: u32,
    pub height: u32,
    pub cached: bool,
    pub elapsed_ms: f32,
    pub resolution_div: u32,
}
pub use ofx::*;

fn err(e: impl Into<String>) -> OurVideoError {
    OurVideoError::Render(e.into())
}
fn bytes(w: u32, h: u32) -> Result<usize> {
    if w == 0 || h == 0 || w.max(h) > 32768 || u64::from(w) * u64::from(h) > 67_108_864 {
        return Err(err("invalid or oversized image"));
    }
    Ok(w as usize * h as usize * 4)
}
fn cache_dir() -> PathBuf {
    std::env::var_os("OURVIDEO_CACHE_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| Path::new(env!("CARGO_MANIFEST_DIR")).join("../../_cache"))
}

#[derive(Debug, Clone)]
pub struct EngineConfig {
    pub use_gpu: bool,
    pub gpu_cache_bytes: usize,
    pub ram_cache_bytes: usize,
    pub ofx_bridge_path: Option<PathBuf>,
}
impl Default for EngineConfig {
    fn default() -> Self {
        Self {
            use_gpu: true,
            gpu_cache_bytes: 512 << 20,
            ram_cache_bytes: 256 << 20,
            ofx_bridge_path: None,
        }
    }
}
pub struct RenderEngine {
    indices: Mutex<Option<(u64, Arc<index::Indices>)>>,
    audio: Mutex<audio::AudioCache>,
    preview: preview::Preview<FrameKey>,
    raster: preview::Preview,
    gpu: Mutex<Option<Gpu>>,
    ofx: Mutex<Option<OfxHostBridge>>,
    config: EngineConfig,
}
impl RenderEngine {
    /// Use the host renderer's device and its matching queue.
    pub fn new_with_wgpu(
        config: EngineConfig,
        device: wgpu::Device,
        queue: wgpu::Queue,
        adapter_name: String,
    ) -> Result<Self> {
        let gpu = pollster::block_on(Gpu::with_device(
            config.gpu_cache_bytes,
            false,
            device,
            queue,
            adapter_name,
        ))?;
        Self::with_gpu(config, gpu)
    }
    fn with_gpu(config: EngineConfig, gpu: Gpu) -> Result<Self> {
        let mut engine = Self::new(EngineConfig {
            use_gpu: false,
            ..config
        })?;
        *engine.gpu.get_mut() = Some(gpu);
        engine.config.use_gpu = true;
        Ok(engine)
    }
    /// Require GPU timestamp queries. Normal renders do not allocate queries.
    pub fn new_profiled(config: EngineConfig) -> Result<Self> {
        let gpu = pollster::block_on(Gpu::create(config.gpu_cache_bytes, true))?;
        Self::with_gpu(config, gpu)
    }
    /// Last uncached frame's GPU commands, including uploads and all passes
    /// across OFX boundaries, excluding CPU work and output readbacks.
    pub fn gpu_frame_ns(&self) -> u64 {
        self.gpu.lock().as_ref().map_or(0, |g| g.frame_ns)
    }
    pub fn new(config: EngineConfig) -> Result<Self> {
        let gpu = if config.use_gpu {
            match pollster::block_on(Gpu::new(config.gpu_cache_bytes)) {
                Ok(g) => Some(g),
                Err(e) => {
                    tracing::warn!("Using CPU compositor: {e}");
                    None
                }
            }
        } else {
            None
        };
        Ok(Self {
            indices: Mutex::default(),
            audio: Mutex::default(),
            preview: preview::Preview::new(config.ram_cache_bytes / 4),
            raster: preview::Preview::new(config.ram_cache_bytes / 4 * 3),
            gpu: Mutex::new(gpu),
            ofx: Mutex::new(None),
            config,
        })
    }
    pub fn gpu_name(&self) -> Option<String> {
        self.gpu.lock().as_ref().map(|g| g.name.clone())
    }
    /// Bytes retained by preview and raster caches, and by the GPU texture pool.
    /// Excludes transient staging buffers and decoded audio.
    pub fn cache_usage_bytes(&self) -> (usize, usize) {
        let gpu = self.gpu.lock().as_ref().map_or(0, |g| g.used);
        (self.preview.bytes() + self.raster.bytes(), gpu)
    }
    pub fn load_ofx_plugin(&mut self, path: &Path) -> Result<OfxPluginInfo> {
        let b = self.ofx.get_mut();
        if b.is_none() {
            let dll = self
                .config
                .ofx_bridge_path
                .clone()
                .or_else(|| {
                    let exe = std::env::current_exe().ok()?;
                    let dll = exe.parent()?.join("ofx/ourvideo_ofx_bridge.dll");
                    dll.is_file().then_some(dll)
                })
                .unwrap_or_else(|| cache_dir().join("ofx/ourvideo_ofx_bridge.dll"));
            *b = Some(OfxHostBridge::new(&dll)?);
        }
        // A failed replacement can already have unloaded the old instance.
        let plugin = b.as_mut().unwrap().load_plugin(path);
        self.preview = preview::Preview::new(self.config.ram_cache_bytes / 4);
        if let Some(g) = self.gpu.get_mut() {
            g.clear_viewports();
        }
        plugin
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn gpu_pipeline() {
        let mut g = pollster::block_on(Gpu::new(1 << 20)).unwrap();
        eprintln!("GPU {}", g.name);
        let mut b = Backend(Some(&mut g));
        let f = b
            .pass((17, 19), None, None, &[18., 1., 0., 0., 0.5])
            .unwrap();
        assert_eq!(b.read(&f).unwrap().rgba8[..4], [128, 0, 0, 128]);
    }
}
