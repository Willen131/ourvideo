use crate::*;

use std::collections::{BTreeSet, HashMap};

pub(crate) const TRACKS: [&str; 5] = [
    "transform.anchor",
    "transform.position",
    "transform.scale",
    "transform.rotation",
    "transform.opacity",
];
pub(crate) fn invalid(msg: impl Into<String>) -> OurVideoError {
    OurVideoError::InvalidScene(msg.into())
}
fn missing(id: &str) -> OurVideoError {
    OurVideoError::NotFound(id.into())
}
fn comp_mut<'a>(s: &'a mut SceneIr, c: &str) -> Result<&'a mut Composition> {
    s.compositions.get_mut(c).ok_or_else(|| missing(c))
}
pub(crate) fn layer_positions(comp: &Composition) -> HashMap<String, usize> {
    comp.layers
        .iter()
        .enumerate()
        .map(|(i, layer)| (layer.id.clone(), i))
        .collect()
}
fn canonical(p: &str) -> &str {
    match p {
        "blendMode" => "blend_mode",
        "trackMatte" => "track_matte",
        "parent" | "parentId" => "parent_id",
        "inFrame" => "in_frame",
        "outFrame" => "out_frame",
        "startFrame" => "start_frame",
        "mediaInFrame" => "media_in_frame",
        "text" | "textSpec" => "text_spec",
        "text.content" | "textSpec.text" => "text_spec.text",
        "textSpec.fontSize" | "text.font_size" | "text.style.font_size" => "text_spec.font_size",
        "textSpec.colorRgba" | "text.color_rgba" | "text.style.color_rgba" => {
            "text_spec.color_rgba"
        }
        "text.style" => "text_spec.style",
        _ => p,
    }
}
fn within(p: &str, group: &str) -> bool {
    p == group
        || p.strip_prefix(group).is_some_and(|s| s.starts_with('.'))
        || (group == "timing"
            && matches!(
                p,
                "in_frame" | "out_frame" | "start_frame" | "media_in_frame"
            ))
}
pub(crate) fn human(layer: &Layer, p: &str) -> bool {
    layer.locked
        || layer.is_property_human_locked(p)
        || layer.property_locks.iter().any(|(key, owner)| {
            *owner == LockOwner::Human && (within(p, canonical(key)) || within(canonical(key), p))
        })
        || layer.effects.iter().any(|e| {
            e.locked_by == Some(LockOwner::Human)
                && p.strip_prefix("effects.") == Some(e.id.as_str())
        })
}
pub(crate) fn protected(layer: &Layer) -> bool {
    layer.locked
        || layer
            .property_locks
            .values()
            .any(|o| *o == LockOwner::Human)
        || TRACKS.iter().any(|p| layer.is_property_human_locked(p))
        || layer
            .effects
            .iter()
            .any(|e| e.locked_by == Some(LockOwner::Human))
}

struct Owner {
    comp: String,
    layer: String,
    path: &'static str,
}

#[derive(Default)]
pub(crate) struct ProtectedAssets(HashMap<String, Vec<Owner>>);
impl ProtectedAssets {
    pub(crate) fn from_scene(scene: &SceneIr) -> Self {
        let mut owners = Self::default();
        for (cid, comp) in &scene.compositions {
            for layer in &comp.layers {
                owners.include(cid, layer);
            }
        }
        owners
    }
    fn include(&mut self, cid: &str, layer: &Layer) {
        if !protected(layer) {
            return;
        }
        let baked = layer.smart_precomp.as_ref().and_then(|s| s.baked_asset_id.as_ref());
        for (id, path) in [
            (layer.asset_id.as_ref(), "asset_id"),
            (baked, "smart_precomp.baked_asset_id"),
        ] {
            let Some(id) = id else { continue };
            let owners = self.0.entry(id.clone()).or_default();
            // A swap can exclude only one target, so two distinct owners suffice.
            if owners.len() < 2 && !owners.iter().any(|o| o.comp == cid && o.layer == layer.id) {
                owners.push(Owner {
                    comp: cid.into(),
                    layer: layer.id.clone(),
                    path,
                });
            }
        }
    }
    pub(crate) fn protected_asset_ref(
        &self,
        id: &str,
        target: Option<(&str, &str)>,
    ) -> Option<(&str, &'static str)> {
        self.0.get(id)?.iter()
            .find(|o| target != Some((&o.comp, &o.layer)))
            .map(|o| (o.layer.as_str(), o.path))
    }
}

