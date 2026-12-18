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
impl Studio {
    pub fn viewer(&mut self, ui: &mut Ui, s: &Arc<SceneIr>, c: &Composition) {
        ui.horizontal(|ui| {
            ui.strong("Composition");
            ui.weak(&c.name);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.monospace(format!("{:.1} ms", self.ms));
                ui.separator();
                ui.colored_label(
                    TEAL,
                    format!("{:.1} fps", if self.ed.playing { self.fps } else { 0. }),
                );
            });
        });
        ui.separator();
        let (area, resp) = ui.allocate_exact_size(
            vec2(ui.available_width(), (ui.available_height() - 36.).max(40.)),
            Sense::click_and_drag(),
        );
        let size = vec2(c.width as f32, c.height as f32);
        if resp.hovered() {
            let scroll = ui.input(|i| i.smooth_scroll_delta.y);
            if scroll.abs() > 0.01 {
                self.zoom = (self.actual_zoom * (scroll * 0.003).exp()).clamp(0.03, 8.);
            }
        }
        if resp.dragged_by(egui::PointerButton::Middle) {
            self.pan += resp.drag_delta();
        }
        let z = if self.zoom == 0. {
            ((area.width() - 28.) / size.x)
                .min((area.height() - 38.) / size.y)
                .max(0.01)
        } else {
            self.zoom
        };
        self.actual_zoom = z;
        self.render(ui.ctx(), s, c);
        let r = Rect::from_center_size(area.center() + self.pan, size * z);
        let p = ui.painter().with_clip_rect(area);
        p.rect_filled(area, 0., Color::from_rgb(11, 13, 17));
        p.rect_stroke(area, 0., Stroke::new(1.0_f32, LINE), StrokeKind::Inside);
        p.rect_filled(r, 0., Color::BLACK);
        if self.check {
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
                tex.id(),
                r,
                Rect::from_min_max(Pos2::ZERO, pos2(1., 1.)),
                Color::WHITE,
            );
        }
        if let Some(l) = c
            .find_layer(&self.ed.selected)
            .filter(|l| !l.locked && !self.ed.playing)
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
            if self.ed.pen {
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
                            Stroke::new(1.6_f32, TEAL),
                        ));
                    }
                }
                for (i, a) in vertices.iter().enumerate() {
                    let center = point(a.pos);
                    for (j, h) in [a.in_handle, a.out_handle].into_iter().enumerate() {
                        let endpoint = center + apply(m, v(h)) * z;
                        p.line_segment([center, endpoint], (1., DIM));
                        p.circle_filled(endpoint, 3.5, TEAL);
                        let response = handle(ui, endpoint, ("tangent", i, j));
                        if response.dragged() {
                            let vertex = &mut changed.get_or_insert_with(copy).vertices[i];
                            let moved = pair(v(h) + inverse(m, response.drag_delta() / z));
                            if j == 0 {
                                vertex.in_handle = moved;
                            } else {
                                vertex.out_handle = moved;
                            }
                        }
                    }
                    p.circle_filled(center, 4.5, GOLD);
                    let response = handle(ui, center, ("vertex", i));
                    if response.dragged() {
                        changed.get_or_insert_with(copy).vertices[i].pos =
                            pair(v(a.pos) + inverse(m, response.drag_delta() / z));
                    }
                    if i == 0 && n >= 3 && response.clicked() {
                        changed.get_or_insert_with(copy).closed = true;
                    }
                }
                if !closed && !changed.as_ref().is_some_and(|m| m.closed)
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
                    self.op(s, mask_op(c, l, mask));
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
                let corners = [vec2(-1., -1.), vec2(1., -1.), vec2(1., 1.), vec2(-1., 1.)]
                    .map(|q| screen(q * half));
                let pivot = screen(v(t.anchor));
                let top = corners[0].lerp(corners[1], 0.5);
                let knob = top + (top - origin).normalized() * 24.;
                let outline = Stroke::new(1.0_f32, GOLD.gamma_multiply(0.77));
                for i in 0..4 {
                    p.line_segment([corners[i], corners[(i + 1) % 4]], outline);
                }
                p.line_segment([top, knob], (1., GOLD));
                p.circle_stroke(knob, 5., (1.5, GOLD));
                let rot = handle(ui, knob, "rotation").on_hover_text("Rotation");
                if rot.dragged()
                    && let Some(pt) = rot.interact_pointer_pos()
                {
                    let delta = egui::emath::normalized_angle(
                        (pt - pivot).angle() - (pt - rot.drag_delta() - pivot).angle(),
                    );
                    self.op(
                        s,
                        Prop::Rotation.set(
                            c,
                            l,
                            f,
                            [t.rotation + delta.to_degrees() as f64, 0.],
                            false,
                        ),
                    );
                }
                for (i, q) in corners.into_iter().enumerate() {
                    p.rect_filled(Rect::from_center_size(q, Vec2::splat(7.)), 0., GOLD);
                    let scale = handle(ui, q, ("scale", i)).on_hover_text("Scale");
                    if scale.dragged()
                        && let Some(pt) = scale.interact_pointer_pos()
                    {
                        let k = (pt - pivot).length() / (q - pivot).length().max(0.1);
                        self.op(
                            s,
                            Prop::Scale.set(
                                c,
                                l,
                                f,
                                t.scale.map(|a| a * k.max(0.001) as f64),
                                false,
                            ),
                        );
                    }
                }
                p.circle_stroke(pivot, 6., (1.5, GOLD));
                for d in [Vec2::X, Vec2::Y] {
                    p.line_segment([pivot - d * 10., pivot + d * 10.], (1., GOLD));
                }
                let anchor = handle(ui, pivot, "anchor").on_hover_text("Anchor");
                if anchor.dragged() {
                    self.send(
                        s,
                        move_layer(s, c, l, f, Prop::Anchor, anchor.drag_delta() / z),
                    );
                }
                if resp.dragged_by(egui::PointerButton::Primary) {
                    self.send(
                        s,
                        move_layer(s, c, l, f, Prop::Position, resp.drag_delta() / z),
                    );
                }
            }
            ui.set_clip_rect(old);
        }
        ui.horizontal(|ui| {
            if ui.selectable_label(self.zoom == 0., "Fit").clicked() {
                self.zoom = 0.;
                self.pan = Vec2::ZERO;
            }
            if ui.button("100%").clicked() {
                self.zoom = 1.;
                self.pan = Vec2::ZERO;
            }
            for (name, k) in [("−", 0.8), ("+", 1.25)] {
                if ui.button(name).clicked() {
                    self.zoom = (z * k).clamp(0.03, 8.);
                }
            }
            ui.monospace(format!("{:.0}%", 100. * z));
            ui.toggle_value(&mut self.check, "Alpha grid");
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.colored_label(GOLD, timecode(c, self.ed.frame));
                ui.monospace(format!("F {:04}", self.ed.frame));
            });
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
