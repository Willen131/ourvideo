//! The tree, tracks and hit tests share a window into one virtual row index.
use crate::{
    actions::UiAction,
    ae_state::{AeUiState, DragPayload, FocusedPanel, PickWhipState, WorkArea},
    edit::{self, Editor, PROPS, Prop, Track},
    icons::{AeIcon as Icon, paint_icon},
    runtime::Template,
    scrub::{ScrubConfig, scrub_timecode, scrub_value},
    theme::*,
};
use egui::{
    Align2, Color32, CursorIcon, FontId, Id, Key, Painter, Pos2, Rect, Response, Sense, Shape,
    Stroke, StrokeKind, Ui, UiBuilder, pos2, vec2,
};
use ourvideo_core::{
    BlendMode, CommandOp, Composition, InterpolationKind, Layer, LayerKind, LockOwner, MaskMode,
    SceneIr, TrackMatte, TrackMatteMode,
};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    ops::Range,
    sync::Arc,
};

pub struct TimelineDrawInput<'a> {
    pub scene: &'a SceneIr,
    pub comp: &'a Composition,
    pub ram_cached_frames: &'a BTreeSet<i64>,
    pub templates: &'a [Template],
    pub plugins: &'a [ourvideo_engine::OfxPluginInfo],
    pub allow_shortcuts: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Group {
    Masks,
    Effects,
    Transform,
    Essential,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TimelineRow<'a> {
    Layer,
    Group(Group),
    Mask(usize),
    Effect(usize),
    Parameter(usize, &'a str),
    Property(Prop, Option<usize>),
    Essential(&'a str),
}
type Rows<'a> = Vec<(usize, TimelineRow<'a>)>;
const TRANSFORM_ORDER: [Prop; 5] = [
    Prop::Anchor,
    Prop::Position,
    Prop::Scale,
    Prop::Rotation,
    Prop::Opacity,
];

// Each layout has a bounded number of groups. Arbitrarily long mask lists use
// arithmetic offsets. Map keys need a side index because BTreeMap::nth is linear.
#[derive(Default)]
struct LayerLayout {
    masks: Option<usize>,
    effects: Option<Range<usize>>,
    transform: bool,
    props: [bool; 5],
    separate: bool,
    essential: Option<Range<usize>>,
}

#[derive(Default)]
struct RowIndex {
    layers_ptr: usize,
    first_layer_id: Option<String>,
    epoch: u64,
    twirls_revision: u64,
    fx_revision: u64,
    shy: bool,
    filter: String,
    by_id: HashMap<String, usize>,
    filtered_layers: Vec<usize>,
    prefix_rows: Vec<usize>,
    layouts: Vec<LayerLayout>,
    effects: Vec<(usize, Option<String>)>,
    essential: Vec<String>,
}

impl RowIndex {
    fn build(layers: &[Layer], epoch: u64, ae: &AeUiState, state: &Panel, shy: bool) -> Self {
        let mut index = Self {
            layers_ptr: layers.as_ptr() as usize,
            first_layer_id: layers.first().map(|l| l.id.clone()),
            epoch,
            twirls_revision: ae.twirls_revision(),
            fx_revision: state.fx_revision,
            shy,
            filter: state.filter.clone(),
            by_id: HashMap::with_capacity(layers.len()),
            prefix_rows: vec![0],
            ..Default::default()
        };
        let filter = state.filter.trim().to_lowercase();
        for (i, l) in layers.iter().enumerate() {
            index.by_id.insert(l.id.clone(), i);
            if shy && l.shy || !filter.is_empty() && !l.name.to_lowercase().contains(&filter) {
                continue;
            }
            let mut layout = LayerLayout::default();
            let mut count = 1;
            if let Some(t) = ae.twirl(&l.id).filter(|t| t.expanded) {
                if !t.filtered_mode || t.masks_open {
                    let n = if t.masks_open { l.masks.len() } else { 0 };
                    layout.masks = Some(n);
                    count += 1 + n;
                }
                if (!t.filtered_mode && !l.effects.is_empty()) || t.effects_open {
                    let start = index.effects.len();
                    if t.effects_open {
                        for (j, fx) in l.effects.iter().enumerate() {
                            index.effects.push((j, None));
                            if state.open_fx.contains(&fx.id) {
                                index
                                    .effects
                                    .extend(fx.params.keys().map(|k| (j, Some(k.clone()))));
                            }
                        }
                    }
                    layout.effects = Some(start..index.effects.len());
                    count += 1 + index.effects.len() - start;
                }
                layout.transform = !t.filtered_mode;
                count += usize::from(layout.transform);
                layout.separate = t.separate_dimensions;
                layout.props = TRANSFORM_ORDER.map(|p| {
                    let shown = if t.filtered_mode {
                        t.revealed_props.contains(&p)
                    } else {
                        t.transform_open
                    };
                    if shown {
                        count += 1 + usize::from(p == Prop::Position && t.separate_dimensions);
                    }
                    shown
                });
                if !t.filtered_mode && l.kind == LayerKind::SmartPrecomp {
                    let start = index.essential.len();
                    if t.essential_open
                        && let Some(spec) = &l.smart_precomp
                    {
                        index.essential.extend(spec.props.keys().cloned());
                    }
                    layout.essential = Some(start..index.essential.len());
                    count += 1 + index.essential.len() - start;
                }
            }
            index.filtered_layers.push(i);
            index.layouts.push(layout);
            index.prefix_rows.push(index.total_rows() + count);
        }
        index
    }

    fn total_rows(&self) -> usize {
        self.prefix_rows.last().copied().unwrap_or(0)
    }

    fn layer<'a>(&self, comp: &'a Composition, id: &str) -> Option<&'a Layer> {
        self.by_id.get(id).map(|&i| &comp.layers[i])
    }

    fn row(&self, k: usize, mut offset: usize) -> TimelineRow<'_> {
        if offset == 0 {
            return TimelineRow::Layer;
        }
        offset -= 1;
        let layout = &self.layouts[k];
        if let Some(n) = layout.masks {
            if offset == 0 {
                return TimelineRow::Group(Group::Masks);
            }
            if offset <= n {
                return TimelineRow::Mask(offset - 1);
            }
            offset -= 1 + n;
        }
        if let Some(range) = &layout.effects {
            if offset == 0 {
                return TimelineRow::Group(Group::Effects);
            }
            if offset <= range.len() {
                let (j, name) = &self.effects[range.start + offset - 1];
                return match name {
                    None => TimelineRow::Effect(*j),
                    Some(key) => TimelineRow::Parameter(*j, key),
                };
            }
            offset -= 1 + range.len();
        }
        if layout.transform {
            if offset == 0 {
                return TimelineRow::Group(Group::Transform);
            }
            offset -= 1;
        }
        for (p, shown) in TRANSFORM_ORDER.into_iter().zip(layout.props) {
            if !shown {
                continue;
            }
            let split = p == Prop::Position && layout.separate;
            let n = 1 + usize::from(split);
            if offset < n {
                return TimelineRow::Property(p, split.then_some(offset));
            }
            offset -= n;
        }
        let range = layout.essential.as_ref().expect("row outside layer");
        if offset == 0 {
            return TimelineRow::Group(Group::Essential);
        }
        TimelineRow::Essential(&self.essential[range.start + offset - 1])
    }

    fn window(&self, visible: Range<usize>) -> Rows<'_> {
        let mut k = self.prefix_rows.partition_point(|&p| p <= visible.start) - 1;
        visible
            .map(|j| {
                if j == self.prefix_rows[k + 1] {
                    k += 1;
                }
                (
                    self.filtered_layers[k],
                    self.row(k, j - self.prefix_rows[k]),
                )
            })
            .collect()
    }
}

impl Panel {
    fn toggle_effect(&mut self, id: &str) {
        if !self.open_fx.remove(id) {
            self.open_fx.insert(id.to_owned());
        }
        self.fx_revision = self.fx_revision.wrapping_add(1);
    }

    fn row_index(
        &mut self,
        layers: &[Layer],
        epoch: u64,
        ae: &AeUiState,
        shy: bool,
    ) -> Arc<RowIndex> {
        let i = &self.index;
        let first_id = layers.first().map(|l| l.id.as_str());
        if i.prefix_rows.is_empty()
            || i.layers_ptr != layers.as_ptr() as usize
            || i.first_layer_id.as_deref() != first_id
            || i.epoch != epoch
            || i.by_id.len() != layers.len()
            || i.twirls_revision != ae.twirls_revision()
            || i.fx_revision != self.fx_revision
            || i.shy != shy
            || i.filter != self.filter
        {
            self.index = Arc::new(RowIndex::build(layers, epoch, ae, self, shy));
        }
        Arc::clone(&self.index)
    }
}

fn visible_rows(count: usize, scroll: f32, height: f32) -> std::ops::Range<usize> {
    ((scroll / ROW_H).floor() as usize).min(count)
        ..(((scroll + height) / ROW_H).ceil() as usize).min(count)
}

#[derive(Clone, Default)]
struct Panel {
    #[cfg(test)]
    rendered_rows: Range<usize>,
    index: Arc<RowIndex>,
    fx_revision: u64,
    modes: bool,
    blur: bool,
    split: f32,
    scroll: f32,
    filter: String,
    start: f64,
    end: f64,
    rename: Option<(String, String)>,
    open_fx: BTreeSet<String>,
    unlinked: BTreeSet<String>,
    drag: Option<Drag>,
}
#[derive(Clone)]
enum Drag {
    Bar(usize, Option<bool>, f32),
    Keys(usize, i64, f32, bool),
    Box(Pos2, bool),
}

#[derive(Clone, Copy)]
pub(crate) struct TimeAxis {
    pub rect: Rect,
    pub start: f64,
    pub end: f64,
}
impl TimeAxis {
    fn span(self) -> f32 {
        (self.rect.width() - 16.).max(1.)
    }
    pub fn x(self, f: f64) -> f32 {
        self.rect.left() + 8. + self.span() * ((f - self.start) / (self.end - self.start)) as f32
    }
    pub fn frame(self, x: f32) -> f64 {
        self.start + ((x - self.rect.left() - 8.) / self.span()) as f64 * (self.end - self.start)
    }
    fn delta(self, dx: f32) -> i64 {
        (self.frame(self.rect.left() + 8. + dx) - self.start).round() as i64
    }
}
pub(crate) fn cell(r: Rect, x: f32, width: f32) -> Rect {
    Rect::from_min_size(r.min + vec2(x, 0.), vec2(width.max(0.), r.height()))
}
fn band(r: Rect, y: f32, height: f32) -> Rect {
    Rect::from_min_size(r.min + vec2(0., y), vec2(r.width(), height))
}
pub(crate) fn text(p: &Painter, r: Rect, s: impl ToString, color: Color32) {
    p.with_clip_rect(r).text(
        r.left_center() + vec2(4., 0.),
        Align2::LEFT_CENTER,
        s,
        FontId::proportional(FONT_SIZE),
        color,
    );
}
fn child(ui: &mut Ui, r: Rect, id: Id) -> Ui {
    let mut sub = ui.new_child(
        UiBuilder::new()
            .id_salt(id)
            .max_rect(r)
            .layout(egui::Layout::left_to_right(egui::Align::Center)),
    );
    sub.set_clip_rect(ui.clip_rect().intersect(r));
    sub.spacing_mut().interact_size.y = 17.;
    sub.spacing_mut().item_spacing.x = 2.;
    sub
}
fn icon(p: &Painter, r: Rect, i: Icon, color: Color32) {
    paint_icon(
        p,
        Rect::from_center_size(r.center(), vec2(12., 12.)),
        i,
        color,
    );
}
pub(crate) fn button(ui: &Ui, id: Id, r: Rect, i: Icon, active: bool, hint: &str) -> bool {
    let resp = ui.interact(r, id, Sense::click()).on_hover_text(hint);
    if resp.hovered() || active {
        ui.painter().rect_filled(
            r.shrink(1.),
            2.,
            if active { ROW_SELECTED } else { BORDER_STRONG },
        );
    }
    icon(
        ui.painter(),
        r,
        i,
        if active { FOCUS_BLUE } else { TEXT_MAIN },
    );
    resp.clicked()
}
fn popup(ui: &Ui, resp: &Response, show: impl FnOnce(&mut Ui)) {
    let id = resp.id.with("popup");
    if resp.clicked() {
        ui.memory_mut(|m| m.toggle_popup(id))
    }
    egui::popup_below_widget(
        ui,
        id,
        resp,
        egui::PopupCloseBehavior::CloseOnClickOutside,
        |ui| {
            ui.set_min_width(112.);
            egui::ScrollArea::vertical().max_height(270.).show(ui, show);
        },
    );
}
fn dropdown(ui: &Ui, r: Rect, id: Id, label: &str, show: impl FnOnce(&mut Ui)) {
    let resp = ui.interact(r, id, Sense::click()).on_hover_text(label);
    let p = ui.painter();
    p.rect_filled(
        r.shrink(1.),
        2.,
        if resp.hovered() {
            BORDER_STRONG
        } else {
            BG_DEEP
        },
    );
    text(p, cell(r, 0., r.width() - 12.), label, TEXT_MAIN);
    icon(p, cell(r, r.width() - 13., 12.), Icon::TwirlDown, TEXT_DIM);
    popup(ui, &resp, show);
}
fn edit_layer(l: &Layer, edit: impl FnOnce(&mut Layer) + 'static) -> UiAction {
    UiAction::EditLayer {
        layer_id: l.id.clone(),
        edit: Box::new(edit),
    }
}
fn op(actions: &mut Vec<UiAction>, cmd: CommandOp) {
    actions.push(UiAction::ApplyOps(vec![cmd]))
}
fn select(ed: &mut Editor, l: &Layer, additive: bool, actions: &mut Vec<UiAction>) {
    ed.select_layer(&l.id, additive);
    actions.push(UiAction::SelectLayer {
        layer_id: l.id.clone(),
        additive,
    });
}
fn seek(ed: &mut Editor, c: &Composition, f: i64, actions: &mut Vec<UiAction>) {
    ed.frame = f.clamp(0, (c.duration_frames - 1).max(0));
    actions.push(UiAction::SetFrame(ed.frame));
}
fn human(l: &Layer, p: Prop) -> bool {
    l.property_locks.get(p.path()) == Some(&LockOwner::Human)
        || match p.track(l, 0) {
            Track::Scalar(t) => t.locked_by,
            Track::Vector(t, _) => t.locked_by,
        } == Some(LockOwner::Human)
}
pub(super) fn human_badge(l: &Layer) -> bool {
    l.property_locks.values().any(|o| *o == LockOwner::Human)
        || PROPS.iter().any(|&pr| human(l, pr))
        || l.effects
            .iter()
            .any(|e| e.locked_by == Some(LockOwner::Human))
}
fn unlock_shield(ui: &Ui, rect: Rect) -> bool {
    icon(ui.painter(), rect, Icon::HumanShield, HUMAN_LOCK);
    ui.interact(rect, ui.id().with("unlock"), Sense::click())
        .on_hover_text("Locked by Human — click to unlock")
        .clicked()
}

