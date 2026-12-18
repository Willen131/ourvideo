use super::*;
fn v(a: [f64; 2]) -> Vec2 {
    vec2(a[0] as f32, a[1] as f32)
}
fn pair(v: Vec2) -> [f64; 2] {
    [v.x as f64, v.y as f64]
}
fn apply(m: [f64; 6], p: Vec2) -> Vec2 {
    vec2(
        m[0] as f32 * p.x + m[2] as f32 * p.y,
        m[1] as f32 * p.x + m[3] as f32 * p.y,
    )
}
pub fn inverse(m: [f64; 6], d: Vec2) -> Vec2 {
    let [a, b, c, e, _, _] = m;
    let det = a * e - b * c;
    if det.abs() < 1e-8 {
        return Vec2::ZERO;
    }
    apply([e / det, -b / det, -c / det, a / det, 0., 0.], d)
}
pub fn move_layer(
    scene: &SceneIr,
    c: &Composition,
    l: &Layer,
    f: i64,
    prop: Prop,
    d: Vec2,
) -> Vec<CommandOp> {
    let mut value = v(prop.value(l, f));
    let mut ops = vec![];
    if prop == Prop::Anchor {
        let m = RenderEngine::eval_layer_transform(scene, l, f).matrix;
        value += inverse(m, d);
        ops = move_layer(scene, c, l, f, Prop::Position, d);
    } else {
        value += l
            .parent_id
            .as_ref()
            .and_then(|id| c.find_layer(id))
            .map_or(d, |p| {
                inverse(RenderEngine::eval_layer_transform(scene, p, f).matrix, d)
            });
    }
    ops.push(prop.set(c, l, f, pair(value), false));
    ops
}
pub fn new_mask(i: usize) -> MaskPath {
    MaskPath {
        id: uid(),
        name: format!("Mask {}", i + 1),
        mode: MaskMode::Add,
        inverted: false,
        feather_px: 0.,
        opacity: 1.,
        closed: false,
        vertices: vec![],
    }
}
pub fn mask_op(c: &Composition, l: &Layer, mask: MaskPath) -> CommandOp {
    CommandOp::UpsertMask {
        comp_id: c.id.clone(),
        layer_id: l.id.clone(),
        mask,
    }
}
fn handle(ui: &Ui, p: Pos2, id: impl std::hash::Hash) -> egui::Response {
    ui.interact(
        Rect::from_center_size(p, vec2(15., 15.)),
        ui.id().with(id),
        Sense::click_and_drag(),
    )
    .on_hover_cursor(egui::CursorIcon::Grab)
}
use crate::{
    ae_state::*,
    icons::{AeIcon, icon_button},
    theme::*,
};
use egui::{CursorIcon, Id, PointerButton as Mouse};

#[derive(Clone, Copy)]
pub enum Gesture {
    Move,
    Anchor,
    Rotate,
    Scale(Vec2),
}

// Preview edits never enter the shared undo stack or durable batch journal.
// Each command describes the complete new value (including both anchor tracks).
pub(crate) struct DragPreview {
    baseline: Arc<SceneIr>,
    scratch: ourvideo_sync::SyncEngine,
    layer: String,
    comp: String,
    frame: i64,
    tool: ActiveTool,
    pending: Vec<CommandOp>,
}

impl DragPreview {
    fn new(
        scene: &Arc<SceneIr>,
        comp: &str,
        layer: &str,
        frame: i64,
        tool: ActiveTool,
    ) -> Result<Self> {
        let config = ourvideo_sync::SyncConfig {
            max_history: 0,
            ..Default::default()
        };
        Ok(Self {
            baseline: scene.clone(),
            scratch: ourvideo_sync::SyncEngine::new((**scene).clone(), config)?,
            layer: layer.into(),
            comp: comp.into(),
            frame,
            tool,
            pending: vec![],
        })
    }
    fn update(&mut self, ops: Vec<CommandOp>) -> Result<()> {
        for op in &ops {
            self.scratch
                .apply_command(MutationOrigin::Gui, op.clone())?;
        }
        self.pending = ops;
        Ok(())
    }
    fn finish(self, sync: &mut ourvideo_sync::SyncEngine) -> Result<()> {
        if !std::ptr::eq(sync.scene(), self.baseline.as_ref()) {
            return Err(OurVideoError::InvalidScene(
                "Scene changed during drag".into(),
            ));
        }
        commit(sync, self.pending)
    }
}

