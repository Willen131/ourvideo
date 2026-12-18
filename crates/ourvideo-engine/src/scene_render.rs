use crate::scene_hash::{fast_raster_key, fast_scene_hash, mask_key};
use crate::*;
fn scaled_size((w, h): (u32, u32), div: u32) -> (u32, u32) {
    ((w / div).max(1), (h / div).max(1))
}
fn scaled_inverse(mut p: [f32; 8], div: u32) -> [f32; 8] {
    p[5] /= div as f32;
    p[6] /= div as f32;
    p
}
fn can_crop(l: &Layer) -> bool {
    l.masks.is_empty() && !l.effects.iter().any(|fx| fx.enabled)
}
fn color(b: &mut Backend, size: (u32, u32), c: [f32; 4]) -> Result<Surface> {
    let [r, g, bl, a] = c.map(|x| x.clamp(0., 1.));
    b.pass(size, None, None, &[18., r, g, bl, a])
}
pub(crate) fn comp<'a>(s: &'a SceneIr, id: &str) -> Result<&'a Composition> {
    let c = s
        .compositions
        .get(id)
        .ok_or_else(|| OurVideoError::NotFound(id.into()))?;
    bytes(c.width, c.height)?;
    if c.fps.num == 0 || c.fps.den == 0 {
        return Err(err("zero frame rate"));
    }
    Ok(c)
}
struct Render<'a> {
    direct: bool,
    div: u32,
    engine: &'a RenderEngine,
    scene: &'a SceneIr,
    indices: &'a index::Indices,
}
impl RenderEngine {
    pub fn render_frame(&self, scene: &SceneIr, id: &str, frame: i64) -> Result<FrameBuffer> {
        self.render_pixels(scene, id, frame, 1, true)
    }
    /// Render at preview resolution without requiring a device.
    pub fn render_viewport_cpu(
        &self,
        scene: &SceneIr,
        comp_id: &str,
        frame: i64,
        resolution_div: u32,
    ) -> Result<FrameBuffer> {
        self.render_pixels(scene, comp_id, frame, resolution_div.clamp(1, 4), false)
    }
    fn render_pixels(
        &self,
        scene: &SceneIr,
        id: &str,
        frame: i64,
        div: u32,
        use_gpu: bool,
    ) -> Result<FrameBuffer> {
        comp(scene, id)?;
        let scene_key = fast_scene_hash(scene, id);
        let key = FrameKey {
            scene: scene_key,
            frame,
            div,
        };
        if let Some(f) = self.preview.get(key) {
            return Ok((*f).clone());
        }
        let indices = self.indices(scene, id, scene_key)?;
        let renderer = Render {
            direct: false,
            div,
            engine: self,
            scene,
            indices: &indices,
        };
        let mut gpu = use_gpu.then(|| self.gpu.lock());
        let render = |b: &mut Backend| -> Result<FrameBuffer> {
            let s = renderer.composite(b, id, frame, 0)?;
            b.read(&s)
        };
        let result = if let Some(gpu) = gpu.as_deref_mut().and_then(Option::as_mut) {
            gpu.invoked_ofx = false;
            gpu.frame_ns = 0;
            let result = render(&mut Backend(Some(gpu)));
            match result {
                Err(OurVideoError::Render(msg)) if !gpu.invoked_ofx && msg.starts_with("GPU ") => {
                    tracing::warn!("CPU fallback: {msg}");
                    render(&mut Backend(None))?
                }
                v => v?,
            }
        } else {
            render(&mut Backend(None))?
        };
        self.preview.store_copy(key, &result);
        Ok(result)
    }