fn unlock(c: &Composition, l: &Layer, property_path: String) -> CommandOp {
    CommandOp::SetPropertyLock {
        comp_id: c.id.clone(),
        layer_id: l.id.clone(),
        property_path,
        locked_by: None,
    }
}

fn can_parent(c: &Composition, source: &str, target: &Layer) -> bool {
    let mut node = target;
    for _ in 0..c.layers.len() {
        if node.id == source {
            return false;
        }
        let Some(next) = node.parent_id.as_deref().and_then(|id| c.find_layer(id)) else {
            return true;
        };
        node = next;
    }
    false
}
fn set_parent(c: &Composition, l: &Layer, parent: Option<&Layer>, actions: &mut Vec<UiAction>) {
    if l.locked || parent.is_some_and(|target| !can_parent(c, &l.id, target)) {
        return;
    }
    op(
        actions,
        CommandOp::SetLayerParent {
            comp_id: c.id.clone(),
            layer_id: l.id.clone(),
            parent_id: parent.map(|t| t.id.clone()),
        },
    );
}
fn spiral(ui: &Ui, r: Rect, id: Id, l: &Layer, prop: Option<Prop>, ae: &mut AeUiState) {
    let resp = ui
        .interact(r, id, Sense::drag())
        .on_hover_text(if prop.is_some() {
            "Expression pick whip"
        } else {
            "Parent pick whip"
        });
    icon(
        ui.painter(),
        r,
        Icon::PickWhipSpiral,
        if resp.hovered() { FOCUS_BLUE } else { TEXT_DIM },
    );
    if prop.is_none() && ae.snapshot_scenario == crate::ae_state::SnapshotScenario::PickWhipGizmo {
        if l.name == "OurVideo Title" {
            ui.data_mut(|d| d.insert_temp(Id::new("snapshot target"), r.center() - vec2(165., 0.)));
        }
        if l.name == "Caption" {
            ae.pick_whip = Some(PickWhipState {
                source_layer_id: l.id.clone(),
                source_prop: None,
                origin: r.center(),
            });
        }
    }
    if !l.locked && resp.drag_started() {
        ae.pick_whip = Some(PickWhipState {
            source_layer_id: l.id.clone(),
            source_prop: prop,
            origin: r.center(),
        });
    }
}
fn finish_whip(
    ui: &Ui,
    c: &Composition,
    ae: &mut AeUiState,
    target: Option<(&Layer, Option<Prop>)>,
    actions: &mut Vec<UiAction>,
) {
    let Some(w) = ae.pick_whip.as_ref() else {
        return;
    };
    let (pointer, down, cancel) = ui.input(|i| {
        (
            i.pointer.interact_pos(),
            i.pointer.primary_down(),
            i.key_pressed(Key::Escape),
        )
    });
    let simulated = ae.snapshot_scenario == crate::ae_state::SnapshotScenario::PickWhipGizmo;
    let pointer = if simulated {
        ui.data(|d| d.get_temp::<Pos2>(Id::new("snapshot target")))
    } else {
        pointer
    };
    if simulated || down && !cancel {
        if let Some(end) = pointer {
            let p = ui.ctx().layer_painter(egui::LayerId::new(
                egui::Order::Foreground,
                ui.id().with("whip"),
            ));
            let d = vec2(((end.x - w.origin.x).abs() * 0.48).max(24.), 0.);
            p.add(egui::epaint::CubicBezierShape::from_points_stroke(
                [w.origin, w.origin + d, end - d, end],
                false,
                Color32::TRANSPARENT,
                Stroke::new(1.8_f32, FOCUS_BLUE),
            ));
            p.add(Shape::convex_polygon(
                vec![end, end - vec2(8., 4.), end - vec2(8., -4.)],
                FOCUS_BLUE,
                Stroke::NONE,
            ));
        }
        return;
    }
    let w = ae.pick_whip.take().unwrap();
    if cancel || !ui.input(|i| i.pointer.primary_released()) {
        return;
    }
    let Some((target, dest)) = target else { return };
    let Some(l) = c.find_layer(&w.source_layer_id).filter(|l| !l.locked) else {
        return;
    };
    if let Some(src) = w.source_prop {
        let dest = dest.unwrap_or(src);
        if target.id == l.id && dest == src {
            return;
        }
        let expression = format!("thisComp.layer({}).{}", json!(target.name), dest.path());
        actions.push(edit_layer(l, move |l| {
            let t = &mut l.transform;
            macro_rules! link {
                ($a:expr) => {{
                    $a.expression = Some(expression);
                    $a.locked_by = Some(LockOwner::Human);
                }};
            }
            match src {
                Prop::Anchor => link!(t.anchor),
                Prop::Scale => link!(t.scale),
                Prop::Position => link!(t.position),
                Prop::Rotation => link!(t.rotation),
                Prop::Opacity => link!(t.opacity),
            }
            l.property_locks.insert(src.path().into(), LockOwner::Human);
        }))
    } else {
        set_parent(c, l, (l.id != target.id).then_some(target), actions)
    }
}