impl Studio {
    fn preview_drag(&mut self, ui: &Ui, scene: &Arc<SceneIr>, ops: Vec<CommandOp>) {
        if self.drag_cancelled {
            return;
        }
        let update = || -> Result<()> {
            if self.preview.is_none() {
                self.preview = Some(DragPreview::new(
                    scene,
                    &self.cid,
                    &self.ed.selected,
                    self.ed.frame,
                    self.ae.active_tool,
                )?);
            }
            self.preview.as_mut().unwrap().update(ops)
        };
        if let Err(err) = update() {
            self.status = err.to_string();
            self.preview = None;
            self.drag_cancelled = true;
            self.invalidate_view();
        }
        ui.ctx().request_repaint();
    }

    /// Returns the editable scene and the view-only scene for this frame.
    pub(crate) fn preview_scene(
        &mut self,
        ctx: &egui::Context,
        scene: Arc<SceneIr>,
    ) -> (Arc<SceneIr>, Arc<SceneIr>) {
        let (down, released, cancel) = ctx.input(|i| {
            (
                i.pointer.primary_down(),
                i.pointer.primary_released(),
                i.key_pressed(Key::Escape) || !i.focused,
            )
        });
        if !down {
            self.drag_cancelled = false;
        }
        let Some(drag) = self.preview.as_ref() else {
            return (scene.clone(), scene);
        };
        let changed = !Arc::ptr_eq(&scene, &drag.baseline);
        let cancelled = changed
            || cancel
            || self.ed.playing
            || self.cid != drag.comp
            || self.ed.selected != drag.layer
            || self.ed.frame != drag.frame
            || self.ae.active_tool != drag.tool
            || self.dialog_open();
        if !cancelled && down && !released {
            return (scene, drag.scratch.snapshot());
        }
        let drag = self.preview.take().unwrap();
        self.drag = None;
        // Independent preview epochs can coincide with shared epochs on release.
        self.invalidate_view();
        if !cancelled && released {
            let mut sync = self.rt.sync.write();
            if let Err(err) = drag.finish(&mut sync) {
                self.status = err.to_string();
            }
            ctx.request_repaint();
            let scene = sync.snapshot();
            return (scene.clone(), scene);
        }
        self.drag_cancelled = down;
        if changed {
            self.status = "Scene changed during drag. Preview cancelled.".into();
        }
        (scene.clone(), scene)
    }
}

fn zoom_pan(center: Pos2, pt: Pos2, pan: Vec2, factor: f32) -> Vec2 {
    let offset = pt - center;
    offset - (offset - pan) * factor
}

fn overlays(p: &egui::Painter, r: Rect, o: ViewerOverlays) {
    let p = p.with_clip_rect(r.intersect(p.clip_rect()));
    if o.grid {
        for i in 1..16 {
            let k = i as f32 / 16.;
            let color = Color::from_white_alpha(if i % 4 == 0 { 82 } else { 35 });
            p.vline(r.left() + r.width() * k, r.y_range(), (1., color));
            p.hline(r.x_range(), r.top() + r.height() * k, (1., color));
        }
    }
    if o.safe_zones {
        for k in [0.8, 0.9] {
            p.rect_stroke(
                Rect::from_center_size(r.center(), r.size() * k),
                0.,
                (1., Color::from_white_alpha(160)),
                StrokeKind::Inside,
            );
        }
    }
    if o.guides {
        let guide = Color::from_rgb(35, 222, 234);
        p.vline(r.center().x, r.y_range(), (1., guide));
        p.hline(r.x_range(), r.center().y, (1., guide));
    }
    if o.view_3d {
        let q = p.clip_rect().left_bottom() + vec2(26., -25.);
        for (d, c, name) in [
            (Vec2::X, Color::LIGHT_RED, "X"),
            (-Vec2::Y, Color::LIGHT_GREEN, "Y"),
            (vec2(-0.6, 0.6), HOT_TEXT, "Z"),
        ] {
            p.line_segment([q, q + d * 19.], (1., c));
            p.text(
                q + d * 26.,
                Align2::CENTER_CENTER,
                name,
                FontId::monospace(10.),
                c,
            );
        }
    }
}