    /// Submit one GPU frame, retaining the same display view across equal sizes.
    /// The caller can sample it on the shared queue immediately after this call.
    pub fn render_viewport_wgpu(
        &self,
        scene: &SceneIr,
        comp_id: &str,
        frame: i64,
        resolution_div: u32,
        target: &mut Option<ViewportSurface>,
    ) -> Result<ViewportFrameStats> {
        let start = std::time::Instant::now();
        let c = comp(scene, comp_id)?;
        let div = resolution_div.clamp(1, 4);
        let (width, height) = scaled_size((c.width, c.height), div);
        let key = FrameKey {
            scene: fast_scene_hash(scene, comp_id),
            frame,
            div,
        };
        let mut lock = self.gpu.lock();
        let gpu = lock
            .as_mut()
            .ok_or_else(|| err("GPU viewport unavailable"))?;
        let cached = gpu.present_cached(key, target);
        if !cached {
            let indices = self.indices(scene, comp_id, key.scene)?;
            let renderer = Render {
                direct: true,
                engine: self,
                scene,
                indices: &indices,
                div,
            };
            // The OFX host accepts CPU buffers only. Keep those graphs on
            // the CPU until upload so even plugins never force a GPU download.
            let host = indices.keys().any(|id| {
                scene.compositions[id].layers.iter().any(|l| {
                    l.effects
                        .iter()
                        .any(|fx| fx.enabled && fx.kind == EffectKind::OfxPlugin)
                })
            });
            gpu.frame_ns = 0;
            let mut b = Backend(Some(gpu));
            let output = if host {
                let Surface::Cpu(pixels) =
                    renderer.composite(&mut Backend(None), comp_id, frame, 0)?
                else {
                    unreachable!()
                };
                b.upload(pixels)?
            } else {
                renderer.composite(&mut b, comp_id, frame, 0)?
            };
            b.0.as_mut().unwrap().present_frame(key, output, target);
        }
        Ok(ViewportFrameStats {
            width,
            height,
            cached,
            elapsed_ms: start.elapsed().as_secs_f32() * 1000.,
            resolution_div: div,
        })
    }
    /// Premultiplied RGBA8, matching FrameBuffer. Prefer the best available
    /// CPU preview. Otherwise estimate from solids and resident rasters only,
    /// without decoding media, running effects or waiting for the renderer.
    pub fn sample_pixel_approx(
        &self,
        scene: &SceneIr,
        comp_id: &str,
        frame: i64,
        comp_x: f32,
        comp_y: f32,
    ) -> Option<[u8; 4]> {
        let c = comp(scene, comp_id).ok()?;
        if !(0.0..c.width as f32).contains(&comp_x) || !(0.0..c.height as f32).contains(&comp_y) {
            return None;
        }
        let key = fast_scene_hash(scene, comp_id);
        for div in 1..=4 {
            if let Some(f) = self.preview.get(FrameKey {
                scene: key,
                frame,
                div,
            }) {
                let x = (comp_x as u32 / div).min(f.width - 1);
                let y = (comp_y as u32 / div).min(f.height - 1);
                let i = ((y * f.width + x) * 4) as usize;
                return f.rgba8[i..i + 4].try_into().ok();
            }
        }
        let premult = |[r, g, b, a]: [f32; 4]| {
            let a = a.clamp(0., 1.);
            [r, g, b, 1.].map(|v| v.clamp(0., 1.) * a)
        };
        let bytes = |v: [f32; 4]| v.map(|x| (x.clamp(0., 1.) * 255.).round() as u8);
        let mut dst = premult(c.background_rgba);
        let indices = self.indices.try_lock().and_then(|guard| {
            guard
                .as_ref()
                .filter(|(k, _)| *k == key)
                .map(|(_, v)| v.clone())
        });
        let Some(indices) = indices else {
            return Some(bytes(dst));
        };
        let index = &indices[comp_id];
        let mut transforms = animation::Transforms::new(c, index, frame);
        for i in index.active(c, frame).into_iter().rev() {
            let l = &c.layers[i];
            let Some(p) = transforms.get(i).inverse() else {
                continue;
            };
            let (u, v) = (comp_x.floor() + 0.5 - p[5], comp_y.floor() + 0.5 - p[6]);
            let (x, y) = (u * p[1] + v * p[3], u * p[2] + v * p[4]);
            let src = match l.kind {
                LayerKind::Solid
                    if x.abs() <= c.width as f32 * 0.5 && y.abs() <= c.height as f32 * 0.5 =>
                {
                    premult(l.solid_color_rgba.unwrap_or_default())
                }
                LayerKind::Shape
                    if l.shape_spec
                        .as_ref()
                        .is_some_and(|s| s.shape_kind == "ellipse") =>
                {
                    raster::ellipse_sample(l.shape_spec.as_ref().unwrap(), x, y)
                }
                LayerKind::Text | LayerKind::Shape => {
                    let Some((div, f)) = (1..=4).find_map(|d| {
                        let size = scaled_size((c.width, c.height), d);
                        self.raster
                            .get(fast_raster_key(size, d, l, can_crop(l)))
                            .map(|f| (d as f32, f))
                    }) else {
                        continue;
                    };
                    cpu::sample(
                        &f,
                        x / div + f.width as f32 * 0.5 - 0.5,
                        y / div + f.height as f32 * 0.5 - 0.5,
                    )
                }
                _ => continue,
            };
            dst = cpu::composite_pixel(src.map(|v| v * p[7]), dst, l.blend_mode as i32);
        }
        Some(bytes(dst))
    }

