use crate::lru::Lru;
use crate::*;
use std::{
    collections::{HashMap, VecDeque},
    sync::Weak,
};

type Size = (u32, u32);

/// Stable, caller-owned display texture, independent of pool eviction.
pub struct ViewportSurface {
    texture: Arc<wgpu::Texture>,
    view: wgpu::TextureView,
    width: u32,
    height: u32,
    device: wgpu::Device,
}
impl ViewportSurface {
    pub fn texture(&self) -> &wgpu::Texture {
        &self.texture
    }
    pub fn view(&self) -> &wgpu::TextureView {
        &self.view
    }
    pub fn size(&self) -> (u32, u32) {
        (self.width, self.height)
    }
    fn new(device: &wgpu::Device, (width, height): Size) -> Self {
        let texture = Arc::new(device.create_texture(&wgpu::TextureDescriptor {
            label: Some("OurVideo viewport"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_DST
                | wgpu::TextureUsages::COPY_SRC
                | wgpu::TextureUsages::RENDER_ATTACHMENT,
            // Preserve the compositor's bytes on copy and decode sRGB when egui samples.
            view_formats: &[wgpu::TextureFormat::Rgba8UnormSrgb],
        }));
        let view = texture.create_view(&wgpu::TextureViewDescriptor {
            format: Some(wgpu::TextureFormat::Rgba8UnormSrgb),
            ..Default::default()
        });
        Self {
            texture,
            view,
            width,
            height,
            device: device.clone(),
        }
    }
}
struct Texture {
    raw: wgpu::Texture,
    view: wgpu::TextureView,
}
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Key {
    Scratch(Size, u64),
    Upload(usize),
    Viewport(FrameKey),
}
#[derive(Default)]
struct Idle {
    entries: Lru<Key, (Arc<Texture>, Weak<FrameBuffer>)>,
    sizes: HashMap<Size, VecDeque<u64>>,
    serial: u64,
    live: HashMap<usize, Weak<Texture>>,
}
impl Idle {
    fn recycle_scratch(&mut self, texture: Arc<Texture>) {
        let size = (texture.raw.width(), texture.raw.height());
        self.serial = self.serial.wrapping_add(1);
        self.sizes.entry(size).or_default().push_back(self.serial);
        self.entries
            .push(Key::Scratch(size, self.serial), (texture, Weak::new()));
    }
    fn scratch(&mut self, size: Size) -> Option<Arc<Texture>> {
        let ids = self.sizes.get_mut(&size)?;
        let id = ids.pop_back()?;
        Some(self.entries.remove(Key::Scratch(size, id)).unwrap().0)
    }
    fn evict(&mut self) -> Option<usize> {
        let (key, (t, _)) = self.entries.pop()?;
        if let Key::Scratch(size, id) = key {
            let ids = self.sizes.get_mut(&size).unwrap();
            let oldest = ids.pop_front();
            debug_assert_eq!(oldest, Some(id));
        }
        let size = (t.raw.width(), t.raw.height());
        if self.sizes.get(&size).is_some_and(VecDeque::is_empty) {
            self.sizes.remove(&size);
        }
        Some(t.raw.width() as usize * t.raw.height() as usize * 4)
    }
}
/// Only idle textures have LRU links. Dropping the last input reference
/// makes a scratch texture reusable by the next command in this encoder.
#[derive(Clone)]
pub(crate) struct Lease {
    texture: Option<Arc<Texture>>,
    idle: Arc<Mutex<Idle>>,
    source: Weak<FrameBuffer>,
}
impl Lease {
    fn texture(&self) -> &Arc<Texture> {
        self.texture.as_ref().unwrap()
    }
}
impl Drop for Lease {
    fn drop(&mut self) {
        let Some(t) = self.texture.take() else { return };
        let mut idle = self.idle.lock();
        // Release non-final pins under the lock, so two concurrent drops
        // cannot both miss the last pin. Reuse the texture's Arc allocation.
        if Arc::strong_count(&t) > 1 {
            return;
        }
        let ptr = self.source.as_ptr() as usize;
        idle.live.remove(&ptr);
        if self.source.strong_count() > 0 {
            idle.entries
                .push(Key::Upload(ptr), (t, std::mem::take(&mut self.source)));
        } else {
            idle.recycle_scratch(t);
        }
    }
}

// Queue writes precede the submitted commands. Each command needs a distinct
// range until submission, including texture uploads that reuse a destination.
#[derive(Default)]
struct Arena {
    pages: Vec<wgpu::Buffer>,
    page: usize,
    offset: u64,
}
impl Arena {
    fn reset(&mut self) {
        self.pages.truncate(self.page + 1);
        self.page = 0;
        self.offset = 0;
    }
    fn reserve(
        &mut self,
        device: &wgpu::Device,
        len: u64,
        usage: wgpu::BufferUsages,
    ) -> Result<(&wgpu::Buffer, u64)> {
        let max = device.limits().max_buffer_size;
        if len > max {
            return Err(err("GPU buffer limit"));
        }
        if self.offset != 0 && self.offset + len > self.pages[self.page].size() {
            self.page += 1;
            self.offset = 0;
        }
        if self.pages.get(self.page).is_none_or(|b| b.size() < len) {
            self.pages.truncate(self.page);
            self.pages
                .push(device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("OurVideo frame data"),
                    size: len.max(65536).next_power_of_two().min(max),
                    usage: usage | wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                }));
        }
        let offset = self.offset;
        self.offset += len.next_multiple_of(256);
        Ok((&self.pages[self.page], offset))
    }
}