impl Studio {
    pub fn set_zoom(&mut self, z: f32) {
        self.zoom = z;
        self.pan = Vec2::ZERO;
    }
    fn zoom_at(&mut self, area: Rect, pt: Pos2, factor: f32) {
        self.zoom = (self.actual_zoom * factor).clamp(0.01, 32.);
        self.pan = zoom_pan(area.center(), pt, self.pan, self.zoom / self.actual_zoom);
        self.actual_zoom = self.zoom;
    }

    pub fn viewer(
        &mut self,
        ui: &mut Ui,
        s: &Arc<SceneIr>,
        c: &Composition,
        actions: &mut Vec<actions::UiAction>,
    ) {
        use ActiveTool::*;
        let (area, resp) = ui.allocate_exact_size(
            vec2(ui.available_width(), (ui.available_height() - 24.).max(1.)),
            Sense::click_and_drag(),
        );
        let size = vec2(c.width as f32, c.height as f32);
        let fit = ((area.width() - 24.) / size.x)
            .min((area.height() - 24.) / size.y)
            .max(0.01);
        self.actual_zoom = if self.zoom < 0. {
            fit.min(1.)
        } else if self.zoom == 0. {
            fit
        } else {
            self.zoom
        };
        let tool = self.ae.active_tool;
        let (space, shift, alt) =
            ui.input(|i| (i.key_down(Key::Space), i.modifiers.shift, i.modifiers.alt));
        let pan = tool == Hand || space || self.space_pan || resp.dragged_by(Mouse::Middle);
        if pan {
            resp.clone().on_hover_cursor(CursorIcon::Grab);
            if resp.dragged() {
                self.pan += resp.drag_delta();
                self.space_pan |= space;
                self.drag = None;
            }
        } else if tool == Zoom {
            resp.clone().on_hover_cursor(if alt {
                CursorIcon::ZoomOut
            } else {
                CursorIcon::ZoomIn
            });
            if resp.clicked()
                && let Some(pt) = resp.interact_pointer_pos()
            {
                self.zoom_at(area, pt, if alt { 0.5 } else { 2. });
            }
        }
        if resp.hovered()
            && let Some(pt) = resp.hover_pos()
        {
            let scroll = ui.input(|i| i.smooth_scroll_delta.y);
            if scroll.abs() > 0.01 {
                self.zoom_at(area, pt, (scroll * 0.003).exp())
            }
        }
        let z = self.actual_zoom;
        let r = Rect::from_center_size(area.center() + self.pan, size * z);
        let p = ui.painter_at(area);
        p.rect_filled(area, 0., BG_DEEP);
        p.rect_filled(r, 0., Color::BLACK);
        if self.ae.overlays.transparency_grid {
            let clip = r.intersect(area);
            let cp = p.with_clip_rect(clip);
            cp.rect_filled(clip, 0., Color::from_gray(70));
            for y in 0..(clip.height() / 12.).ceil() as i32 {
                for x in (y % 2..(clip.width() / 12.).ceil() as i32).step_by(2) {
                    cp.rect_filled(
                        Rect::from_min_size(
                            clip.min + vec2(x as f32 * 12., y as f32 * 12.),
                            Vec2::splat(12.),
                        ),
                        0.,
                        Color::from_gray(100),
                    );
                }
            }
        }
        if let Some(tex) = &self.texture {
            p.image(
                *tex,
                r,
                Rect::from_min_max(Pos2::ZERO, pos2(1., 1.)),
                Color::WHITE,
            );
        }

        overlays(&p, r, self.ae.overlays);
        self.ae.info_pixel = InfoPixelSample::default();
        if let Some(pt) = ui
            .ctx()
            .pointer_hover_pos()
            .filter(|q| area.contains(*q) && r.contains(*q) && ui.rect_contains_pointer(area))
        {
            let q = (pt - r.min) / z;
            self.ae.info_pixel = InfoPixelSample {
                comp_pos: Some(q.into()),
                rgba: self
                    .rt
                    .engine
                    .sample_pixel_approx(s, &c.id, self.ed.frame, q.x, q.y),
            };
            if ui.input(|i| i.pointer.primary_released())
                && let Some(payload) = self.ae.drag_payload.take()
            {
                use actions::UiAction;
                match &payload {
                    DragPayload::SmartTemplate(id) => {
                        if let Some(t) = self.templates.iter().find(|t| t.template_id == *id) {
                            actions.push(UiAction::AddLayer {
                                kind: LayerKind::SmartPrecomp,
                                template: Some(t.clone()),
                            });
                        }
                    }
                    DragPayload::Asset(id) => actions.push(UiAction::AddMedia(id.clone())),
                    _ => {
                        if let Some(effect) =
                            effect_controls_panel::resolve_effect(&payload, &self.rt.plugins)
                        {
                            actions.push(UiAction::AddEffectToLayer {
                                layer_id: self.ed.selected.clone(),
                                effect,
                            });
                        }
                    }
                }
            }
        }
        if !pan
            && matches!(tool, Shape | Text)
            && let Some(start) = ui
                .input(|i| i.pointer.press_origin())
                .filter(|pt| r.contains(*pt))
            && let Some(pt) = resp.interact_pointer_pos()
        {
            let bounds = Rect::from_two_pos(start, pt);
            if resp.dragged_by(Mouse::Primary) {
                p.rect_stroke(bounds, 0., (1., FOCUS_BLUE), StrokeKind::Inside);
            }
            if resp.drag_stopped_by(Mouse::Primary) || resp.clicked() {
                let mut l = layer(
                    c,
                    if tool == Shape {
                        LayerKind::Shape
                    } else {
                        LayerKind::Text
                    },
                    None,
                );
                l.transform.position.default_value = pair((bounds.center() - r.min) / z);
                if bounds.size().min_elem() > 2. {
                    if let Some(sh) = &mut l.shape_spec {
                        sh.size = (bounds.size() / z).into();
                        sh.corner_radius = 0.;
                    }
                    if let Some(t) = &mut l.text_spec {
                        t.font_size = (bounds.height() / z).clamp(4., 1024.);
                    }
                }
                self.insert_layer(s, c, l);
            }
        }
        if !resp.dragged_by(Mouse::Primary) {
            self.drag = None;
        }
        if let Some(l) = c
            .find_layer(&self.ed.selected)
            .filter(|l| !l.locked && !self.ed.playing && l.is_active_at_frame(self.ed.frame))
        {
            let old = ui.clip_rect();
            ui.set_clip_rect(old.intersect(area));
            let f = self.ed.frame;
            let t = RenderEngine::eval_layer_transform(s, l, f);
            let m = t.matrix;
            let origin = r.min + vec2(m[4] as f32, m[5] as f32) * z;
            let screen = |q| origin + apply(m, q) * z;
            let source = l
                .asset_id
                .as_ref()
                .and_then(|id| s.assets.get(id))
                .map(|a| vec2(a.width as f32, a.height as f32))
                .unwrap_or(size);
            if tool == Pen && !pan {
                let idx = self.mask_index.min(l.masks.len().saturating_sub(1));
                let mask = l.masks.get(idx);
                let vertices = mask.map_or(&[][..], |m| m.vertices.as_slice());
                let closed = mask.is_some_and(|m| m.closed);
                let mut changed = None;
                let copy = || mask.cloned().unwrap_or_else(|| new_mask(idx));
                let point = |a| screen(v(a) - source * 0.5);
                let n = vertices.len();
                for i in 0..n {
                    let a = &vertices[i];
                    let b = &vertices[(i + 1) % n];
                    if i + 1 < n || closed {
                        p.add(egui::epaint::CubicBezierShape::from_points_stroke(
                            [
                                point(a.pos),
                                point(a.pos) + apply(m, v(a.out_handle)) * z,
                                point(b.pos) + apply(m, v(b.in_handle)) * z,
                                point(b.pos),
                            ],
                            false,
                            Color::TRANSPARENT,
                            Stroke::new(1.6_f32, HOT_TEXT),
                        ));
                    }
                }
                for (i, a) in vertices.iter().enumerate() {
                    let center = point(a.pos);
                    for (j, h) in [a.in_handle, a.out_handle].into_iter().enumerate() {
                        let endpoint = center + apply(m, v(h)) * z;
                        p.line_segment([center, endpoint], (1., TEXT_DIM));
                        p.circle_filled(endpoint, 3.5, HOT_TEXT);
                        let response = handle(ui, endpoint, ("tangent", i, j));
                        if response.dragged_by(Mouse::Primary)
                            && response.drag_delta() != Vec2::ZERO
                        {
                            let vertex = &mut changed.get_or_insert_with(copy).vertices[i];
                            let moved = pair(v(h) + inverse(m, response.drag_delta() / z));
                            if j == 0 {
                                vertex.in_handle = moved;
                            } else {
                                vertex.out_handle = moved;
                            }
                        }
                    }
                    p.circle_filled(center, 4.5, FOCUS_BLUE);
                    let response = handle(ui, center, ("vertex", i));
                    if response.dragged_by(Mouse::Primary) && response.drag_delta() != Vec2::ZERO {
                        changed.get_or_insert_with(copy).vertices[i].pos =
                            pair(v(a.pos) + inverse(m, response.drag_delta() / z));
                    }
                    if i == 0 && n >= 3 && response.clicked() {
                        changed.get_or_insert_with(copy).closed = true;
                    }
                }
                if !closed
                    && !changed.as_ref().is_some_and(|m| m.closed)
                    && resp.clicked()
                    && let Some(q) = resp.interact_pointer_pos().filter(|q| r.contains(*q))
                {
                    let pos = pair(inverse(m, (q - origin) / z) + source * 0.5);
                    let dx = 25. / z as f64;
                    changed.get_or_insert_with(copy).vertices.push(MaskVertex {
                        pos,
                        in_handle: [-dx, 0.],
                        out_handle: [dx, 0.],
                    });
                }
                if let Some(mask) = changed {
                    let op = mask_op(c, l, mask);
                    if ui.input(|i| i.pointer.primary_down()) {
                        self.preview_drag(ui, s, vec![op]);
                    } else {
                        self.op(s, op);
                    }
                }
            } else {
                let half = if let Some(sh) = &l.shape_spec {
                    Vec2::from(sh.size) * 0.5
                } else if let Some(t) = &l.text_spec {
                    vec2(
                        (t.text.chars().count() as f32 * t.font_size * 0.26).min(size.x * 0.5),
                        t.font_size * 0.55,
                    )
                } else {
                    source * 0.5
                };
                if tool == Puppet && !pan {
                    resp.clone().on_hover_cursor(CursorIcon::Crosshair);
                    let id = ui.id().with(("puppet-pin", &s.project_id, &c.id, &l.id));
                    if resp.clicked()
                        && let Some(pt) = resp.interact_pointer_pos().filter(|pt| r.contains(*pt))
                    {
                        let local = inverse(m, (pt - origin) / z);
                        if local.x.abs() <= half.x && local.y.abs() <= half.y {
                            ui.data_mut(|data| data.insert_temp(id, local));
                        }
                    }
                    if let Some(local) = ui.data(|data| data.get_temp::<Vec2>(id)) {
                        let pin = screen(local);
                        p.circle(pin, 6., BG_DEEP, (1.5, KEY_YELLOW));
                        p.circle_filled(pin, 2.5, KEY_YELLOW);
                    }
                }
                let label = self.ae.layer_flags_mut(l).label.color();
                let dirs = [
                    vec2(-1., -1.),
                    vec2(0., -1.),
                    vec2(1., -1.),
                    Vec2::X,
                    vec2(1., 1.),
                    Vec2::Y,
                    vec2(-1., 1.),
                    -Vec2::X,
                ];
                let points = dirs.map(|d| screen(d * half));
                let pivot = screen(v(t.anchor));
                for i in (0..8).step_by(2) {
                    p.line_segment([points[i], points[(i + 2) % 8]], (1., label));
                }
                for q in points {
                    p.rect(
                        Rect::from_center_size(q, Vec2::splat(5.)),
                        0.,
                        BG_DEEP,
                        (1., label),
                        StrokeKind::Inside,
                    );
                }
                p.circle_stroke(pivot, 5., (1., label));
                for d in [Vec2::X, Vec2::Y] {
                    p.line_segment([pivot - d * 9., pivot + d * 9.], (1., label));
                }
                let hit = |pt: Pos2| {
                    let local = inverse(m, (pt - origin) / z);
                    let inside = local.x.abs() <= half.x && local.y.abs() <= half.y;
                    match tool {
                        PanBehind if pt.distance(pivot) <= 12. => Some(Gesture::Anchor),
                        Rotate if inside => Some(Gesture::Rotate),
                        Select => {
                            if let Some(i) = points.iter().position(|q| pt.distance(*q) <= 5.) {
                                Some(Gesture::Scale(dirs[i]))
                            } else if inside {
                                Some(Gesture::Move)
                            } else if points.iter().step_by(2).any(|q| pt.distance(*q) < 19.) {
                                Some(Gesture::Rotate)
                            } else {
                                None
                            }
                        }
                        _ => None,
                    }
                };
                if !pan {
                    if let Some(g) = resp.hover_pos().and_then(hit) {
                        resp.clone().on_hover_cursor(match g {
                            Gesture::Move => CursorIcon::Move,
                            Gesture::Scale(d) if d.x == 0. => CursorIcon::ResizeVertical,
                            Gesture::Scale(d) if d.y == 0. => CursorIcon::ResizeHorizontal,
                            Gesture::Scale(d) if d.x * d.y > 0. => CursorIcon::ResizeNwSe,
                            Gesture::Scale(_) => CursorIcon::ResizeNeSw,
                            _ => CursorIcon::Crosshair,
                        });
                    }
                    if resp.drag_started_by(Mouse::Primary) {
                        self.drag = ui.input(|i| i.pointer.press_origin()).and_then(hit);
                    }
                    if let Some(g) = self.drag
                        && let Some(pt) = resp.interact_pointer_pos()
                        && resp.drag_delta() != Vec2::ZERO
                    {
                        let d = resp.drag_delta();
                        match g {
                            Gesture::Move | Gesture::Anchor => self.preview_drag(
                                ui,
                                s,
                                move_layer(
                                    s,
                                    c,
                                    l,
                                    f,
                                    if matches!(g, Gesture::Move) {
                                        Prop::Position
                                    } else {
                                        Prop::Anchor
                                    },
                                    d / z,
                                ),
                            ),
                            Gesture::Rotate => {
                                let parent =
                                    l.parent_id.as_ref().and_then(|id| c.find_layer(id)).map(
                                        |parent| {
                                            RenderEngine::eval_layer_transform(s, parent, f).matrix
                                        },
                                    );
                                let angle = |d| parent.map_or(d, |m| inverse(m, d)).angle();
                                let delta = egui::emath::normalized_angle(
                                    angle(pt - pivot) - angle(pt - d - pivot),
                                );
                                self.preview_drag(
                                    ui,
                                    s,
                                    vec![Prop::Rotation.set(
                                        c,
                                        l,
                                        f,
                                        [t.rotation + delta.to_degrees() as f64, 0.],
                                        false,
                                    )],
                                );
                            }
                            Gesture::Scale(dir) => {
                                let arm = dir * half - v(t.anchor);
                                let local = inverse(m, d / z);
                                let k = |axis: usize| {
                                    if dir[axis] != 0. && arm[axis].abs() > 0.001 {
                                        1. + local[axis] / arm[axis]
                                    } else {
                                        1.
                                    }
                                };
                                let mut factor = vec2(k(0), k(1));
                                if shift {
                                    let radial = apply(m, arm * dir.abs()) * z;
                                    factor = Vec2::splat(
                                        1. + d.dot(radial) / radial.length_sq().max(0.001),
                                    );
                                }
                                self.preview_drag(
                                    ui,
                                    s,
                                    vec![Prop::Scale.set(
                                        c,
                                        l,
                                        f,
                                        pair(v(t.scale) * factor.max(Vec2::splat(0.001))),
                                        false,
                                    )],
                                );
                            }
                        }
                    }
                }
            }
            ui.set_clip_rect(old);
        }
        self.viewer_bar(ui, c);
    }

