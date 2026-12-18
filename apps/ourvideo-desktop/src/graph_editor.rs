//! Temporal curves use the same horizontal projection as the timeline ruler.
//! Core handles are offsets normalized by the adjacent segment's time and value.
use crate::{
    actions::{EaseMode, UiAction},
    ae_state::AeUiState,
    ae_timeline::{
        Selection, TimeAxis, apply_moves, button, cell, key_icon, key_moves, marquee,
        moved_selection, property_name, text,
    },
    edit::{Editor, PROPS, Prop, Track},
    icons::{AeIcon as Icon, paint_icon},
    theme::*,
};
use egui::{Align2, Color32, FontId, Painter, Pos2, Rect, Sense, Shape, Stroke, Ui, pos2, vec2};
use ourvideo_core::{BezierHandle, Composition, InterpolationKind, Layer, ScalarKeyframe};

const RED: Color32 = Color32::from_rgb(0xe0, 0x52, 0x52);
const GREEN: Color32 = Color32::from_rgb(0x52, 0xc4, 0x6e);
#[derive(Clone, Copy)]
struct Scale {
    min: f64,
    max: f64,
    rect: Rect,
}
impl Scale {
    fn y(self, v: f64) -> f32 {
        self.rect.bottom() - ((v - self.min) / (self.max - self.min)) as f32 * self.rect.height()
    }
    fn value(self, y: f32) -> f64 {
        self.min + ((self.rect.bottom() - y) / self.rect.height()) as f64 * (self.max - self.min)
    }
}
#[derive(Clone, Copy)]
struct Curve {
    prop: Prop,
    axis: usize,
    color: Color32,
}
impl Curve {
    fn track(self, l: &Layer) -> Track<'_> {
        self.prop.track(l, self.axis)
    }
    fn sample(self, l: &Layer, f: f64, rate: Option<f64>) -> f64 {
        self.track(l).sample(f, rate.is_some()) * rate.unwrap_or(1.)
    }
}
fn curves(l: &Layer, ed: &Editor) -> Vec<Curve> {
    let mut result = Vec::new();
    for prop in PROPS {
        if prop != ed.prop && !ed.keys.iter().any(|k| k.0 == prop) {
            continue;
        }
        if !ed.speed && prop.vector(l).is_some() {
            result.push(Curve {
                prop,
                axis: 0,
                color: RED,
            });
            result.push(Curve {
                prop,
                axis: 1,
                color: GREEN,
            });
        } else {
            result.push(Curve {
                prop,
                axis: 0,
                color: HOT_TEXT,
            })
        }
    }
    result
}
fn unit(prop: Prop, speed: bool) -> &'static str {
    match (prop, speed) {
        (Prop::Rotation, true) => "°/s",
        (Prop::Rotation, false) => "°",
        (Prop::Opacity | Prop::Scale, true) => "%/s",
        (Prop::Opacity | Prop::Scale, false) => "%",
        (_, true) => "px/s",
        (_, false) => "px",
    }
}
#[derive(Clone, Copy)]
struct Segment {
    frames: f64,
    change: f64,
    incoming: bool,
}
impl Segment {
    fn at(track: Track, index: usize, incoming: bool, speed: bool) -> Option<Self> {
        let a = if incoming {
            index.checked_sub(1)?
        } else {
            index
        };
        let k0 = track.get(a)?;
        let k1 = track.get(a + 1)?;
        let frames = (k1.frame - k0.frame) as f64;
        if frames <= 0. || k0.interpolation != InterpolationKind::Bezier {
            return None;
        }
        let change = match track {
            Track::Vector(v, _) if speed => {
                let [x, y] = v.keyframes[a].value;
                let [u, w] = v.keyframes[a + 1].value;
                (u - x).hypot(w - y)
            }
            _ => k1.value - k0.value,
        };
        Some(Self {
            frames,
            change,
            incoming,
        })
    }
    fn dx(self, x: f64) -> f64 {
        if self.incoming {
            x.clamp(-1., -1e-3)
        } else {
            x.clamp(1e-3, 1.)
        }
    }
    fn point(self, k: &ScalarKeyframe, rate: Option<f64>) -> (f64, f64) {
        let h = if self.incoming {
            k.in_tangent
        } else {
            k.out_tangent
        };
        let dx = self.dx(h.dx);
        let value = if let Some(fps) = rate {
            self.change * fps * h.dy / (self.frames * dx)
        } else {
            k.value + self.change * h.dy
        };
        (k.frame as f64 + self.frames * dx, value)
    }
    fn handle(self, k: &ScalarKeyframe, frame: f64, v: f64, rate: Option<f64>) -> BezierHandle {
        let dx = self.dx((frame - k.frame as f64) / self.frames);
        let dy = if self.change.abs() < 1e-9 {
            0.
        } else if let Some(fps) = rate {
            v * self.frames * dx / (fps * self.change)
        } else {
            (v - k.value) / self.change
        };
        BezierHandle { dx, dy }
    }
}
#[derive(Clone, Copy)]
struct Point {
    curve: Curve,
    index: usize,
    frame: i64,
    segment: Option<Segment>,
    pos: Pos2,
}
#[derive(Clone, Copy)]
struct Gesture {
    origin: Pos2,
    point: Option<Point>,
    scale: Scale,
    add: bool,
    stretch: bool,
}
fn samples(time: TimeAxis, steps: usize) -> impl Iterator<Item = f64> {
    (0..=steps).map(move |i| time.start + (time.end - time.start) * i as f64 / steps as f64)
}
fn fit(time: TimeAxis, l: &Layer, curves: &[Curve], rate: Option<f64>, zoom: f64) -> Scale {
    let (mut min, mut max) = (f64::INFINITY, f64::NEG_INFINITY);
    let mut include = |v: f64| {
        if v.is_finite() {
            min = min.min(v);
            max = max.max(v)
        }
    };
    if rate.is_some() {
        include(0.)
    }
    for &curve in curves {
        let track = curve.track(l);
        for f in samples(time, 256) {
            include(curve.sample(l, f, rate))
        }
        for i in
            track.partition(|f| (f as f64) < time.start)..track.partition(|f| f as f64 <= time.end)
        {
            let k = track.get(i).unwrap();
            include(curve.sample(l, k.frame as f64, rate));
            for incoming in [false, true] {
                if let Some(seg) = Segment::at(track, i, incoming, rate.is_some()) {
                    include(seg.point(&k, rate).1)
                }
            }
        }
    }
    let half = (max - min).max(1.) * 0.62 / zoom;
    let center = (max + min) * 0.5;
    Scale {
        rect: time.rect.shrink2(vec2(0., 8.)),
        min: center - half,
        max: center + half,
    }
}
fn graph_grid(p: &Painter, scale: Scale, unit: &str) {
    let r = scale.rect;
    let raw = (scale.max - scale.min) / (r.height() as f64 / 35.).max(1.);
    let decade = 10f64.powf(raw.log10().floor());
    let step = [1., 2., 5., 10.]
        .into_iter()
        .map(|n| n * decade)
        .find(|v| *v >= raw)
        .unwrap_or(raw);
    let start = (scale.min / step).ceil();
    for i in 0..=(r.height() / 22.) as usize + 1 {
        let v = (start + i as f64) * step;
        if v > scale.max {
            break;
        }
        let y = scale.y(v);
        p.hline(r.x_range(), y, Stroke::new(1_f32, Color32::from_gray(38)));
        let precision = (-step.log10().floor()).clamp(0., 4.) as usize;
        p.text(
            pos2(r.left() - 4., y),
            Align2::RIGHT_CENTER,
            format!("{v:.precision$} {unit}"),
            FontId::monospace(FONT_SMALL),
            TEXT_MUTED,
        );
    }
}
fn paint_curves(
    p: &Painter,
    time: TimeAxis,
    scale: Scale,
    curves: &[Curve],
    l: &Layer,
    keys: &Selection,
    rate: Option<f64>,
) -> Vec<Point> {
    let mut hits = Vec::new();
    for &curve in curves {
        let track = curve.track(l);
        let range = track
            .partition(|f| (f as f64) < time.start)
            .saturating_sub(1)
            ..(track.partition(|f| f as f64 <= time.end) + 1).min(track.len());
        let mut frames =
            samples(time, time.rect.width().ceil().max(2.) as usize).collect::<Vec<_>>();
        for i in range.clone() {
            let f = track.get(i).unwrap().frame as f64;
            if (time.start..=time.end).contains(&f) {
                frames.push(f);
                if i > 0 && track.get(i - 1).unwrap().interpolation == InterpolationKind::Hold {
                    frames.push(f - 1e-6)
                }
            }
        }
        frames.sort_unstable_by(f64::total_cmp);
        let points = frames
            .into_iter()
            .map(|f| pos2(time.x(f), scale.y(curve.sample(l, f, rate))))
            .collect();
        p.add(Shape::line(points, Stroke::new(1.7_f32, curve.color)));
        for index in range {
            let key = track.get(index).unwrap();
            let frame = key.frame;
            let pos = pos2(
                time.x(frame as f64),
                scale.y(curve.sample(l, frame as f64, rate)),
            );
            let hit = Point {
                curve,
                index,
                frame,
                segment: None,
                pos,
            };
            let selected = keys.contains(&(curve.prop, frame));
            if selected || keys.is_empty() {
                for incoming in [true, false] {
                    let Some(seg) = Segment::at(track, index, incoming, rate.is_some()) else {
                        continue;
                    };
                    let (f, v) = seg.point(&key, rate);
                    let h = pos2(time.x(f), scale.y(v));
                    let tint = if rate.is_some() {
                        KEY_YELLOW
                    } else {
                        curve.color
                    };
                    p.line_segment([pos, h], Stroke::new(1_f32, tint));
                    p.circle_filled(h, 3., tint);
                    hits.push(Point {
                        segment: Some(seg),
                        pos: h,
                        ..hit
                    });
                }
            }
            let color = if selected { FOCUS_BLUE } else { TEXT_MAIN };
            paint_icon(
                p,
                Rect::from_center_size(pos, vec2(12., 12.)),
                key_icon(key.interpolation),
                color,
            );
            hits.push(hit);
        }
    }
    hits
}
fn nearest(points: &[Point], pt: Pos2) -> Option<Point> {
    points
        .iter()
        .copied()
        .filter(|h| h.pos.distance(pt) <= 7.)
        .min_by(|a, b| a.pos.distance_sq(pt).total_cmp(&b.pos.distance_sq(pt)))
}
fn toolbar(
    ui: &Ui,
    r: Rect,
    l: Option<&Layer>,
    ed: &mut Editor,
    ae: &mut AeUiState,
    actions: &mut Vec<UiAction>,
    zoom: &mut f64,
) {
    let id = ui.id().with("graph toolbar");
    let p = ui.painter_at(r);
    p.rect_filled(r, 0., PANEL_HEADER);
    p.hline(r.x_range(), r.top(), Stroke::new(1_f32, SPLITTER));
    let size = (r.width() / 9.).clamp(8., 23.);
    let presets = [
        (Icon::TangentAutoBezier, "Auto Bezier", EaseMode::AutoBezier),
        (Icon::TangentLinear, "Linear", EaseMode::Linear),
        (Icon::TangentHold, "Hold", EaseMode::Hold),
        (Icon::TangentEasyEase, "Easy Ease (F9)", EaseMode::EasyEase),
        (Icon::TangentEaseIn, "Easy Ease In", EaseMode::EasyEaseIn),
        (Icon::TangentEaseOut, "Easy Ease Out", EaseMode::EasyEaseOut),
    ];
    let w = (r.width() - 8. * size).min(115.);
    let mode = cell(r, 0., w);
    let label = if ed.speed {
        "Speed Graph"
    } else {
        "Value Graph"
    };
    let resp = ui
        .interact(mode, id.with("speed"), Sense::click())
        .on_hover_text("Toggle Speed Graph / Value Graph");
    paint_icon(
        &p,
        Rect::from_center_size(cell(mode, 0., size).center(), vec2(15., 15.)),
        if ed.speed {
            Icon::GraphSpeed
        } else {
            Icon::GraphValue
        },
        HOT_TEXT,
    );
    if w > size + 50. {
        text(&p, cell(mode, size, w - size), label, TEXT_MAIN)
    }
    if resp.clicked() {
        ed.speed ^= true;
        *zoom = 1.
    }
    let separated = l
        .and_then(|l| ae.twirl(&l.id))
        .is_some_and(|t| t.separate_dimensions);
    if button(
        ui,
        id.with("separate"),
        cell(r, w, size),
        Icon::SeparateDimensions,
        separated,
        "Separate Dimensions",
    ) && let Some(l) = l
    {
        ae.twirl_mut(&l.id).separate_dimensions ^= true;
    }
    if button(
        ui,
        id.with("fit"),
        cell(r, w + size, size),
        Icon::FitGraph,
        false,
        "Fit Graph",
    ) {
        *zoom = 1.
    }
    for (i, (icon, title, mode)) in presets.into_iter().enumerate() {
        let area = cell(r, r.width() - (6 - i) as f32 * size, size);
        if button(ui, id.with(i), area, icon, false, title) && l.is_some_and(|l| !l.locked) {
            actions.push(UiAction::ApplyEasyEaseSelected { mode });
        }
    }
}