const LEFT: [(Icon, &str); 4] = [
    (Icon::Eye, "Video"),
    (Icon::AudioSpeaker, "Audio"),
    (Icon::SoloDot, "Solo"),
    (Icon::Lock, "Lock"),
];
const CENTER: [(Icon, &str); 8] = [
    (Icon::ShyGuy, "Shy"),
    (Icon::CollapseSun, "Collapse transformations"),
    (Icon::QualitySlash, "Best quality"),
    (Icon::FxBadge, "Effects"),
    (Icon::FrameBlend, "Frame blending"),
    (Icon::MotionBlur, "Motion blur"),
    (Icon::AdjustmentHalf, "Adjustment layer"),
    (Icon::Cube3D, "3D layer"),
];
fn columns(ui: &Ui, r: Rect, modes: bool) {
    let p = ui.painter();
    for (j, (i, _)) in LEFT.iter().enumerate() {
        icon(p, cell(r, j as f32 * 16., 16.), *i, TEXT_DIM)
    }
    let mid = r.width() - 238.;
    text(p, cell(r, 96., 26.), "#", TEXT_DIM);
    text(p, cell(r, 122., mid - 122.), "Layer Name", TEXT_MAIN);
    if modes {
        text(p, cell(r, mid, 68.), "Mode", TEXT_DIM);
        text(p, cell(r, mid + 68., 60.), "TrkMat", TEXT_DIM);
    } else {
        for (j, (i, _)) in CENTER.iter().enumerate() {
            icon(p, cell(r, mid + j as f32 * 16., 16.), *i, TEXT_DIM)
        }
    }
    text(p, cell(r, mid + 128., 110.), "Parent & Link", TEXT_MAIN);
    dividers(p, r, modes);
}
fn dividers(p: &Painter, r: Rect, modes: bool) {
    let mid = r.right() - 238.;
    for x in (1..=4).map(|n| r.left() + 16. * n as f32).chain([
        r.left() + 94.,
        r.left() + 122.,
        mid,
        mid + 128.,
    ]) {
        p.vline(x, r.y_range(), Stroke::new(1_f32, SPLITTER));
    }
    if modes {
        p.vline(mid + 68., r.y_range(), Stroke::new(1_f32, SPLITTER));
    } else {
        for n in 1..8 {
            p.vline(
                mid + 16. * n as f32,
                r.y_range(),
                Stroke::new(1_f32, SPLITTER),
            );
        }
    }
}
fn modes(ui: &Ui, r: Rect, c: &Composition, l: &Layer, actions: &mut Vec<UiAction>) {
    dropdown(
        ui,
        cell(r, 0., 68.),
        ui.id().with("blend"),
        &format!("{:?}", l.blend_mode),
        |ui| {
            for mode in BlendMode::ALL {
                if ui
                    .selectable_label(l.blend_mode == mode, format!("{mode:?}"))
                    .clicked()
                {
                    op(
                        actions,
                        CommandOp::SetLayerBlendMode {
                            comp_id: c.id.clone(),
                            layer_id: l.id.clone(),
                            blend_mode: mode,
                        },
                    );
                    ui.close_menu();
                }
            }
        },
    );
    let matte = l.track_matte.as_ref();
    let label = matte.map_or("None".into(), |m| format!("{:?}", m.mode));
    dropdown(ui, cell(r, 68., 60.), ui.id().with("matte"), &label, |ui| {
        let mut set = |track_matte| {
            op(
                actions,
                CommandOp::SetLayerTrackMatte {
                    comp_id: c.id.clone(),
                    layer_id: l.id.clone(),
                    track_matte,
                },
            )
        };
        if ui.selectable_label(matte.is_none(), "None").clicked() {
            set(None);
            ui.close_menu()
        }
        for other in c.layers.iter().filter(|t| t.id != l.id) {
            ui.menu_button(&other.name, |ui| {
                use TrackMatteMode::*;
                for mode in [Alpha, AlphaInverted, Luma, LumaInverted] {
                    if ui.button(format!("{mode:?}")).clicked() {
                        set(Some(TrackMatte {
                            mode,
                            matte_layer_id: Some(other.id.clone()),
                        }));
                        ui.close_menu();
                    }
                }
            });
        }
    });
}
fn layer_row(
    ui: &mut Ui,
    r: Rect,
    c: &Composition,
    n: usize,
    ed: &mut Editor,
    ae: &mut AeUiState,
    state: &mut Panel,
    actions: &mut Vec<UiAction>,
) {
    let l = &c.layers[n];
    let id = ui.id();
    let f = *ae.layer_flags_mut(l);
    let mid = r.width() - 238.;
    let p = ui.painter().clone();
    dividers(&p, r, state.modes);
    let states = [
        l.enabled,
        !f.audio_muted,
        l.solo,
        l.locked,
        l.shy,
        f.collapse_transform,
        !f.quality_draft,
        l.effects.iter().any(|effect| effect.enabled),
        f.frame_blend,
        f.motion_blur,
        l.kind == LayerKind::Adjustment,
        f.is_3d,
    ];
    for (j, (i, hint)) in LEFT.into_iter().chain(CENTER).enumerate() {
        if j >= 4 && state.modes {
            break;
        }
        let box_r = cell(
            r,
            if j < 4 {
                16. * j as f32
            } else {
                mid + 16. * (j - 4) as f32
            },
            16.,
        );
        let resp = ui
            .interact(box_r, id.with(j), Sense::click())
            .on_hover_text(hint);
        icon(
            &p,
            box_r,
            i,
            if states[j] {
                if resp.hovered() {
                    FOCUS_BLUE
                } else {
                    Color32::from_gray(0xe0)
                }
            } else if resp.hovered() {
                SWITCH_HOVER
            } else {
                SWITCH_IDLE
            },
        );
        if resp.clicked() && (!l.locked || j == 3) {
            let flags = ae.layer_flags_mut(l);
            match j {
                0 | 2 | 3 | 4 => {
                    let path = ["enabled", "", "solo", "locked", "shy"][j];
                    actions.push(edit_layer(l, move |l| edit::toggle_switch(l, path)));
                }
                1 => flags.audio_muted ^= true,
                5 => flags.collapse_transform ^= true,
                6 => flags.quality_draft ^= true,
                7 => {
                    let ops = l
                        .effects
                        .iter()
                        .filter(|effect| effect.enabled == states[j])
                        .cloned()
                        .map(|mut effect| {
                            effect.enabled = !states[j];
                            CommandOp::UpsertEffect {
                                comp_id: c.id.clone(),
                                layer_id: l.id.clone(),
                                effect,
                            }
                        })
                        .collect::<Vec<_>>();
                    if !ops.is_empty() {
                        actions.push(UiAction::ApplyOps(ops));
                    }
                }
                8 => flags.frame_blend ^= true,
                9 => flags.motion_blur ^= true,
                10 => {
                    let original = id.with("original kind");
                    let kind = if l.kind == LayerKind::Adjustment {
                        ui.data(|d| d.get_temp(original))
                            .unwrap_or(LayerKind::Solid)
                    } else {
                        ui.data_mut(|d| d.insert_temp(original, l.kind));
                        LayerKind::Adjustment
                    };
                    actions.push(edit_layer(l, move |l| l.kind = kind))
                }
                _ => flags.is_3d ^= true,
            }
        }
    }
    let expanded = ae.twirl(&l.id).is_some_and(|t| t.expanded);
    if twirl(ui, cell(r, 64., 16.), expanded) {
        let t = ae.twirl_mut(&l.id);
        t.toggle_main();
        if t.expanded {
            t.transform_open = true
        }
    }
    let sw = cell(r, 80., 14.);
    p.rect_filled(
        Rect::from_center_size(sw.center(), vec2(10., 12.)),
        1.,
        f.label.color(),
    );
    let label = ui
        .interact(sw, id.with("label"), Sense::click())
        .on_hover_text(f.label.name());
    popup(ui, &label, |ui| {
        for row in ALL_LABELS[1..].chunks(4) {
            ui.horizontal(|ui| {
                for col in row {
                    let (r, resp) = ui.allocate_exact_size(vec2(21., 18.), Sense::click());
                    ui.painter().rect_filled(r, 1., col.color());
                    if resp.on_hover_text(col.name()).clicked() {
                        ae.layer_flags_mut(l).label = *col;
                        ui.close_menu()
                    }
                }
            });
        }
        if ui.button("None").clicked() {
            ae.layer_flags_mut(l).label = LabelColor::None;
            ui.close_menu()
        }
    });
    p.text(
        cell(r, 94., 28.).center(),
        Align2::CENTER_CENTER,
        n + 1,
        FontId::monospace(FONT_SMALL),
        TEXT_DIM,
    );
    let name = cell(r, 123., mid - 124.);
    let mut finish = false;
    if let Some((_, buf)) = state.rename.as_mut().filter(|(lid, _)| *lid == l.id) {
        let mut sub = child(ui, name, id.with("rename"));
        let edit = sub.add(
            egui::TextEdit::singleline(buf)
                .id(id.with("input"))
                .background_color(BG_DEEP)
                .desired_width(name.width()),
        );
        if sub.input(|i| i.key_pressed(Key::Escape)) {
            finish = true
        } else if edit.lost_focus() || edit.has_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
            finish = true;
            if !buf.trim().is_empty() && *buf != l.name {
                let value = buf.trim().to_owned();
                actions.push(edit_layer(l, move |l| l.name = value));
            }
        } else if !edit.has_focus() {
            edit.request_focus()
        }
    } else {
        let mut offset = 0.;
        if l.kind == LayerKind::SmartPrecomp {
            icon(&p, cell(name, 0., 14.), Icon::SmartPrecomp, HOT_TEXT);
            offset += 14.
        }
        if human_badge(l) {
            if unlock_shield(ui, cell(name, offset, 14.)) {
                let paths: BTreeSet<_> = l
                    .property_locks
                    .iter()
                    .filter(|(_, owner)| **owner == LockOwner::Human)
                    .map(|(key, _)| key.clone())
                    .chain(
                        PROPS
                            .into_iter()
                            .filter(|&pr| human(l, pr))
                            .map(|pr| pr.path().to_owned()),
                    )
                    .chain(
                        l.effects
                            .iter()
                            .filter(|e| e.locked_by == Some(LockOwner::Human))
                            .map(|e| format!("effects.{}", e.id)),
                    )
                    .collect();
                actions.push(UiAction::ApplyOps(
                    paths.into_iter().map(|path| unlock(c, l, path)).collect(),
                ));
            }
            offset += 14.;
        }
        text(
            &p,
            cell(name, offset, name.width() - offset),
            &l.name,
            TEXT_MAIN,
        );
        let resp = ui
            .interact(
                cell(name, offset, name.width() - offset),
                id.with("name"),
                Sense::click(),
            )
            .on_hover_text(&l.name);
        if resp.clicked() {
            select(ed, l, ui.input(|i| i.modifiers.shift), actions)
        }
        if resp.double_clicked() && !l.locked {
            state.rename = Some((l.id.clone(), l.name.clone()))
        }
    }
    if finish {
        state.rename = None
    }
    if state.modes {
        let mode_rect = cell(r, mid, 128.);
        let mut mode_ui = child(ui, mode_rect, id.with("modes"));
        if l.locked {
            mode_ui.disable()
        }
        modes(&mode_ui, mode_rect, c, l, actions)
    }
    spiral(
        ui,
        cell(r, mid + 128., 18.),
        id.with("parent whip"),
        l,
        None,
        ae,
    );
    let current = l
        .parent_id
        .as_deref()
        .and_then(|id| state.index.layer(c, id))
        .map_or("None", |a| a.name.as_str());
    dropdown(
        ui,
        cell(r, mid + 146., 92.),
        id.with("parent"),
        current,
        |ui| {
            if ui.button("None").clicked() {
                set_parent(c, l, None, actions);
                ui.close_menu()
            }
            for a in &c.layers {
                if a.id != l.id
                    && ui
                        .add_enabled(can_parent(c, &l.id, a), egui::Button::new(&a.name))
                        .clicked()
                {
                    set_parent(c, l, Some(a), actions);
                    ui.close_menu()
                }
            }
        },
    );
}
fn twirl(ui: &Ui, r: Rect, open: bool) -> bool {
    button(
        ui,
        ui.id().with("expand"),
        r,
        if open {
            Icon::TwirlDown
        } else {
            Icon::TwirlRight
        },
        false,
        if open { "Collapse" } else { "Expand" },
    )
}
pub(crate) fn key_icon(i: InterpolationKind) -> Icon {
    match i {
        InterpolationKind::Linear => Icon::KeyDiamond,
        InterpolationKind::Bezier => Icon::KeyHourglass,
        InterpolationKind::Hold => Icon::KeyHoldSquare,
    }
}
pub(crate) fn property_name(p: Prop) -> &'static str {
    match p {
        Prop::Position => "Position",
        Prop::Scale => "Scale",
        Prop::Anchor => "Anchor Point",
        Prop::Rotation => "Rotation",
        Prop::Opacity => "Opacity",
    }
}
fn remove_keys(l: &mut Layer, p: Prop, f: i64, all: bool, value: [f64; 2]) {
    let t = &mut l.transform;
    macro_rules! remove {
        ($a:expr,$value:expr) => {{
            $a.keyframes.retain(|k| !all && k.frame != f);
            if $a.keyframes.is_empty() {
                $a.default_value = $value;
            }
            $a.locked_by = Some(LockOwner::Human);
        }};
    }
    match p {
        Prop::Position => remove!(t.position, value),
        Prop::Scale => remove!(t.scale, value),
        Prop::Anchor => remove!(t.anchor, value),
        Prop::Rotation => remove!(t.rotation, value[0]),
        Prop::Opacity => remove!(t.opacity, value[0]),
    }
    l.property_locks.insert(p.path().into(), LockOwner::Human);
}
fn property_row(
    ui: &mut Ui,
    r: Rect,
    c: &Composition,
    l: &Layer,
    p: Prop,
    axis: Option<usize>,
    ed: &mut Editor,
    ae: &mut AeUiState,
    state: &mut Panel,
    actions: &mut Vec<UiAction>,
) {
    let id = ui.id();
    let f = ed.frame;
    let track = p.track(l, 0);
    let mut v = p.value(l, f);
    let exists = track.at(f).is_some();
    let mut activate = false;
    for (j, (ico, lit, hint)) in [
        (Icon::KeyPrev, false, "Previous key"),
        (Icon::KeyDiamond, exists, "Add or remove key"),
        (Icon::KeyNext, false, "Next key"),
        (Icon::Stopwatch, track.len() > 0, "Toggle animation"),
    ]
    .into_iter()
    .enumerate()
    {
        if !button(
            ui,
            id.with(j),
            cell(r, 3. + 16. * j as f32, 16.),
            ico,
            lit,
            hint,
        ) {
            continue;
        }
        activate = true;
        if j == 0 || j == 2 {
            let index = if j == 0 {
                track.partition(|x| x < f).checked_sub(1)
            } else {
                Some(track.partition(|x| x <= f))
            };
            if let Some(key) = index.and_then(|k| track.get(k)) {
                seek(ed, c, key.frame, actions)
            }
        } else if !l.locked {
            let all = j == 3;
            if exists || all && track.len() != 0 {
                actions.push(edit_layer(l, move |l| remove_keys(l, p, f, all, v)));
                if ed.selected == l.id {
                    ed.keys.retain(|&(pr, k)| pr != p || !all && k != f)
                }
            } else {
                op(actions, p.set(c, l, f, v, true))
            }
        }
    }
    let name = match axis {
        Some(0) => "X Position",
        Some(_) => "Y Position",
        None => property_name(p),
    };
    let label = cell(r, 93., 92.);
    text(
        ui.painter(),
        label,
        name,
        if ed.selected == l.id && ed.prop == p && axis.is_none_or(|a| a == ed.axis) {
            HOT_TEXT
        } else {
            TEXT_MAIN
        },
    );
    if human(l, p) && unlock_shield(ui, cell(r, 185., 16.)) {
        op(actions, unlock(c, l, p.path().into()));
    }
    let resp = ui.interact(label, id.with("name"), Sense::click());
    if resp.clicked() {
        activate = true;
        ed.keys.clear()
    }
    if p == Prop::Position {
        resp.context_menu(|ui| {
            let mut separate = ae.twirl(&l.id).is_some_and(|t| t.separate_dimensions);
            if ui.checkbox(&mut separate, "Separate Dimensions").changed() {
                ae.twirl_mut(&l.id).separate_dimensions = separate;
                ui.close_menu()
            }
        });
    }
    if p == Prop::Scale {
        let linked = !state.unlinked.contains(&l.id);
        if button(
            ui,
            id.with("scale"),
            cell(r, 206., 18.),
            Icon::SeparateDimensions,
            linked,
            "Constrain proportions",
        ) {
            if linked {
                state.unlinked.insert(l.id.clone());
            } else {
                state.unlinked.remove(&l.id);
            }
        }
    }
    let mut x = 225.;
    for a in 0..if p.vector(l).is_some() { 2 } else { 1 } {
        if axis.is_some_and(|n| a != n) {
            continue;
        }
        let width = if p == Prop::Rotation { 100. } else { 68. };
        let cfg = ScrubConfig {
            width,
            rotation_mode: p == Prop::Rotation,
            suffix: if matches!(p, Prop::Opacity | Prop::Scale) {
                "%"
            } else {
                ""
            },
            min: if p == Prop::Opacity {
                0.
            } else {
                f64::NEG_INFINITY
            },
            max: if p == Prop::Opacity {
                100.
            } else {
                f64::INFINITY
            },
            ..Default::default()
        };
        let mut sub = child(ui, cell(r, x, width), id.with(("val", a)));
        if l.locked {
            sub.disable()
        }
        let old = v[a];
        let result = scrub_value(&mut sub, id.with(("scrub", a)), &mut v[a], cfg);
        if result.changed && !l.locked {
            if p == Prop::Scale && !state.unlinked.contains(&l.id) {
                v[1 - a] = if old.abs() > 1e-9 {
                    v[1 - a] * v[a] / old
                } else {
                    v[a]
                };
            }
            op(actions, p.set(c, l, f, v, false));
            ed.axis = a;
            activate = true;
        }
        x += width + 3.;
    }
    if activate {
        if l.id != ed.selected {
            select(ed, l, false, actions)
        }
        ed.prop = p;
        ed.axis = axis.unwrap_or(if p.vector(l).is_some() {
            ed.axis.min(1)
        } else {
            0
        });
    }
    spiral(
        ui,
        cell(r, r.width() - 22., 20.),
        id.with("prop whip"),
        l,
        Some(p),
        ae,
    );
}

