use crate::*;
use std::hash::{DefaultHasher, Hash, Hasher};
fn hash(v: impl Hash) -> u64 {
    let mut h = DefaultHasher::new();
    v.hash(&mut h);
    h.finish()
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
    engine: &'a RenderEngine,
    scene: &'a SceneIr,
    indices: &'a index::Indices,
}
impl RenderEngine {
    pub fn render_frame(&self, scene: &SceneIr, id: &str, frame: i64) -> Result<FrameBuffer> {
        comp(scene, id)?;
        let scene_key = hash((id, serde_json::to_vec(scene)?));
        let key = hash((scene_key, frame));
        if let Some(f) = self.preview.get(key) {
            return Ok((*f).clone());
        }
        let indices = self.indices(scene, id, scene_key)?;
        let renderer = Render {
            engine: self,
            scene,
            indices: &indices,
        };
        let mut gpu = self.gpu.lock();
        let render = |b: &mut Backend| -> Result<FrameBuffer> {
            let s = renderer.composite(b, id, frame, 0)?;
            b.read(&s)
        };
        let result = if let Some(gpu) = gpu.as_mut() {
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
}
impl Render<'_> {
    fn mask(&self, size: (u32, u32), masks: &[MaskPath]) -> Result<Arc<FrameBuffer>> {
        let key = hash(("mask", size, serde_json::to_vec(masks)?));
        if let Some(frame) = self.engine.raster.get(key) {
            return Ok(frame);
        }
        let frame = Arc::new(raster::mask(size, masks));
        self.engine.raster.put(key, frame.clone());
        Ok(frame)
    }
    fn composite(&self, b: &mut Backend, id: &str, frame: i64, depth: usize) -> Result<Surface> {
        if depth >= 32 {
            return Err(err("precomp or matte cycle"));
        }
        let c = comp(self.scene, id)?;
        let mut transforms = animation::Transforms::new(c, &self.indices[id], frame);
        let size = (c.width, c.height);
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
                    if let Some(inv) = transforms.get(j).inverse() {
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
                let mut fx = self.engine.effects(b, out.clone(), l, frame, self.scene)?;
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
            let src = self.layer(b, &mut transforms, i, depth)?;
            out = b.apply(&src, Some(&out), &[l.blend_mode as u8 as f32])?;
        }
        Ok(out)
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
        let size = (c.width, c.height);
        let l = &c.layers[i];
        let frame = transforms.frame;
        let local = local_frame(l, frame)?;
        let Some(inv) = transforms.get(i).inverse() else {
            return color(b, size, [0.; 4]);
        };
        let mut s = match l.kind {
            LayerKind::Solid => color(b, size, l.solid_color_rgba.unwrap_or([0.; 4]))?,
            LayerKind::Shape | LayerKind::Text => {
                let key = hash((
                    size,
                    l.kind as u8,
                    serde_json::to_vec(&(&l.text_spec, &l.shape_spec))?,
                ));
                let cached = self.engine.raster.get(key);
                let f = if let Some(f) = cached {
                    f
                } else {
                    let mut f = FrameBuffer::new_empty(c.width, c.height);
                    if l.kind == LayerKind::Text {
                        raster::text(
                            &mut f,
                            l.text_spec.as_ref().ok_or_else(|| err("missing text"))?,
                        )?;
                    } else {
                        raster::shape(
                            &mut f,
                            l.shape_spec.as_ref().ok_or_else(|| err("missing shape"))?,
                            [c.width as f32 / 2., c.height as f32 / 2.],
                            0.,
                        );
                    }
                    let f = Arc::new(f);
                    self.engine.raster.put(key, f.clone());
                    f
                };
                b.upload(f)?
            }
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
                let f = raster::media(a, local, size)?;
                b.upload(Arc::new(f))?
            }
            _ => color(b, size, [0.; 4])?,
        };
        if !l.masks.is_empty() {
            let mask = b.upload(self.mask(s.size(), &l.masks)?)?;
            s = b.apply(&s, Some(&mask), &[26.])?;
        }
        s = self.engine.effects(b, s, l, frame, self.scene)?;
        if s.size() != size
            || inv
                != [
                    19.,
                    1.,
                    0.,
                    0.,
                    1.,
                    c.width as f32 / 2.,
                    c.height as f32 / 2.,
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
    l.kind == LayerKind::Solid
        && l.blend_mode == BlendMode::Normal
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