/// During a gesture the source stays immutable. Preview and commit share the
/// same transformation, so a drag produces a single undoable layer edit.
fn preview(
    l: &Layer,
    hit: Point,
    gesture: Gesture,
    pt: Pos2,
    time: TimeAxis,
    rate: Option<f64>,
    keys: &Selection,
) -> Option<(Layer, Selection)> {
    let prop = hit.curve.prop;
    let axis = hit.curve.axis;
    let track = hit.curve.track(l);
    let mut key = track.get(hit.index).filter(|k| k.frame == hit.frame)?;
    let delta = pt - gesture.origin;
    let dest = hit.pos + delta;
    let mut next = l.clone();
    if let Some(seg) = hit.segment {
        let mut v = gesture.scale.value(dest.y);
        if rate.is_some() && prop.vector(l).is_some() {
            v = v.max(0.)
        }
        let h = seg.handle(&key, time.frame(dest.x), v, rate);
        if seg.incoming {
            key.in_tangent = h
        } else {
            key.out_tangent = h
        }
        prop.move_key(&mut next, hit.index, axis, key);
        return Some((next, keys.clone()));
    }
    let df = (time.frame(dest.x) - time.frame(hit.pos.x)).round() as i64;
    let moves = key_moves(l, keys, hit.frame, df, gesture.stretch);
    if moves.is_empty() {
        return None;
    }
    if delta.y.abs() > 0.5 && !gesture.stretch {
        if rate.is_none() {
            let dv = gesture.scale.value(dest.y) - key.value;
            for &(pr, f) in keys {
                if pr != prop {
                    continue;
                }
                let idx = track.partition(|x| x < f);
                let mut k = track.get(idx)?;
                k.value += dv;
                if prop == Prop::Opacity {
                    k.value = k.value.clamp(0., 100.)
                }
                prop.move_key(&mut next, idx, axis, k);
            }
        } else {
            let mut v = gesture.scale.value(dest.y);
            if prop.vector(l).is_some() {
                v = v.max(0.)
            }
            for incoming in [true, false] {
                if let Some(seg) = Segment::at(track, hit.index, incoming, true) {
                    let (f, _) = seg.point(&key, rate);
                    let handle = seg.handle(&key, f, v, rate);
                    if incoming {
                        key.in_tangent = handle
                    } else {
                        key.out_tangent = handle
                    }
                }
            }
            prop.move_key(&mut next, hit.index, axis, key);
        }
    }
    if df != 0 {
        apply_moves(&mut next, &moves)
    }
    Some((next, moved_selection(&moves)))
}
pub(crate) fn plot_rect(rect: Rect) -> Rect {
    rect.with_min_x(rect.left() + 48_f32.min((rect.width() - 24.).max(0.)))
}

