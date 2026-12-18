use super::*;
fn handle_dx(incoming: bool, dx: f64) -> f64 {
    if incoming {
        dx.clamp(-1., -1e-3)
    } else {
        dx.clamp(1e-3, 1.)
    }
}

pub(super) fn speed_handle(incoming: bool, dx: f64, speed: f64, rate: f64) -> BezierHandle {
    let dx = handle_dx(incoming, dx);
    BezierHandle {
        dx,
        dy: speed * dx / rate,
    }
}

pub(super) fn human_badge(l: &Layer) -> bool {
    l.property_locks.values().any(|o| *o == LockOwner::Human)
        || PROPS.iter().any(|p| l.is_property_human_locked(p.path()))
        || l.effects
            .iter()
            .any(|e| e.locked_by == Some(LockOwner::Human))
}

// Reserve space for pre/post handles even when the clip fills the composition.
pub(super) fn timeline_span(s: &SceneIr, c: &Composition) -> std::ops::Range<i64> {
    c.layers
        .iter()
        .filter(|l| l.smart_precomp.is_some())
        .fold(0..c.duration_frames, |span, l| {
            let w = bounds(s, c, l);
            span.start.min(w.start)..span.end.max(w.end)
        })
}
fn mark(p: &egui::Painter, q: Pos2, kind: InterpolationKind, selected: bool) {
    let col = if selected { GOLD } else { INK };
    let d = if selected { 6. } else { 4. };
    let stroke = Stroke::new(1.0_f32, BG);
    match kind {
        InterpolationKind::Hold => {
            p.rect(qrect(q, d), 0., col, stroke, StrokeKind::Inside);
        }
        InterpolationKind::Linear => {
            p.add(egui::Shape::convex_polygon(
                vec![
                    q - Vec2::Y * d,
                    q + Vec2::X * d,
                    q + Vec2::Y * d,
                    q - Vec2::X * d,
                ],
                col,
                stroke,
            ));
        }
        InterpolationKind::Bezier => {
            for sign in [-1., 1.] {
                p.add(egui::Shape::convex_polygon(
                    vec![q, q + vec2(sign * d, -d), q + vec2(sign * d, d)],
                    col,
                    stroke,
                ));
            }
        }
    }
}
fn qrect(q: Pos2, d: f32) -> Rect {
    Rect::from_center_size(q, Vec2::splat(d * 2.))
}
fn combo<T: Copy + PartialEq + std::fmt::Debug>(
    ui: &mut Ui,
    id: &str,
    v: &mut T,
    items: &[T],
    width: f32,
) -> bool {
    let old = *v;
    let label = format!("{v:?}");
    ui.scope(|ui| {
        soften_combo_visuals(ui);
        ComboBox::from_id_salt(id)
            .width(width)
            .truncate()
            .selected_text(Text::new(label).color(INK))
            .show_ui(ui, |ui| {
                for &item in items {
                    ui.selectable_value(v, item, format!("{item:?}"));
                }
            });
    });
    old != *v
}
fn soften_combo_visuals(ui: &mut Ui) {
    let w = &mut ui.visuals_mut().widgets;
    w.inactive.fg_stroke.color = CHEVRON;
    w.inactive.weak_bg_fill = Color::from_rgb(31, 35, 44);
    w.inactive.bg_stroke = Stroke::new(1.0_f32, Color::from_rgb(46, 53, 66));
    w.hovered.fg_stroke.color = MUTED;
    w.open.fg_stroke.color = INK;
}
fn source<'a>(ui: &mut Ui, c: &'a Composition, l: &'a Layer) -> Option<&'a str> {
    let mut current = l.parent_id.as_deref();
    let active_name = current
        .and_then(|id| c.find_layer(id))
        .map(|l| l.name.as_str());
    let text_col = if active_name.is_some() { INK } else { DIM };
    ui.scope(|ui| {
        soften_combo_visuals(ui);
        ComboBox::from_id_salt("parent")
            .width(77.)
            .truncate()
            .selected_text(Text::new(active_name.unwrap_or("None")).color(text_col))
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut current, None, "None");
                for dest in &c.layers {
                    if dest.id != l.id {
                        ui.selectable_value(&mut current, Some(dest.id.as_str()), &dest.name);
                    }
                }
            });
    });
    current
}
#[derive(Clone, Copy, PartialEq)]
struct Target {
    key: usize,
    incoming: Option<bool>,
}