fn parameter(ui: &mut Ui, r: Rect, name: &str, value: &Value) -> Option<Value> {
    text(ui.painter(), cell(r, 110., 113.), name, TEXT_MAIN);
    let id = ui.id().with(name);
    let mut sub = child(ui, cell(r, 225., r.width() - 230.), id);
    if let Some(mut v) = value.as_f64() {
        let res = scrub_value(
            &mut sub,
            id.with("value"),
            &mut v,
            ScrubConfig {
                speed: 0.1,
                decimals: 2,
                width: 98.,
                ..Default::default()
            },
        );
        return res.changed.then(|| json!(v));
    }
    if let Some(mut v) = value.as_bool() {
        return sub.checkbox(&mut v, "").changed().then(|| json!(v));
    }
    if let Some(s) = value.as_str().filter(|s| s.starts_with('#'))
        && let Ok(mut col) = Color32::from_hex(s)
    {
        return sub.color_edit_button_srgba(&mut col).changed().then(|| {
            let mut hex = col.to_hex();
            if s.len() == 7 && hex.len() == 9 {
                hex.truncate(7)
            }
            json!(hex)
        });
    }
    if let Some(v) = value
        .as_array()
        .filter(|v| matches!(v.len(), 3 | 4) && v.iter().all(|x| x.is_number()))
    {
        let mut color = [1.; 4];
        for (x, y) in color.iter_mut().zip(v) {
            *x = y.as_f64()? as f32
        }
        return sub
            .color_edit_button_rgba_unmultiplied(&mut color)
            .changed()
            .then(|| json!(color[..v.len()]));
    }
    let mut buf = ui.data(|d| d.get_temp::<String>(id)).unwrap_or_else(|| {
        value
            .as_str()
            .map(str::to_owned)
            .unwrap_or_else(|| value.to_string())
    });
    let field = sub.add(
        egui::TextEdit::singleline(&mut buf)
            .text_color(HOT_TEXT)
            .id(id.with("edit")),
    );
    if field.lost_focus() {
        ui.data_mut(|d| d.remove::<String>(id));
        if !ui.input(|i| i.key_pressed(Key::Escape)) {
            let new = if value.is_string() {
                Value::String(buf)
            } else {
                serde_json::from_str(&buf).ok()?
            };
            return (new != *value).then_some(new);
        }
    } else if field.has_focus() {
        ui.data_mut(|d| d.insert_temp(id, buf))
    }
    None
}
fn detail(
    ui: &mut Ui,
    r: Rect,
    row: TimelineRow,
    c: &Composition,
    l: &Layer,
    ae: &mut AeUiState,
    state: &mut Panel,
    actions: &mut Vec<UiAction>,
) {
    if l.locked && !matches!(row, TimelineRow::Group(_) | TimelineRow::Effect(_)) {
        ui.disable()
    }
    let id = ui.id();
    match row {
        TimelineRow::Group(g) => {
            let t = ae.twirl(&l.id).expect("only expanded layers have groups");
            let (name, open) = match g {
                Group::Masks => ("Masks", t.masks_open),
                Group::Transform => ("Transform", t.transform_open),
                Group::Effects => ("Effects", t.effects_open),
                Group::Essential => ("Essential Properties", t.essential_open),
            };
            if twirl(ui, cell(r, 74., 16.), open) {
                let t = ae.twirl_mut(&l.id);
                match g {
                    Group::Masks => t.masks_open ^= true,
                    Group::Transform => t.transform_open ^= true,
                    Group::Effects => t.effects_open ^= true,
                    Group::Essential => t.essential_open ^= true,
                }
            }
            text(ui.painter(), cell(r, 90., 180.), name, TEXT_MAIN);
            if g == Group::Masks
                && !l.locked
                && button(
                    ui,
                    id.with("new mask"),
                    cell(r, 145., 18.),
                    Icon::Plus,
                    false,
                    "Add mask",
                )
            {
                let index = l.masks.len();
                op(
                    actions,
                    crate::canvas::mask_op(c, l, crate::canvas::new_mask(index)),
                );
                actions.push(UiAction::SelectMask {
                    layer_id: l.id.clone(),
                    index,
                });
                ae.twirl_mut(&l.id).masks_open = true;
            }
        }
        TimelineRow::Mask(i) => {
            let mut m = l.masks[i].clone();
            text(
                ui.painter(),
                cell(r, 93., 75.),
                format!("Mask {}", i + 1),
                TEXT_MAIN,
            );
            dropdown(
                ui,
                cell(r, 168., 83.),
                id.with("mode"),
                &format!("{:?}", m.mode),
                |ui| {
                    for mode in [
                        MaskMode::Add,
                        MaskMode::Subtract,
                        MaskMode::Intersect,
                        MaskMode::None,
                    ] {
                        if ui
                            .selectable_value(&mut m.mode, mode, format!("{mode:?}"))
                            .clicked()
                        {
                            ui.close_menu()
                        }
                    }
                },
            );
            if ui
                .interact(cell(r, 93., 75.), id.with("mask"), Sense::click())
                .on_hover_text("Edit with Pen")
                .clicked()
            {
                actions.push(UiAction::SelectMask {
                    layer_id: l.id.clone(),
                    index: i,
                });
            }
            for (x, label, hint, value) in [
                (368., "Inv", "Inverted", &mut m.inverted),
                (392., "Cls", "Closed", &mut m.closed),
            ] {
                let area = cell(r, x, 24.);
                let response = ui
                    .interact(area, id.with(hint), Sense::click())
                    .on_hover_text(hint);
                if response.clicked() {
                    *value ^= true;
                }
                if *value || response.hovered() {
                    ui.painter().rect_filled(
                        area.shrink(1.),
                        2.,
                        if *value { ROW_SELECTED } else { ROW_HOVER },
                    );
                }
                ui.painter().text(
                    area.center(),
                    Align2::CENTER_CENTER,
                    label,
                    FontId::proportional(FONT_SMALL),
                    if *value { HOT_TEXT } else { TEXT_MAIN },
                );
            }
            let mut feather = m.feather_px as f64;
            let mut opacity = m.opacity as f64 * 100.;
            for (x, v, title, suffix, max) in [
                (256., &mut feather, "Feather", " px", f64::INFINITY),
                (312., &mut opacity, "Opacity", "%", 100.),
            ] {
                let mut sub = child(ui, cell(r, x, 55.), id.with(title));
                scrub_value(
                    &mut sub,
                    id.with(("mask", title)),
                    v,
                    ScrubConfig {
                        width: 55.,
                        min: 0.,
                        max,
                        suffix,
                        ..Default::default()
                    },
                );
                sub.response().on_hover_text(title);
            }
            m.feather_px = feather as f32;
            m.opacity = (opacity / 100.) as f32;
            if m != l.masks[i] && !l.locked {
                op(
                    actions,
                    CommandOp::UpsertMask {
                        comp_id: c.id.clone(),
                        layer_id: l.id.clone(),
                        mask: m,
                    },
                )
            }
        }
        TimelineRow::Effect(i) => {
            let fx = &l.effects[i];
            let open = state.open_fx.contains(&fx.id);
            if twirl(ui, cell(r, 90., 16.), open) {
                state.toggle_effect(&fx.id);
            }
            text(
                ui.painter(),
                cell(r, 108., r.width() - 140.),
                fx.plugin_id
                    .clone()
                    .unwrap_or_else(|| format!("{:?}", fx.kind)),
                TEXT_MAIN,
            );
            if button(
                ui,
                id.with("fx"),
                cell(r, r.width() - 25., 20.),
                Icon::FxBadge,
                fx.enabled,
                "Enable effect",
            ) && !l.locked
            {
                actions.push(UiAction::ToggleEffectEnabled {
                    layer_id: l.id.clone(),
                    effect_id: fx.id.clone(),
                })
            }
        }
        TimelineRow::Parameter(i, k) => {
            let fx = &l.effects[i];
            if let Some(value) = parameter(ui, r, k, &fx.params[k])
                && !l.locked
            {
                let mut effect = fx.clone();
                effect.params.insert(k.into(), value);
                op(
                    actions,
                    CommandOp::UpsertEffect {
                        comp_id: c.id.clone(),
                        layer_id: l.id.clone(),
                        effect,
                    },
                )
            }
        }
        TimelineRow::Essential(k) => {
            if let Some(spec) = &l.smart_precomp
                && let Some(value) = parameter(ui, r, k, &spec.props[k])
                && !l.locked
            {
                op(
                    actions,
                    CommandOp::SetSmartPrecompProps {
                        comp_id: c.id.clone(),
                        layer_id: l.id.clone(),
                        props_patch: BTreeMap::from([(k.into(), value)]),
                    },
                );
            }
        }
        _ => unreachable!("handled in the row dispatcher"),
    }
}
fn new_menu(ui: &mut Ui, templates: &[Template], actions: &mut Vec<UiAction>) {
    ui.menu_button("New", |ui| {
        for kind in [
            LayerKind::Solid,
            LayerKind::Text,
            LayerKind::Shape,
            LayerKind::Null,
            LayerKind::Adjustment,
        ] {
            if ui.button(format!("{kind:?}")).clicked() {
                actions.push(UiAction::AddLayer {
                    kind,
                    template: None,
                });
                ui.close_menu()
            }
        }
        ui.menu_button("Smart Pre-comp", |ui| {
            if templates.is_empty() && ui.button("Refresh templates").clicked() {
                actions.push(UiAction::RefreshTemplates);
                ui.close_menu()
            }
            for t in templates {
                if ui.button(&t.name).clicked() {
                    actions.push(UiAction::AddLayer {
                        kind: LayerKind::SmartPrecomp,
                        template: Some(t.clone()),
                    });
                    ui.close_menu()
                }
            }
        });
    });
}
fn drop_payload(
    ui: &Ui,
    input: &TimelineDrawInput,
    ae: &mut AeUiState,
    target: Option<&Layer>,
    actions: &mut Vec<UiAction>,
) {
    if !ui.input(|i| i.pointer.primary_released()) {
        return;
    }
    let payload = egui::DragAndDrop::payload::<DragPayload>(ui.ctx());
    let Some(payload) = payload.as_deref().or(ae.drag_payload.as_ref()) else {
        return;
    };
    match payload {
        DragPayload::Asset(id) => actions.push(UiAction::AddMedia(id.clone())),
        DragPayload::SmartTemplate(id) => {
            if let Some(t) = input.templates.iter().find(|t| t.template_id == *id) {
                actions.push(UiAction::AddLayer {
                    kind: LayerKind::SmartPrecomp,
                    template: Some(t.clone()),
                });
            }
        }
        _ => {
            if let Some(l) = target.filter(|l| !l.locked)
                && let Some(effect) =
                    crate::effect_controls_panel::resolve_effect(payload, input.plugins)
            {
                actions.push(UiAction::AddEffectToLayer {
                    layer_id: l.id.clone(),
                    effect,
                });
            }
        }
    }
    ae.drag_payload = None;
    egui::DragAndDrop::clear_payload(ui.ctx());
}

fn strip(
    ui: &mut Ui,
    r: Rect,
    c: &Composition,
    ed: &mut Editor,
    ae: &mut AeUiState,
    state: &mut Panel,
    actions: &mut Vec<UiAction>,
) {
    let id = ui.id();
    ui.painter().rect_filled(r, 0., PANEL_HEADER);
    let name_w = (r.width() * 0.18).clamp(75., 185.);
    text(ui.painter(), cell(r, 3., name_w - 6.), &c.name, TEXT_MAIN);
    ui.painter().hline(
        cell(r, 4., name_w - 8.).x_range(),
        r.bottom() - 1.,
        Stroke::new(1_f32, FOCUS_BLUE),
    );
    let mut sub = child(ui, cell(r, name_w, 98.), id.with("tc"));
    let mut f = ed.frame;
    if scrub_timecode(
        &mut sub,
        id.with("time"),
        &mut f,
        c.fps.num as f64 / c.fps.den as f64,
        (c.duration_frames - 1).max(0),
    ) {
        seek(ed, c, f, actions)
    }
    let x = name_w + 102.;
    let w = (r.width() - x - 110.).clamp(0., 134.);
    if w > 40. {
        icon(ui.painter(), cell(r, x, 16.), Icon::Search, TEXT_DIM);
        child(ui, cell(r, x + 17., w - 18.), id.with("filter")).add(
            egui::TextEdit::singleline(&mut state.filter)
                .hint_text("Filter layers")
                .desired_width(w - 22.),
        );
    }
    for (j, (i, v, label)) in [
        (Icon::ShyGuy, &mut ed.shy, "Hide shy layers"),
        (Icon::MotionBlur, &mut state.blur, "Motion blur"),
        (Icon::GraphEditor, &mut ed.graph, "Graph Editor"),
    ]
    .into_iter()
    .enumerate()
    {
        if button(
            ui,
            id.with(("master", j)),
            cell(r, x + w + j as f32 * 26., 24.),
            i,
            *v,
            label,
        ) {
            *v ^= true
        }
    }
    let a = ae.work_area_for(&c.id, c.duration_frames);
    if r.width() > x + w + 230. {
        ui.painter().text(
            r.right_center() - vec2(8., 0.),
            Align2::RIGHT_CENTER,
            format!(
                "Work Area   {} – {}   ·   {}f",
                a.start,
                a.end,
                a.end - a.start
            ),
            FontId::monospace(FONT_SMALL),
            TEXT_DIM,
        );
    }
}
fn area_change(area: &mut WorkArea, c: &Composition, actions: &mut Vec<UiAction>) {
    area.clamp(c.duration_frames);
    actions.push(UiAction::SetWorkArea {
        start: area.start,
        end: area.end,
    });
}
fn ruler(
    ui: &Ui,
    r: Rect,
    input: &TimelineDrawInput,
    ed: &mut Editor,
    state: &mut Panel,
    area: &mut WorkArea,
    actions: &mut Vec<UiAction>,
) -> TimeAxis {
    let c = input.comp;
    let duration = c.duration_frames.max(1) as f64;
    let id = ui.id();
    let p = ui.painter_at(r);
    let nav = band(r, 0., 12.);
    let work = band(r, 12., 12.);
    let scale = band(r, 24., 18.);
    let full = TimeAxis {
        rect: r,
        start: 0.,
        end: duration,
    };
    p.rect_filled(r, 0., PANEL_ALT);
    p.rect_filled(nav, 0., BG_DEEP);
    let window = Rect::from_x_y_ranges(
        full.x(state.start)..=full.x(state.end),
        nav.shrink(1.).y_range(),
    );
    p.rect_filled(window, 2., Color32::from_gray(76));
    let pan = ui
        .interact(nav, id.with("pan"), Sense::drag())
        .on_hover_cursor(CursorIcon::Grab);
    if pan.dragged() {
        let span = state.end - state.start;
        state.start = (state.start + pan.drag_delta().x as f64 * duration / full.span() as f64)
            .clamp(0., (duration - span).max(0.));
        state.end = state.start + span;
    }
    for end in [false, true] {
        let x = if end { window.right() } else { window.left() };
        let handle = Rect::from_center_size(
            pos2(x.clamp(nav.left() + 3., nav.right() - 3.), nav.center().y),
            vec2(6., 10.),
        );
        p.rect_filled(handle, 2., TEXT_DIM);
        let resp = ui
            .interact(handle, id.with(("zoom", end)), Sense::drag())
            .on_hover_cursor(CursorIcon::ResizeHorizontal);
        if resp.dragged()
            && let Some(pt) = resp.interact_pointer_pos()
        {
            let f = full.frame(pt.x);
            if end {
                state.end = f.clamp((state.start + 1.).min(duration), duration)
            } else {
                state.start = f.clamp(0., (state.end - 1.).max(0.))
            }
        }
    }
    let axis = TimeAxis {
        rect: r,
        start: state.start,
        end: state.end,
    };
    let a = axis.x(area.start as f64);
    let b = axis.x(area.end as f64);
    p.rect_filled(
        Rect::from_x_y_ranges(a..=b, work.y_range()),
        0.,
        WORK_AREA_BLUE.gamma_multiply(0.32),
    );
    for end in [false, true] {
        let edge = if end { b } else { a };
        if edge < r.left() || edge > r.right() {
            continue;
        }
        let handle = Rect::from_center_size(
            pos2(edge + if end { -2. } else { 2. }, work.center().y),
            vec2(5., 12.),
        );
        p.rect_filled(handle, 1., WORK_AREA_BLUE);
        let resp = ui
            .interact(
                handle.expand2(vec2(2., 0.)),
                id.with(("work", end)),
                Sense::drag(),
            )
            .on_hover_cursor(CursorIcon::ResizeHorizontal);
        if resp.dragged()
            && let Some(pt) = resp.interact_pointer_pos()
        {
            let f = axis.frame(pt.x).round() as i64;
            if end {
                area.end = f.max(area.start + 1)
            } else {
                area.start = f.min(area.end - 1)
            }
            area_change(area, c, actions)
        }
    }
    let fps = (c.fps.num as f64 / c.fps.den as f64).round().max(1.) as i64;
    let ppf = axis.span() as f64 / (axis.end - axis.start);
    let major = fps * (53. / (ppf * fps as f64)).ceil().max(1.) as i64;
    let minor = if ppf >= 5. { 1 } else { (major / 5).max(1) };
    for base in
        ((axis.start as i64 / major * major)..=axis.end.ceil() as i64).step_by(major as usize)
    {
        let x = axis.x(base as f64);
        p.vline(x, scale.y_range(), Stroke::new(1_f32, TEXT_MUTED));
        let label = p.layout_no_wrap(
            format!("{:02}:00", base / fps),
            FontId::monospace(FONT_SMALL),
            TEXT_DIM,
        );
        let width = label.size().x;
        if x >= r.left() && x <= r.right() {
            let left = if x + 4. + width <= r.right() {
                x + 4.
            } else {
                x - width - 4.
            };
            p.galley(
                pos2(left, scale.center().y - label.size().y * 0.5),
                label,
                TEXT_DIM,
            );
        }
        for f in (base + minor..base + major).step_by(minor as usize) {
            p.vline(
                axis.x(f as f64),
                scale.bottom() - 4. ..=scale.bottom(),
                Stroke::new(1_f32, TEXT_MUTED),
            );
        }
    }
    let resp = ui
        .interact(scale, id.with("ruler"), Sense::click_and_drag())
        .on_hover_cursor(CursorIcon::PointingHand);
    if (resp.clicked() || resp.is_pointer_button_down_on())
        && let Some(pt) = resp.interact_pointer_pos()
    {
        seek(ed, c, axis.frame(pt.x).round() as i64, actions)
    }
    let mut frames = input
        .ram_cached_frames
        .range(axis.start.floor() as i64..axis.end.ceil() as i64)
        .copied()
        .peekable();
    while let Some(first) = frames.next() {
        let mut end = first + 1;
        while frames.next_if_eq(&end).is_some() {
            end += 1
        }
        let left = axis.x(first as f64);
        p.rect_filled(
            Rect::from_x_y_ranges(
                left..=axis.x(end as f64).max(left + 1.),
                band(r, 42., 2.).y_range(),
            ),
            0.,
            RAM_GREEN,
        );
    }
    let x = axis.x(ed.frame as f64);
    let y = scale.top();
    p.add(Shape::convex_polygon(
        vec![
            pos2(x - 6., y),
            pos2(x + 6., y),
            pos2(x + 6., y + 11.),
            pos2(x, y + 18.),
            pos2(x - 6., y + 11.),
        ],
        FOCUS_BLUE,
        Stroke::NONE,
    ));
    axis
}