    fn viewer_bar(&mut self, ui: &mut Ui, c: &Composition) {
        let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 24.), Sense::hover());
        let mut bar = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(r.shrink2(vec2(5., 1.)))
                .layout(egui::Layout::left_to_right(egui::Align::Center)),
        );
        let ui = &mut bar;
        ui.set_clip_rect(ui.clip_rect().intersect(r));
        ui.painter().rect_filled(r, 0., PANEL_HEADER);
        ui.painter()
            .hline(r.x_range(), r.top() + 0.5, (1., SPLITTER));
        ui.spacing_mut().item_spacing.x = 3.;
        ui.spacing_mut().button_padding = vec2(3., 1.);
        ui.spacing_mut().interact_size.y = 18.;
        ComboBox::from_id_salt("zoom")
            .width(65.)
            .selected_text(format!("{:.1}%", 100. * self.actual_zoom))
            .show_ui(ui, |ui| {
                for (name, z) in [
                    ("Fit", 0.),
                    ("Fit up to 100%", -1.),
                    ("25%", 0.25),
                    ("50%", 0.5),
                    ("100%", 1.),
                    ("200%", 2.),
                    ("400%", 4.),
                ] {
                    if ui.selectable_label(self.zoom == z, name).clicked() {
                        self.set_zoom(z)
                    }
                }
            });
        let res = &mut self.ae.preview_resolution;
        ComboBox::from_id_salt("resolution")
            .width(66.)
            .selected_text(res.label())
            .show_ui(ui, |ui| {
                use PreviewResolution::*;
                for opt in [Full, Half, Third, Quarter] {
                    ui.selectable_value(res, opt, opt.label());
                }
            });
        let o = &mut self.ae.overlays;
        if icon_button(
            ui,
            20.,
            AeIcon::FastPreviewBolt,
            o.fast_preview_adaptive,
            FOCUS_BLUE,
            "Adaptive resolution while dragging",
        )
        .clicked()
        {
            o.fast_preview_adaptive ^= true;
        }
        if icon_button(
            ui,
            20.,
            AeIcon::TransparencyGrid,
            o.transparency_grid,
            FOCUS_BLUE,
            "Transparency Grid",
        )
        .clicked()
        {
            o.transparency_grid ^= true;
        }
        let guides = icon_button(
            ui,
            20.,
            AeIcon::SafeGuides,
            o.grid || o.guides || o.safe_zones,
            FOCUS_BLUE,
            "Grid and Guide Options",
        );
        let id = guides.id.with("popup");
        if guides.clicked() {
            ui.memory_mut(|m| m.toggle_popup(id));
        }
        egui::popup_below_widget(
            ui,
            id,
            &guides,
            egui::PopupCloseBehavior::CloseOnClickOutside,
            |ui| {
                ui.checkbox(&mut o.safe_zones, "Title / Action Safe");
                ui.checkbox(&mut o.grid, "Grid");
                ui.checkbox(&mut o.guides, "Guides");
                ui.checkbox(&mut o.view_3d, "3D Axis");
            },
        );
        let narrow = r.width() < 535.;
        ComboBox::from_id_salt("camera")
            .width(if narrow { 55. } else { 112. })
            .selected_text(if narrow && self.camera == "Active Camera" {
                "Active"
            } else {
                self.camera
            })
            .show_ui(ui, |ui| {
                for name in ["Active Camera", "Front", "Top"] {
                    if ui.selectable_value(&mut self.camera, name, name).changed() {
                        o.view_3d = name != "Active Camera";
                    }
                }
            });
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let ms = self.last_render_ms;
            if ui.available_width() > 192. {
                ui.colored_label(
                    if ms <= 16.6 { RAM_GREEN } else { TEXT_DIM },
                    format!("{ms:.1} ms"),
                );
            }
            if ui.available_width() > 139. {
                ui.label(
                    egui::RichText::new(format!("F {:04}", self.ed.frame))
                        .color(TEXT_DIM)
                        .monospace(),
                );
            }
            scrub::scrub_timecode(
                ui,
                Id::new("viewer-time"),
                &mut self.ed.frame,
                c.fps.to_f64(),
                (c.duration_frames - 1).max(0),
            );
        });
    }
}
pub fn timecode(c: &Composition, f: i64) -> String {
    let rate = (c.fps.to_f64().round() as i64).max(1);
    let s = f / rate;
    format!(
        "{:02}:{:02}:{:02}:{:02}",
        s / 3600,
        s / 60 % 60,
        s % 60,
        f % rate
    )
}