#[derive(Clone)]
pub(crate) enum Surface {
    Cpu(Arc<FrameBuffer>),
    Gpu(Lease),
}
impl Surface {
    pub fn size(&self) -> (u32, u32) {
        match self {
            Self::Cpu(f) => (f.width, f.height),
            Self::Gpu(t) => (t.texture().raw.width(), t.texture().raw.height()),
        }
    }
    fn view(&self) -> &wgpu::TextureView {
        match self {
            Self::Gpu(t) => &t.texture().view,
            Self::Cpu(_) => unreachable!("mixed render backends"),
        }
    }
}
struct TimestampPair {
    queries: wgpu::QuerySet,
    resolved: wgpu::Buffer,
}
pub(crate) struct Gpu {
    timer: Option<TimestampPair>,
    pub(super) frame_ns: u64,
    device: wgpu::Device,
    queue: wgpu::Queue,
    pipeline: wgpu::ComputePipeline,
    layout: wgpu::BindGroupLayout,
    idle: Arc<Mutex<Idle>>,
    encoder: Option<wgpu::CommandEncoder>,
    params: Arena,
    uploads: Arena,
    pub(super) used: usize,
    pub(super) invoked_ofx: bool,
    cap: usize,
    staging: Option<wgpu::Buffer>,
    pub name: String,
}
impl Gpu {
    pub async fn new(cap: usize) -> Result<Self> {
        Self::create(cap, false).await
    }
    pub async fn create(cap: usize, profile: bool) -> Result<Self> {
        let instance = wgpu::Instance::new(&wgpu::InstanceDescriptor::default());
        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions {
                power_preference: wgpu::PowerPreference::HighPerformance,
                ..Default::default()
            })
            .await
            .ok_or_else(|| err("no GPU adapter"))?;
        let mut descriptor = wgpu::DeviceDescriptor::default();
        if profile {
            descriptor.required_features =
                wgpu::Features::TIMESTAMP_QUERY | wgpu::Features::TIMESTAMP_QUERY_INSIDE_ENCODERS;
        }
        let (device, queue) = adapter
            .request_device(&descriptor, None)
            .await
            .map_err(|e| err(e.to_string()))?;
        Self::with_device(cap, profile, device, queue, adapter.get_info().name).await
    }
    pub async fn with_device(
        cap: usize,
        profile: bool,
        device: wgpu::Device,
        queue: wgpu::Queue,
        name: String,
    ) -> Result<Self> {
        device.push_error_scope(wgpu::ErrorFilter::Validation);
        let module = device.create_shader_module(wgpu::include_wgsl!("compose.wgsl"));
        let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("OurVideo compositor"),
            layout: None,
            module: &module,
            entry_point: Some("main"),
            compilation_options: Default::default(),
            cache: None,
        });
        if let Some(e) = device.pop_error_scope().await {
            return Err(err(e.to_string()));
        }
        Ok(Self {
            timer: profile.then(|| TimestampPair {
                queries: device.create_query_set(&wgpu::QuerySetDescriptor {
                    label: Some("Compositor timestamps"),
                    ty: wgpu::QueryType::Timestamp,
                    count: 2,
                }),
                resolved: device.create_buffer(&wgpu::BufferDescriptor {
                    label: None,
                    size: 16,
                    usage: wgpu::BufferUsages::QUERY_RESOLVE | wgpu::BufferUsages::COPY_SRC,
                    mapped_at_creation: false,
                }),
            }),
            frame_ns: 0,
            device,
            queue,
            layout: pipeline.get_bind_group_layout(0),
            pipeline,
            idle: Default::default(),
            encoder: None,
            params: Arena::default(),
            uploads: Arena::default(),
            used: 0,
            invoked_ofx: false,
            cap,
            staging: None,
            name,
        })
    }
    pub fn cached_frames(&self, scene: u64, frames: &mut Vec<i64>) {
        frames.extend(self.idle.lock().entries.keys().filter_map(|key| match key {
            Key::Viewport(k) if k.scene == scene => Some(k.frame),
            _ => None,
        }));
    }
    pub fn clear_viewports(&mut self) {
        let mut idle = self.idle.lock();
        let keys: Vec<_> = idle
            .entries
            .keys()
            .filter(|k| matches!(k, Key::Viewport(_)))
            .collect();
        for key in keys {
            let (t, _) = idle.entries.remove(key).unwrap();
            self.used -= t.raw.width() as usize * t.raw.height() as usize * 4;
        }
    }
    fn present(&mut self, src: &wgpu::Texture, target: &mut Option<ViewportSurface>) {
        let size = (src.width(), src.height());
        if target
            .as_ref()
            .is_none_or(|v| v.size() != size || v.device != self.device)
        {
            *target = Some(ViewportSurface::new(&self.device, size));
        }
        let dst = target.as_ref().unwrap().texture();
        let mut encoder = self.encoder.take().unwrap_or_else(|| self.begin_commands());
        encoder.copy_texture_to_texture(src.as_image_copy(), dst.as_image_copy(), src.size());
        self.submit(Some(encoder.finish()));
    }
    pub fn present_cached(&mut self, key: FrameKey, target: &mut Option<ViewportSurface>) -> bool {
        let cached = self.idle.lock().entries.remove(Key::Viewport(key));
        let Some((t, source)) = cached else {
            return false;
        };
        self.present(&t.raw, target);
        self.idle
            .lock()
            .entries
            .push(Key::Viewport(key), (t, source));
        true
    }
    // Transfer the final scratch texture to the same byte-bounded LRU as
    // uploads. It cannot be reused as scratch until its frame key is evicted.
    pub fn present_frame(
        &mut self,
        key: FrameKey,
        frame: Surface,
        target: &mut Option<ViewportSurface>,
    ) {
        let Surface::Gpu(mut lease) = frame else {
            unreachable!("GPU output required")
        };
        let t = lease.texture.take().unwrap();
        self.present(&t.raw, target);
        let mut idle = self.idle.lock();
        idle.live.remove(&(lease.source.as_ptr() as usize));
        idle.entries.push(Key::Viewport(key), (t, Weak::new()));
    }
    fn begin_commands(&self) -> wgpu::CommandEncoder {
        let mut encoder = self.device.create_command_encoder(&Default::default());
        if let Some(t) = &self.timer {
            encoder.write_timestamp(&t.queries, 0);
        }
        encoder
    }
    fn acquire(&mut self, size: Size) -> Result<Lease> {
        let texture = self.texture(size)?;
        Ok(Lease {
            texture: Some(texture),
            idle: self.idle.clone(),
            source: Weak::new(),
        })
    }
    fn texture(&mut self, (w, h): Size) -> Result<Arc<Texture>> {
        let len = bytes(w, h)?;
        if w.max(h) > self.device.limits().max_texture_dimension_2d || len > self.cap {
            return Err(err("GPU texture limit"));
        }
        let mut idle = self.idle.lock();
        if let Some(t) = idle.scratch((w, h)) {
            return Ok(t);
        }
        while self.used > self.cap - len {
            self.used -= idle.evict().ok_or_else(|| err("GPU pool fully pinned"))?;
        }
        let raw = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("OurVideo resident RGBA"),
            size: wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::COPY_DST
                | wgpu::TextureUsages::COPY_SRC
                | wgpu::TextureUsages::STORAGE_BINDING
                | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let view = raw.create_view(&Default::default());
        self.used += len;
        Ok(Arc::new(Texture { raw, view }))
    }
    fn upload(&mut self, f: Arc<FrameBuffer>) -> Result<Surface> {
        let key = Arc::as_ptr(&f) as usize;
        let cached = {
            let mut idle = self.idle.lock();
            if let Some(texture) = idle.live.get(&key).and_then(Weak::upgrade) {
                return Ok(Surface::Gpu(Lease {
                    texture: Some(texture),
                    idle: self.idle.clone(),
                    source: Arc::downgrade(&f),
                }));
            }
            match idle.entries.remove(Key::Upload(key)) {
                Some((t, source))
                    if source.upgrade().is_some_and(|old| Arc::ptr_eq(&old, &f))
                        && (t.raw.width(), t.raw.height()) == (f.width, f.height) =>
                {
                    Some(t)
                }
                Some((t, _)) => {
                    idle.recycle_scratch(t);
                    None
                }
                None => None,
            }
        };
        let texture = if let Some(texture) = cached {
            texture
        } else {
            let t = self.texture((f.width, f.height))?;
            let row = f.width * 4;
            let padded = row.next_multiple_of(256);
            let len = u64::from(padded) * u64::from(f.height);
            if self.encoder.is_none() {
                self.encoder = Some(self.begin_commands());
            }
            let (buffer, offset) =
                self.uploads
                    .reserve(&self.device, len, wgpu::BufferUsages::COPY_SRC)?;
            if row == padded {
                self.queue.write_buffer(buffer, offset, &f.rgba8);
            } else {
                let mut dst = self
                    .queue
                    .write_buffer_with(buffer, offset, wgpu::BufferSize::new(len).unwrap())
                    .ok_or_else(|| err("GPU upload allocation"))?;
                for (src, line) in f
                    .rgba8
                    .chunks_exact(row as usize)
                    .zip(dst.chunks_exact_mut(padded as usize))
                {
                    line[..src.len()].copy_from_slice(src);
                }
            }
            let encoder = self.encoder.as_mut().unwrap();
            encoder.copy_buffer_to_texture(
                wgpu::TexelCopyBufferInfo {
                    buffer,
                    layout: wgpu::TexelCopyBufferLayout {
                        offset,
                        bytes_per_row: Some(padded),
                        rows_per_image: None,
                    },
                },
                t.raw.as_image_copy(),
                t.raw.size(),
            );
            t
        };
        self.idle.lock().live.insert(key, Arc::downgrade(&texture));
        Ok(Surface::Gpu(Lease {
            texture: Some(texture),
            idle: self.idle.clone(),
            source: Arc::downgrade(&f),
        }))
    }
    fn dispatch(
        &mut self,
        size: (u32, u32),
        a: Option<&Surface>,
        b: Option<&Surface>,
        coverage: Option<&Surface>,
        p: &[f32],
    ) -> Result<Surface> {
        let dummy = if a.is_none() {
            Some(Surface::Gpu(self.acquire((1, 1))?))
        } else {
            None
        };
        let src = a.or(dummy.as_ref()).unwrap();
        let out = self.acquire(size)?;
        let views = [src.view(), b.unwrap_or(src).view(), &out.texture().view];
        let data = bytemuck::cast_slice(p);
        if self.encoder.is_none() {
            self.encoder = Some(self.begin_commands());
        }
        let len = data.len() as u64;
        if len > self.device.limits().max_storage_buffer_binding_size as u64 {
            return Err(err("GPU parameter limit"));
        }
        let (args, offset) = self
            .params
            .reserve(&self.device, len, wgpu::BufferUsages::STORAGE)?;
        self.queue.write_buffer(args, offset, data);
        let entry = |i: usize| wgpu::BindGroupEntry {
            binding: i as u32,
            resource: wgpu::BindingResource::TextureView(views[i]),
        };
        let bind = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &self.layout,
            entries: &[
                entry(0),
                entry(1),
                entry(2),
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                        buffer: args,
                        offset,
                        size: wgpu::BufferSize::new(len),
                    }),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: wgpu::BindingResource::TextureView(coverage.unwrap_or(src).view()),
                },
            ],
        });
        let encoder = self.encoder.as_mut().unwrap();
        {
            let mut pass = encoder.begin_compute_pass(&Default::default());
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, &bind, &[]);
            pass.dispatch_workgroups(size.0.div_ceil(8), size.1.div_ceil(8), 1);
        }
        Ok(Surface::Gpu(out))
    }
    fn submit(&mut self, commands: Option<wgpu::CommandBuffer>) {
        self.queue.submit(commands);
        self.params.reset();
        self.uploads.reset();
    }
    fn download(&mut self, t: &wgpu::Texture) -> Result<FrameBuffer> {
        let row = t.width() * 4;
        let padded = row.next_multiple_of(256);
        let pixels = u64::from(padded) * u64::from(t.height());
        let len = pixels + if self.timer.is_some() { 16 } else { 0 };
        if len > self.device.limits().max_buffer_size {
            return Err(err("GPU staging limit"));
        }
        let buf = self
            .staging
            .take()
            .filter(|b| b.size() >= len)
            .unwrap_or_else(|| {
                self.device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("OurVideo readback"),
                    size: len,
                    usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
                    mapped_at_creation: false,
                })
            });
        let mut encoder = self.encoder.take().unwrap_or_else(|| self.begin_commands());
        if let Some(t) = &self.timer {
            encoder.write_timestamp(&t.queries, 1);
            encoder.resolve_query_set(&t.queries, 0..2, &t.resolved, 0);
            encoder.copy_buffer_to_buffer(&t.resolved, 0, &buf, pixels, 16);
        }
        encoder.copy_texture_to_buffer(
            t.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &buf,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(padded),
                    rows_per_image: None,
                },
            },
            t.size(),
        );
        self.submit(Some(encoder.finish()));
        let slice = buf.slice(..len);
        let (tx, rx) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |r| {
            let _ = tx.send(r);
        });
        // Commit output pages while the GPU is busy, ahead of the mapped copy.
        let mut rgba8 = Vec::with_capacity(row as usize * t.height() as usize);
        for page in rgba8.spare_capacity_mut().chunks_mut(4096) {
            page[0].write(0u8);
        }
        self.device.poll(wgpu::Maintain::Wait);
        rx.recv()
            .map_err(|_| err("GPU disconnected"))?
            .map_err(|e| err(e.to_string()))?;
        {
            let mapped = slice.get_mapped_range();
            let (data, timestamps) = mapped.split_at(pixels as usize);
            if self.timer.is_some() {
                let start = u64::from_ne_bytes(timestamps[..8].try_into().unwrap());
                let end = u64::from_ne_bytes(timestamps[8..].try_into().unwrap());
                self.frame_ns += (end.saturating_sub(start) as f64
                    * f64::from(self.queue.get_timestamp_period()))
                    as u64;
            }
            if row == padded {
                rgba8.extend_from_slice(data)
            } else {
                for line in data.chunks_exact(padded as usize) {
                    rgba8.extend_from_slice(&line[..row as usize]);
                }
            }
        }
        buf.unmap();
        self.staging = Some(buf);
        Ok(FrameBuffer {
            width: t.width(),
            height: t.height(),
            rgba8,
            alpha_mode: AlphaMode::Premultiplied,
        })
    }
}
pub(crate) struct Backend<'a>(pub Option<&'a mut Gpu>);
impl Drop for Backend<'_> {
    fn drop(&mut self) {
        if let Some(g) = self.0.as_mut() {
            if g.encoder.take().is_some() {
                // Discard unexecuted texture copies, but flush queue writes so
                // repeated CPU fallback cannot accumulate staging allocations.
                g.submit(None);
                g.idle = Default::default();
                g.used = 0;
            }
        }
    }
}
impl Backend<'_> {
    pub fn read(&mut self, s: &Surface) -> Result<FrameBuffer> {
        match s {
            Surface::Cpu(f) => Ok((**f).clone()),
            Surface::Gpu(t) => self.0.as_mut().unwrap().download(&t.texture().raw),
        }
    }
    pub fn upload(&mut self, f: Arc<FrameBuffer>) -> Result<Surface> {
        if let Some(g) = self.0.as_mut() {
            g.upload(f)
        } else {
            Ok(Surface::Cpu(f))
        }
    }
    pub fn pass(
        &mut self,
        size: (u32, u32),
        a: Option<&Surface>,
        b: Option<&Surface>,
        p: &[f32],
    ) -> Result<Surface> {
        self.pass_with_coverage(size, a, b, None, p)
    }
    pub fn pass_with_coverage(
        &mut self,
        size: (u32, u32),
        a: Option<&Surface>,
        b: Option<&Surface>,
        coverage: Option<&Surface>,
        p: &[f32],
    ) -> Result<Surface> {
        if let Some(g) = self.0.as_mut() {
            return g.dispatch(size, a, b, coverage, p);
        }
        let cpu = |s: Option<&Surface>| match s {
            Some(Surface::Cpu(f)) => Some(f.clone()),
            _ => None,
        };
        Ok(Surface::Cpu(Arc::new(crate::cpu::run(
            size,
            cpu(a),
            cpu(b),
            cpu(coverage),
            p,
        ))))
    }
    pub fn apply(&mut self, s: &Surface, b: Option<&Surface>, p: &[f32]) -> Result<Surface> {
        self.pass(s.size(), Some(s), b, p)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn displacement_rescales_map_and_preserves_transparent_pixels() {
        let mut gpu = pollster::block_on(Gpu::new(1 << 20)).unwrap();
        let mut src = FrameBuffer::new_empty(7, 5);
        for (i, px) in src.rgba8.chunks_exact_mut(4).enumerate() {
            px.copy_from_slice(&[i as u8 * 6, 0, 0, 255]);
        }
        let src = Arc::new(src);
        let render = |b: &mut Backend, map: &FrameBuffer| {
            let input = b.upload(src.clone()).unwrap();
            let map = b.upload(Arc::new(map.clone())).unwrap();
            let result = b.apply(&input, Some(&map), &[24., 2., 2.]).unwrap();
            b.read(&result).unwrap().rgba8
        };
        let mut map = FrameBuffer::new_empty(2, 2);
        let mut device = Backend(Some(&mut gpu));
        assert_eq!(render(&mut Backend(None), &map), src.rgba8);
        assert_eq!(render(&mut device, &map), src.rgba8);

        map.rgba8[4..8].copy_from_slice(&[0, 255, 0, 255]);
        map.rgba8[8..12].copy_from_slice(&[255, 0, 0, 255]);
        map.rgba8[12..].copy_from_slice(&[0, 0, 0, 128]);
        let cpu = render(&mut Backend(None), &map);
        assert_eq!(render(&mut device, &map), cpu);
        // (3, 0) and (0, 2) lie exactly on the right and bottom UV boundaries.
        assert_eq!(cpu[3 * 4], src.rgba8[(7 + 2) * 4]);
        assert_eq!(cpu[14 * 4], src.rgba8[8 * 4]);
        assert_eq!(cpu[34 * 4], 180); // Half-alpha shifts about half a pixel per axis.
    }
    #[test]
    fn pinned_texture_budget_and_lru() {
        let mut gpu = pollster::block_on(Gpu::new(128)).unwrap();
        let a = gpu.acquire((4, 4)).unwrap();
        let b = gpu.acquire((4, 4)).unwrap();
        let first = Arc::downgrade(a.texture());
        let second = Arc::downgrade(b.texture());
        assert!(gpu.acquire((1, 1)).is_err());
        drop(a);
        drop(b);
        let _small = gpu.acquire((2, 2)).unwrap();
        assert!(first.upgrade().is_none() && second.upgrade().is_some());
        assert_eq!(gpu.used, 80);
    }

    #[test]
    fn ordered_uploads_can_reuse_the_same_texture() {
        let mut gpu = pollster::block_on(Gpu::new(4 * 3 * 5 * 3)).unwrap();
        let mut b = Backend(Some(&mut gpu));
        let upload = |b: &mut Backend, color| {
            b.upload(Arc::new(FrameBuffer::from_solid(3, 5, color)))
                .unwrap()
        };
        let red = upload(&mut b, [1., 0., 0., 1.]);
        let back = b.apply(&red, None, &[0.]).unwrap();
        drop(red);
        let blue = upload(&mut b, [0., 0., 1., 0.5]);
        let result = b.apply(&blue, Some(&back), &[0.]).unwrap();
        assert!(
            b.read(&result)
                .unwrap()
                .rgba8
                .chunks_exact(4)
                .all(|p| p == [127, 0, 128, 255])
        );
    }

    #[test]
    fn stale_upload_is_rewritten_and_scratch_bytes_stay_accounted() {
        let mut gpu = pollster::block_on(Gpu::new(64)).unwrap();
        let old = Arc::new(FrameBuffer::from_solid(4, 4, [1., 0., 0., 1.]));
        let old_key = Key::Upload(Arc::as_ptr(&old) as usize);
        drop(gpu.upload(old.clone()).unwrap());
        drop(old);

        // A Weak keeps the allocation reserved, so inject the stale key deterministically.
        let fresh = Arc::new(FrameBuffer::from_solid(4, 4, [0., 1., 0., 1.]));
        let key = Key::Upload(Arc::as_ptr(&fresh) as usize);
        {
            let mut idle = gpu.idle.lock();
            let entry = idle.entries.remove(old_key).unwrap();
            assert!(entry.1.upgrade().is_none());
            idle.entries.push(key, entry);
        }
        let uploaded = gpu.upload(fresh.clone()).unwrap();
        assert_eq!(
            Backend(Some(&mut gpu)).read(&uploaded).unwrap().rgba8,
            fresh.rgba8
        );
        assert_eq!(gpu.used, 64);
        drop(uploaded);

        // Even a matching source must not serve a texture of the wrong dimensions.
        let small = Arc::new(FrameBuffer::new_empty(2, 2));
        {
            let mut idle = gpu.idle.lock();
            let (texture, _) = idle.entries.remove(key).unwrap();
            idle.entries.push(
                Key::Upload(Arc::as_ptr(&small) as usize),
                (texture, Arc::downgrade(&small)),
            );
        }
        let uploaded = gpu.upload(small).unwrap();
        assert_eq!(uploaded.size(), (2, 2));
        assert_eq!(gpu.used, 16);
        drop(uploaded);
        let _full = gpu.acquire((4, 4)).unwrap();
        assert_eq!(gpu.used, 64);
    }

    #[test]
    fn resident_upload_stays_pinned_until_last_clone() {
        let mut g = pollster::block_on(Gpu::new(64)).unwrap();
        let f = Arc::new(FrameBuffer::new_empty(4, 4));
        let first = g.upload(f.clone()).unwrap();
        let another = g.upload(f.clone()).unwrap();
        let pin = another.clone();
        drop((first, another));
        assert!(g.acquire((1, 1)).is_err());
        drop(pin);
        let cached = g.upload(f).unwrap();
        assert_eq!(g.uploads.offset, 4 * 256);
        drop(cached);
        let _reused = g.acquire((4, 4)).unwrap();
        assert_eq!(g.used, 64);
    }
}

#[cfg(test)]
#[path = "viewport_tests.rs"]
mod viewport_tests;