pub(crate) type Selection = BTreeSet<(Prop, i64)>;
type Moves = BTreeMap<(Prop, i64), i64>;
/// Pin the opposite endpoint and round only after applying the common scale.
fn stretch(frame: i64, anchor: i64, edge: i64, to: i64) -> i64 {
    if anchor == edge {
        return frame;
    }
    anchor
        + ((frame - anchor) as f64 * (to - anchor) as f64 / (edge - anchor) as f64).round() as i64
}
pub(crate) fn key_moves(l: &Layer, keys: &Selection, edge: i64, delta: i64, alt: bool) -> Moves {
    let Some(a) = keys.iter().map(|k| k.1).min() else {
        return Moves::new();
    };
    let b = keys.iter().map(|k| k.1).max().unwrap();
    let rescale = alt && a != b && (edge == a || edge == b);
    let anchor = if edge == a { b } else { a };
    let dest = edge + delta;
    let mut used = Selection::new();
    let mut moves = Moves::new();
    if rescale && (dest - anchor).signum() != (edge - anchor).signum() {
        return moves;
    }
    for &(p, f) in keys {
        let track = p.track(l, 0);
        let next = if rescale {
            stretch(f, anchor, edge, dest)
        } else {
            f + delta
        };
        // Reject collisions as a unit, including keys hidden by a filter.
        if track.at(f).is_none()
            || !used.insert((p, next))
            || !keys.contains(&(p, next)) && track.at(next).is_some()
        {
            return Moves::new();
        }
        moves.insert((p, f), next);
    }
    moves
}
pub(crate) fn apply_moves(l: &mut Layer, moves: &Moves) {
    for p in PROPS {
        if !moves.keys().any(|k| k.0 == p) {
            continue;
        }
        let t = &mut l.transform;
        macro_rules! shift {
            ($track:expr) => {{
                for k in &mut $track.keyframes {
                    if let Some(&next) = moves.get(&(p, k.frame)) {
                        k.frame = next;
                    }
                }
                $track.sort_keyframes();
                $track.locked_by = Some(LockOwner::Human);
            }};
        }
        match p {
            Prop::Anchor => shift!(t.anchor),
            Prop::Position => shift!(t.position),
            Prop::Scale => shift!(t.scale),
            Prop::Rotation => shift!(t.rotation),
            Prop::Opacity => shift!(t.opacity),
        }
        l.property_locks.insert(p.path().into(), LockOwner::Human);
    }
}
pub(crate) fn moved_selection(moves: &Moves) -> Selection {
    moves.iter().map(|(&(p, _), &f)| (p, f)).collect()
}
pub(crate) fn marquee(p: &Painter, r: Rect) {
    p.rect_filled(r, 0., FOCUS_BLUE.gamma_multiply(0.16));
    p.rect_stroke(r, 0., Stroke::new(1_f32, FOCUS_BLUE), StrokeKind::Inside);
}
fn draw_bar(
    p: &Painter,
    r: Rect,
    l: &Layer,
    axis: TimeAxis,
    scene: &SceneIr,
    c: &Composition,
    label: LabelColor,
    drag: Option<(Option<bool>, i64)>,
) {
    let (mut a, mut b) = (l.in_frame, l.out_frame);
    let mut offset = 0;
    if let Some((trim, df)) = drag {
        match trim {
            Some(true) => b = (b + df).max(a + 1),
            Some(false) => a = (a + df).min(b - 1),
            None => {
                a += df;
                b += df;
                offset = df
            }
        }
    }
    let y = r.shrink2(vec2(0., 2.)).y_range();
    let span = |a: i64, b: i64| Rect::from_x_y_ranges(axis.x(a as f64)..=axis.x(b as f64), y);
    if l.smart_precomp.is_some() {
        let w = edit::bounds(scene, c, l);
        for wing in [span(w.start + offset, a), span(b, w.end + offset)] {
            let wing = wing.intersect(axis.rect);
            if wing.is_positive() {
                p.rect_filled(wing, 0., label.bar_fill().gamma_multiply(0.32));
                let clip = p.with_clip_rect(wing);
                let mut x = wing.left() - 12.;
                while x < wing.right() {
                    clip.line_segment(
                        [pos2(x, wing.bottom()), pos2(x + 10., wing.top())],
                        Stroke::new(1_f32, label.bar_border().gamma_multiply(0.56)),
                    );
                    x += 6.;
                }
            }
        }
    }
    let bar = span(a, b);
    p.rect_filled(bar, 1., label.bar_fill());
    p.rect_stroke(
        bar,
        1.,
        Stroke::new(1_f32, label.bar_border()),
        StrokeKind::Inside,
    );
    if bar.width() > 11. {
        for x in [bar.left() + 3., bar.right() - 3.] {
            p.vline(
                x,
                bar.shrink(4.).y_range(),
                Stroke::new(1_f32, Color32::from_black_alpha(135)),
            );
        }
    }
}
fn visible_keys(track: Track<'_>, axis: TimeAxis) -> Range<usize> {
    track.partition(|f| (f as f64) < axis.start)..track.partition(|f| f as f64 <= axis.end)
}

fn tracks(
    ui: &Ui,
    axis: TimeAxis,
    input: &TimelineDrawInput,
    first_row: usize,
    rows: &Rows,
    ed: &mut Editor,
    ae: &mut AeUiState,
    state: &mut Panel,
    actions: &mut Vec<UiAction>,
) {
    let r = axis.rect;
    let p = ui.painter_at(r);
    let c = input.comp;
    let resp = ui.interact(r, ui.id().with("tracks"), Sense::click_and_drag());
    let (pointer, origin, mods) = ui.input(|i| {
        (
            i.pointer.interact_pos(),
            i.pointer.press_origin(),
            i.modifiers,
        )
    });
    let point = |pt: Pos2| {
        let j = ((pt.y - r.top() + state.scroll) / ROW_H).floor() as usize;
        rows.get(j.checked_sub(first_row)?).copied()
    };
    let mut hit = None;
    if let Some(pt) = origin.or(pointer).filter(|&pt| r.contains(pt))
        && let Some((n, row)) = point(pt)
    {
        let l = &c.layers[n];
        match row {
            TimelineRow::Layer => {
                let a = axis.x(l.in_frame as f64);
                let b = axis.x(l.out_frame as f64);
                if pt.x >= a - 2. && pt.x <= b + 2. {
                    let trim = ((pt.x - a).abs().min((pt.x - b).abs()) < 4.)
                        .then_some(pt.x > (a + b) / 2.);
                    if !l.locked && resp.hovered() {
                        ui.ctx().set_cursor_icon(if trim.is_none() {
                            CursorIcon::Grab
                        } else {
                            CursorIcon::ResizeHorizontal
                        })
                    }
                    hit = Some((n, None, Drag::Bar(n, trim, pt.x)));
                }
            }
            TimelineRow::Property(pr, ax) => {
                let track = pr.track(l, 0);
                if let Some(k) = track
                    .nearest(|f| axis.x(f as f64), pt.x)
                    .and_then(|i| track.get(i))
                    && (axis.x(k.frame as f64) - pt.x).abs() <= 6.
                {
                    hit = Some((
                        n,
                        Some((pr, ax, k.frame)),
                        Drag::Keys(n, k.frame, pt.x, mods.alt),
                    ));
                }
            }
            _ => {}
        }
    }
    if resp.clicked() || resp.drag_started() {
        if let Some((n, key, drag)) = hit {
            let l = &c.layers[n];
            if ed.selected != l.id || key.is_none() {
                select(ed, l, mods.shift, actions)
            }
            if let Some((pr, ax, f)) = key {
                ed.axis = ax.unwrap_or(0);
                ed.prop = pr;
                if resp.clicked() || !ed.keys.contains(&(pr, f)) {
                    ed.pick(pr, f, mods.shift)
                }
            }
            if resp.drag_started() && !l.locked {
                state.drag = Some(drag)
            }
        } else if resp.drag_started() {
            if let Some(start) = origin {
                state.drag = Some(Drag::Box(start, mods.shift))
            }
        } else if !mods.shift {
            ed.keys.clear()
        }
    }
    resp.context_menu(|ui| new_menu(ui, input.templates, actions));
    let mut moves = Moves::new();
    let mut boxed = Selection::new();
    let mut box_rect = None;
    let mut bar_drag = None;
    let release = resp.drag_stopped();
    if let Some(pt) = pointer
        && let Some(drag) = &state.drag
    {
        match *drag {
            Drag::Bar(i, trim, x) if i < c.layers.len() => {
                let l = &c.layers[i];
                let df = axis.delta(pt.x - x);
                bar_drag = Some((i, trim, df));
                if release && df != 0 && !l.locked && ed.selected == l.id {
                    let end = trim == Some(true);
                    let f = if end { l.out_frame } else { l.in_frame } + df;
                    let ops = edit::timing(input.scene, c, l, f, end, trim.is_some());
                    if !ops.is_empty() {
                        actions.push(UiAction::ApplyOps(ops))
                    }
                }
            }
            Drag::Keys(i, f, x, alt) if i < c.layers.len() && c.layers[i].id == ed.selected => {
                let l = &c.layers[i];
                let df = axis.delta(pt.x - x);
                if df != 0 && !l.locked {
                    moves = key_moves(l, &ed.keys, f, df, alt);
                    if release && !moves.is_empty() {
                        ed.keys = moved_selection(&moves);
                        let changes = moves.clone();
                        actions.push(edit_layer(l, move |l| apply_moves(l, &changes)));
                    }
                }
            }
            Drag::Box(start, add) => {
                box_rect = Some(Rect::from_two_pos(start, pt));
                if add {
                    boxed = ed.keys.clone()
                }
            }
            _ => {}
        }
    }
    let mut box_layer = None;
    for (offset, &(i, row)) in rows.iter().enumerate() {
        let j = first_row + offset;
        let l = &c.layers[i];
        let line = band(r, j as f32 * ROW_H - state.scroll, ROW_H);
        match row {
            TimelineRow::Layer => {
                draw_bar(
                    &p,
                    line,
                    l,
                    axis,
                    input.scene,
                    c,
                    ae.layer_flags_mut(l).label,
                    bar_drag.filter(|b| b.0 == i).map(|(_, t, d)| (t, d)),
                );
            }
            TimelineRow::Property(pr, _) => {
                let track = pr.track(l, 0);
                let range = visible_keys(track, axis);
                let active = l.id == ed.selected;
                // Merge the sorted selection with the visible keys in one pass.
                let mut selected_keys = ed
                    .keys
                    .range((pr, axis.start.ceil() as i64)..=(pr, axis.end.floor() as i64))
                    .peekable();
                let stationary = range.filter_map(|k| {
                    let key = track.get(k)?;
                    let selected = active && selected_keys.next_if_eq(&&(pr, key.frame)).is_some();
                    if active && moves.contains_key(&(pr, key.frame)) {
                        return None;
                    }
                    Some((key.frame, key.interpolation, selected))
                });
                // Dragged keys may enter the viewport from outside the source range.
                // Only inspect the active selection, never the rest of the track.
                let dragged = moves
                    .range((pr, i64::MIN)..=(pr, i64::MAX))
                    .filter(|&(_, &to)| active && (axis.start..=axis.end).contains(&(to as f64)))
                    .filter_map(|(&(_, from), &to)| {
                        Some((to, track.at(from)?.interpolation, true))
                    });
                for (frame, interpolation, selected) in stationary.chain(dragged) {
                    let pair = (pr, frame);
                    let pt = pos2(axis.x(frame as f64), line.center().y);
                    if !r.expand(6.).contains(pt) {
                        continue;
                    }
                    if box_layer.is_none() && box_rect.is_some_and(|b| b.contains(pt)) {
                        box_layer = Some(i);
                        if l.id != ed.selected {
                            boxed.clear()
                        }
                    }
                    let inside = box_layer == Some(i) && box_rect.is_some_and(|b| b.contains(pt));
                    if inside {
                        boxed.insert(pair);
                    }
                    paint_icon(
                        &p,
                        Rect::from_center_size(pt, vec2(13., 13.)),
                        key_icon(interpolation),
                        if selected || inside {
                            FOCUS_BLUE
                        } else {
                            Color32::from_gray(184)
                        },
                    );
                }
            }
            _ => {}
        }
    }
    if let Some(b) = box_rect {
        marquee(&p, b);
        if release {
            if let Some(i) = box_layer
                && c.layers[i].id != ed.selected
            {
                select(ed, &c.layers[i], false, actions);
            }
            if let Some(&(pr, _)) = boxed.first() {
                ed.prop = pr
            }
            ed.keys = boxed;
        }
    }
    if release || !ui.input(|i| i.pointer.primary_down()) {
        state.drag = None
    }
    p.vline(
        axis.x(ed.frame as f64),
        r.y_range(),
        Stroke::new(1_f32, FOCUS_BLUE),
    );
}

