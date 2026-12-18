use crate::{
    engine::advance,
    history::Change,
    mutation::{TRACKS, human, invalid, layer_positions},
    *,
};
use std::sync::Arc;

/// Ratios are derived from integer frames so the wire descriptor stays lossless.
pub fn timing_ratios(sample: &CurveSample) -> Vec<f64> {
    let frames = &sample.keyframe_frames;
    let Some(&start) = frames.first() else {
        return vec![];
    };
    let span = (frames[frames.len() - 1] as i128 - start as i128).max(1) as f64;
    frames
        .iter()
        .map(|&f| (f as i128 - start as i128) as f64 / span)
        .collect()
}
impl SyncEngine {
    pub fn sample_human_curves(&self, cid: &str, id: &str) -> Vec<CurveSample> {
        let Some(l) = self
            .scene
            .compositions
            .get(cid)
            .and_then(|c| c.find_layer(id))
        else {
            return vec![];
        };
        let mut result = vec![];
        let t = &l.transform;
        macro_rules! sample {
            ($path:expr,$track:expr) => {{
                if human(l, $path) && !$track.keyframes.is_empty() {
                    let keys = &$track.keyframes;
                    result.push(CurveSample {
                        layer_id: id.into(),
                        property_path: $path.into(),
                        human_locked: true,
                        keyframe_frames: keys.iter().map(|k| k.frame).collect(),
                        interpolations: keys.iter().map(|k| k.interpolation).collect(),
                        in_tangents: keys.iter().map(|k| k.in_tangent).collect(),
                        out_tangents: keys.iter().map(|k| k.out_tangent).collect(),
                    })
                }
            }};
        }
        sample!("transform.anchor", t.anchor);
        sample!("transform.position", t.position);
        sample!("transform.scale", t.scale);
        sample!("transform.rotation", t.rotation);
        sample!("transform.opacity", t.opacity);
        result
    }
    pub fn generalize_curve_to_unlocked(
        &mut self,
        cid: &str,
        source: &str,
        targets: &[String],
        paths: &[String],
    ) -> Result<MutationReceipt> {
        if paths.iter().any(|p| !TRACKS.contains(&p.as_str())) {
            return Err(invalid("unknown curve path"));
        }
        let samples = self.sample_human_curves(cid, source);
        let mut state = (*self.scene).clone();
        let comp = state.compositions.get_mut(cid)
            .ok_or_else(|| OurVideoError::NotFound(cid.into()))?;
        let positions = layer_positions(comp);
        let src = &comp.layers[*positions.get(source)
            .ok_or_else(|| OurVideoError::NotFound(source.into()))?];
        let source_bounds = (src.in_frame, src.out_frame);
        let mut skipped = Vec::new();
        let mut applied = false;
        for id in targets {
            let index = positions.get(id).ok_or_else(|| OurVideoError::NotFound(id.clone()))?;
            let l = &mut comp.layers[*index];
            for sample in &samples {
                let p = &sample.property_path;
                if !paths.is_empty() && !paths.contains(p) {
                    continue;
                }
                if human(l, p) {
                    skipped.push(format!("{id}.{p}"));
                    continue;
                }
                let t = &mut l.transform;
                // Use existing target endpoints when available. A static target keeps
                // its value and inherits the source's relative placement in the layer.
                macro_rules! transfer {
                    ($track:expr,$key:ident,$eval:ident) => {{
                        let track = &mut $track;
                        let keys = &track.keyframes;
                        let count = sample.keyframe_frames.len();
                        let ratios = timing_ratios(sample);
                        let mut output = Vec::with_capacity(count);
                        for (i, &src_frame) in sample.keyframe_frames.iter().enumerate() {
                            let frame = if keys.len() >= 2 && count >= 2 {
                                rescale(
                                    sample.keyframe_frames[0],
                                    sample.keyframe_frames[count - 1],
                                    src_frame,
                                    keys[0].frame,
                                    keys[keys.len() - 1].frame,
                                )?
                            } else {
                                rescale(
                                    source_bounds.0,
                                    source_bounds.1,
                                    src_frame,
                                    l.in_frame,
                                    l.out_frame,
                                )?
                            };
                            let value = if keys.len() == count {
                                keys[i].value
                            } else if keys.len() >= 2 {
                                let a = keys[0].frame as f64;
                                $eval(
                                    track,
                                    a + (keys[keys.len() - 1].frame as f64 - a) * ratios[i],
                                )
                            } else {
                                $eval(track, frame as f64)
                            };
                            output.push($key {
                                frame,
                                value,
                                interpolation: sample.interpolations[i],
                                in_tangent: sample.in_tangents[i],
                                out_tangent: sample.out_tangents[i],
                            });
                        }
                        if output.windows(2).any(|pair| pair[0].frame >= pair[1].frame) {
                            return Err(invalid("insufficient frames for curve"));
                        }
                        track.keyframes = output;
                    }};
                }
                match p.as_str() {
                    "transform.anchor" => transfer!(t.anchor, Vec2Keyframe, eval_vec2),
                    "transform.position" => transfer!(t.position, Vec2Keyframe, eval_vec2),
                    "transform.scale" => transfer!(t.scale, Vec2Keyframe, eval_vec2),
                    "transform.rotation" => transfer!(t.rotation, ScalarKeyframe, eval_scalar),
                    "transform.opacity" => transfer!(t.opacity, ScalarKeyframe, eval_scalar),
                    _ => return Err(invalid("unsupported curve")),
                }
                applied = true;
            }
        }
        if applied {
            advance(&mut state, CommandOrigin::Agent)?;
            let after = Arc::new(state);
            self.record_edit(Change {
                before: self.snapshot(),
                after: after.clone(),
                label: "Generalize curves".into(),
                batch: None,
            });
            self.replace_scene(after);
        }
        Ok(MutationReceipt {
            origin: CommandOrigin::Agent,
            epoch: self.mutation_epoch(),
            applied,
            skipped_human_locks: skipped,
            dirty_generator_layers: vec![],
        })
    }
}

fn rescale(a: i64, b: i64, f: i64, x: i64, y: i64) -> Result<i64> {
    if a >= b || x >= y {
        return Err(invalid("invalid timing interval"));
    }
    let delta = (f as i128 - a as i128) as f64;
    let scale = (y as i128 - x as i128) as f64 / (b as i128 - a as i128) as f64;
    (x as i128 + (delta * scale).round() as i128)
        .try_into()
        .map_err(|_| invalid("frame overflow"))
}