pub fn draw_full_width_graph_editor(
    ui: &mut Ui,
    rect: Rect,
    comp: &Composition,
    layer: Option<&Layer>,
    ed: &mut Editor,
    ae: &mut AeUiState,
    view_start: f64,
    view_end: f64,
    actions: &mut Vec<UiAction>,
) {
    if rect.height() <= 40. || rect.width() < 80. || view_end <= view_start {
        return;
    }
    let id = ui.make_persistent_id(("graph", &comp.id, &ed.selected));
    let mut zoom = ui.data(|d| d.get_temp::<f64>(id)).unwrap_or(1.);
    let mut plot = rect;
    plot.max.y -= 24.;
    let bar = Rect::from_min_max(plot.left_bottom(), rect.max);
    toolbar(ui, bar, layer, ed, ae, actions, &mut zoom);
    let grid = ui.painter_at(plot);
    grid.rect_filled(plot, 0., BG_DEEP);
    plot = plot_rect(plot);
    let time = TimeAxis {
        rect: plot,
        start: view_start,
        end: view_end,
    };
    let work = ae.work_area_for(&comp.id, comp.duration_frames);
    let p = ui.painter_at(plot);
    p.rect_filled(plot, 0., BG_DEEP);
    p.rect_filled(
        Rect::from_x_y_ranges(
            time.x(work.start as f64)..=time.x(work.end as f64),
            plot.y_range(),
        ),
        0.,
        Color32::from_gray(0x21),
    );
    let cti = || {
        p.vline(
            time.x(ed.frame as f64),
            plot.y_range(),
            Stroke::new(1_f32, FOCUS_BLUE),
        );
    };
    let Some(l) = layer else {
        p.text(
            plot.center(),
            Align2::CENTER_CENTER,
            "Select a layer to edit its curves",
            FontId::proportional(FONT_SIZE),
            TEXT_DIM,
        );
        cti();
        return;
    };
    let resp = ui.interact(plot, id.with("canvas"), Sense::click_and_drag());
    let (pointer, origin, mods) = ui.input(|i| {
        (
            i.pointer.interact_pos(),
            i.pointer.press_origin(),
            i.modifiers,
        )
    });
    if resp.hovered() {
        zoom =
            (zoom * ui.input(|i| (i.smooth_scroll_delta.y as f64 * 0.005).exp())).clamp(0.05, 30.);
    }
    let rate = ed.speed.then(|| comp.fps.to_f64());
    let curves = curves(l, ed);
    let gid = id.with(("gesture", ed.speed));
    let mut drag = ui.data(|d| d.get_temp::<Gesture>(gid));
    let scale = drag
        .map(|g| g.scale)
        .unwrap_or_else(|| fit(time, l, &curves, rate, zoom));
    graph_grid(&grid, scale, unit(ed.prop, ed.speed));
    let preview = if let (Some(g), Some(pt)) = (drag, pointer)
        && let Some(hit) = g.point
        && !l.locked
    {
        preview(l, hit, g, pt, time, rate, &ed.keys)
    } else {
        None
    };
    let (model, keys) = preview
        .as_ref()
        .map_or((l, &ed.keys), |(layer, keys)| (layer, keys));
    let hits = paint_curves(&p, time, scale, &curves, model, keys, rate);
    cti();
    if (resp.clicked() || resp.drag_started())
        && let Some(start) = origin.or(pointer)
    {
        let point = nearest(&hits, start);
        if let Some(h) = point {
            let prop = h.curve.prop;
            ed.prop = prop;
            ed.axis = h.curve.axis;
            if (h.segment.is_none() && resp.clicked()) || !ed.keys.contains(&(prop, h.frame)) {
                ed.pick(prop, h.frame, mods.shift);
            }
        } else if !mods.shift {
            ed.keys.clear()
        }
        if resp.drag_started() {
            drag = Some(Gesture {
                origin: start,
                point,
                scale,
                add: mods.shift,
                stretch: mods.alt,
            });
        }
    }
    if let (Some(g), Some(pt)) = (drag, pointer)
        && g.point.is_none()
    {
        let r = Rect::from_two_pos(g.origin, pt);
        marquee(&p, r);
        if resp.drag_stopped() {
            if !g.add {
                ed.keys.clear()
            }
            for h in &hits {
                if h.segment.is_none() && r.contains(h.pos) {
                    ed.keys.insert((h.curve.prop, h.frame));
                    ed.prop = h.curve.prop;
                    ed.axis = h.curve.axis;
                }
            }
        }
    }
    let released = resp.drag_stopped();
    if !ui.input(|i| i.pointer.primary_down()) || released {
        drag = None
    }
    if resp.hovered()
        && let Some(pt) = pointer
    {
        let frame = time.frame(pt.x);
        if nearest(&hits, pt).is_some() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::Grab)
        }
        resp.on_hover_ui_at_pointer(|ui| {
            ui.monospace(format!("{frame:.2} f"));
            for &curve in &curves {
                let axis = if !ed.speed && curve.prop.vector(l).is_some() {
                    if curve.axis == 0 { " X" } else { " Y" }
                } else {
                    ""
                };
                let v = curve.sample(model, frame, rate);
                ui.colored_label(
                    curve.color,
                    format!(
                        "{}{axis}   {v:.2} {}",
                        property_name(curve.prop),
                        unit(curve.prop, ed.speed)
                    ),
                );
            }
        });
    }
    if released
        && let Some((changed, selection)) = preview
        && changed.transform != l.transform
    {
        if selection == ed.keys {
            // A value or tangent edit can use the granular property commands.
            let ops = selection
                .iter()
                .filter_map(|&(pr, frame)| {
                    let axis = if pr == ed.prop { ed.axis } else { 0 };
                    let original = pr.track(l, axis);
                    let index = original.partition(|f| f < frame);
                    let key = pr.track(&changed, axis).get(index)?;
                    (original.get(index).as_ref() != Some(&key))
                        .then(|| pr.key_op(comp, l, index, axis, &key))
                })
                .collect::<Vec<_>>();
            if !ops.is_empty() {
                actions.push(UiAction::ApplyOps(ops))
            }
        } else {
            // Retiming must remove the old frames in the same undo transaction.
            let edited = changed.transform;
            let old = &l.transform;
            let affected = PROPS.map(|pr| match pr {
                Prop::Position => old.position != edited.position,
                Prop::Anchor => old.anchor != edited.anchor,
                Prop::Scale => old.scale != edited.scale,
                Prop::Opacity => old.opacity != edited.opacity,
                Prop::Rotation => old.rotation != edited.rotation,
            });
            actions.push(UiAction::EditLayer {
                layer_id: l.id.clone(),
                edit: Box::new(move |l| {
                    for (pr, changed) in PROPS.into_iter().zip(affected) {
                        if !changed {
                            continue;
                        }
                        let t = &mut l.transform;
                        match pr {
                            Prop::Position => t.position = edited.position.clone(),
                            Prop::Anchor => t.anchor = edited.anchor.clone(),
                            Prop::Scale => t.scale = edited.scale.clone(),
                            Prop::Opacity => t.opacity = edited.opacity.clone(),
                            Prop::Rotation => t.rotation = edited.rotation.clone(),
                        }
                        l.property_locks
                            .insert(pr.path().into(), ourvideo_core::LockOwner::Human);
                    }
                }),
            });
        }
        ed.keys = selection;
    }
    ui.data_mut(|d| {
        d.insert_temp(id, zoom);
        if let Some(g) = drag {
            d.insert_temp(gid, g)
        } else {
            d.remove::<Gesture>(gid)
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn drag_outgoing_influence_commits_one_property_edit() {
        use egui::{Event, Modifiers, PointerButton};
        let mut scene = ourvideo_core::SceneIr::new_default("Graph drag");
        let c = scene.compositions.get_mut(&scene.active_comp_id).unwrap();
        let l = &mut c.layers[0];
        l.transform.rotation.keyframes = [10, 110]
            .map(|f| serde_json::from_value(serde_json::json!({"frame":f, "value":f})).unwrap())
            .to_vec();
        let l = &c.layers[0];
        let mut ed = Editor {
            selected: l.id.clone(),
            prop: Prop::Rotation,
            graph: true,
            speed: true,
            ..Editor::default()
        };
        let rect = Rect::from_min_size(Pos2::ZERO, vec2(600., 264.));
        let time = TimeAxis {
            rect: plot_rect(Rect::from_min_size(Pos2::ZERO, vec2(600., 240.))),
            start: 0.,
            end: 150.,
        };
        let scale = fit(time, l, &curves(l, &ed), Some(c.fps.to_f64()), 1.);
        // Default outgoing influence is 22% of the 100-frame segment.
        let start = pos2(time.x(32.), scale.y(0.));
        let end = pos2(time.x(50.), scale.y(30.));
        let click = |pos, pressed| Event::PointerButton {
            pos,
            pressed,
            button: PointerButton::Primary,
            modifiers: Modifiers::NONE,
        };
        let ctx = egui::Context::default();
        let mut ae = AeUiState::default();
        let mut actions = Vec::new();
        for events in [
            vec![],
            vec![Event::PointerMoved(start), click(start, true)],
            vec![Event::PointerMoved(end)],
            vec![click(end, false)],
        ] {
            assert!(actions.is_empty());
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(rect),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default()
                        .frame(egui::Frame::NONE)
                        .show(ctx, |ui| {
                            draw_full_width_graph_editor(
                                ui,
                                rect,
                                c,
                                Some(l),
                                &mut ed,
                                &mut ae,
                                0.,
                                150.,
                                &mut actions,
                            );
                        });
                },
            );
        }
        let [UiAction::ApplyOps(ops)] = actions.as_slice() else {
            panic!("expected one edit")
        };
        let [
            ourvideo_core::CommandOp::SetScalarProperty {
                property_path,
                frame: Some(10),
                out_tangent: Some(h),
                ..
            },
        ] = ops.as_slice()
        else {
            panic!("expected one rotation key")
        };
        assert_eq!(property_path, "transform.rotation");
        assert!((h.dx - 0.4).abs() < 1e-5 && (h.dy - 0.2).abs() < 1e-5);
    }

    #[test]
    fn speed_handles_keep_direction_and_nonzero_slope() {
        for (incoming, sign) in [(true, -1.), (false, 1.)] {
            for dx in [0., sign * 0.00001, -sign * 0.2] {
                let seg = Segment {
                    frames: 1.,
                    change: 1.,
                    incoming,
                };
                let k: ScalarKeyframe = serde_json::from_str(r#"{"frame":0,"value":0}"#).unwrap();
                let h = seg.handle(&k, dx, 5., Some(2.));
                assert_eq!(h.dx, sign * 1e-3);
                assert_eq!(h.dy.signum(), sign);
                assert!((2. * h.dy / h.dx - 5.).abs() < 1e-9);
            }
        }
    }

    #[test]
    fn normalized_handles_round_trip_value_and_speed() {
        let k: ScalarKeyframe = serde_json::from_str(r#"{"frame":30,"value":120}"#).unwrap();
        for incoming in [true, false] {
            let seg = Segment {
                frames: 20.,
                change: -70.,
                incoming,
            };
            let f = if incoming { 25. } else { 35. };
            for rate in [None, Some(30.)] {
                let h = seg.handle(&k, f, 45., rate);
                let mut edited = k.clone();
                if incoming {
                    edited.in_tangent = h
                } else {
                    edited.out_tangent = h
                }
                let (x, y) = seg.point(&edited, rate);
                assert!((x - f).abs() < 1e-8 && (y - 45.).abs() < 1e-8);
                assert_eq!(
                    seg.handle(&k, 30., 0., rate).dx,
                    if incoming { -1e-3 } else { 1e-3 }
                );
            }
        }
    }
}
