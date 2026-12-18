use super::*;
pub use egui::{
    Align2, Color32 as Color, ComboBox, DragValue, FontId, Key, Pos2, Rect, RichText as Text,
    Sense, Stroke, StrokeKind, Ui, Vec2, pos2, vec2,
};
use ourvideo_sync::{SyncConfig, SyncEngine};
pub const BG: Color = Color::from_rgb(17, 19, 24);
pub const PANEL: Color = Color::from_rgb(24, 27, 34);
pub const LINE: Color = Color::from_rgb(40, 46, 58);
pub const GOLD: Color = Color::from_rgb(245, 158, 11);
pub const TEAL: Color = Color::from_rgb(45, 212, 191);
pub const DIM: Color = Color::from_rgb(147, 159, 176);
pub const MUTED: Color = Color::from_rgb(168, 180, 198);
pub const DIVIDER: Color = Color::from_rgb(48, 55, 68);
pub const GRID_HAIRLINE: Color = Color::from_rgba_premultiplied(18, 20, 23, 32);
pub const CHEVRON: Color = Color::from_rgb(104, 116, 134);
pub const INK: Color = Color::from_rgb(223, 228, 234);
pub fn label(ui: &mut Ui, s: impl Into<String>) {
    ui.label(Text::new(s).size(11.5).strong().color(MUTED));
}
pub fn section_divider(ui: &mut Ui) {
    ui.add_space(5.);
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.), Sense::hover());
    ui.painter()
        .line_segment([r.left_center(), r.right_center()], (1.0, DIVIDER));
    ui.add_space(4.);
}
pub fn title(ui: &mut Ui, s: &str) {
    ui.horizontal(|ui| {
        let (r, _) = ui.allocate_exact_size(vec2(3., 14.), Sense::hover());
        ui.painter().rect_filled(r, 1., GOLD);
        ui.strong(s);
    });
    ui.separator();
}
pub fn load(path: &Path) -> Result<SceneIr> {
    match ext(path).as_str() {
        "otio" => io::import_otio(path),
        "json" | "lottie" => io::import_lottie(path),
        _ => io::load_ovproj(path),
    }
}
fn video_size(path: &Path) -> anyhow::Result<(u32, u32)> {
    let output = std::process::Command::new("ffprobe")
        .args([
            "-v",
            "error",
            "-select_streams",
            "v:0",
            "-show_entries",
            "stream=width,height",
            "-of",
            "csv=s=x:p=0",
        ])
        .arg(path.canonicalize()?)
        .output()?;
    anyhow::ensure!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let dimensions = std::str::from_utf8(&output.stdout)?.trim();
    let (w, h) = dimensions
        .split_once('x')
        .ok_or_else(|| anyhow::anyhow!("No video stream"))?;
    Ok((w.parse()?, h.parse()?))
}
fn ext(p: &Path) -> String {
    p.extension()
        .unwrap_or_default()
        .to_string_lossy()
        .to_ascii_lowercase()
}
pub fn current_comp<'a>(scene: &'a SceneIr, cid: &mut String) -> Result<&'a Composition> {
    if let Some(c) = scene.compositions.get(cid) {
        return Ok(c);
    }
    let c = scene.active_comp()?;
    cid.clone_from(&scene.active_comp_id);
    Ok(c)
}
pub fn starter() -> SceneIr {
    let mut s = SceneIr::new_default("Orbit");
    let c = s.active_comp_mut().unwrap();
    c.name = "Orbit   /   Main".into();
    let mut bg = c.layers.pop().unwrap();
    bg.solid_color_rgba = Some([0.035, 0.11, 0.13, 1.]);
    let title = &mut c.layers[0];
    let t = title.text_spec.as_mut().unwrap();
    t.text = "OurVideo".into();
    t.font_size = 223.;
    t.letter_spacing = -9.;
    t.font_family = "Arial".into();
    title.transform.scale.keyframes = [(0, 72.), (65, 100.), (180, 100.), (286, 112.)]
        .into_iter()
        .map(|(frame, v)| Vec2Keyframe {
            frame,
            value: [v, v],
            interpolation: InterpolationKind::Bezier,
            in_tangent: BezierHandle { dx: -0.65, dy: 0. },
            out_tangent: BezierHandle { dx: 0.32, dy: 0. },
        })
        .collect();
    title.transform.scale.locked_by = Some(LockOwner::Human);
    let mut sub = layer(c, LayerKind::Text, None);
    sub.name = "Caption".into();
    sub.text_spec = Some(TextSpec {
        text: "MOTION    /    STUDY     01".into(),
        letter_spacing: 9.,
        font_size: 31.,
        font_weight: 500,
        ..Default::default()
    });
    sub.transform.position.default_value = [960., 708.];
    c.layers.push(sub);
    for (name, w, h, x, y, rot, color, stroke) in [
        (
            "Satellite",
            60.,
            60.,
            456.,
            373.,
            0.,
            [1., 0.76, 0.32, 1.],
            0.,
        ),
        (
            "Orbit line",
            1510.,
            440.,
            960.,
            540.,
            -21.,
            [0.52, 0.93, 0.87, 0.7],
            3.,
        ),
        (
            "Solar disc",
            475.,
            475.,
            1445.,
            398.,
            0.,
            [0.94, 0.42, 0.115, 1.],
            0.,
        ),
        (
            "Inner orbit",
            982.,
            982.,
            960.,
            540.,
            0.,
            [0.13, 0.34, 0.35, 1.],
            2.,
        ),
        (
            "Horizon",
            960.,
            960.,
            385.,
            953.,
            0.,
            [0.035, 0.47, 0.435, 1.],
            0.,
        ),
    ] {
        let mut l = layer(c, LayerKind::Shape, None);
        l.name = name.into();
        l.transform.position.default_value = [x, y];
        l.transform.rotation.default_value = rot;
        let sh = l.shape_spec.as_mut().unwrap();
        sh.shape_kind = "ellipse".into();
        sh.size = [w, h];
        sh.stroke_width = stroke;
        sh.stroke_rgba = color;
        sh.fill_rgba = if stroke > 0. { [0.; 4] } else { color };
        c.layers.push(l);
    }
    c.layers.push(bg);
    s
}
#[derive(Default)]
struct FrameCache {
    displayed: Option<Arc<FrameId>>,
    // Bounded by the worker channels. Identity also rejects pre-reload results.
    pending: Vec<Arc<FrameId>>,
}