#[derive(Default)]
pub(super) struct CurveCache {
    layout: Option<(egui::Id, Rect, f32, f64, f64)>,
    samples: Vec<f64>,
    path: egui::epaint::tessellator::Path,
    mesh: Arc<egui::Mesh>,
    points: Vec<(Pos2, Target)>,
    active: Option<Target>,
}

impl CurveCache {
    // Search a fixed 13-pixel band, even when many keys overlap on the time axis.
    fn hit(&self, q: Pos2) -> Option<Target> {
        let mut best = None;
        let row = q.y.round() as i32;
        for y in row - 6..=row + 6 {
            let i = self.points.partition_point(|(p, _)| {
                let r = p.y.round() as i32;
                r < y || (r == y && p.x < q.x)
            });
            for &(p, target) in &self.points[i.saturating_sub(1)..(i + 1).min(self.points.len())] {
                if p.y.round() as i32 != y || (p.x - q.x).abs() > 6. {
                    continue;
                }
                let d = p.distance_sq(q);
                if best.is_none_or(|(old, _)| d < old) {
                    best = Some((d, target));
                }
            }
        }
        best.map(|(_, target)| target)
    }
}

impl Studio {
    pub fn timeline(&mut self, ui: &mut Ui, s: &SceneIr, c: &Composition) {
        ui.horizontal(|ui| {
            ui.strong("Timeline");
            ui.separator();
            ui.colored_label(
                GOLD,
                Text::new(canvas::timecode(c, self.ed.frame)).monospace(),
            );
            for (name, k) in [
                ("◀", Key::J),
                (
                    if self.ed.playing {
                        "Stop"
                    } else {
                        "▶   RAM Preview"
                    },
                    Key::Space,
                ),
                ("▶", Key::K),
            ] {
                if ui.button(name).clicked() {
                    self.key(k, Default::default());
                }
            }
            ui.separator();
            ui.toggle_value(&mut self.ed.reveal, "Animated   U");
            ui.toggle_value(&mut self.ed.shy, "Hide shy");
            ui.toggle_value(&mut self.ed.graph, "Graph Editor");
            if self.ed.graph {
                ui.separator();
                ui.selectable_value(&mut self.ed.speed, false, "Value");
                ui.selectable_value(&mut self.ed.speed, true, "Speed");
                combo(ui, "prop", &mut self.ed.prop, &PROPS, 90.);
                if c.find_layer(&self.ed.selected)
                    .and_then(|l| self.ed.prop.vector(l))
                    .is_some()
                {
                    ui.selectable_value(&mut self.ed.axis, 0, "X");
                    ui.selectable_value(&mut self.ed.axis, 1, "Y");
                }
            }
        });
        ui.separator();
        ui.horizontal_top(|ui| {
            let w = if self.ed.graph {
                (ui.available_width() * 0.30).max(260.)
            } else {
                0.
            };
            let h = ui.available_height();
            let stack = if ui.available_width() - w > 880. {
                508.
            } else {
                459.
            };
            ui.allocate_ui_with_layout(
                vec2((ui.available_width() - w - 9.).max(stack + 100.), h),
                egui::Layout::top_down(egui::Align::Min),
                |ui| {
                    let width = ui.available_width();
                    let (head, _) = ui.allocate_exact_size(vec2(width, 26.), Sense::hover());
                    let left = head.left() + stack;
                    let right = head.right() - 12.;
                    let span = timeline_span(s, c);
                    let step = (right - left) / (span.end - span.start) as f32;
                    let x = |f: i64| left + step * (f - span.start) as f32;
                    let frame = |v: f32| ((v - left) / step).round() as i64 + span.start;
                    let p = ui.painter();
                    let offset = if stack > 500. { 0. } else { 41. };
                    for (off, name) in [
                        (0., "SWITCHES"),
                        (106., "LAYER"),
                        (236. - offset, "BLEND"),
                        (323. - offset, "MATTE"),
                        (415. - offset, "PARENT"),
                    ] {
                        if off < stack {
                            p.text(
                                head.left_center() + vec2(off, 0.),
                                Align2::LEFT_CENTER,
                                name,
                                FontId::proportional(11.),
                                MUTED,
                            );
                        }
                    }
                    p.line_segment(
                        [pos2(head.left(), head.bottom()), pos2(right, head.bottom())],
                        (1.0, DIVIDER),
                    );
                    p.line_segment(
                        [pos2(left - 4., head.top()), pos2(left - 4., head.top() + h)],
                        (1.0, LINE),
                    );
                    let ticks = ((right - left) / 68.).floor().max(1.) as i64;
                    let stride = (c.duration_frames / ticks).max(1);
                    let minor_divs = 4_i64;
                    let tick_major = Color::from_rgb(96, 108, 128);
                    let tick_minor = Color::from_rgb(56, 64, 78);
                    for i in 0..=ticks {
                        let f = i * stride;
                        if f > c.duration_frames {
                            break;
                        }
                        let tx = x(f);
                        p.line_segment(
                            [pos2(tx, head.bottom()), pos2(tx, head.top() + h)],
                            (1.0, GRID_HAIRLINE),
                        );
                        p.line_segment(
                            [pos2(tx, head.bottom() - 7.), pos2(tx, head.bottom())],
                            (1.0, tick_major),
                        );
                        if tx + 24. <= right {
                            p.text(
                                pos2(tx + 4., head.top() + 1.),
                                Align2::LEFT_TOP,
                                format!("{:.1}s", c.fps.frame_to_seconds(f)),
                                FontId::monospace(10.),
                                MUTED,
                            );
                        }
                        for m in 1..minor_divs {
                            let mf = f + (stride * m) / minor_divs;
                            if mf < c.duration_frames {
                                let mx = x(mf);
                                p.line_segment(
                                    [pos2(mx, head.bottom() - 4.), pos2(mx, head.bottom())],
                                    (1.0, tick_minor),
                                );
                            }
                        }
                    }
                    let scrub = ui.interact(
                        Rect::from_min_max(pos2(left, head.top()), head.max),
                        ui.id().with("ruler"),
                        Sense::click_and_drag(),
                    );
                    if (scrub.clicked() || scrub.dragged())
                        && let Some(q) = scrub.interact_pointer_pos()
                    {
                        self.ed.frame = frame(q.x).clamp(0, c.duration_frames - 1);
                        self.ed.playing = false;
                        self.ed.keys.clear();
                    }
                    let mut drop_target = None;
                    egui::ScrollArea::vertical()
                        .id_salt("layers")
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            ui.spacing_mut().item_spacing = vec2(3., 2.);
                            for (i, l) in c.layers.iter().enumerate() {
                                if self.ed.shy && l.shy {
                                    continue;
                                }
                                let selected = l.id == self.ed.selected;
                                let (row, _) =
                                    ui.allocate_exact_size(vec2(width - 12., 27.), Sense::hover());
                                if selected {
                                    ui.painter()
                                        .rect_filled(row, 2., Color::from_rgb(44, 47, 54));
                                }
                                if row.contains(
                                    ui.input(|i| i.pointer.hover_pos().unwrap_or_default()),
                                ) {
                                    drop_target = Some(&l.id);
                                }
                                let mut props = row;
                                props.max.x = left - 3.;
                                ui.scope_builder(
                                    egui::UiBuilder::new()
                                        .id_salt(&l.id)
                                        .max_rect(props)
                                        .layout(egui::Layout::left_to_right(egui::Align::Center)),
                                    |ui| {
                                        ui.set_clip_rect(ui.clip_rect().intersect(props));
                                        ui.spacing_mut().button_padding = vec2(4., 2.);
                                        for (name, on, path) in [
                                            ("", l.enabled, "enabled"),
                                            ("S", l.solo, "solo"),
                                            ("Y", l.shy, "shy"),
                                            ("L", l.locked, "locked"),
                                        ] {
                                            let clicked = if path == "enabled" {
                                                let (r, response) = ui.allocate_exact_size(
                                                    Vec2::splat(20.),
                                                    Sense::click(),
                                                );
                                                let q = r.center();
                                                let color = if on { INK } else { DIM };
                                                ui.painter().add(
                                                    egui::epaint::EllipseShape::stroke(
                                                        q,
                                                        vec2(7., 4.5),
                                                        Stroke::new(1.0_f32, color),
                                                    ),
                                                );
                                                if on {
                                                    ui.painter().circle_filled(q, 2.4, color);
                                                } else {
                                                    ui.painter().line_segment(
                                                        [q - vec2(6., 6.), q + vec2(6., 6.)],
                                                        (1., DIM),
                                                    );
                                                }
                                                !l.locked
                                                    && response
                                                        .on_hover_text("Visibility")
                                                        .clicked()
                                            } else {
                                                ui.add_enabled(
                                                    !l.locked || path == "locked",
                                                    egui::SelectableLabel::new(on, name),
                                                )
                                                .on_hover_text(path)
                                                .clicked()
                                            };
                                            if clicked {
                                                self.edit_layer(s, c, l, |a| {
                                                    toggle_switch(a, path)
                                                });
                                            }
                                        }
                                        let locked = human_badge(l);
                                        ui.colored_label(
                                            if locked { GOLD } else { DIM },
                                            if locked { "H" } else { "·" },
                                        )
                                        .on_hover_text("H · Human-locked property");
                                        let name = ui.add_sized(
                                            [if stack > 500. { 145. } else { 104. }, 22.],
                                            egui::Label::new(
                                                Text::new(format!("{:02}   {}", i + 1, l.name))
                                                    .color(if selected { GOLD } else { INK }),
                                            )
                                            .truncate()
                                            .sense(Sense::click()),
                                        );
                                        if name.clicked() {
                                            self.ed.select(&l.id);
                                        }
                                        ui.add_enabled_ui(!l.locked, |ui| {
                                            let mut blend = l.blend_mode;
                                            if combo(ui, "blend", &mut blend, &BlendMode::ALL, 84.)
                                            {
                                                self.op(
                                                    s,
                                                    CommandOp::SetLayerBlendMode {
                                                        comp_id: c.id.clone(),
                                                        layer_id: l.id.clone(),
                                                        blend_mode: blend,
                                                    },
                                                );
                                            }
                                            let matte = l.track_matte.as_ref();
                                            let old_mode = matte.map_or(TrackMatteMode::None, |m| m.mode);
                                            let old_id = matte.and_then(|m| m.matte_layer_id.as_deref());
                                            let (mut mode, mut source_id) = (old_mode, old_id);
                                            let matte_col = if mode == TrackMatteMode::None {
                                                DIM
                                            } else {
                                                INK
                                            };
                                            ui.scope(|ui| {
                                                soften_combo_visuals(ui);
                                                ComboBox::from_id_salt("matte")
                                                    .width(76.)
                                                    .truncate()
                                                    .selected_text(
                                                        Text::new(match mode {
                                                            TrackMatteMode::None => "None",
                                                            TrackMatteMode::Alpha => "Alpha",
                                                            TrackMatteMode::AlphaInverted => {
                                                                "AlphaInv"
                                                            }
                                                            TrackMatteMode::Luma => "Luma",
                                                            TrackMatteMode::LumaInverted => {
                                                                "LumaInv"
                                                            }
                                                        })
                                                        .color(matte_col),
                                                    )
                                                    .show_ui(ui, |ui| {
                                                        for choice in [
                                                            TrackMatteMode::None,
                                                            TrackMatteMode::Alpha,
                                                            TrackMatteMode::AlphaInverted,
                                                            TrackMatteMode::Luma,
                                                            TrackMatteMode::LumaInverted,
                                                        ] {
                                                            ui.selectable_value(
                                                                &mut mode,
                                                                choice,
                                                                format!("{choice:?}"),
                                                            );
                                                        }
                                                        ui.separator();
                                                        ui.label("Matte source");
                                                        for other in &c.layers {
                                                            if l.id != other.id {
                                                                ui.selectable_value(
                                                                    &mut source_id,
                                                                    Some(other.id.as_str()),
                                                                    &other.name,
                                                                );
                                                            }
                                                        }
                                                    });
                                            });
                                            if (mode, source_id) != (old_mode, old_id) {
                                                let track_matte = (mode != TrackMatteMode::None).then(|| {
                                                    let source = source_id.or_else(|| {
                                                        c.layers.iter().find(|a| a.id != l.id)
                                                            .map(|a| a.id.as_str())
                                                    });
                                                    TrackMatte {
                                                        mode,
                                                        matte_layer_id: source.map(str::to_owned),
                                                    }
                                                });
                                                self.op(
                                                    s,
                                                    CommandOp::SetLayerTrackMatte {
                                                        comp_id: c.id.clone(),
                                                        layer_id: l.id.clone(),
                                                        track_matte,
                                                    },
                                                );
                                            }
                                            let pick = ui
                                                .add(
                                                    egui::Label::new(Text::new("◎").color(DIM))
                                                        .sense(Sense::drag()),
                                                )
                                                .on_hover_text("Drag to parent layer");
                                            if pick.drag_started() {
                                                self.whip =
                                                    Some((l.id.clone(), pick.rect.center()));
                                            }
                                            let parent = source(ui, c, l);
                                            if parent != l.parent_id.as_deref() {
                                                self.op(
                                                    s,
                                                    CommandOp::SetLayerParent {
                                                        comp_id: c.id.clone(),
                                                        layer_id: l.id.clone(),
                                                        parent_id: parent.map(str::to_owned),
                                                    },
                                                );
                                            }
                                        });
                                    },
                                );
                                let track = Rect::from_min_max(
                                    pos2(left, row.top() + 4.),
                                    pos2(right, row.bottom() - 4.),
                                );
                                let p = ui.painter().with_clip_rect(
                                    ui.clip_rect().intersect(track.expand2(vec2(0., 3.))),
                                );
                                let bar = |a, b| {
                                    Rect::from_min_max(
                                        pos2(x(a), track.top()),
                                        pos2(x(b), track.bottom()),
                                    )
                                };
                                let fill = match l.kind {
                                    LayerKind::SmartPrecomp => TEAL,
                                    LayerKind::Text => Color::from_rgb(218, 150, 65),
                                    LayerKind::Shape => Color::from_rgb(61, 152, 149),
                                    _ => Color::from_rgb(111, 132, 156),
                                };
                                if l.smart_precomp.is_some() {
                                    let w = bounds(s, c, l);
                                    for (a, b, edge) in [
                                        (w.start, l.in_frame, w.start),
                                        (l.out_frame, w.end, w.end),
                                    ] {
                                        if a >= b {
                                            continue;
                                        }
                                        let wing = bar(a, b).shrink2(vec2(0., 4.));
                                        p.rect_filled(wing, 1., TEAL.gamma_multiply(0.28));
                                        p.vline(x(edge), wing.y_range(), (2., TEAL));
                                    }
                                }
                                let block = bar(l.in_frame, l.out_frame);
                                p.rect_filled(
                                    block,
                                    2.,
                                    fill.gamma_multiply(if selected { 0.72 } else { 0.39 }),
                                );
                                p.line_segment([block.left_top(), block.right_top()], (1., fill));
                                let click =
                                    ui.interact(track, ui.id().with(("bar", i)), Sense::click());
                                if click.clicked() {
                                    self.ed.select(&l.id);
                                }
                                for (end, q) in
                                    [(false, block.left_center()), (true, block.right_center())]
                                {
                                    if l.locked || q.x < left || q.x > right {
                                        continue;
                                    }
                                    let edge = ui
                                        .interact(
                                            Rect::from_center_size(q, vec2(8., track.height())),
                                            ui.id().with(("trim", i, end)),
                                            Sense::drag(),
                                        )
                                        .on_hover_cursor(egui::CursorIcon::ResizeHorizontal);
                                    if edge.dragged()
                                        && let Some(pt) = edge.interact_pointer_pos()
                                    {
                                        self.send(s, timing(s, c, l, frame(pt.x), end, true));
                                    }
                                }
                                let mut hit = None;
                                for prop in PROPS {
                                    let keys = prop.track(l, 0);
                                    if keys.len() == 0 {
                                        continue;
                                    }
                                    let mut y = track.center().y;
                                    if self.ed.reveal && selected {
                                        let (r, _) = ui.allocate_exact_size(
                                            vec2(width - 12., 21.),
                                            Sense::hover(),
                                        );
                                        y = r.center().y;
                                        ui.painter().text(
                                            r.left_center() + vec2(122., 0.),
                                            Align2::LEFT_CENTER,
                                            format!("{prop:?}"),
                                            FontId::proportional(12.),
                                            if l.is_property_human_locked(prop.path()) {
                                                GOLD
                                            } else {
                                                DIM
                                            },
                                        );
                                    }
                                    let strip = Rect::from_min_max(
                                        pos2(left, y - 5.),
                                        pos2(right, y + 5.),
                                    );
                                    if !ui.is_rect_visible(strip) {
                                        continue;
                                    }
                                    let click = if self.ed.reveal && selected {
                                        let row = ui.interact(
                                            strip,
                                            ui.id().with((i, prop.path())),
                                            Sense::click(),
                                        );
                                        row.interact_pointer_pos().filter(|_| row.clicked())
                                    } else {
                                        click.interact_pointer_pos().filter(|_| click.clicked())
                                    };
                                    if let Some(q) = click
                                        && let Some(index) = keys.nearest(x, q.x)
                                        && let Some(k) = keys.get(index)
                                    {
                                        let pt = pos2(x(k.frame), y);
                                        let d = (pt.x - q.x).abs();
                                        if strip.contains(pt) && qrect(pt, 5.).contains(q)
                                            && hit.is_none_or(|(best, _, _)| d <= best)
                                        {
                                            hit = Some((d, prop, k.frame));
                                        }
                                    }
                                    // Painting visits visible marks only. Hit testing above never scans them.
                                    let start = keys.partition(|f| x(f) < left);
                                    let end = keys.partition(|f| x(f) <= right);
                                    for index in start..end {
                                        let k = keys.get(index).unwrap();
                                        mark(
                                            ui.painter(),
                                            pos2(x(k.frame), y),
                                            k.interpolation,
                                            selected && self.ed.keys.contains(&(prop, k.frame)),
                                        );
                                    }
                                }
                                if let Some((_, prop, f)) = hit {
                                    self.ed.select(&l.id);
                                    self.ed.pick(prop, f, ui.input(|i| i.modifiers.shift));
                                }
                            }
                        });
                    if let Some((id, q)) = &self.whip {
                        if let Some(pt) = ui.input(|i| i.pointer.hover_pos()) {
                            ui.painter().line_segment([*q, pt], (1.5, GOLD));
                        }
                        if ui.input(|i| i.pointer.any_released()) {
                            if let Some(target) = drop_target
                                && target != id
                            {
                                self.op(
                                    s,
                                    CommandOp::SetLayerParent {
                                        comp_id: c.id.clone(),
                                        layer_id: id.clone(),
                                        parent_id: Some(target.clone()),
                                    },
                                );
                            }
                            self.whip = None;
                        }
                    }
                    let px = x(self.ed.frame);
                    let cap_y = head.bottom();
                    ui.painter().line_segment(
                        [pos2(px, cap_y - 2.), pos2(px, head.top() + h)],
                        (1.5, GOLD),
                    );
                    ui.painter().add(egui::Shape::convex_polygon(
                        vec![
                            pos2(px - 4.5, cap_y - 9.),
                            pos2(px + 4.5, cap_y - 9.),
                            pos2(px + 4.5, cap_y - 4.),
                            pos2(px, cap_y + 1.5),
                            pos2(px - 4.5, cap_y - 4.),
                        ],
                        GOLD,
                        Stroke::new(0.8_f32, BG),
                    ));
                },
            );
            if self.ed.graph
                && let Some(l) = c.find_layer(&self.ed.selected)
            {
                self.graph(ui, s, c, l, vec2(w, h));
            }
        });
    }
    fn graph(&mut self, ui: &mut Ui, s: &SceneIr, c: &Composition, l: &Layer, size: Vec2) {
        let (r, drag) = ui.allocate_exact_size(size, Sense::click_and_drag());
        let p = ui.painter().with_clip_rect(r);
        p.rect_filled(r, 3., BG);
        p.rect_stroke(r, 3., Stroke::new(1.0_f32, LINE), StrokeKind::Inside);
        let plot_min = pos2(r.left() + 44., r.top() + 28.);
        let plot_max = pos2(
            (r.right() - 14.).max(plot_min.x + 1.),
            (r.bottom() - 20.).max(plot_min.y + 1.),
        );
        let plot = Rect::from_min_max(plot_min, plot_max);
        let prop = self.ed.prop;
        let axis = self.ed.axis;
        let keys = prop.track(l, axis);
        let speed = self.ed.speed;
        let view = egui::Id::new((
            &s.project_id, s.mutation_epoch, &c.id, &l.id, prop.path(), axis, speed,
        ));
        if self.curve.layout.is_none_or(|layout| layout.0 != view) {
            self.curve.samples.clear();
            self.curve.samples.extend((0..=200).map(|i| {
                keys.sample(c.duration_frames as f64 * i as f64 / 200., speed)
            }));
        }
        let samples = &self.curve.samples;
        let lo = samples.iter().copied().fold(f64::INFINITY, f64::min);
        let hi = samples.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        if !ui.input(|i| i.pointer.primary_down()) {
            self.graph_range = None;
        }
        let (base, span) = self.graph_range.unwrap_or((lo, (hi - lo).max(1.)));
        let x = |f: i64| plot.left() + f as f32 / c.duration_frames as f32 * plot.width();
        let y = |v: f64| plot.bottom() - ((v - base) / span) as f32 * plot.height();
        let grid_axis = Color::from_rgba_unmultiplied(147, 159, 176, 52);
        let tick_col = Color::from_rgb(138, 150, 168);
        for i in 0..=4 {
            let t = i as f32 / 4.;
            let py = plot.top() + t * plot.height();
            p.line_segment(
                [pos2(plot.left(), py), pos2(plot.right(), py)],
                (1.0, if i == 4 { grid_axis } else { GRID_HAIRLINE }),
            );
            p.line_segment(
                [pos2(plot.left() - 3., py), pos2(plot.left(), py)],
                (1.0, grid_axis),
            );
            let val = base + span * (1. - t as f64);
            let label_txt = if span >= 20. {
                format!("{val:.0}")
            } else if span >= 2. {
                format!("{val:.1}")
            } else {
                format!("{val:.2}")
            };
            p.text(
                pos2(plot.left() - 6., py),
                Align2::RIGHT_CENTER,
                label_txt,
                FontId::monospace(9.5),
                tick_col,
            );
        }
        let v_steps = ((plot.width() / 64.).floor() as i64).clamp(3, 6);
        for i in 0..=v_steps {
            let frac = i as f32 / v_steps as f32;
            let px = plot.left() + frac * plot.width();
            p.line_segment(
                [pos2(px, plot.top()), pos2(px, plot.bottom())],
                (1.0, if i == 0 { grid_axis } else { GRID_HAIRLINE }),
            );
            let sec = c
                .fps
                .frame_to_seconds((c.duration_frames as f32 * frac).round() as i64);
            let align = if i == 0 {
                Align2::LEFT_TOP
            } else if i == v_steps {
                Align2::RIGHT_TOP
            } else {
                Align2::CENTER_TOP
            };
            p.text(
                pos2(px, plot.bottom() + 4.),
                align,
                format!("{sec:.1}s"),
                FontId::monospace(9.5),
                tick_col,
            );
        }
        p.text(
            r.left_top() + vec2(10., 7.),
            Align2::LEFT_TOP,
            format!(
                "{prop:?}   /   {}      {:.1} – {:.1}",
                if speed { "Speed" } else { "Value" },
                lo,
                hi
            ),
            FontId::monospace(10.5),
            MUTED,
        );
        let scale = ui.ctx().pixels_per_point();
        let layout = (view, plot, scale, base, span);
        let rebuild = self.curve.layout != Some(layout);
        if rebuild {
            self.curve.layout = Some(layout);
            let points: [Pos2; 201] = std::array::from_fn(|i| {
                pos2(plot.left() + plot.width() * i as f32 / 200., y(samples[i]))
            });
            self.curve.path.clear();
            self.curve.path.add_open_points(&points);
            let mesh = Arc::make_mut(&mut self.curve.mesh);
            mesh.clear();
            self.curve.path.stroke_open(1. / scale, &(2., TEAL).into(), mesh);
        }
        p.add(egui::Shape::Mesh(self.curve.mesh.clone()));
        p.line_segment(
            [
                pos2(x(self.ed.frame), plot.top()),
                pos2(x(self.ed.frame), plot.bottom()),
            ],
            (1., GOLD),
        );
        if keys.len() == 0 {
            p.text(
                r.center(),
                Align2::CENTER_CENTER,
                "Add a key from Transform",
                FontId::proportional(13.),
                DIM,
            );
        }
        let point = |k: &ScalarKeyframe| {
            pos2(
                x(k.frame),
                y(if speed {
                    samples[((k.frame as f64 / c.duration_frames as f64 * 200.).round() as usize)
                        .min(200)]
                } else {
                    k.value
                }),
            )
        };
        let tangent = |i: usize, k: &ScalarKeyframe, incoming: bool| {
            let j = if incoming { i.checked_sub(1)? } else { i + 1 };
            let other = keys.get(j)?;
            let pt = point(k);
            let handle = if incoming {
                k.in_tangent
            } else {
                k.out_tangent
            };
            let dx = (x(other.frame) - pt.x).abs();
            let dy = if incoming {
                k.value - other.value
            } else {
                other.value - k.value
            };
            let length = if dy.abs() < 1e-6 { span } else { dy };
            // Speed handles use normalized Bezier slope, in units per frame.
            let dist = if let Some(vec) = prop.vector(l) {
                let a = vec.keyframes[i].value;
                let b = vec.keyframes[j].value;
                (a[0] - b[0]).hypot(a[1] - b[1])
            } else {
                dy
            };
            let rate = dist / (other.frame - k.frame).unsigned_abs().max(1) as f64;
            if speed && rate.abs() < 1e-9 {
                return None;
            }
            let signed_dx = handle_dx(incoming, handle.dx);
            let height = if speed {
                rate * handle.dy / signed_dx
            } else {
                k.value + length * handle.dy
            };
            let q = pos2(pt.x + dx * signed_dx as f32, y(height));
            Some((q, j, other, dx, signed_dx, height, rate, length))
        };
        if rebuild {
            self.curve.points.clear();
        }
        for i in 0..keys.len() {
            let k = keys.get(i).unwrap();
            let pt = point(&k);
            for incoming in [true, false] {
                if let Some((q, ..)) = tangent(i, &k, incoming) {
                    p.line_segment([pt, q], (1., DIM));
                    p.circle_filled(q, 3.5, GOLD);
                    if rebuild {
                        self.curve.points.push((q, Target { key: i, incoming: Some(incoming) }));
                    }
                }
            }
            mark(&p, pt, k.interpolation, self.ed.keys.contains(&(prop, k.frame)));
            if rebuild {
                self.curve.points.push((pt, Target { key: i, incoming: None }));
            }
        }
        if rebuild {
            self.curve.points.sort_unstable_by(|(a, _), (b, _)| {
                (a.y.round() as i32).cmp(&(b.y.round() as i32))
                    .then_with(|| a.x.total_cmp(&b.x))
            });
        }
        // Resolve once on press and retain the key index through the entire drag.
        if ui.input(|i| i.pointer.primary_pressed()) {
            self.curve.active = ui.input(|i| i.pointer.press_origin().or(i.pointer.interact_pos()))
                .filter(|q| r.contains(*q))
                .and_then(|q| self.curve.hit(q));
        }
        let Some(Target { key: i, incoming }) = self.curve.active else { return };
        let Some(k) = keys.get(i) else { return };
        if let Some(incoming) = incoming {
            if drag.dragged() && !l.locked
                && let Some((_, j, other, dx, signed_dx, height, rate, length)) = tangent(i, &k, incoming)
            {
                self.graph_range = Some((base, span));
                let mut ops = Vec::new();
                let mut key = k;
                let h = if incoming {
                    &mut key.in_tangent
                } else {
                    &mut key.out_tangent
                };
                let new_dx = signed_dx + (drag.drag_delta().x / dx.max(0.01)) as f64;
                let moved = drag.drag_delta().y as f64 / plot.height() as f64 * span;
                if speed {
                    *h = speed_handle(incoming, new_dx, height - moved, rate);
                } else {
                    h.dx = handle_dx(incoming, new_dx);
                    h.dy -= moved / length;
                }
                if incoming && other.interpolation != InterpolationKind::Bezier {
                    let mut prev = other;
                    prev.interpolation = InterpolationKind::Bezier;
                    ops.push(prop.key_op(c, l, j, axis, &prev));
                } else if !incoming {
                    key.interpolation = InterpolationKind::Bezier;
                }
                ops.push(prop.key_op(c, l, i, axis, &key));
                self.send(s, ops);
            }
            return;
        }
        if drag.clicked() {
            self.ed.pick(prop, k.frame, ui.input(|i| i.modifiers.shift));
        }
        if drag.dragged()
            && !l.locked
            && let Some(q) = drag.interact_pointer_pos()
        {
            self.graph_range = Some((base, span));
            let mut key = k.clone();
            let min = if i == 0 { 0 } else { keys.get(i - 1).unwrap().frame + 1 };
            let max = keys
                .get(i + 1)
                .map_or(c.duration_frames - 1, |k| k.frame - 1);
            key.frame =
                (((q.x - plot.left()) / plot.width() * c.duration_frames as f32).round()
                    as i64)
                    .clamp(min, max.max(min));
            if !speed {
                key.value = base + span * ((plot.bottom() - q.y) / plot.height()) as f64;
            }
            self.ed.pick(prop, key.frame, false);
            if key.frame != k.frame {
                self.edit_layer(s, c, l, |a| prop.move_key(a, i, axis, key));
            } else if key != k {
                self.op(s, prop.key_op(c, l, i, axis, &key));
            }
        }
    }
}

#[test]
fn curve_hit_separates_overlapping_frames_and_handles() {
    let mut curve = CurveCache::default();
    let key = Target { key: 1, incoming: None };
    let handle = Target { key: 2, incoming: Some(true) };
    curve.points.extend([(pos2(40., 10.), key), (pos2(40., 19.), handle)]);
    assert!(curve.hit(pos2(40., 9.)) == Some(key));
    assert!(curve.hit(pos2(42., 18.)) == Some(handle));
    assert!(curve.hit(pos2(47., 18.)).is_none());
}