    /// Frames currently resident at any preview resolution, including exports.
    pub fn cached_frames(&self, scene: &SceneIr, comp_id: &str) -> Vec<i64> {
        let key = fast_scene_hash(scene, comp_id);
        let mut frames = self.preview.cached_frames(key);
        if let Some(g) = self.gpu.lock().as_ref() {
            g.cached_frames(key, &mut frames);
        }
        frames.sort_unstable();
        frames.dedup();
        frames
    }
}
impl Render<'_> {
    fn mask(&self, size: (u32, u32), masks: &[MaskPath]) -> Result<Arc<FrameBuffer>> {
        let key = mask_key(size, self.div, masks);
        if let Some(frame) = self.engine.raster.get(key) {
            return Ok(frame);
        }
        let frame = Arc::new(raster::mask(size, masks, self.div));
        self.engine.raster.put(key, frame.clone());
        Ok(frame)
    }
    fn composite(&self, b: &mut Backend, id: &str, frame: i64, depth: usize) -> Result<Surface> {
        if depth >= 32 {
            return Err(err("precomp or matte cycle"));
        }
        let c = comp(self.scene, id)?;
        let mut transforms = animation::Transforms::new(c, &self.indices[id], frame);
        let size = scaled_size((c.width, c.height), self.div);
        let mut out = color(b, size, c.background_rgba)?;
        let mut active = transforms
            .index
            .active(c, frame)
            .into_iter()
            .rev()
            .peekable();
        while let Some(i) = active.next() {
            let l = &c.layers[i];
            if b.0.is_some() && simple_solid(l) {
                // Each record is the same inverse affine + RGBA used in the
                // individual transform and fill passes. Bound shader loop work.
                let mut params = [0f32; 2 + 64 * 12];
                params[0] = 31.;
                let mut j = i;
                let mut n = 0;
                loop {
                    let layer = &c.layers[j];
                    local_frame(layer, frame)?;
                    if let Some(inv) = transforms
                        .get(j)
                        .inverse()
                        .map(|v| scaled_inverse(v, self.div))
                    {
                        let pos = 2 + n * 12;
                        params[pos..pos + 8].copy_from_slice(&inv);
                        params[pos + 8..pos + 12].copy_from_slice(
                            &layer
                                .solid_color_rgba
                                .unwrap_or_default()
                                .map(|x| x.clamp(0., 1.)),
                        );
                        n += 1;
                    }
                    if n == 64 {
                        break;
                    }
                    let Some(next) = active.next_if(|&k| simple_solid(&c.layers[k])) else {
                        break;
                    };
                    j = next;
                }
                if n > 0 {
                    params[1] = n as f32;
                    out = b.apply(&out, None, &params[..2 + n * 12])?;
                }
                continue;
            }
            if l.kind == LayerKind::Adjustment {
                let alpha = transforms.get(i).opacity as f32 / 100.;
                if alpha == 0. {
                    continue;
                }
                let mut fx = self
                    .engine
                    .effects(b, out.clone(), l, frame, self.scene, self.div)?;
                // Normal adjustments replace the processed pixels, preserving
                // translucent backdrops. Limit all modes (including stencil)
                // to the covered region after computing the blend.
                if l.blend_mode != BlendMode::Normal {
                    fx = b.apply(&fx, Some(&out), &[l.blend_mode as u8 as f32])?;
                }
                let coverage = if !l.masks.is_empty()
                    || l.track_matte
                        .as_ref()
                        .is_some_and(|m| m.mode != TrackMatteMode::None)
                {
                    let mask = if l.masks.is_empty() {
                        color(b, size, [1.; 4])?
                    } else {
                        b.upload(self.mask(size, &l.masks)?)?
                    };
                    Some(self.apply_matte(b, &mut transforms, i, depth, mask)?)
                } else {
                    None
                };
                out = b.pass_with_coverage(
                    size,
                    Some(&fx),
                    Some(&out),
                    coverage.as_ref(),
                    &[30., alpha, u8::from(coverage.is_some()) as f32],
                )?;
                continue;
            }
            // Normal unmasked vector layers need no intermediate full-size
            // surface. Combine sampling, transform and source-over in one pass.
            if self.direct
                && b.0.is_some()
                && simple_layer(l)
                && matches!(l.kind, LayerKind::Shape | LayerKind::Text)
            {
                local_frame(l, frame)?;
                let Some(inv) = transforms.get(i).inverse() else {
                    continue;
                };
                let mut inv = scaled_inverse(inv, self.div);
                if let Some(spec) = l.shape_spec.as_ref().filter(|s| {
                    l.kind == LayerKind::Shape
                        && s.shape_kind == "ellipse"
                        && s.size.iter().all(|v| v.abs() >= 0.01)
                }) {
                    let mut params = [0.; 19];
                    params[..8].copy_from_slice(&inv);
                    params[0] = 32.;
                    let [a, h] = spec.size.map(|v| v.abs() * 0.5 / self.div as f32);
                    params[8..11].copy_from_slice(&[a, h, spec.stroke_width / self.div as f32]);
                    params[11..15].copy_from_slice(&spec.fill_rgba.map(|x| x.clamp(0., 1.)));
                    params[15..].copy_from_slice(&spec.stroke_rgba.map(|x| x.clamp(0., 1.)));
                    out = b.apply(&out, None, &params)?;
                } else {
                    inv[0] = 33.;
                    let src = self.raster_source(b, l, size)?;
                    out = b.pass(size, Some(&src), Some(&out), &inv)?;
                }
                continue;
            }
            let src = self.layer(b, &mut transforms, i, depth)?;
            out = b.apply(&src, Some(&out), &[l.blend_mode as u8 as f32])?;
        }
        Ok(out)
    }
    fn raster_source(&self, b: &mut Backend, l: &Layer, size: (u32, u32)) -> Result<Surface> {
        let crop = can_crop(l);
        let key = fast_raster_key(size, self.div, l, crop);
        let f = if let Some(f) = self.engine.raster.get(key) {
            f
        } else {
            let f = if l.kind == LayerKind::Text {
                raster::text(
                    size,
                    l.text_spec.as_ref().ok_or_else(|| err("missing text"))?,
                    self.div,
                    crop,
                )?
            } else {
                raster::layer_shape(
                    size,
                    l.shape_spec.as_ref().ok_or_else(|| err("missing shape"))?,
                    self.div,
                    crop,
                )
            };
            let f = Arc::new(f);
            self.engine.raster.put(key, f.clone());
            f
        };
        b.upload(f)
    }
    fn layer(
        &self,
        b: &mut Backend,
        transforms: &mut animation::Transforms,
        i: usize,
        depth: usize,
    ) -> Result<Surface> {
        if depth >= 32 {
            return Err(err("precomp or matte cycle"));
        }
        let c = transforms.comp;
        let size = scaled_size((c.width, c.height), self.div);
        let l = &c.layers[i];
        let frame = transforms.frame;
        let local = local_frame(l, frame)?;
        let Some(inv) = transforms
            .get(i)
            .inverse()
            .map(|v| scaled_inverse(v, self.div))
        else {
            return color(b, size, [0.; 4]);
        };
        let mut s = match l.kind {
            LayerKind::Solid => color(b, size, l.solid_color_rgba.unwrap_or([0.; 4]))?,
            LayerKind::Shape | LayerKind::Text => self.raster_source(b, l, size)?,
            LayerKind::Precomp => {
                let nested = l
                    .precomp_id
                    .as_deref()
                    .ok_or_else(|| err("missing precomp"))?;
                self.composite(b, nested, local, depth + 1)?
            }
            LayerKind::Media | LayerKind::SmartPrecomp | LayerKind::Lottie => {
                let id = l
                    .smart_precomp
                    .as_ref()
                    .and_then(|a| a.baked_asset_id.as_ref())
                    .or(l.asset_id.as_ref());
                if id.is_none() && l.kind == LayerKind::SmartPrecomp {
                    return color(b, size, [0.; 4]);
                }
                let a = id
                    .and_then(|id| self.scene.assets.get(id))
                    .ok_or_else(|| err(format!("missing asset on {}", l.id)))?;
                let f = raster::media(a, local, (c.width, c.height))?;
                let src = b.upload(Arc::new(f))?;
                if self.div == 1 {
                    src
                } else {
                    let dst = scaled_size(src.size(), self.div);
                    let d = self.div as f32;
                    b.pass(
                        dst,
                        Some(&src),
                        None,
                        &[
                            19.,
                            d,
                            0.,
                            0.,
                            d,
                            dst.0 as f32 * 0.5,
                            dst.1 as f32 * 0.5,
                            1.,
                        ],
                    )?
                }
            }
            _ => color(b, size, [0.; 4])?,
        };
        if !l.masks.is_empty() {
            let mask = b.upload(self.mask(s.size(), &l.masks)?)?;
            s = b.apply(&s, Some(&mask), &[26.])?;
        }
        s = self.engine.effects(b, s, l, frame, self.scene, self.div)?;
        if s.size() != size
            || inv
                != [
                    19.,
                    1.,
                    0.,
                    0.,
                    1.,
                    size.0 as f32 / 2.,
                    size.1 as f32 / 2.,
                    1.,
                ]
        {
            s = b.pass(size, Some(&s), None, &inv)?;
        }
        self.apply_matte(b, transforms, i, depth, s)
    }
    fn apply_matte(
        &self,
        b: &mut Backend,
        transforms: &mut animation::Transforms,
        i: usize,
        depth: usize,
        mut s: Surface,
    ) -> Result<Surface> {
        let frame = transforms.frame;
        let l = &transforms.comp.layers[i];
        if let Some(m) = l
            .track_matte
            .as_ref()
            .filter(|m| m.mode != TrackMatteMode::None)
        {
            let j = transforms.index.mattes[i].ok_or_else(|| err("missing track matte"))?;
            let source = &transforms.comp.layers[j];
            let mask = if frame >= source.in_frame && frame < source.out_frame {
                self.layer(b, transforms, j, depth + 1)?
            } else {
                color(b, s.size(), [0.; 4])?
            };
            s = b.apply(&s, Some(&mask), &[25. + m.mode as u8 as f32])?;
        }
        Ok(s)
    }
}
fn local_frame(l: &Layer, frame: i64) -> Result<i64> {
    frame
        .checked_sub(l.start_frame)
        .and_then(|v| v.checked_add(l.media_in_frame))
        .ok_or_else(|| err("layer time overflow"))
}
fn simple_solid(l: &Layer) -> bool {
    l.kind == LayerKind::Solid && simple_layer(l)
}
fn simple_layer(l: &Layer) -> bool {
    l.blend_mode == BlendMode::Normal
        && l.masks.is_empty()
        && !l.effects.iter().any(|fx| fx.enabled)
        && l.track_matte
            .as_ref()
            .is_none_or(|m| m.mode == TrackMatteMode::None)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn solid_batch_matches_individual_gpu_passes() {
        let mut scene = SceneIr::new_default("fused");
        let c = scene.active_comp_mut().unwrap();
        let (w, h) = (129, 83);
        c.width = w;
        c.height = h;
        c.background_rgba = [0.31, 0.01, 0.73, 0.55];
        c.layers = (0..70)
            .map(|i| {
                let k = (i + 1) as f32 / 70.;
                let mut layer =
                    Layer::new_solid(i.to_string(), "solid", [k, 0.42, 1. - k, 0.4], 100, w, h);
                layer.transform.rotation.expression = Some(format!("frame * {}", 0.1 + k));
                if i % 3 == 0 {
                    layer.transform.opacity.default_value = 73.;
                }
                layer
            })
            .collect();
        let engine = RenderEngine::new(Default::default()).unwrap();
        let id = &scene.active_comp_id;
        let indices = engine.indices(&scene, id, 0).unwrap();
        let renderer = Render {
            direct: false,
            div: 1,
            engine: &engine,
            scene: &scene,
            indices: &indices,
        };
        let mut gpu = engine.gpu.lock();
        let mut b = Backend(Some(gpu.as_mut().unwrap()));
        let c = scene.active_comp().unwrap();
        for frame in [0, 1, 15, 37, 60] {
            let fused = renderer.composite(&mut b, id, frame, 0).unwrap();
            let actual = b.read(&fused).unwrap();
            let mut reference = color(&mut b, (w, h), c.background_rgba).unwrap();
            let mut transforms = animation::Transforms::new(c, &indices[id], frame);
            for i in (0..c.layers.len()).rev() {
                let src = renderer.layer(&mut b, &mut transforms, i, 0).unwrap();
                reference = b.apply(&src, Some(&reference), &[0.]).unwrap();
            }
            let expected = b.read(&reference).unwrap();
            let differences = actual
                .rgba8
                .iter()
                .zip(&expected.rgba8)
                .filter(|(a, b)| a != b)
                .count();
            assert_eq!(differences, 0, "frame {frame}");
        }
    }
}