impl FrameCache {
    fn update(
        &mut self,
        scene: &Arc<SceneIr>,
        comp: &str,
        frame: i64,
        zoom: f32,
        moving: bool,
        render: &crossbeam_channel::Sender<(Arc<FrameId>, Arc<SceneIr>)>,
        frames: &crossbeam_channel::Receiver<Frame>,
    ) -> Option<Frame> {
        let same_view = |id: &FrameId| {
            id.project == scene.project_id && id.comp == comp && id.zoom == zoom.to_bits()
        };
        let exact = |id: &Arc<FrameId>| {
            id.frame == frame && id.epoch == scene.mutation_epoch && same_view(id)
        };
        let mut ready = None;
        let mut hit = self.displayed.as_ref().is_some_and(exact);
        for result in frames.try_iter() {
            let Some(index) = self.pending.iter().position(|id| Arc::ptr_eq(id, &result.id)) else {
                continue;
            };
            self.pending.swap_remove(index);
            // Never replace an exact hit with a late playback or drag preview.
            if !hit && (exact(&result.id) || (moving && same_view(&result.id))) {
                hit = exact(&result.id);
                ready = Some(result);
            }
        }
        if let Some(result) = &ready {
            self.displayed = Some(result.id.clone());
        }
        if !hit && !self.pending.iter().any(exact) && !render.is_full() {
            let id = Arc::new(FrameId {
                project: scene.project_id.clone(),
                comp: comp.into(),
                epoch: scene.mutation_epoch,
                frame,
                zoom: zoom.to_bits(),
            });
            if render.try_send((id.clone(), scene.clone())).is_ok() {
                self.pending.push(id);
            }
        }
        ready
    }
}