fn shortcuts(
    ui: &Ui,
    c: &Composition,
    ed: &Editor,
    ae: &mut AeUiState,
    state: &mut Panel,
    actions: &mut Vec<UiAction>,
) {
    if ui.ctx().wants_keyboard_input() || state.rename.is_some() {
        return;
    }
    let press = |k| ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, k));
    if press(Key::F4)
        || ui.data_mut(|d| {
            d.remove_temp::<bool>(Id::new("toggle modes"))
                .unwrap_or_default()
        })
    {
        state.modes ^= true
    }
    let area = ae.work_area_for(&c.id, c.duration_frames);
    if press(Key::B) {
        area.start = ed.frame;
        area_change(area, c, actions)
    }
    if press(Key::N) {
        area.end = (ed.frame + 1).min(c.duration_frames);
        area.start = area.start.min(area.end - 1);
        area_change(area, c, actions)
    }
    let Some(l) = state.index.layer(c, &ed.selected) else {
        return;
    };
    if !l.locked && press(Key::Enter) {
        state.rename = Some((l.id.clone(), l.name.clone()))
    }
}
fn footer(ui: &mut Ui, r: Rect, c: &Composition, ed: &Editor, state: &mut Panel) {
    ui.painter().rect_filled(r, 0., PANEL_HEADER);
    let toggle = cell(r, 3., 184.);
    icon(
        ui.painter(),
        cell(toggle, 0., 21.),
        Icon::SwitchesModes,
        if state.modes { FOCUS_BLUE } else { TEXT_MAIN },
    );
    text(
        ui.painter(),
        cell(toggle, 21., 162.),
        "Toggle Switches / Modes (F4)",
        TEXT_MAIN,
    );
    if ui
        .interact(toggle, ui.id().with("modes"), Sense::click())
        .clicked()
    {
        state.modes ^= true
    }
    let duration = c.duration_frames.max(1) as f64;
    let span = state.end - state.start;
    let mut zoom = (duration / span).log2();
    let mut sub = child(ui, cell(r, 196., 155.), ui.id().with("slider"));
    sub.spacing_mut().slider_width = 118.;
    sub.small("−");
    if sub
        .add(egui::Slider::new(&mut zoom, 0.0..=duration.log2()).show_value(false))
        .changed()
    {
        let span = duration / zoom.exp2();
        state.start = (ed.frame as f64 - span * 0.5).clamp(0., (duration - span).max(0.));
        state.end = state.start + span;
    }
    sub.small("+");
}
#[cfg(test)]
#[derive(Clone, Default)]
pub(crate) struct ScrollProbe {
    pub fraction: f32,
    pub epoch: u64,
    pub total: usize,
    pub rows: Range<usize>,
}

#[cfg(test)]
impl ScrollProbe {
    pub fn id() -> Id {
        Id::new("timeline stress scroll")
    }
}

pub fn draw_ae_timeline(
    ui: &mut Ui,
    scene: &SceneIr,
    comp: &Composition,
    ed: &mut Editor,
    ae: &mut AeUiState,
    ram_cached_frames: &BTreeSet<i64>,
    templates: &[Template],
    plugins: &[ourvideo_engine::OfxPluginInfo],
    allow_shortcuts: bool,
    actions: &mut Vec<UiAction>,
) {
    let input = TimelineDrawInput {
        scene,
        comp,
        ram_cached_frames,
        templates,
        plugins,
        allow_shortcuts,
    };
    let rect = ui.available_rect_before_wrap();
    if rect.height() < 95. || rect.width() < 110. {
        return;
    }
    ui.allocate_rect(rect, Sense::hover());
    let id = ui.make_persistent_id(("ae timeline", &scene.project_id, &comp.id));
    let mut panel = child(ui, rect, id);
    let ui = &mut panel;
    let duration = comp.duration_frames.max(1) as f64;
    let mut state = ui
        .data_mut(|d| d.remove_temp::<Panel>(id))
        .unwrap_or_else(|| Panel {
            split: 510.,
            end: duration,
            ..Default::default()
        });
    state.start = state.start.clamp(0., duration - 1.);
    state.end = state.end.clamp(state.start + 1., duration);
    let p = ui.painter().clone();
    p.rect_filled(rect, 0., PANEL_BG);
    if ui.rect_contains_pointer(rect) && ui.input(|i| i.pointer.any_pressed()) {
        ae.focused_panel = FocusedPanel::Timeline;
        actions.push(UiAction::SetFocus(FocusedPanel::Timeline));
    }
    strip(ui, band(rect, 0., 24.), comp, ed, ae, &mut state, actions);
    // Keep this frame's layout stable if a row changes its twirl while painting.
    let index = state.row_index(&comp.layers, scene.mutation_epoch, ae, ed.shy);
    if state.rename.as_ref().is_some_and(|(layer_id, _)| {
        index.layer(comp, layer_id).is_none() || ui.input(|i| i.key_pressed(Key::Escape))
    }) {
        state.rename = None;
    }
    if input.allow_shortcuts {
        shortcuts(ui, comp, ed, ae, &mut state, actions);
    }
    let split = state
        .split
        .clamp(424., (rect.width() - 180.).max(424.))
        .min(rect.width() * 0.78);
    let left = cell(rect, 0., split);
    let right = cell(rect, split, rect.width() - split);
    let header = band(left, 24., 44.);
    let body = band(rect, 68., rect.height() - 92.);
    let tree = cell(body, 0., split);
    let track = cell(body, split, right.width());
    let bottom = band(left, rect.height() - 24., 24.);
    let area = ae.work_area_for(&comp.id, comp.duration_frames);
    let mut axis = ruler(
        ui,
        band(
            if ed.graph {
                crate::graph_editor::plot_rect(right)
            } else {
                right
            },
            24.,
            44.,
        ),
        &input,
        ed,
        &mut state,
        area,
        actions,
    );
    axis.rect = track;
    let header_ui = child(ui, header, id.with("columns"));
    let width = split.max(424.);
    let header = cell(header, 0., width);
    header_ui.painter().rect_filled(header, 0., PANEL_HEADER);
    let summary = band(header, 0., 24.);
    text(
        header_ui.painter(),
        summary,
        format!("{} layers", comp.layers.len()),
        TEXT_DIM,
    );
    if let Some(l) = index.layer(comp, &ed.selected) {
        text(
            header_ui.painter(),
            cell(summary, 94., width - 100.),
            &l.name,
            HOT_TEXT,
        )
    }
    columns(&header_ui, band(header, 24., 20.), state.modes);
    footer(ui, bottom, comp, ed, &mut state);
    let content = index.total_rows() as f32 * ROW_H;
    let max_scroll = (content - body.height()).max(0.);
    if ui.rect_contains_pointer(if ed.graph { tree } else { body }) {
        state.scroll -= ui.input(|i| i.smooth_scroll_delta.y);
    }
    if input.allow_shortcuts
        && ae.focused_panel == FocusedPanel::Timeline
        && !ui.ctx().wants_keyboard_input()
        && state.rename.is_none()
    {
        let press = |key| ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, key));
        if press(Key::Home) {
            state.scroll = 0.;
        }
        if press(Key::End) {
            state.scroll = max_scroll;
        }
        if press(Key::PageUp) {
            state.scroll -= body.height();
        }
        if press(Key::PageDown) {
            state.scroll += body.height();
        }
        if press(Key::ArrowUp) {
            state.scroll -= ROW_H;
        }
        if press(Key::ArrowDown) {
            state.scroll += ROW_H;
        }
    }
    #[cfg(test)]
    if let Some(probe) = ui.data(|d| d.get_temp::<ScrollProbe>(ScrollProbe::id())) {
        state.scroll = probe.fraction * max_scroll;
    }
    state.scroll = state.scroll.clamp(0., max_scroll);
    let visible = visible_rows(index.total_rows(), state.scroll, body.height());
    let first_row = visible.start;
    let rows = index.window(visible);
    let list = if ed.graph { tree } else { body };
    let bg = p.with_clip_rect(list);
    let pointer = ui.input(|i| i.pointer.interact_pos());
    let mut target = None;
    let dropping = ae.drag_payload.is_some()
        || egui::DragAndDrop::has_payload_of_type::<DragPayload>(ui.ctx());
    let empty = ui.interact(tree, id.with("empty"), Sense::click());
    empty.context_menu(|ui| new_menu(ui, templates, actions));
    let mut tree_ui = child(ui, tree, id.with("rows"));
    #[cfg(test)]
    {
        state.rendered_rows = first_row..first_row;
    }
    for (offset, &(i, row)) in rows.iter().enumerate() {
        let j = first_row + offset;
        let l = &comp.layers[i];
        #[cfg(test)]
        {
            state.rendered_rows.end += 1;
        }
        let r = band(list, j as f32 * ROW_H - state.scroll, ROW_H);
        let hovered = pointer.is_some_and(|pt| list.contains(pt) && r.contains(pt));
        let selected = row == TimelineRow::Layer && ed.extra_layers.contains(&l.id)
            || ed.selected == l.id
                && (row == TimelineRow::Layer
                    || matches!(row,TimelineRow::Property(pr,ax) if pr==ed.prop&&ax.is_none_or(|n|n==ed.axis)));
        let highlight = hovered && (ae.pick_whip.is_some() || dropping);
        bg.rect_filled(
            r,
            0.,
            if highlight {
                FOCUS_BLUE
            } else if selected {
                ROW_SELECTED
            } else if hovered {
                ROW_HOVER
            } else if j % 2 == 0 {
                ROW_EVEN
            } else {
                ROW_ODD
            },
        );
        bg.hline(r.x_range(), r.bottom() - 0.5, Stroke::new(1_f32, SPLITTER));
        let row_rect = cell(r, 0., width);
        let mut sub = child(&mut tree_ui, row_rect, id.with((&l.id, format!("{row:?}"))));
        if row != TimelineRow::Layer {
            sub.painter().vline(
                r.left() + 72.,
                r.y_range(),
                Stroke::new(1_f32, BORDER_STRONG),
            );
            if !matches!(row, TimelineRow::Group(_)) {
                sub.painter().vline(
                    r.left() + 86.,
                    r.y_range(),
                    Stroke::new(1_f32, BORDER_STRONG),
                );
            }
        }
        match row {
            TimelineRow::Layer => {
                layer_row(&mut sub, row_rect, comp, i, ed, ae, &mut state, actions)
            }
            TimelineRow::Property(pr, ax) => property_row(
                &mut sub, row_rect, comp, l, pr, ax, ed, ae, &mut state, actions,
            ),
            _ => detail(&mut sub, row_rect, row, comp, l, ae, &mut state, actions),
        }
        if hovered {
            target = Some((
                l,
                if let TimelineRow::Property(pr, _) = row {
                    Some(pr)
                } else {
                    None
                },
            ));
        }
    }
    if dropping && ui.rect_contains_pointer(body) {
        drop_payload(ui, &input, ae, target.map(|(l, _)| l), actions);
    }
    if max_scroll > 0. {
        let rail = cell(tree, split - 8., 5.);
        let h = (rail.height() * rail.height() / content)
            .max(12.)
            .min(rail.height());
        let thumb = band(rail, state.scroll / max_scroll * (rail.height() - h), h);
        let resp = ui.interact(thumb, id.with("scroll"), Sense::drag());
        if resp.dragged() {
            state.scroll = (state.scroll
                + resp.drag_delta().y * max_scroll / (rail.height() - h).max(1.))
            .clamp(0., max_scroll)
        }
        p.rect_filled(thumb, 2., TEXT_MUTED);
    }
    if ed.graph {
        state.drag = None;
        let graph = band(right, 68., right.height() - 68.);
        crate::graph_editor::draw_full_width_graph_editor(
            ui,
            graph,
            comp,
            index.layer(comp, &ed.selected),
            ed,
            ae,
            axis.start,
            axis.end,
            actions,
        );
    } else {
        let area = ae.work_area_for(&comp.id, comp.duration_frames);
        p.with_clip_rect(track).rect_filled(
            Rect::from_x_y_ranges(
                axis.x(area.start as f64)..=axis.x(area.end as f64),
                track.y_range(),
            ),
            0.,
            Color32::from_white_alpha(3),
        );
        tracks(
            ui, axis, &input, first_row, &rows, ed, ae, &mut state, actions,
        );
    }
    let divider = band(cell(rect, split - 2., 5.), 24., rect.height() - 24.);
    let handle = ui
        .interact(divider, id.with("split"), Sense::drag())
        .on_hover_cursor(CursorIcon::ResizeHorizontal);
    if handle.dragged() {
        state.split = (split + handle.drag_delta().x).clamp(424., (rect.width() - 180.).max(424.))
    }
    p.vline(
        right.left(),
        divider.y_range(),
        Stroke::new(
            1_f32,
            if handle.hovered() || handle.dragged() {
                FOCUS_BLUE
            } else {
                SPLITTER
            },
        ),
    );
    finish_whip(ui, comp, ae, target, actions);
    #[cfg(test)]
    ui.data_mut(|d| {
        if let Some(mut probe) = d.get_temp::<ScrollProbe>(ScrollProbe::id()) {
            probe.epoch = index.epoch;
            probe.total = index.total_rows();
            probe.rows = state.rendered_rows.clone();
            d.insert_temp(ScrollProbe::id(), probe);
        }
    });
    ui.data_mut(|d| d.insert_temp(id, state));
}