#[cfg(test)]
mod preview_tests {
    use super::*;
    use ourvideo_sync::{SyncConfig, SyncEngine};

    fn setup(tool: ActiveTool) -> (SyncEngine, DragPreview) {
        let mut scene = starter();
        let c = scene.active_comp_mut().unwrap();
        let mut mask = new_mask(0);
        mask.vertices.push(MaskVertex {
            pos: [4., 5.],
            in_handle: [-1., 0.],
            out_handle: [1., 0.],
        });
        c.layers[0].masks.push(mask);
        let engine = SyncEngine::new(scene, SyncConfig::new(cache().join(uid()))).unwrap();
        let c = engine.scene().active_comp().unwrap();
        let preview =
            DragPreview::new(&engine.snapshot(), &c.id, &c.layers[0].id, 65, tool).unwrap();
        (engine, preview)
    }

    #[test]
    fn anchor_drag_previews_both_tracks_and_undoes_once() {
        let (mut engine, mut preview) = setup(ActiveTool::PanBehind);
        let before = engine.snapshot();
        for _ in 0..4 {
            let scene = preview.scratch.snapshot();
            let c = scene.active_comp().unwrap();
            preview
                .update(move_layer(
                    &scene,
                    c,
                    &c.layers[0],
                    65,
                    Prop::Anchor,
                    vec2(2., 3.),
                ))
                .unwrap();
            assert!(Arc::ptr_eq(&engine.snapshot(), &before));
        }
        let expected = preview.scratch.scene().active_comp().unwrap().layers[0].clone();
        assert_eq!(expected.transform.anchor.default_value, [8., 12.]);
        preview.finish(&mut engine).unwrap();
        assert_eq!(engine.scene().active_comp().unwrap().layers[0], expected);
        assert_eq!(engine.undo().unwrap().remaining_undo, 0);
        assert_eq!(
            engine.scene().active_comp().unwrap(),
            before.active_comp().unwrap()
        );
    }

    #[test]
    fn pen_drag_is_atomic_and_cannot_replace_intervening_edits() {
        for concurrent in [false, true] {
            let (mut engine, mut preview) = setup(ActiveTool::Pen);
            let before = engine.snapshot();
            let c = before.active_comp().unwrap();
            let l = &c.layers[0];
            let mut mask = l.masks[0].clone();
            for x in [2., 4., 8.] {
                mask.vertices[0].out_handle[0] = x;
                preview.update(vec![mask_op(c, l, mask.clone())]).unwrap();
            }
            if concurrent {
                engine
                    .edit_gui_layer(&c.id, &l.id, |l| l.name = "External".into())
                    .unwrap();
                assert!(preview.finish(&mut engine).is_err());
                let current = &engine.scene().active_comp().unwrap().layers[0];
                assert_eq!(current.name, "External");
                assert_eq!(current.masks, l.masks);
            } else {
                preview.finish(&mut engine).unwrap();
                assert_eq!(
                    engine.scene().active_comp().unwrap().layers[0].masks[0],
                    mask
                );
            }
            assert_eq!(engine.undo().unwrap().remaining_undo, 0);
            assert_eq!(
                engine.scene().active_comp().unwrap(),
                before.active_comp().unwrap()
            );
        }
    }
}