pub struct Studio {
    pub rt: Runtime,
    pub ed: Editor,
    pub cid: String,
    pub templates: Vec<Template>,
    pub status: String,
    pub path: PathBuf,
    pub zoom: f32,
    pub check: bool,
    pub pan: Vec2,
    pub actual_zoom: f32,
    pub whip: Option<(String, Pos2)>,
    pub graph_range: Option<(f64, f64)>,
    pub curve: timeline::CurveCache,
    pub mask_index: usize,
    brand: egui::TextureHandle,
    pub texture: Option<egui::TextureHandle>,
    cache: FrameCache,
    pub ms: f32,
    pub fps: f32,
    last: Instant,
    clock: Instant,
    frac: f64,
    dialog: Option<(&'static str, String)>,
    snapshot: Option<PathBuf>,
    capture: usize,
    report: Arc<parking_lot::Mutex<Option<String>>>,
}
impl Studio {
    pub fn new(
        ctx: &egui::Context,
        rt: Runtime,
        project: Option<PathBuf>,
        snapshot: Option<PathBuf>,
        report: Arc<parking_lot::Mutex<Option<String>>>,
    ) -> Self {
        let mut v = egui::Visuals::dark();
        v.panel_fill = PANEL;
        v.window_fill = PANEL;
        v.extreme_bg_color = BG;
        v.faint_bg_color = BG;
        v.override_text_color = Some(INK);
        v.selection.bg_fill = Color::from_rgb(87, 63, 27);
        v.selection.stroke = Stroke::new(1.0_f32, GOLD);
        v.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, LINE);
        v.widgets.inactive.weak_bg_fill = LINE;
        v.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, DIM);
        v.widgets.active.bg_stroke = Stroke::new(1.0_f32, GOLD);
        ctx.set_visuals(v);
        ctx.style_mut(|s| {
            s.spacing.item_spacing = vec2(6., 5.);
            s.spacing.interact_size.y = 22.;
            s.spacing.combo_width = 76.;
            s.spacing.button_padding = vec2(7., 4.);
        });
        let png = icon(include_bytes!(
            "../../../assets/branding/ourvideo-topbar-32.png"
        ))
        .unwrap();
        let brand = ctx.load_texture(
            "OurVideo",
            egui::ColorImage::from_rgba_unmultiplied([32, 32], &png.rgba),
            Default::default(),
        );
        let s = rt.sync.read().snapshot();
        let c = s.active_comp().unwrap();
        let starter = project.is_none();
        let path = project
            .map(|p| p.with_extension("ovproj"))
            .unwrap_or_else(|| cache().join(format!("Orbit-{}.ovproj", s.project_id)));
        let ed = Editor {
            selected: c.layers.first().map(|l| l.id.clone()).unwrap_or_default(),
            frame: if starter { 78 } else { 0 },
            prop: if starter { Prop::Scale } else { Prop::Position },
            graph: starter,
            ..Default::default()
        };
        let _ = rt.jobs.send(BakeTask::Registry);
        Self {
            rt,
            ed,
            cid: c.id.clone(),
            templates: local_templates(),
            status: String::new(),
            path,
            brand,
            texture: None,
            cache: FrameCache::default(),
            ms: 0.,
            fps: 0.,
            last: Instant::now(),
            clock: Instant::now(),
            frac: 0.,
            zoom: 0.,
            actual_zoom: 1.,
            pan: Vec2::ZERO,
            check: false,
            dialog: None,
            snapshot,
            capture: 0,
            report,
            whip: None,
            graph_range: None,
            curve: Default::default(),
            mask_index: 0,
        }
    }
    pub fn send(&mut self, s: &SceneIr, ops: Vec<CommandOp>) {
        self.apply(s, |sync| commit(sync, ops));
    }
    pub fn edit_layer(
        &mut self,
        s: &SceneIr,
        c: &Composition,
        l: &Layer,
        edit: impl FnOnce(&mut Layer),
    ) {
        self.apply(s, |sync| sync.edit_gui_layer(&c.id, &l.id, edit));
    }
    fn apply(&mut self, s: &SceneIr, edit: impl FnOnce(&mut SyncEngine) -> Result<()>) {
        let mut sync = self.rt.sync.write();
        if !std::ptr::eq(sync.scene(), s) {
            self.status = "Scene changed. Repeat edit".into();
            return;
        }
        if let Err(e) = edit(&mut sync) {
            self.status = e.to_string();
        }
    }
    pub fn op(&mut self, s: &SceneIr, op: CommandOp) {
        self.send(s, vec![op]);
    }
    pub fn key(&mut self, k: Key, m: egui::Modifiers) {
        let result = self
            .ed
            .shortcut(&mut self.rt.sync.write(), &self.cid, k, m, &self.path);
        match result {
            Err(e) => self.status = e.to_string(),
            Ok(()) if k == Key::S && m.command => {
                self.status = format!("Saved {}", self.path.display())
            }
            _ => {}
        }
    }
    pub fn render(&mut self, ctx: &egui::Context, s: &Arc<SceneIr>, c: &Composition) {
        let Some(frame) = self.cache.update(
            s,
            &c.id,
            self.ed.frame,
            self.actual_zoom,
            self.ed.playing || ctx.input(|i| i.pointer.primary_down()),
            &self.rt.render,
            &self.rt.frames,
        ) else {
            return;
        };
        self.ms = frame.ms;
        self.fps = 1. / self.last.elapsed().as_secs_f32().max(0.001);
        self.last = Instant::now();
        match frame.image {
            Ok(img) => {
                if let Some(t) = &mut self.texture {
                    t.set(img, Default::default());
                } else {
                    self.texture = Some(ctx.load_texture("Composition", img, Default::default()));
                }
            }
            Err(e) => {
                self.status = e.to_string();
                self.texture = None;
            }
        }
    }
    fn project(&mut self, ui: &mut Ui, s: &SceneIr, c: &Composition) {
        title(ui, "Project");
        ui.horizontal(|ui| {
            for action in ["Open", "Import", "Export"] {
                if ui
                    .button(action)
                    .on_hover_text(match action {
                        "Open" => "Open OVProj, OTIO or Lottie",
                        "Import" => "Import image or video",
                        _ => "Export OVProj, OTIO or Lottie",
                    })
                    .clicked()
                {
                    self.dialog = Some((
                        action,
                        if action == "Export" {
                            self.path.display().to_string()
                        } else {
                            String::new()
                        },
                    ));
                }
            }
        });
        egui::ScrollArea::vertical().show(ui, |ui| {
            ui.add_space(7.);
            label(ui, "COMPOSITIONS");
            for comp in s.compositions.values() {
                if ui
                    .selectable_label(comp.id == self.cid, format!("▣   {}", comp.name))
                    .clicked()
                {
                    self.cid = comp.id.clone();
                    self.ed
                        .select(comp.layers.first().map(|l| l.id.as_str()).unwrap_or(""));
                    self.ed.frame = 0;
                }
            }
            ui.small(format!(
                "{} × {}   /   {:.2} fps",
                c.width,
                c.height,
                c.fps.to_f64()
            ));
            ui.add_space(9.);
            label(ui, format!("MEDIA    {}", s.assets.len()));
            for a in s.assets.values() {
                if ui
                    .selectable_label(false, format!("+   {}", a.name))
                    .on_hover_text(&a.path)
                    .clicked()
                {
                    self.add(s, c, LayerKind::Media, None, Some(a));
                }
            }
            if s.assets.is_empty() {
                ui.weak("Drop media here");
            }
            ui.separator();
            label(ui, "NEW LAYER");
            egui::Grid::new("create")
                .num_columns(2)
                .spacing([5., 5.])
                .show(ui, |ui| {
                    for (i, (name, kind)) in [
                        ("Solid", LayerKind::Solid),
                        ("Text", LayerKind::Text),
                        ("Shape", LayerKind::Shape),
                        ("Null", LayerKind::Null),
                        ("Adjustment", LayerKind::Adjustment),
                        ("Smart", LayerKind::SmartPrecomp),
                    ]
                    .into_iter()
                    .enumerate()
                    {
                        if ui.add_sized([85., 25.], egui::Button::new(name)).clicked() {
                            let t = self.templates.first().cloned();
                            self.add(s, c, kind, t.as_ref(), None);
                        }
                        if i % 2 == 1 {
                            ui.end_row();
                        }
                    }
                });
            section_divider(ui);
            ui.allocate_ui_with_layout(
                vec2(ui.available_width(), 22.),
                egui::Layout::left_to_right(egui::Align::Center),
                |ui| {
                    ui.label(Text::new("Smart Pre-comps").size(12.5).strong().color(TEAL));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let (r, resp) = ui.allocate_exact_size(vec2(20., 20.), Sense::click());
                        let hovered = resp.hovered();
                        let bg = if hovered {
                            LINE
                        } else {
                            Color::from_rgb(31, 35, 44)
                        };
                        let border = if hovered { DIM } else { DIVIDER };
                        let fg = if hovered { INK } else { MUTED };
                        ui.painter().rect(
                            r,
                            3.,
                            bg,
                            Stroke::new(1.0_f32, border),
                            StrokeKind::Inside,
                        );
                        let q = r.center();
                        let rad = 4.4_f32;
                        let pts: Vec<Pos2> = (0..=12)
                            .map(|i| {
                                let a = (45. + i as f32 * (270. / 12.)).to_radians();
                                q + vec2(a.cos() * rad, a.sin() * rad)
                            })
                            .collect();
                        ui.painter()
                            .add(egui::Shape::line(pts, Stroke::new(1.3_f32, fg)));
                        let tip_a = (315.0_f32).to_radians();
                        let tip = q + vec2(tip_a.cos() * rad, tip_a.sin() * rad);
                        ui.painter().add(egui::Shape::line(
                            vec![tip + vec2(0.0, -3.2), tip, tip + vec2(-3.2, 0.0)],
                            Stroke::new(1.3_f32, fg),
                        ));
                        if resp.on_hover_text("Refresh registry").clicked() {
                            let _ = self.rt.jobs.send(BakeTask::Registry);
                        }
                    });
                },
            );
            ui.add_space(2.);
            let mut chosen = None;
            for t in &self.templates {
                if ui
                    .selectable_label(false, format!("+  {}", t.name))
                    .on_hover_text(format!("{:?}  /  {}", t.engine, t.template_id))
                    .clicked()
                {
                    chosen = Some(t.clone());
                }
            }
            if let Some(t) = chosen {
                self.add(s, c, LayerKind::SmartPrecomp, Some(&t), None);
            }
        });
    }
    fn add(
        &mut self,
        s: &SceneIr,
        c: &Composition,
        kind: LayerKind,
        t: Option<&Template>,
        a: Option<&MediaAsset>,
    ) {
        let mut l = layer(c, kind, t);
        if let Some(a) = a {
            l.asset_id = Some(a.id.clone());
            l.name = a.name.clone();
        }
        self.ed.select(&l.id);
        self.op(
            s,
            CommandOp::AddLayer {
                comp_id: c.id.clone(),
                layer: Box::new(l),
                index: Some(0),
            },
        );
    }
    fn file(
        &mut self,
        action: &str,
        path: &Path,
        s: &SceneIr,
        c: &Composition,
    ) -> anyhow::Result<()> {
        match action {
            "Open" => {
                let new = load(path)?;
                self.cid = new.active_comp_id.clone();
                self.ed = Editor {
                    selected: new
                        .active_comp()?
                        .layers
                        .first()
                        .map(|l| l.id.clone())
                        .unwrap_or_default(),
                    ..Default::default()
                };
                *self.rt.sync.write() = SyncEngine::new(new, SyncConfig::default())?;
                self.path = path.with_extension("ovproj");
                self.cache = FrameCache::default();
                self.curve = Default::default();
                self.texture = None;
            }
            "Import" => {
                anyhow::ensure!(path.is_file(), "Missing media file");
                let video = matches!(ext(path).as_str(), "mp4" | "mov" | "webm" | "avi" | "mkv");
                let (width, height) = if video {
                    video_size(path)?
                } else {
                    image::image_dimensions(path)?
                };
                let a = MediaAsset {
                    id: uid(),
                    name: path.file_name().unwrap().to_string_lossy().into_owned(),
                    path: path.canonicalize()?.to_string_lossy().into_owned(),
                    width,
                    height,
                    kind: if video {
                        MediaAssetKind::Video
                    } else {
                        MediaAssetKind::Image
                    },
                    alpha_mode: AlphaMode::Straight,
                    content_hash: None,
                    duration_frames: c.duration_frames,
                    fps: c.fps,
                    handle_before: 0,
                    handle_after: 0,
                };
                self.op(s, CommandOp::UpsertAsset { asset: a });
            }
            _ => {
                let mut scene = s.clone();
                scene.active_comp_id = c.id.clone();
                match ext(path).as_str() {
                    "otio" => io::export_otio(&scene, path)?,
                    "json" | "lottie" => {
                        let warnings = io::export_lottie(&scene, path)?;
                        if !warnings.is_empty() {
                            self.status = warnings.join(", ");
                            return Ok(());
                        }
                    }
                    "ovproj" => {
                        io::save_ovproj(&scene, path)?;
                        self.path = path.into();
                    }
                    _ => anyhow::bail!("Choose .ovproj, .otio or .lottie"),
                }
            }
        }
        self.status = format!("{action}  ·  {}", path.display());
        Ok(())
    }
    fn dialog(&mut self, ctx: &egui::Context, s: &SceneIr, c: &Composition) {
        if let Some((action, mut path)) = self.dialog.take() {
            let mut keep = true;
            egui::Window::new(action)
                .collapsible(false)
                .show(ctx, |ui| {
                    ui.label(match action {
                        "Import" => "Image or video path",
                        "Open" => "Open project and replace current session",
                        _ => "Save as .ovproj, .otio or .lottie",
                    });
                    let line = ui.add(egui::TextEdit::singleline(&mut path).desired_width(460.));
                    ui.horizontal(|ui| {
                        if ui.button(action).clicked()
                            || line.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter))
                        {
                            match self.file(action, Path::new(path.trim().trim_matches('"')), s, c)
                            {
                                Ok(()) => keep = false,
                                Err(e) => self.status = e.to_string(),
                            }
                        }
                        if ui.button("Cancel").clicked() {
                            keep = false;
                        }
                    });
                });
            if keep {
                self.dialog = Some((action, path));
            }
        }
        if let Some(p) = ctx.input(|i| i.raw.dropped_files.first().and_then(|x| x.path.clone()))
            && let Err(e) = self.file("Import", &p, s, c)
        {
            self.status = e.to_string();
        }
    }
    fn capture(&mut self, ctx: &egui::Context) {
        if let Some(path) = &self.snapshot {
            ctx.request_repaint();
            if let Some(img) = ctx.input(|i| {
                i.events.iter().find_map(|e| {
                    if let egui::Event::Screenshot { image, .. } = e {
                        Some(image.clone())
                    } else {
                        None
                    }
                })
            }) {
                let bytes: Vec<_> = img.pixels.iter().flat_map(|p| p.to_array()).collect();
                *self.report.lock() = image::save_buffer(
                    path,
                    &bytes,
                    img.width() as u32,
                    img.height() as u32,
                    image::ColorType::Rgba8,
                )
                .err()
                .map(|e| e.to_string());
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            } else if self.cache.displayed.is_some() {
                if self.texture.is_none() {
                    *self.report.lock() = Some(self.status.clone());
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                    return;
                }
                self.capture += 1;
                if self.capture == 3 {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(Default::default()));
                }
            }
        }
    }
}
impl eframe::App for Studio {
    fn update(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        let s = self.rt.boundary(&mut self.status);
        for n in self.rt.notices.try_iter() {
            match n {
                Notice::Message(m) => self.status = m,
                Notice::Templates(t) if !t.is_empty() => self.templates = t,
                _ => {}
            }
        }
        let c = match current_comp(&s, &mut self.cid) {
            Ok(c) => c,
            Err(error) => {
                egui::CentralPanel::default().show(ctx, |ui| {
                    ui.label(error.to_string());
                });
                ctx.request_repaint_after(Duration::from_millis(100));
                return;
            }
        };
        if !ctx.wants_keyboard_input() && self.dialog.is_none() {
            for event in ctx.input(|i| i.events.clone()) {
                if let egui::Event::Key {
                    key,
                    pressed: true,
                    repeat: false,
                    modifiers,
                    ..
                } = event
                {
                    self.key(key, modifiers);
                }
            }
        }
        let dt = self.clock.elapsed().as_secs_f64();
        self.clock = Instant::now();
        if self.ed.playing {
            self.frac += dt * c.fps.to_f64();
            self.ed.frame =
                (self.ed.frame + self.frac.floor() as i64).rem_euclid(c.duration_frames);
            self.frac = self.frac.fract();
            ctx.request_repaint();
        } else {
            ctx.request_repaint_after(Duration::from_millis(50));
        }
        self.ed.frame = self.ed.frame.clamp(0, c.duration_frames - 1);
        if c.find_layer(&self.ed.selected).is_none() {
            self.ed
                .select(c.layers.first().map(|l| l.id.as_str()).unwrap_or(""));
        }
        egui::TopBottomPanel::top("header")
            .exact_height(46.)
            .frame(egui::Frame::new().fill(BG).inner_margin(7))
            .show(ctx, |ui| {
                ui.horizontal_centered(|ui| {
                    ui.image((self.brand.id(), vec2(32., 32.)));
                    ui.label(Text::new("OurVideo").strong().size(19.));
                    ui.add_space(13.);
                    ui.separator();
                    ui.add_space(6.);
                    ui.strong(&s.name);
                    ui.add_space(10.);
                    for (name, k) in [("Save", Key::S), ("Undo", Key::Z), ("Redo", Key::Y)] {
                        if ui.button(name).clicked() {
                            self.key(k, egui::Modifiers::COMMAND);
                        }
                    }
                    ui.add_space(15.);
                    ui.selectable_value(&mut self.ed.pen, false, "Transform");
                    ui.selectable_value(&mut self.ed.pen, true, "Pen mask");
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.colored_label(TEAL, format!("Control   {}", self.rt.server.port()));
                        let (dot, _) = ui.allocate_exact_size(Vec2::splat(9.), Sense::hover());
                        ui.painter().circle_filled(dot.center(), 3., TEAL);
                        ui.separator();
                        ui.weak(&self.rt.gpu);
                    });
                });
            });
        egui::TopBottomPanel::bottom("status")
            .exact_height(26.)
            .frame(
                egui::Frame::new()
                    .fill(PANEL)
                    .inner_margin(egui::Margin::symmetric(10, 4))
                    .stroke(Stroke::new(1.0_f32, LINE)),
            )
            .show(ctx, |ui| {
                ui.horizontal_centered(|ui| {
                    ui.label(
                        Text::new(format!(
                            "Epoch {}   /   {:?}",
                            s.mutation_epoch, s.last_origin
                        ))
                        .size(11.5)
                        .color(MUTED),
                    );
                    ui.separator();
                    if self.status.is_empty() {
                        for (key, desc) in [
                            ("U", "Animated properties"),
                            ("F9", "Easy Ease"),
                            ("J / K", "Previous / next key"),
                            ("Space", "RAM Preview"),
                        ] {
                            ui.label(Text::new(key).size(11.5).strong().color(INK));
                            ui.label(Text::new(desc).size(11.5).color(MUTED));
                            ui.add_space(10.);
                        }
                    } else {
                        ui.add(
                            egui::Label::new(Text::new(&self.status).size(11.5).color(MUTED))
                                .truncate(),
                        )
                        .on_hover_text(&self.status);
                    }
                });
            });
        egui::TopBottomPanel::bottom("timeline")
            .resizable(true)
            .default_height((ctx.screen_rect().height() * 0.32).max(205.))
            .height_range(165. ..=ctx.screen_rect().height() * 0.60)
            .show(ctx, |ui| self.timeline(ui, &s, c));
        egui::SidePanel::left("project")
            .default_width(210.)
            .min_width(194.)
            .show(ctx, |ui| self.project(ui, &s, c));
        egui::SidePanel::right("controls")
            .default_width(295.)
            .min_width(268.)
            .show(ctx, |ui| self.controls(ui, &s, c));
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(BG).inner_margin(9))
            .show(ctx, |ui| self.viewer(ui, &s, c));
        self.dialog(ctx, &s, c);
        *self.rt.gui.write() = GuiState {
            playhead_frame: self.ed.frame,
            selected_layer_ids: c
                .find_layer(&self.ed.selected)
                .map(|l| vec![l.id.clone()])
                .unwrap_or_default(),
            active_tool: if self.ed.pen { "pen" } else { "transform" }.into(),
            viewport_zoom: self.actual_zoom,
            comp_id: self.cid.clone(),
        };
        self.capture(ctx);
    }
}

