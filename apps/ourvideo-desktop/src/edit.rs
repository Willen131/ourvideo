use super::*;
use egui::{Key, Modifiers};
use ourvideo_sync::SyncEngine;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum Prop {
    #[default]
    Position,
    Anchor,
    Scale,
    Rotation,
    Opacity,
}
pub const PROPS: [Prop; 5] = [
    Prop::Position,
    Prop::Anchor,
    Prop::Scale,
    Prop::Rotation,
    Prop::Opacity,
];
// Borrow the original sorted keys. Project a vector axis only for the key being edited.
#[derive(Clone, Copy)]
pub enum Track<'a> {
    Scalar(&'a AnimatedScalar),
    Vector(&'a AnimatedVec2, usize),
}
impl Track<'_> {
    pub fn len(self) -> usize {
        match self {
            Self::Scalar(t) => t.keyframes.len(),
            Self::Vector(t, _) => t.keyframes.len(),
        }
    }
    pub fn get(self, i: usize) -> Option<ScalarKeyframe> {
        match self {
            Self::Scalar(t) => t.keyframes.get(i).cloned(),
            Self::Vector(t, axis) => t.keyframes.get(i).map(|k| ScalarKeyframe {
                frame: k.frame,
                value: k.value[axis],
                interpolation: k.interpolation,
                in_tangent: k.in_tangent,
                out_tangent: k.out_tangent,
            }),
        }
    }
    pub fn partition(self, pred: impl Fn(i64) -> bool) -> usize {
        match self {
            Self::Scalar(t) => t.keyframes.partition_point(|k| pred(k.frame)),
            Self::Vector(t, _) => t.keyframes.partition_point(|k| pred(k.frame)),
        }
    }
    pub fn at(self, frame: i64) -> Option<ScalarKeyframe> {
        self.get(self.partition(|f| f < frame)).filter(|k| k.frame == frame)
    }
    pub fn nearest(self, x: impl Fn(i64) -> f32, target: f32) -> Option<usize> {
        let i = self.partition(|f| x(f) < target);
        [i.checked_sub(1), (i < self.len()).then_some(i)]
            .into_iter()
            .flatten()
            .min_by(|&a, &b| {
                let distance = |index| (x(self.get(index).unwrap().frame) - target).abs();
                distance(a).total_cmp(&distance(b))
            })
    }
    pub fn sample(self, t: f64, speed: bool) -> f64 {
        match (self, speed) {
            (Self::Scalar(a), false) => eval_scalar(a, t),
            (Self::Scalar(a), true) => eval_scalar_speed(a, t),
            (Self::Vector(a, axis), false) => eval_vec2(a, t)[axis],
            (Self::Vector(a, _), true) => eval_vec2_speed(a, t),
        }
    }
}
impl Prop {
    pub fn path(self) -> &'static str {
        match self {
            Self::Position => "transform.position",
            Self::Anchor => "transform.anchor",
            Self::Scale => "transform.scale",
            Self::Rotation => "transform.rotation",
            Self::Opacity => "transform.opacity",
        }
    }
    pub fn vector(self, l: &Layer) -> Option<&AnimatedVec2> {
        let t = &l.transform;
        match self {
            Self::Position => Some(&t.position),
            Self::Anchor => Some(&t.anchor),
            Self::Scale => Some(&t.scale),
            _ => None,
        }
    }
    pub fn track(self, l: &Layer, axis: usize) -> Track<'_> {
        match self {
            Self::Rotation => Track::Scalar(&l.transform.rotation),
            Self::Opacity => Track::Scalar(&l.transform.opacity),
            _ => Track::Vector(self.vector(l).unwrap(), axis),
        }
    }
    pub fn value(self, l: &Layer, f: i64) -> [f64; 2] {
        match self.track(l, 0) {
            Track::Scalar(a) => [eval_scalar(a, f as f64), 0.],
            Track::Vector(a, _) => eval_vec2(a, f as f64),
        }
    }
    pub fn set(self, c: &Composition, l: &Layer, f: i64, value: [f64; 2], key: bool) -> CommandOp {
        let a = self.track(l, 0);
        let old = a.at(f);
        let frame = (key || a.len() != 0).then_some(f);
        self.property_op(c, l, frame, value, old.as_ref())
    }
    pub fn key_op(
        self,
        c: &Composition,
        l: &Layer,
        index: usize,
        axis: usize,
        key: &ScalarKeyframe,
    ) -> CommandOp {
        let mut value = self
            .vector(l)
            .map_or([key.value, 0.], |v| v.keyframes[index].value);
        if self.vector(l).is_some() {
            value[axis] = key.value;
        }
        self.property_op(c, l, Some(key.frame), value, Some(key))
    }
    fn property_op(
        self,
        c: &Composition,
        l: &Layer,
        frame: Option<i64>,
        value: [f64; 2],
        old: Option<&ScalarKeyframe>,
    ) -> CommandOp {
        let interpolation = old.map(|k| k.interpolation);
        let in_tangent = old.map(|k| k.in_tangent);
        let out_tangent = old.map(|k| k.out_tangent);
        let (comp_id, layer_id, property_path) =
            (c.id.clone(), l.id.clone(), self.path().to_string());
        if self.vector(l).is_some() {
            CommandOp::SetVec2Property {
                comp_id,
                layer_id,
                property_path,
                value,
                frame,
                interpolation,
                in_tangent,
                out_tangent,
            }
        } else {
            CommandOp::SetScalarProperty {
                comp_id,
                layer_id,
                property_path,
                value: value[0],
                frame,
                interpolation,
                in_tangent,
                out_tangent,
            }
        }
    }
    // Set*Property upserts by frame. A time change must move the existing
    // key in one edit so the old frame doesn't survive as a second key.
    pub fn move_key(self, l: &mut Layer, index: usize, axis: usize, key: ScalarKeyframe) {
        l.property_locks
            .insert(self.path().into(), LockOwner::Human);
        let t = &mut l.transform;
        match self {
            Self::Rotation | Self::Opacity => {
                let track = if self == Self::Rotation {
                    &mut t.rotation
                } else {
                    &mut t.opacity
                };
                track.locked_by = Some(LockOwner::Human);
                track.keyframes[index] = key;
            }
            _ => {
                let v = match self {
                    Self::Anchor => &mut t.anchor,
                    Self::Position => &mut t.position,
                    _ => &mut t.scale,
                };
                v.locked_by = Some(LockOwner::Human);
                let k = &mut v.keyframes[index];
                k.frame = key.frame;
                k.value[axis] = key.value;
                k.interpolation = key.interpolation;
                k.in_tangent = key.in_tangent;
                k.out_tangent = key.out_tangent;
            }
        }
    }
}
pub fn commit(sync: &mut SyncEngine, mut ops: Vec<CommandOp>) -> Result<()> {
    if ops.len() == 1 {
        sync.apply_command(MutationOrigin::Gui, ops.remove(0))?;
    } else if !ops.is_empty() {
        sync.apply_batch(
            MutationOrigin::Gui,
            CommandBatch {
                batch_id: uid(),
                label: "Studio edit".into(),
                atomic: true,
                ops,
            },
        )?;
    }
    Ok(())
}
pub fn toggle_switch(layer: &mut Layer, path: &str) {
    let flag = match path {
        "enabled" => &mut layer.enabled,
        "solo" => &mut layer.solo,
        "shy" => &mut layer.shy,
        "locked" => &mut layer.locked,
        _ => return,
    };
    *flag = !*flag;
    if path == "locked" && !*flag {
        layer.property_locks.remove(path);
    } else {
        layer.property_locks.insert(path.into(), LockOwner::Human);
    }
}