fn set_lock(layer: &mut Layer, path: &str, owner: Option<LockOwner>) {
    let path = canonical(path);
    layer.property_locks.retain(|k, _| canonical(k) != path);
    if let Some(o) = owner {
        layer.property_locks.insert(path.into(), o);
    }
    let t = &mut layer.transform;
    match path {
        "transform.position" => t.position.locked_by = owner,
        "transform.anchor" => t.anchor.locked_by = owner,
        "transform.scale" => t.scale.locked_by = owner,
        "transform.rotation" => t.rotation.locked_by = owner,
        "transform.opacity" => t.opacity.locked_by = owner,
        _ => {
            if let Some(effect) = layer
                .effects
                .iter_mut()
                .find(|e| path.strip_prefix("effects.") == Some(&e.id))
            {
                effect.locked_by = owner;
            }
        }
    }
}
fn scalar<'a>(l: &'a mut Layer, p: &str) -> Result<&'a mut AnimatedScalar> {
    match p {
        "transform.rotation" => Ok(&mut l.transform.rotation),
        "transform.opacity" => Ok(&mut l.transform.opacity),
        _ => Err(invalid(format!("unknown scalar path {p}"))),
    }
}
fn vector<'a>(l: &'a mut Layer, p: &str) -> Result<&'a mut AnimatedVec2> {
    match p {
        "transform.position" => Ok(&mut l.transform.position),
        "transform.anchor" => Ok(&mut l.transform.anchor),
        "transform.scale" => Ok(&mut l.transform.scale),
        _ => Err(invalid(format!("unknown vector path {p}"))),
    }
}
fn upsert<T>(items: &mut Vec<T>, item: T, key: impl Fn(&T) -> &str) {
    if let Some(existing) = items.iter_mut().find(|t| key(t) == key(&item)) {
        *existing = item
    } else {
        items.push(item)
    }
}