#[test]
fn viewport_queues_and_displays_each_idle_frame_only_once() {
    let (render, jobs) = crossbeam_channel::bounded(1);
    let (done, frames) = crossbeam_channel::unbounded();
    let mut scene = Arc::new(starter());
    let mut cache = FrameCache::default();
    let poll = |cache: &mut FrameCache, scene: &Arc<SceneIr>, comp: &str, frame, zoom| {
        cache.update(scene, comp, frame, zoom, true, &render, &frames)
    };
    let finish = |id| done.send(Frame {
        id,
        image: Ok(egui::ColorImage::new([1, 1], Color::BLACK)),
        ms: 1.,
    }).unwrap();
    assert!(poll(&mut cache, &scene, "main", 0, 1.).is_none());
    let (first, _) = jobs.try_recv().unwrap();
    for _ in 0..8 {
        assert!(poll(&mut cache, &scene, "main", 0, 1.).is_none());
        assert!(jobs.is_empty());
    }
    finish(first);
    assert!(poll(&mut cache, &scene, "main", 0, 1.).is_some());
    assert!(poll(&mut cache, &scene, "main", 1, 1.).is_none());
    finish(jobs.try_recv().unwrap().0);
    // Return to the displayed key while the next frame is in flight.
    for _ in 0..8 {
        assert!(poll(&mut cache, &scene, "main", 0, 1.).is_none());
        assert!(jobs.is_empty());
    }
    for (comp, zoom, epoch) in [("main", 2., 0), ("other", 2., 0), ("other", 2., 1)] {
        Arc::make_mut(&mut scene).mutation_epoch = epoch;
        assert!(poll(&mut cache, &scene, comp, 0, zoom).is_none());
        finish(jobs.try_recv().unwrap().0);
        assert!(poll(&mut cache, &scene, comp, 0, zoom).is_some());
        assert!(jobs.is_empty());
    }
}