#[cfg(test)]
mod tests {
    use super::*;
    fn all_rows<'a>(index: &'a RowIndex) -> Rows<'a> {
        index.window(0..index.total_rows())
    }

    fn layer() -> Layer {
        Layer::new_solid("l", "Subject", [1.; 4], 300, 1920, 1080)
    }
    #[test]
    fn axis_reserves_keyframe_edges_and_preserves_deltas() {
        let axis = TimeAxis {
            rect: Rect::from_min_size(pos2(510., 0.), vec2(616., 80.)),
            start: 0.,
            end: 300.,
        };
        assert_eq!(axis.x(0.), 518.);
        assert_eq!(axis.x(300.), 1118.);
        assert_eq!(axis.frame(518.), 0.);
        assert_eq!(axis.delta(20.), 10);
        assert_eq!(axis.delta(-20.), -10);
    }

    #[test]
    fn group_shortcuts_can_extend_a_property_filter() {
        let layers = [layer()];
        let mut ae = AeUiState::default();
        let t = ae.twirl_mut("l");
        t.toggle_prop_shortcut(Prop::Scale, false);
        t.toggle_group(true, true);
        t.toggle_group(false, true);
        assert_eq!(
            all_rows(&RowIndex::build(&layers, 0, &ae, &Panel::default(), false)),
            [
                (0, TimelineRow::Layer),
                (0, TimelineRow::Group(Group::Masks)),
                (0, TimelineRow::Group(Group::Effects)),
                (0, TimelineRow::Property(Prop::Scale, None))
            ]
        );
        let t = ae.twirl_mut("l");
        t.toggle_group(false, false);
        assert!(t.effects_open && !t.transform_open && !t.masks_open && t.filtered_mode);
        t.toggle_group(false, false);
        assert!(!t.expanded);
    }

    #[test]
    fn alt_stretch_pins_opposite_endpoint_in_both_directions() {
        assert_eq!([10, 20, 40].map(|f| stretch(f, 10, 40, 70)), [10, 30, 70]);
        assert_eq!([10, 20, 40].map(|f| stretch(f, 40, 10, 25)), [25, 30, 40]);
        assert_eq!(stretch(11, 10, 14, 16), 12);
        assert_eq!(stretch(7, 7, 7, 18), 7);
    }
    #[test]
    fn alt_stretch_preserves_values_and_rejects_collisions() {
        let mut l = layer();
        let pr = Prop::Rotation;
        let keys = Selection::from([(pr, 5), (pr, 10), (pr, 15)]);
        l.transform.rotation.keyframes = [5, 10, 15, 25]
            .map(|f| serde_json::from_value(json!({"frame":f,"value":f*2})).unwrap())
            .to_vec();
        assert!(key_moves(&l, &keys, 15, 10, true).is_empty());
        assert!(key_moves(&l, &keys, 15, -9, true).is_empty());
        assert!(key_moves(&l, &keys, 5, 11, true).is_empty());
        let moves = key_moves(&l, &keys, 15, 6, true);
        apply_moves(&mut l, &moves);
        assert_eq!(
            moved_selection(&moves),
            Selection::from([(pr, 5), (pr, 13), (pr, 21)])
        );
        assert_eq!(
            l.transform
                .rotation
                .keyframes
                .iter()
                .map(|k| (k.frame, k.value as i64))
                .collect::<Vec<_>>(),
            [(5, 10), (13, 20), (21, 30), (25, 50)]
        );
    }
    #[test]
    fn index_keeps_layer_and_replaces_groups_when_filtered() {
        use TimelineRow::*;
        let layers = [layer()];
        let mut ae = AeUiState::default();
        let panel = Panel::default();
        assert_eq!(
            all_rows(&RowIndex::build(&layers, 0, &ae, &panel, false)),
            [(0, Layer)]
        );
        let t = ae.twirl_mut("l");
        t.toggle_main();
        t.transform_open = true;
        let index = RowIndex::build(&layers, 0, &ae, &panel, false);
        let rows = all_rows(&index);
        assert_eq!(rows.len(), 8);
        assert_eq!(rows[1].1, Group(super::Group::Masks));
        assert_eq!(rows[2].1, Group(super::Group::Transform));
        assert_eq!(rows[3].1, Property(Prop::Anchor, None));
        assert_eq!(rows[7].1, Property(Prop::Opacity, None));
        let t = ae.twirl_mut("l");
        t.separate_dimensions = true;
        t.toggle_prop_shortcut(Prop::Position, false);
        t.toggle_prop_shortcut(Prop::Rotation, true);
        assert_eq!(
            all_rows(&RowIndex::build(&layers, 0, &ae, &panel, false)),
            [
                (0, Layer),
                (0, Property(Prop::Position, Some(0))),
                (0, Property(Prop::Position, Some(1))),
                (0, Property(Prop::Rotation, None))
            ]
        );
        assert_eq!(visible_rows(200, ROW_H * 180. + 1., ROW_H * 5.), 180..186);
        assert_eq!(visible_rows(3, ROW_H * 6., ROW_H), 3..3);
    }
    #[test]
    fn index_invalidates_for_structure_and_jumps_into_nested_groups() {
        let scene = SceneIr::new_default("Groups");
        let mut smart = edit::layer(
            scene.active_comp().unwrap(),
            LayerKind::SmartPrecomp,
            Some(&crate::runtime::local_templates()[0]),
        );
        smart.name = "Nested".into();
        smart.smart_precomp.as_mut().unwrap().props = BTreeMap::from([("size".into(), json!(2))]);
        smart.masks = (0..1000).map(crate::canvas::new_mask).collect();
        let fx =
            crate::effect_controls_panel::effect(ourvideo_core::EffectKind::GaussianBlur, None);
        let fx_id = fx.id.clone();
        smart.effects = vec![fx];
        let mut layers = [layer(), smart];
        layers[0].shy = true;
        let mut panel = Panel::default();
        let mut ae = AeUiState::default();
        let collapsed = panel.row_index(&layers, 0, &ae, false);
        assert_eq!(collapsed.prefix_rows, [0, 1, 2]);
        let t = ae.twirl_mut(&layers[1].id);
        t.expanded = true;
        t.masks_open = true;
        t.effects_open = true;
        t.essential_open = true;
        let expanded = panel.row_index(&layers, 0, &ae, false);
        assert_eq!(expanded.prefix_rows, [0, 1, 1008]);
        panel.toggle_effect(&fx_id);
        let open = panel.row_index(&layers, 0, &ae, false);
        assert_eq!(
            open.window(1002..1009),
            [
                (1, TimelineRow::Mask(999)),
                (1, TimelineRow::Group(Group::Effects)),
                (1, TimelineRow::Effect(0)),
                (1, TimelineRow::Parameter(0, "radius")),
                (1, TimelineRow::Group(Group::Transform)),
                (1, TimelineRow::Group(Group::Essential)),
                (1, TimelineRow::Essential("size")),
            ]
        );
        panel.toggle_effect(&fx_id);
        let shy = panel.row_index(&layers, 0, &ae, true);
        assert_eq!(shy.filtered_layers, [1]);
        assert_eq!(shy.total_rows(), 1007);
        panel.filter = " SUBJECT ".into();
        let empty = panel.row_index(&layers, 0, &ae, true);
        assert_eq!(empty.prefix_rows, [0]);
        assert!(empty.window(0..0).is_empty());
        layers[1].name = "Subject".into();
        let renamed = panel.row_index(&layers, 1, &ae, true);
        assert_eq!(renamed.filtered_layers, [1]);
        let both = panel.row_index(&layers, 1, &ae, false);
        assert_eq!(
            both.window(0..3),
            [
                (0, TimelineRow::Layer),
                (1, TimelineRow::Layer),
                (1, TimelineRow::Group(Group::Masks))
            ]
        );
        assert_eq!(
            panel.row_index(&layers[..1], 1, &ae, false).prefix_rows,
            [0, 1]
        );
        let mut replacement = [layer()];
        replacement[0].id = "reopened-layer".into();
        let swapped = panel.row_index(&replacement, 1, &ae, false);
        assert!(swapped.by_id.contains_key("reopened-layer"));
        assert!(!swapped.by_id.contains_key(&layers[0].id));
    }

    #[test]
    fn parent_cycle_is_rejected() {
        let mut s = SceneIr::new_default("Test");
        let c = s.compositions.get_mut(&s.active_comp_id).unwrap();
        c.layers[1].parent_id = Some(c.layers[0].id.clone());
        assert!(!can_parent(c, &c.layers[0].id, &c.layers[1]));
        assert!(can_parent(c, &c.layers[1].id, &c.layers[0]));
    }
    #[test]
    fn egui_draws_tracks_and_both_graph_types() {
        let mut s = SceneIr::new_default("Test");
        let c = s.compositions.get_mut(&s.active_comp_id).unwrap();
        c.layers[0].transform.position.keyframes = [10, 60, 150]
            .map(|f| serde_json::from_value(json!({"frame":f,"value":[f*3,f]})).unwrap())
            .to_vec();
        let c = &s.compositions[&s.active_comp_id];
        let ctx = egui::Context::default();
        let mut ae = AeUiState::default();
        let mut ed = Editor::default();
        ed.select(&c.layers[0].id);
        let t = ae.twirl_mut(&ed.selected);
        t.expanded = true;
        t.transform_open = true;
        for (graph, speed) in [(false, false), (true, false), (true, true)] {
            ed.graph = graph;
            ed.speed = speed;
            let mut actions = Vec::new();
            let output = ctx.run(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1100., 310.))),
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        draw_ae_timeline(
                            ui,
                            &s,
                            c,
                            &mut ed,
                            &mut ae,
                            &BTreeSet::from([0, 1, 4]),
                            &[],
                            &[],
                            true,
                            &mut actions,
                        );
                    });
                },
            );
            assert!(output.shapes.len() > 50);
            assert!(actions.is_empty());
        }
    }
}

#[cfg(test)]
mod interaction_tests {
    use super::*;
    use egui::{Event, Modifiers, PointerButton};
    const HEIGHT: f32 = 510.;
    const BODY_HEIGHT: f32 = HEIGHT - 92.;