// Only a trim outside the baked range needs a new generator specification.
fn extend_handles(c: &Composition, mut layer: Layer, path: &str) -> Vec<CommandOp> {
    let index = c.layers.iter().position(|l| l.id == layer.id);
    layer.property_locks.insert(path.into(), LockOwner::Human);
    vec![
        CommandOp::RemoveLayer {
            comp_id: c.id.clone(),
            layer_id: layer.id.clone(),
        },
        CommandOp::AddLayer {
            comp_id: c.id.clone(),
            layer: Box::new(layer),
            index,
        },
    ]
}
pub fn bounds(scene: &SceneIr, c: &Composition, l: &Layer) -> std::ops::Range<i64> {
    if let Some(a) = l
        .smart_precomp
        .as_ref()
        .and_then(|spec| spec.baked_asset_id.as_ref())
        .or(l.asset_id.as_ref())
        .and_then(|id| scene.assets.get(id))
        .filter(|a| a.kind == MediaAssetKind::PrebakedAlpha)
    {
        l.layer_frame_to_comp_frame(-(a.handle_before as i64))
            ..l.layer_frame_to_comp_frame(a.duration_frames + a.handle_after as i64)
    } else if let Some(spec) = &l.smart_precomp {
        l.layer_frame_to_comp_frame(-(spec.handle_before as i64))
            ..l.layer_frame_to_comp_frame(c.duration_frames + spec.handle_after as i64)
    } else {
        io::trim_window(l)
    }
}
pub fn timing(
    s: &SceneIr,
    c: &Composition,
    l: &Layer,
    frame: i64,
    end: bool,
    trim: bool,
) -> Vec<CommandOp> {
    let (mut a, mut b) = (l.in_frame, l.out_frame);
    let mut start_frame = None;
    if trim {
        if end {
            b = frame.max(a + 1)
        } else {
            a = frame.min(b - 1)
        }
    } else {
        let delta = frame - if end { b } else { a };
        a += delta;
        b += delta;
        start_frame = Some(l.start_frame + delta);
    }
    if a == l.in_frame && b == l.out_frame {
        return vec![];
    }
    if trim && l.smart_precomp.is_some() {
        let w = bounds(s, c, l);
        if a < w.start || b > w.end {
            let mut changed = l.clone();
            let spec = changed.smart_precomp.as_mut().unwrap();
            spec.handle_before = spec
                .handle_before
                .max((-l.comp_frame_to_layer_frame(a)).max(0) as u32);
            spec.handle_after = spec
                .handle_after
                .max((l.comp_frame_to_layer_frame(b) - c.duration_frames).max(0) as u32);
            changed.in_frame = a;
            changed.out_frame = b;
            return extend_handles(c, changed, if end { "out_frame" } else { "in_frame" });
        }
    }
    vec![CommandOp::SetLayerTiming {
        comp_id: c.id.clone(),
        layer_id: l.id.clone(),
        in_frame: (a != l.in_frame).then_some(a),
        out_frame: (b != l.out_frame).then_some(b),
        start_frame,
        media_in_frame: None,
    }]
}
#[derive(Default)]
pub struct Editor {
    pub selected: String,
    pub extra_layers: std::collections::HashSet<String>,
    pub frame: i64,
    pub reveal: bool,
    pub playing: bool,
    pub prop: Prop,
    pub axis: usize,
    pub keys: std::collections::BTreeSet<(Prop, i64)>,
    pub graph: bool,
    pub speed: bool,
    pub pen: bool,
    pub shy: bool,
}
impl Editor {
    pub fn select(&mut self, id: &str) {
        self.extra_layers.clear();
        if id != self.selected {
            self.keys.clear();
            self.selected = id.into();
            self.reveal = false;
        }
    }
    pub fn select_layer(&mut self,id:&str,additive:bool){
        if !additive { self.select(id); }
        else if self.selected!=id {
            if !self.selected.is_empty(){self.extra_layers.insert(self.selected.clone());}
            self.extra_layers.remove(id);
            self.keys.clear();
            self.selected=id.into();
        }
    }
    pub fn selected_layers<'a>(&self,c:&'a Composition)->Vec<&'a Layer>{
        c.layers.iter().filter(|l|l.id==self.selected||self.extra_layers.contains(&l.id)).collect()
    }
    pub fn ease_ops(&self,c:&Composition,mode:actions::EaseMode)->Vec<CommandOp>{
        use actions::EaseMode::*;
        let mut ops=vec![];
        let mut keys=self.keys.clone();
        if keys.is_empty(){keys.extend(PROPS.map(|p|(p,self.frame)));}
        for l in self.selected_layers(c).into_iter().filter(|l|!l.locked){
            for &(prop,f) in &keys{
                let track=prop.track(l,self.axis.min(1));
                let i=track.partition(|k|k<f);
                let Some(mut k)=track.get(i).filter(|k|k.frame==f) else {continue};
                k.interpolation=InterpolationKind::Bezier;
                match mode{
                    Linear=>k.interpolation=InterpolationKind::Linear,
                    Hold=>k.interpolation=InterpolationKind::Hold,
                    EasyEase=>apply_easy_ease_scalar(&mut k),
                    EasyEaseIn=>k.in_tangent=BezierHandle{dx:-0.75,dy:0.},
                    EasyEaseOut=>k.out_tangent=BezierHandle{dx:0.22,dy:0.},
                    AutoBezier=>{
                        let a=i.checked_sub(1).and_then(|i|track.get(i)).unwrap_or_else(||k.clone());
                        let b=track.get(i+1).unwrap_or_else(||k.clone());
                        let slope=(b.value-a.value)/(b.frame-a.frame).max(1) as f64;
                        let tangent=|other:&ScalarKeyframe,dx:f64|{
                            let dv=other.value-k.value;
                            let dy=if dv.abs()<1e-9{0.}else{dx*(slope*(other.frame-k.frame) as f64/dv).clamp(0.,3.)};
                            BezierHandle{dx,dy}
                        };
                        k.in_tangent=tangent(&a,-1./3.);
                        k.out_tangent=tangent(&b,1./3.);
                    }
                }
                ops.push(prop.key_op(c,l,i,self.axis.min(1),&k));
            }
        }
        ops
    }
    pub fn pick(&mut self, p: Prop, f: i64, extend: bool) {
        self.frame = f;
        self.prop = p;
        if !extend {
            self.keys.clear();
        }
        if !self.keys.remove(&(p, f)) {
            self.keys.insert((p, f));
        }
    }
    pub fn prune_keys(&mut self, c: &Composition) {
        if self.keys.is_empty() { return; }
        let layer = c.find_layer(&self.selected);
        self.keys.retain(|&(p, f)| layer.is_some_and(|l| p.track(l, 0).at(f).is_some()));
    }

    pub fn shortcut(
        &mut self,
        sync: &mut SyncEngine,
        cid: &str,
        key: Key,
        m: Modifiers,
        path: &Path,
    ) -> Result<()> {
        if m.ctrl || m.command {
            match key {
                Key::Z if !m.shift => {
                    sync.undo()?;
                }
                Key::Y | Key::Z => {
                    sync.redo()?;
                }
                Key::S => {
                    let mut s = sync.scene().clone();
                    s.active_comp_id = cid.into();
                    if let Some(parent) = path.parent() {
                        std::fs::create_dir_all(parent)?;
                    }
                    io::save_ovproj(&s, path)?;
                }
                _ => {}
            }
            return Ok(());
        }
        let scene = sync.snapshot();
        let Some(c) = scene.compositions.get(cid) else {
            return Ok(());
        };
        if matches!(key, Key::Space | Key::Num0) {
            self.playing = !self.playing;
            return Ok(());
        }
        let Some(l) = c.find_layer(&self.selected) else {
            return Ok(());
        };
        match key {
            Key::U => self.reveal = !self.reveal,
            Key::J | Key::K => {
                let tracks = PROPS.map(|p| p.track(l, 0));
                let f = if key == Key::J {
                    tracks.into_iter().filter_map(|t| {
                        let i = t.partition(|f| f < self.frame).checked_sub(1)?;
                        Some(t.get(i)?.frame)
                    }).max()
                } else {
                    tracks.into_iter().filter_map(|t| {
                        Some(t.get(t.partition(|f| f <= self.frame))?.frame)
                    }).min()
                };
                if let Some(f) = f {
                    self.frame = f;
                    self.keys.clear();
                }
            }
            Key::OpenBracket | Key::CloseBracket if !l.locked => commit(
                sync,
                timing(&scene, c, l, self.frame, key == Key::CloseBracket, m.alt),
            )?,
            Key::F9 if !l.locked => {
                commit(sync,self.ease_ops(c,actions::EaseMode::EasyEase))?;
            }
            _ => {}
        }
        Ok(())
    }
}
pub fn layer(c: &Composition, kind: LayerKind, template: Option<&Template>) -> Layer {
    let mut l = Layer::new_solid(
        uid(),
        format!("{kind:?} {}", c.layers.len() + 1),
        [0.12, 0.23, 0.27, 1.],
        c.duration_frames,
        c.width,
        c.height,
    );
    l.kind = kind;
    if kind != LayerKind::Solid {
        l.solid_color_rgba = None;
    }
    match kind {
        LayerKind::Text => l.text_spec = Some(TextSpec::default()),
        LayerKind::Shape => {
            l.shape_spec = Some(ShapeSpec {
                shape_kind: "rounded_rect".into(),
                size: [320., 180.],
                corner_radius: 24.,
                fill_rgba: [0.17, 0.83, 0.75, 1.],
                stroke_rgba: [0.; 4],
                stroke_width: 0.,
                vertices: vec![],
            })
        }
        LayerKind::SmartPrecomp => {
            let t = template.unwrap();
            l.name = t.name.clone();
            l.handle_before = 24;
            l.handle_after = 24;
            l.smart_precomp = Some(SmartPrecompSpec {
                engine: t.engine,
                template_id: t.template_id.clone(),
                source_path: None,
                props: t.default_props.clone(),
                content_hash: String::new(),
                quality_tier: QualityTier::Proxy,
                baked_asset_id: None,
                handle_before: 24,
                handle_after: 24,
                vector_fallback_lottie: t.vector_fallback_lottie,
            });
        }
        _ => {}
    }
    l
}