pub(crate) struct Mutation {
    origin: CommandOrigin,
    positions: Option<HashMap<String, HashMap<String, usize>>>,
    owners: Option<ProtectedAssets>,
    pub skipped: Vec<String>,
    pub dirty: BTreeSet<String>,
}
impl Mutation {
    pub fn new(origin: CommandOrigin, multiple: bool) -> Self {
        Self {
            origin,
            positions: multiple.then(HashMap::new),
            owners: None,
            skipped: vec![],
            dirty: BTreeSet::new(),
        }
    }
    // Index only compositions touched by a batch. One-off edits need no allocation.
    fn position(&mut self, cid: &str, comp: &Composition, id: &str) -> Option<usize> {
        let Some(all) = &mut self.positions else {
            return comp.layers.iter().position(|l| l.id == id);
        };
        if !all.contains_key(cid) {
            all.insert(cid.into(), layer_positions(comp));
        }
        all[cid].get(id).copied()
    }
    fn reindex(&mut self, cid: &str, comp: &Composition, range: std::ops::Range<usize>) {
        if let Some(positions) = self.positions.as_mut().and_then(|p| p.get_mut(cid)) {
            for i in range {
                let id = &comp.layers[i].id;
                if let Some(index) = positions.get_mut(id) {
                    *index = i;
                } else {
                    positions.insert(id.clone(), i);
                }
            }
        }
    }
    fn layer_mut<'a>(&mut self, s: &'a mut SceneIr, cid: &str, id: &str) -> Result<&'a mut Layer> {
        let comp = comp_mut(s, cid)?;
        let index = self.position(cid, comp, id).ok_or_else(|| missing(id))?;
        Ok(&mut comp.layers[index])
    }
    // Non-GUI commands cannot remove protected layers or clear human locks.
    // Only additions, lock changes and effect upserts can introduce new owners.
    fn include_owner(&mut self, cid: &str, layer: &Layer) {
        if let Some(owners) = &mut self.owners {
            owners.include(cid, layer);
        }
    }
    fn blocked(&mut self, l: &Layer, path: &str) -> bool {
        if self.origin != CommandOrigin::Gui
            && (human(l, path) || (path == "layer" && protected(l)))
        {
            self.skipped.push(format!("{}.{}", l.id, path));
            true
        } else {
            false
        }
    }
    fn lock_gui(&self, l: &mut Layer, path: &str) {
        if self.origin == CommandOrigin::Gui {
            set_lock(l, path, Some(LockOwner::Human))
        }
    }
    pub fn apply(&mut self, s: &mut SceneIr, op: CommandOp) -> Result<bool> {
        use CommandOp::*;
        macro_rules! guard {
            ($c:expr,$id:expr,$path:expr) => {{
                let l = self.layer_mut(s, &$c, &$id)?;
                if self.blocked(l, $path) {
                    return Ok(false);
                }
                l
            }};
        }
        macro_rules! edit {
            ($c:expr,$id:expr,$path:expr) => {{
                let l = guard!($c, $id, $path);
                self.lock_gui(l, $path);
                l
            }};
        }
        macro_rules! set_key {
            ($track:expr,$type:ident,$value:expr,$frame:expr,$interp:expr,$in:expr,$out:expr) => {{
                let track = $track;
                if let Some(frame) = $frame {
                    let key = $type {
                        frame,
                        value: $value,
                        interpolation: $interp.unwrap_or_default(),
                        in_tangent: $in.unwrap_or(BezierHandle { dx: -0.75, dy: 0.0 }),
                        out_tangent: $out.unwrap_or(BezierHandle { dx: 0.22, dy: 0.0 }),
                    };
                    match track.keyframes.binary_search_by_key(&frame, |k| k.frame) {
                        Ok(i) => track.keyframes[i] = key,
                        Err(i) => track.keyframes.insert(i, key),
                    }
                } else {
                    track.default_value = $value;
                }
            }};
        }
        match op {
            AddLayer {
                comp_id,
                mut layer,
                index,
            } => {
                let c = comp_mut(s, &comp_id)?;
                let index = index.unwrap_or(c.layers.len());
                if self.position(&comp_id, c, &layer.id).is_some() {
                    return Err(invalid(format!(
                        "duplicate layer id '{}' in composition '{comp_id}'",
                        layer.id
                    )));
                }
                if index > c.layers.len() || layer.out_frame <= layer.in_frame {
                    return Err(invalid("invalid layer or insertion index"));
                }
                // Later ops binary-search these tracks before SceneIr::validate checks finiteness.
                let t = &mut layer.transform;
                t.anchor.sort_keyframes();
                t.position.sort_keyframes();
                t.scale.sort_keyframes();
                t.rotation.sort_keyframes();
                t.opacity.sort_keyframes();
                let id = layer.id.clone();
                let generated = layer.smart_precomp.is_some() || layer.text_spec.is_some();
                self.include_owner(&comp_id, &layer);
                c.layers.insert(index, *layer);
                self.reindex(&comp_id, c, index..c.layers.len());
                if generated {
                    self.refresh(s, &comp_id, &id)?;
                }
            }
            RemoveLayer { comp_id, layer_id } => {
                guard!(comp_id, layer_id, "layer");
                let c = comp_mut(s, &comp_id)?;
                let index = self.position(&comp_id, c, &layer_id).unwrap();
                c.layers.remove(index);
                if let Some(all) = &mut self.positions {
                    all.get_mut(&comp_id).unwrap().remove(&layer_id);
                }
                self.reindex(&comp_id, c, index..c.layers.len());
                self.dirty.remove(&layer_id);
            }
            ReorderLayer {
                comp_id,
                layer_id,
                new_index,
            } => {
                edit!(comp_id, layer_id, "order");
                let c = comp_mut(s, &comp_id)?;
                if new_index >= c.layers.len() {
                    return Err(invalid("invalid reorder index"));
                }
                let old = self.position(&comp_id, c, &layer_id).unwrap();
                let range = old.min(new_index)..old.max(new_index) + 1;
                if old < new_index {
                    c.layers[range.clone()].rotate_left(1);
                } else {
                    c.layers[range.clone()].rotate_right(1);
                }
                self.reindex(&comp_id, c, range);
            }
            SetLayerTiming {
                comp_id,
                layer_id,
                in_frame,
                out_frame,
                start_frame,
                media_in_frame,
            } => {
                let l = self.layer_mut(s, &comp_id, &layer_id)?;
                let mut applied = false;
                macro_rules! timing {
                    ($field:ident) => {
                        if let Some(v) = $field {
                            if !self.blocked(l, stringify!($field)) {
                                l.$field = v;
                                self.lock_gui(l, stringify!($field));
                                applied = true;
                            }
                        }
                    };
                }
                timing!(in_frame);
                timing!(out_frame);
                timing!(start_frame);
                timing!(media_in_frame);
                if l.in_frame >= l.out_frame {
                    return Err(invalid("invalid layer interval"));
                }
                return Ok(applied);
            }
            SetLayerParent {
                comp_id,
                layer_id,
                parent_id,
            } => edit!(comp_id, layer_id, "parent_id").parent_id = parent_id,
            SetLayerBlendMode {
                comp_id,
                layer_id,
                blend_mode,
            } => edit!(comp_id, layer_id, "blend_mode").blend_mode = blend_mode,
            SetLayerTrackMatte {
                comp_id,
                layer_id,
                track_matte,
            } => edit!(comp_id, layer_id, "track_matte").track_matte = track_matte,
            SetScalarProperty {
                comp_id,
                layer_id,
                property_path,
                value,
                frame,
                interpolation,
                in_tangent,
                out_tangent,
            } => {
                if !value.is_finite() {
                    return Err(invalid("non-finite scalar"));
                }
                let l = edit!(comp_id, layer_id, &property_path);
                set_key!(
                    scalar(l, &property_path)?,
                    ScalarKeyframe,
                    value,
                    frame,
                    interpolation,
                    in_tangent,
                    out_tangent
                );
            }
            SetVec2Property {
                comp_id,
                layer_id,
                property_path,
                value,
                frame,
                interpolation,
                in_tangent,
                out_tangent,
            } => {
                if !value.iter().all(|v| v.is_finite()) {
                    return Err(invalid("non-finite vector"));
                }
                let l = edit!(comp_id, layer_id, &property_path);
                set_key!(
                    vector(l, &property_path)?,
                    Vec2Keyframe,
                    value,
                    frame,
                    interpolation,
                    in_tangent,
                    out_tangent
                );
            }
            ApplyEasyEase {
                comp_id,
                layer_id,
                property_path,
                frame,
            } => {
                let l = edit!(comp_id, layer_id, &property_path);
                if let Ok(t) = scalar(l, &property_path) {
                    apply_easy_ease_scalar(
                        t.keyframes
                            .iter_mut()
                            .find(|k| k.frame == frame)
                            .ok_or_else(|| missing("keyframe"))?,
                    )
                } else {
                    apply_easy_ease_vec2(
                        vector(l, &property_path)?
                            .keyframes
                            .iter_mut()
                            .find(|k| k.frame == frame)
                            .ok_or_else(|| missing("keyframe"))?,
                    )
                }
            }
            SetPropertyLock {
                comp_id,
                layer_id,
                property_path,
                locked_by,
            } => {
                let path = canonical(&property_path);
                let l = guard!(comp_id, layer_id, path);
                set_lock(l, path, locked_by);
                self.include_owner(&comp_id, l);
            }
            UpsertMask {
                comp_id,
                layer_id,
                mask,
            } => {
                let path = format!("masks.{}", mask.id);
                let l = edit!(comp_id, layer_id, &path);
                upsert(&mut l.masks, mask, |m| &m.id);
            }
            UpsertEffect {
                comp_id,
                layer_id,
                effect,
            } => {
                let path = format!("effects.{}", effect.id);
                let l = guard!(comp_id, layer_id, &path);
                upsert(&mut l.effects, effect, |e| &e.id);
                self.lock_gui(l, &path);
                self.include_owner(&comp_id, l);
            }
            SetSmartPrecompProps {
                comp_id,
                layer_id,
                props_patch,
            } => {
                let l = self.layer_mut(s, &comp_id, &layer_id)?;
                let mut changed = false;
                for (k, v) in props_patch {
                    if self.blocked(l, &format!("smart_precomp.props.{k}")) {
                        continue;
                    }
                    l.smart_precomp
                        .as_mut()
                        .ok_or_else(|| missing("smart_precomp"))?
                        .props
                        .insert(k, v);
                    changed = true;
                }
                if changed {
                    self.refresh(s, &comp_id, &layer_id)?;
                }
                return Ok(changed);
            }
            SetTextContent {
                comp_id,
                layer_id,
                text,
                font_size,
                color_rgba,
            } => {
                let l = guard!(comp_id, layer_id, "text_spec.text");
                if (font_size.is_some() || color_rgba.is_some())
                    && self.blocked(l, "text_spec.style")
                {
                    return Ok(false);
                }
                if font_size.is_some() && self.blocked(l, "text_spec.font_size") {
                    return Ok(false);
                }
                if color_rgba.is_some() && self.blocked(l, "text_spec.color_rgba") {
                    return Ok(false);
                }
                let spec = l.text_spec.get_or_insert_with(TextSpec::default);
                spec.text = text;
                if let Some(v) = font_size {
                    spec.font_size = v;
                }
                if let Some(v) = color_rgba {
                    spec.color_rgba = v;
                }
                self.refresh(s, &comp_id, &layer_id)?;
            }
            UpsertEssentialControl { control } => {
                upsert(&mut s.essential_controls, control, |c| &c.id)
            }
            SetEssentialControlValue { control_id, value } => {
                let index = s
                    .essential_controls
                    .iter()
                    .position(|c| c.id == control_id)
                    .ok_or_else(|| missing(&control_id))?;
                let control = s.essential_controls[index].clone();
                let id = control.target_layer_id.clone();
                let cid = s
                    .compositions
                    .iter()
                    .filter(|(cid, c)| self.position(cid, c, &id).is_some())
                    .min_by_key(|(cid, _)| *cid != &s.active_comp_id)
                    .map(|(cid, _)| cid.clone())
                    .ok_or_else(|| missing(&id))?;
                let path = canonical(&control.target_path);
                let layer = guard!(cid, id, path);
                match control.domain {
                    OwnershipDomain::Compositor => {
                        if let Ok(t) = scalar(layer, path) {
                            t.default_value = serde_json::from_value(value.clone())?;
                        } else {
                            vector(layer, path)?.default_value =
                                serde_json::from_value(value.clone())?;
                        }
                        self.lock_gui(layer, path);
                    }
                    OwnershipDomain::Generator => {
                        if let Some(key) = path
                            .strip_prefix("smart_precomp.props.")
                            .or_else(|| path.strip_prefix("props."))
                        {
                            if self.blocked(layer, &format!("smart_precomp.props.{key}")) {
                                return Ok(false);
                            }
                            layer
                                .smart_precomp
                                .as_mut()
                                .ok_or_else(|| missing("smart_precomp"))?
                                .props
                                .insert(key.into(), value.clone());
                        } else {
                            if path != "text_spec.text" && self.blocked(layer, "text_spec.style") {
                                return Ok(false);
                            }
                            let text = layer
                                .text_spec
                                .as_mut()
                                .ok_or_else(|| missing("text_spec"))?;
                            match path {
                                "text_spec.text" => {
                                    text.text = serde_json::from_value(value.clone())?
                                }
                                "text_spec.font_size" => {
                                    text.font_size = serde_json::from_value(value.clone())?
                                }
                                "text_spec.color_rgba" => {
                                    text.color_rgba = serde_json::from_value(value.clone())?
                                }
                                _ => return Err(invalid("unknown generator path")),
                            }
                        }
                        self.refresh(s, &cid, &id)?;
                    }
                }
                s.essential_controls[index].value = value;
            }
            UpsertAsset { asset } => {
                if self.origin != CommandOrigin::Gui
                    && s.assets.contains_key(&asset.id)
                    && let Some((owner, path)) = self.owners
                        .get_or_insert_with(|| ProtectedAssets::from_scene(s))
                        .protected_asset_ref(&asset.id, None)
                {
                    self.skipped.push(format!("{owner}.{path}"));
                    return Ok(false);
                }
                s.assets.insert(asset.id.clone(), asset);
            }
        }
        Ok(true)
    }
    fn refresh(&mut self, s: &mut SceneIr, cid: &str, id: &str) -> Result<()> {
        let c = comp_mut(s, cid)?;
        let (w, h, fps, d) = (c.width, c.height, c.fps, c.duration_frames);
        let index = self.position(cid, c, id).ok_or_else(|| missing(id))?;
        let l = &mut c.layers[index];
        if let Some(spec) = &mut l.smart_precomp {
            spec.content_hash = spec.compute_content_hash(w, h, fps, d);
            if let Some(text) = &l.text_spec {
                spec.content_hash = hmac_proof(
                    "ourvideo",
                    "text",
                    &spec.content_hash,
                    &serde_json::to_string(text)?,
                );
            }
        }
        self.dirty.insert(id.into());
        Ok(())
    }
}