    struct TimelineTest {
        ctx: egui::Context,
        scene: SceneIr,
        ed: Editor,
        ae: AeUiState,
        actions: Vec<UiAction>,
        id: Id,
    }

    impl TimelineTest {
        fn expanded(n: usize) -> Self {
            let mut scene = SceneIr::new_default("Virtual scrolling");
            let c = scene.active_comp_mut().unwrap();
            c.duration_frames = 1201;
            let mut ae = AeUiState::default();
            ae.focused_panel = FocusedPanel::Timeline;
            let keys: Vec<ourvideo_core::ScalarKeyframe> = (0..=1200)
                .map(|frame| {
                    serde_json::from_value(json!({"frame":frame,"value":frame % 360})).unwrap()
                })
                .collect();
            c.layers = (0..n)
                .map(|i| {
                    let mut l = Layer::new_solid(
                        format!("id-{i}"),
                        format!("Layer {i}"),
                        [1.; 4],
                        1201,
                        1920,
                        1080,
                    );
                    l.transform.rotation.keyframes = keys.clone();
                    let t = ae.twirl_mut(&l.id);
                    t.expanded = true;
                    t.transform_open = true;
                    l
                })
                .collect();
            let mut ed = Editor::default();
            ed.select(&c.layers[n - 1].id);
            ed.prop = Prop::Rotation;
            let mut test = Self {
                ctx: Default::default(),
                scene,
                ed,
                ae,
                actions: vec![],
                id: Id::NULL,
            };
            test.frame(vec![]);
            test.ctx.data_mut(|d| {
                let p = d.get_temp_mut_or_default::<Panel>(test.id);
                p.start = 600.;
                p.end = 660.;
            });
            test
        }

        fn frame(&mut self, events: Vec<Event>) -> f64 {
            let c = self.scene.active_comp().unwrap();
            let input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1110., HEIGHT))),
                events,
                ..Default::default()
            };
            let start = std::time::Instant::now();
            let output = self.ctx.run(input, |ctx| {
                egui::CentralPanel::default()
                    .frame(egui::Frame::NONE)
                    .show(ctx, |ui| {
                        self.id =
                            ui.make_persistent_id(("ae timeline", &self.scene.project_id, &c.id));
                        draw_ae_timeline(
                            ui,
                            &self.scene,
                            c,
                            &mut self.ed,
                            &mut self.ae,
                            &BTreeSet::new(),
                            &[],
                            &[],
                            true,
                            &mut self.actions,
                        );
                    });
            });
            let paint = self.ctx.tessellate(output.shapes, output.pixels_per_point);
            let ms = start.elapsed().as_secs_f64() * 1000.;
            assert!(!paint.is_empty());
            ms
        }

        fn panel(&self) -> Panel {
            self.ctx.data(|d| d.get_temp(self.id).unwrap())
        }

        fn scroll_to(&self, y: f32) {
            self.ctx
                .data_mut(|d| d.get_temp_mut_or_default::<Panel>(self.id).scroll = y);
        }

        fn drag(&mut self, start: Pos2, end: Pos2) {
            self.frame(vec![Event::PointerMoved(start), mouse(start, true)]);
            self.frame(vec![Event::PointerMoved(end)]);
            self.frame(vec![mouse(end, false)]);
        }
    }

    #[test]
    fn virtual_scroll_200() {
        let mut test = TimelineTest::expanded(200);
        let index = test.panel().index;
        assert_eq!(index.total_rows(), 1600);
        let bottom = index.total_rows() as f32 * ROW_H - BODY_HEIGHT;
        let mut samples = Vec::with_capacity(60);
        let mut peak = 0;
        for frame in 0..60 {
            let step = (frame / 3) as f32 * 4.5;
            let y = [step, bottom / 2. + step, bottom - step][frame % 3];
            test.scroll_to(y);
            samples.push(test.frame(vec![]));
            let p = test.panel();
            assert!(Arc::ptr_eq(&index, &p.index), "scroll rebuilt the index");
            let visible = visible_rows(1600, y, BODY_HEIGHT);
            assert_eq!(p.rendered_rows, visible);
            peak = peak.max(p.rendered_rows.len());
            assert!((1..=25).contains(&p.rendered_rows.len()));
        }
        samples.sort_by(f64::total_cmp);
        let percentile = |p: usize| samples[(p * samples.len()).div_ceil(100) - 1];
        println!(
            "virtual_scroll_200: 60 frames, 1600 rows, peak {peak} visible, P50={:.6} ms P95={:.6} ms P99={:.6} ms",
            percentile(50),
            percentile(95),
            percentile(99)
        );
        if !cfg!(debug_assertions) {
            assert!(percentile(95) < 4., "release P95 exceeded the frame budget");
        }
    }

    #[test]
    fn virtual_scroll_navigation_and_hit_testing() {
        let mut test = TimelineTest::expanded(32);
        test.frame(vec![
            Event::PointerMoved(pos2(700., 200.)),
            Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                delta: vec2(0., -8.),
                modifiers: Modifiers::NONE,
            },
        ]);
        assert!(test.panel().scroll > 0.);
        let key = |key| Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        };
        test.frame(vec![key(Key::End)]);
        assert_eq!(test.panel().rendered_rows.end, 256);
        test.frame(vec![key(Key::PageUp)]);
        assert!(test.panel().rendered_rows.end < 256);
        test.frame(vec![key(Key::Home)]);
        assert_eq!(test.panel().scroll, 0.);
        test.drag(pos2(504., 78.), pos2(504., 260.));
        assert!(test.panel().scroll > 1000.);
        test.scroll_to(8. * 12. * ROW_H);
        test.frame(vec![]);
        let window = test.panel().rendered_rows;
        assert_eq!(window.start, 96);
        let toggle = pos2(485., 12.);
        for enabled in [true, false] {
            test.drag(toggle, toggle);
            assert_eq!(test.ed.graph, enabled);
            assert_eq!(test.panel().rendered_rows, window);
        }
        // At this offset the first visible layer is 12, followed by 13 eight rows below.
        test.drag(pos2(409., 78.), pos2(200., 78. + 8. * ROW_H));
        assert!(test.actions.iter().any(|a| matches!(a, UiAction::ApplyOps(ops)
            if ops.iter().any(|op| matches!(op, CommandOp::SetLayerParent{layer_id,parent_id: Some(id),..}
                if layer_id == "id-12" && id == "id-13")))));
        let key_pos = pos2(810., 78. + 6. * ROW_H);
        test.drag(key_pos, key_pos);
        assert_eq!(test.ed.selected, "id-12");
        assert!(test.ed.keys.contains(&(Prop::Rotation, 630)));
        let c = test.scene.active_comp().unwrap();
        let track = Prop::Rotation.track(&c.layers[12], 0);
        let axis = TimeAxis {
            rect: Rect::NOTHING,
            start: 600.,
            end: 660.,
        };
        assert_eq!(visible_keys(track, axis), 600..661);
        assert_eq!(
            visible_keys(
                track,
                TimeAxis {
                    start: 600.1,
                    end: 659.9,
                    ..axis
                }
            ),
            601..660
        );
    }

    fn mouse(pos: Pos2, pressed: bool) -> Event {
        Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        }
    }
    #[test]
    fn timeline_drop_resolves_plugin_defaults_and_project_items() {
        let scene = SceneIr::new_default("Drops");
        let comp = scene.active_comp().unwrap();
        let templates = crate::runtime::local_templates();
        let plugin = ourvideo_engine::OfxPluginInfo {
            plugin_id: "grain".into(),
            label: "Grain".into(),
            major_version: 1,
            minor_version: 0,
            params: vec![ourvideo_engine::OfxParamInfo {
                name: "gain".into(),
                label: "Gain".into(),
                param_type: 0,
                default_val: [0.25; 4],
                min_val: [0.; 4],
                max_val: [1.; 4],
            }],
        };
        let input = TimelineDrawInput {
            scene: &scene,
            comp,
            ram_cached_frames: &BTreeSet::new(),
            templates: &templates,
            plugins: &[plugin],
            allow_shortcuts: true,
        };
        let ctx = egui::Context::default();
        let mut actions = Vec::new();
        for data in [
            DragPayload::OfxEffect("grain".into()),
            DragPayload::Asset("footage".into()),
            DragPayload::SmartTemplate(templates[0].template_id.clone()),
        ] {
            let mut ae = AeUiState::default();
            ae.drag_payload = Some(data);
            let _ = ctx.run(
                egui::RawInput {
                    events: vec![mouse(Pos2::ZERO, true), mouse(Pos2::ZERO, false)],
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        drop_payload(ui, &input, &mut ae, comp.layers.first(), &mut actions)
                    });
                },
            );
            assert!(ae.drag_payload.is_none());
        }
        assert!(
            matches!(&actions[0],UiAction::AddEffectToLayer{effect,..} if effect.params["gain"]==json!(0.25))
        );
        assert!(matches!(&actions[1],UiAction::AddMedia(id) if id=="footage"));
        assert!(matches!(
            &actions[2],
            UiAction::AddLayer {
                kind: LayerKind::SmartPrecomp,
                template: Some(_)
            }
        ));
    }

    #[test]
    fn switches_and_shields_emit_real_commands_and_dialog_blocks_n() {
        let scene = crate::studio::starter();
        let c = scene.active_comp().unwrap();
        let l = &c.layers[0];
        let ctx = egui::Context::default();
        let mut ae = AeUiState::default();
        let mut ed = Editor {
            selected: l.id.clone(),
            frame: c.duration_frames - 1,
            ..Default::default()
        };
        ae.twirl_mut(&ed.selected)
            .toggle_prop_shortcut(Prop::Scale, false);
        ae.work_area_for(&c.id, c.duration_frames).end = 10;
        let mut draw = |events, allow| {
            let mut actions = Vec::new();
            let _ = ctx.run(
                egui::RawInput {
                    events,
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1110., 310.))),
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default()
                        .frame(egui::Frame::NONE)
                        .show(ctx, |ui| {
                            draw_ae_timeline(
                                ui,
                                &scene,
                                c,
                                &mut ed,
                                &mut ae,
                                &BTreeSet::new(),
                                &[],
                                &[],
                                allow,
                                &mut actions,
                            );
                        });
                },
            );
            actions
        };
        draw(vec![], true);
        for pos in [pos2(328., 78.), pos2(130., 78.), pos2(193., 99.)] {
            draw(vec![Event::PointerMoved(pos), mouse(pos, true)], true);
            let commands = draw(vec![mouse(pos, false)], true);
            let ops = commands
                .iter()
                .find_map(|a| {
                    if let UiAction::ApplyOps(ops) = a {
                        Some(ops)
                    } else {
                        None
                    }
                })
                .unwrap();
            if pos.x == 328. {
                assert!(
                    matches!(&ops[0],CommandOp::UpsertEffect{effect,..} if !effect.enabled && effect.id == l.effects[0].id)
                );
            } else {
                assert!(ops.iter().any(|op|matches!(op,CommandOp::SetPropertyLock{property_path,locked_by:None,..} if property_path=="transform.scale")));
            }
        }
        for allow in [false, true] {
            let commands = draw(
                [true, false]
                    .map(|pressed| Event::Key {
                        key: Key::N,
                        physical_key: None,
                        pressed,
                        repeat: false,
                        modifiers: Modifiers::NONE,
                    })
                    .into(),
                allow,
            );
            assert_eq!(
                commands
                    .iter()
                    .any(|a| matches!(a,UiAction::SetWorkArea{end,..} if *end==c.duration_frames)),
                allow
            );
        }
    }

    #[test]
    fn drag_key_and_pick_parent_with_pointer_events() {
        let mut scene = SceneIr::new_default("Gestures");
        let comp = scene.compositions.get_mut(&scene.active_comp_id).unwrap();
        comp.layers[0]
            .transform
            .rotation
            .keyframes
            .push(serde_json::from_value(json!({"frame":60,"value":42})).unwrap());
        let c = &scene.compositions[&scene.active_comp_id];
        let ctx = egui::Context::default();
        let mut ae = AeUiState::default();
        let mut ed = Editor::default();
        ed.select(&c.layers[0].id);
        ae.twirl_mut(&ed.selected)
            .toggle_prop_shortcut(Prop::Rotation, false);
        let mut actions = Vec::new();
        let mut frame = |events: Vec<Event>| {
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1110., 310.))),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default()
                        .frame(egui::Frame::NONE)
                        .show(ctx, |ui| {
                            draw_ae_timeline(
                                ui,
                                &scene,
                                c,
                                &mut ed,
                                &mut ae,
                                &BTreeSet::new(),
                                &[],
                                &[],
                                true,
                                &mut actions,
                            );
                        });
                },
            );
        };
        frame(vec![]);
        for (start, end) in [
            (pos2(630., 99.), pos2(650., 99.)),
            (pos2(409., 78.), pos2(200., 120.)),
        ] {
            frame(vec![Event::PointerMoved(start), mouse(start, true)]);
            frame(vec![Event::PointerMoved(end)]);
            frame(vec![mouse(end, false)]);
        }
        let mut result = c.layers[0].clone();
        let mut parent = None;
        for action in actions {
            match action {
                UiAction::EditLayer { edit, .. } => edit(&mut result),
                UiAction::ApplyOps(ops) => {
                    for cmd in ops {
                        if let CommandOp::SetLayerParent { parent_id, .. } = cmd {
                            parent = parent_id
                        }
                    }
                }
                _ => {}
            }
        }
        assert_eq!(result.transform.rotation.keyframes[0].frame, 70);
        assert_eq!(parent.as_deref(), Some(c.layers[1].id.as_str()));
    }
}
