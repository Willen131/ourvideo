use super::*;
use crate::{actions::{UiAction, EaseMode},ae_state::*,theme::LabelColor};
use std::collections::BTreeSet;
pub use egui::{
    Align2, Color32 as Color, ComboBox, FontId, Key, Pos2, Rect,
    Sense, Stroke, StrokeKind, Ui, Vec2, pos2, vec2,
};
use ourvideo_sync::{SyncConfig, SyncEngine};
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
    title.name="OurVideo Title".into();
    let mut glow=effect_controls_panel::effect(EffectKind::Glow,None);
    glow.params.insert("radius".into(),json!(10.0));
    glow.params.insert("intensity".into(),json!(0.35));
    title.effects.push(glow);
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
pub fn starter_for(scenario:SnapshotScenario)->SceneIr{
    let mut scene=starter();
    if scenario==SnapshotScenario::EffectsTabs {
        let mut blur=effect_controls_panel::effect(EffectKind::GaussianBlur,None);
        blur.params.insert("radius".into(),json!(2.0));
        scene.active_comp_mut().unwrap().layers[0].effects.push(blur);
    }
    scene
}

pub struct Studio {
    pub rt: Runtime,
    pub ed: Editor,
    pub cid: String,
    pub templates: Vec<Template>,
    pub status: String,
    pub path: PathBuf,
    pub zoom: f32,
    pub ae:AeUiState,
    pub camera:&'static str,
    pub drag:Option<canvas::Gesture>,
    pub(crate) preview: Option<canvas::DragPreview>,
    pub(crate) drag_cancelled: bool,
    pub space_pan:bool,
    pub space_pressed:bool,
    last_u:Option<(String,Instant)>,
    project_item:String,
    project_search:String,
    effects_search:String,
    ram_cached_frames:BTreeSet<i64>,
    pub pan: Vec2,
    pub actual_zoom: f32,
    pub mask_index: usize,
    brand: egui::TextureHandle,
    pub texture: Option<egui::TextureId>,
    displayed: Option<FrameId>,
    pub last_render_ms:f32,
    #[cfg(test)]
    pub panel_time: Duration,
    pub fps: f32,
    last: Instant,
    clock: Instant,
    frac: f64,
    dialog: Option<(&'static str, String)>,
    pub snapshot: Option<PathBuf>,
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
    scenario:SnapshotScenario,) -> Self {
        theme::apply_spectrum_theme(ctx);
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
        let mut ae=AeUiState::default();
        ae.snapshot_scenario=scenario;
        if starter {
            use LabelColor::*;
            for (l,label) in c.layers.iter().zip([Red,Lavender,Peach,Aqua,Cyan,SeaFoam,Sandstone,DarkGreen]){
                ae.layer_flags_mut(l).label=label;
            }
            ae.work_areas.insert(c.id.clone(), WorkArea{start:18,end:240});
            let t=ae.twirl_mut(&c.layers[0].id);
            match scenario {
                SnapshotScenario::GraphEditor=>{t.toggle_prop_shortcut(Prop::Scale,false);ae.focused_panel=FocusedPanel::Timeline;},
                SnapshotScenario::EffectsTabs=>ae.apply_workspace_preset(WorkspacePreset::Effects),
                SnapshotScenario::Default|SnapshotScenario::TimelineTwirl=>{t.expanded=true;t.transform_open=true;t.effects_open=true;},
                SnapshotScenario::PickWhipGizmo=>{}
            }
        }
        let ed = Editor {
            selected: c.layers.first().map(|l| l.id.clone()).unwrap_or_default(),
            frame: if starter { 78 } else { 0 },
            prop: if starter { Prop::Scale } else { Prop::Position },
            graph: scenario==SnapshotScenario::GraphEditor,
            keys:if starter && scenario==SnapshotScenario::GraphEditor { [0,65,180,286].map(|f|(Prop::Scale,f)).into() }else{Default::default()},
            ..Default::default()
        };
        if snapshot.is_none(){let _ = rt.jobs.send(BakeTask::Registry);}
        Self {
            rt,
            ed,
            cid: c.id.clone(),
            templates: local_templates(),
            status: String::new(),
            path,
            brand,
            texture: None,
            #[cfg(test)]
            panel_time: Duration::ZERO,
            displayed:None,last_render_ms:0.,
            ae, camera:"Active Camera",drag:None,preview:None,drag_cancelled:false,space_pan:false,space_pressed:false,last_u:None,project_item:c.id.clone(),project_search:String::new(),effects_search:String::new(),ram_cached_frames:Default::default(),
            fps: 0.,
            last: Instant::now(),
            clock: Instant::now(),
            frac: 0.,
            zoom: 0.,
            actual_zoom: 1.,
            pan: Vec2::ZERO,

            dialog: None,
            snapshot,
            capture: 0,
            report,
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
    pub fn render(&mut self,ctx:&egui::Context,s:&SceneIr,c:&Composition,adaptive:bool){
        let div=self.ae.preview_resolution.divisor().max(if adaptive && self.ae.overlays.fast_preview_adaptive {2}else{1});
        let id=FrameId{project:s.project_id.clone(),comp:c.id.clone(),epoch:s.mutation_epoch,frame:self.ed.frame,resolution_div:div};
        if self.displayed.as_ref()==Some(&id){return}
        if self.displayed.is_none() && self.snapshot.is_some() && self.ed.frame==78 {
            for frame in 62..78 {
                if let Err(e)=self.rt.render_view(ctx,s,&FrameId{frame,..id.clone()}){
                    self.status=e.to_string();break;
                }
            }
        }
        self.displayed=Some(id);
        match self.rt.render_view(ctx,s,self.displayed.as_ref().unwrap()){
            Ok((tex,ms))=>{
                self.texture=Some(tex);
                self.last_render_ms=ms;
                self.fps=1./self.last.elapsed().as_secs_f32().max(0.001);
                self.last=Instant::now();
                self.ram_cached_frames=self.rt.engine.cached_frames(s,&c.id).into_iter().collect();
                if self.snapshot.is_some(){eprintln!("Viewport adapter={} frame={} div={} submit_ms={:.3} cached_frames={}",self.rt.gpu,self.ed.frame,div,ms,self.ram_cached_frames.len());}
            }
            Err(e)=>{self.texture=None;self.status=e.to_string();self.ram_cached_frames.clear();}
        }
    }
    fn file(
        &mut self,
        action: &str,
        path: &Path,
        s: &SceneIr,
        c: &Composition,
    ) -> anyhow::Result<()> {
        match action {
            "New Folder"=>{
                let name=path.to_string_lossy();
                anyhow::ensure!(!name.trim().is_empty(),"Enter a folder name");
                let mut next=s.clone();
                let id=format!("ourvideo.folder.{}",uid());
                next.metadata.insert(id.clone(),json!(name));
                if self.project_edit(s,next){self.project_item=id;}
                return Ok(())
            }
            "Export" if matches!(ext(path).as_str(),"mp4"|"png")=>{
                if ext(path)=="mp4"{self.rt.engine.export_mp4(s,&c.id,0,c.duration_frames,path)?;}
                else {let frame=self.rt.engine.render_frame(s,&c.id,self.ed.frame)?; image::save_buffer(path,&frame.rgba8,frame.width,frame.height,image::ColorType::Rgba8)?;}
            }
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
                self.displayed=None;self.ae=Default::default(); self.ram_cached_frames.clear();self.project_item=self.cid.clone();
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
    pub(crate) fn dialog_open(&self)->bool { self.dialog.is_some() }

    pub(crate) fn invalidate_view(&mut self) {
        self.displayed=None;
    }
    fn dialog(&mut self, ctx: &egui::Context, s: &SceneIr, c: &Composition) {
        if let Some((action, mut path)) = self.dialog.take() {
            let mut keep = true;
            egui::Window::new(action)
                .collapsible(false)
                .show(ctx, |ui| {
                    ui.label(match action {
                        "New Folder"=>"Folder name",
                        "Export"=>"Output path (.mp4, .png, .ovproj, .otio or .lottie)",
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
            } else if self.displayed.is_some() {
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
impl Studio {
    pub fn insert_layer(&mut self,s:&SceneIr,c:&Composition,l:Layer){
        let id=l.id.clone();
        self.op(s,CommandOp::AddLayer{comp_id:c.id.clone(),layer:Box::new(l),index:Some(0)});
        if self.rt.sync.read().scene().compositions.get(&c.id).is_some_and(|c|c.find_layer(&id).is_some()){self.ed.select(&id);}
    }
    // The sync command vocabulary has no composition or project-item mutations.
    // Validate the whole replacement before installing it in the shared server.
    fn project_edit(&mut self,s:&SceneIr,next:SceneIr)->bool{
        let mut sync=self.rt.sync.write();
        if !std::ptr::eq(sync.scene(),s){self.status="Scene changed. Repeat edit".into();return false;}
        match sync.edit_gui_scene(|scene|{*scene=next;Ok(())}){
            Ok(_)=>true,
            Err(e)=>{self.status=e.to_string();false}
        }
    }
    fn compose(&mut self,s:&SceneIr,c:&Composition,pre:bool){
        let mut next=s.clone();
        let mut comp=Composition{id:uid(),name:format!("{} {}",if pre{"Pre-comp"}else{"Comp"},s.compositions.len()+1),
            layers:vec![],audio_tracks:vec![],markers:vec![],background_rgba:[0.;4],..c.clone()};
        let id=comp.id.clone();
        let mut select=String::new();
        if pre{
            let selected=self.ed.selected_layers(c);
            if selected.is_empty()||selected.iter().any(|l|l.locked){self.status="Select unlocked layers to pre-compose".into();return}
            let ids:BTreeSet<_>=selected.iter().map(|l|l.id.as_str()).collect();
            if c.layers.iter().any(|l|l.parent_id.iter().chain(l.track_matte.iter().filter_map(|m|m.matte_layer_id.as_ref())).any(|id|ids.contains(id.as_str())!=ids.contains(l.id.as_str()))){
                self.status="Include linked parents and track mattes in the selection".into();return
            }
            let outer=next.compositions.get_mut(&c.id).unwrap();
            let index=c.layers.iter().position(|l|ids.contains(l.id.as_str())).unwrap();
            comp.layers=selected.into_iter().cloned().collect();
            outer.layers.retain(|l|!ids.contains(l.id.as_str()));
            let mut l=layer(c,LayerKind::Precomp,None);
            l.name=comp.name.clone(); l.precomp_id=Some(id.clone()); select=l.id.clone();
            outer.layers.insert(index,l);
        }
        next.compositions.insert(id.clone(),comp);
        if self.project_edit(s,next){
            self.project_item=id.clone();
            if !pre {self.cid=id;self.ed=Editor::default();}
            self.ed.select(&select);
        }
    }
    fn delete_item(&mut self,s:&SceneIr){
        let mut next=s.clone();
        let item=&self.project_item;
        if item==&self.cid || item==&s.active_comp_id {self.status="Cannot delete the active composition".into();return;}
        if s.compositions.values().any(|c|c.audio_tracks.iter().any(|a|a.asset_id==*item)||c.layers.iter().any(|l|l.asset_id.as_ref()==Some(item)||l.precomp_id.as_ref()==Some(item)||l.smart_precomp.as_ref().and_then(|p|p.baked_asset_id.as_ref())==Some(item))){
            self.status="Project item is still in use".into();return
        }
        if next.assets.remove(item).is_none() && next.compositions.remove(item).is_none() && next.metadata.remove(item).is_none(){self.status="Choose a project item".into();return}
        if self.project_edit(s,next){self.project_item=self.cid.clone();}
    }

    fn action(&mut self,ctx:&egui::Context,s:&SceneIr,c:&Composition,action:UiAction){
        use UiAction::*;
        let end=(c.duration_frames-1).max(0);
        match action{
            ApplyOps(ops)=>self.send(s,ops),
            EditLayer{layer_id,edit}=>if let Some(l)=c.find_layer(&layer_id){self.edit_layer(s,c,l,edit)},
            SelectLayer{layer_id,additive}=>self.ed.select_layer(&layer_id,additive),
            SelectComp(id) if id==self.cid=>return,
            SelectComp(id)=>if let Some(comp)=s.compositions.get(&id){ self.cid=id;self.ed=Editor::default();if let Some(l)=comp.layers.first(){self.ed.select(&l.id);}self.set_zoom(0.);},
            NewComp=>self.compose(s,c,false),
            AddMedia(id)=>if let Some(asset)=s.assets.get(&id) {
                let mut media=layer(c,LayerKind::Media,None);
                media.asset_id=Some(id);
                media.name=asset.name.clone();
                self.insert_layer(s,c,media);
            },
            SelectMask{layer_id,index}=>if c.find_layer(&layer_id).is_some_and(|l|!l.locked && index<l.masks.len()) {
                self.ed.select(&layer_id);
                self.mask_index=index;
                self.ae.active_tool=ActiveTool::Pen;
                self.ed.pen=true;
            },
            AddLayer{kind,template}=>{
                if kind==LayerKind::SmartPrecomp && template.is_none(){self.status="Choose a Smart Pre-comp template".into();return}
                self.insert_layer(s,c,layer(c,kind,template.as_ref()));
            }
            DeleteSelectedLayers=>{
                let ops=self.ed.selected_layers(c).into_iter().filter(|l|!l.locked).map(|l|CommandOp::RemoveLayer{comp_id:c.id.clone(),layer_id:l.id.clone()}).collect();
                self.send(s,ops);
            }
            DuplicateSelectedLayer=>if let Some(l)=c.find_layer(&self.ed.selected){
                let mut copy=l.clone();
                copy.id=uid();copy.name.push_str(" 2");copy.locked=false;
                for e in &mut copy.effects{e.id=uid();}
                for m in &mut copy.masks{m.id=uid();}
                self.insert_layer(s,c,copy);
            }
            AddEffectToLayer{layer_id,effect}=>{
                if c.find_layer(&layer_id).is_some_and(|l|!l.locked){
                    self.op(s,CommandOp::UpsertEffect{comp_id:c.id.clone(),layer_id,effect});
                }else{ self.status="Select an unlocked layer".into(); }
            }
            RemoveEffect{layer_id,effect_id}=>if let Some(l)=c.find_layer(&layer_id).filter(|l|!l.locked){
                self.edit_layer(s,c,l,|l|l.effects.retain(|e|e.id!=effect_id));
            }
            ToggleEffectEnabled{ref layer_id,ref effect_id}|ResetEffect{ref layer_id,ref effect_id}=>{
                if let Some(mut effect)=c.find_layer(layer_id).filter(|l|!l.locked).and_then(|l|l.effects.iter().find(|e|e.id==*effect_id)).cloned(){
                    if matches!(action,ResetEffect{..}){
                        let plugin=self.rt.plugins.iter().find(|p|Some(&p.plugin_id)==effect.plugin_id.as_ref());
                        if effect.kind==EffectKind::OfxPlugin && plugin.is_none(){self.status="Missing OFX plug-in".into();return}
                        effect.params=effect_controls_panel::effect(effect.kind,plugin).params;
                    }else{effect.enabled^=true}
                    self.op(s,CommandOp::UpsertEffect{comp_id:c.id.clone(),layer_id:layer_id.clone(),effect});
                }
            }
            SetFrame(f)=>self.ed.frame=f.clamp(0,end),
            TogglePlay=>self.ed.playing^=true,
            StepFrame(d)=>self.ed.frame=(self.ed.frame+d).clamp(0,end),
            JumpStart=>self.ed.frame=0,
            JumpEnd=>self.ed.frame=end,
            SetWorkArea{start,end}=>{let mut a=WorkArea{start,end};a.clamp(c.duration_frames);self.ae.work_areas.insert(c.id.clone(),a);}
            SetTool(t)=>{self.ae.active_tool=t;self.drag=None;self.ed.pen=t==ActiveTool::Pen;},
            SetWorkspace(p)=>self.ae.apply_workspace_preset(p),
            SetFocus(p)=>self.ae.focused_panel=p,
            SetPreviewRes(r)=>self.ae.preview_resolution=r,
            SetZoomFit=>self.set_zoom(0.),
            SetZoomPercent(z)=>self.set_zoom(z/100.),
            Undo=>self.key(Key::Z,egui::Modifiers::COMMAND),
            Redo=>self.key(Key::Z,egui::Modifiers::COMMAND | egui::Modifiers::SHIFT),
            Save=>self.key(Key::S,egui::Modifiers::COMMAND),
            OpenDialog("Pre-compose")=>self.compose(s,c,true),
            OpenDialog("Switches/Modes")=>ctx.data_mut(|d|d.insert_temp(egui::Id::new("toggle modes"),true)),
            OpenDialog("Graph Editor")=>self.ed.graph^=true,
            OpenDialog("Add Keyframe")=>{
                let p=self.ed.prop;let f=self.ed.frame;
                self.send(s,self.ed.selected_layers(c).into_iter().filter(|l|!l.locked).map(|l|p.set(c,l,f,p.value(l,f),true)).collect());
            }
            OpenDialog("Delete Project Item")=>self.delete_item(s),
            OpenDialog(name)=>self.dialog=Some((name,if name=="New Folder"{"Untitled Folder".into()}else{String::new()})),
            RefreshTemplates=>{let _=self.rt.jobs.send(BakeTask::Registry);}
            ApplyEasyEaseSelected{mode}=>self.send(s,self.ed.ease_ops(c,mode)),
            ToggleRevealProp{..}|ToggleRevealAnimated{..}|RevealModified=>{
                for l in self.ed.selected_layers(c){
                    let t=self.ae.twirl_mut(&l.id);
                    match action{
                        ToggleRevealProp{prop,additive}=>{t.toggle_prop_shortcut(prop,additive);self.ed.prop=prop;},
                        ToggleRevealAnimated{additive}=>t.reveal_animated(l,additive),
                        _=>t.reveal_modified_in(l,c.width,c.height)
                    }
                    if l.id==self.ed.selected{self.ed.reveal=t.expanded;}
                }
            }
            Status(msg)=>self.status=msg,
        }
        ctx.request_repaint();
    }

    fn dispatch_key(&mut self,ctx:&egui::Context,s:&SceneIr,c:&Composition,k:Key,m:egui::Modifiers){
        use UiAction::*;
        use ActiveTool::*;
        let cmd=m.command||m.ctrl;
        let make=|kind|AddLayer{kind,template:None};
        let action=match k {
            Key::F9=>ApplyEasyEaseSelected{mode:if cmd && m.shift{EaseMode::EasyEaseOut}else if m.shift{EaseMode::EasyEaseIn}else{EaseMode::EasyEase}},
            Key::T if cmd && m.alt && m.shift=>make(LayerKind::Text),
            Key::Y if cmd && m.alt && m.shift=>make(LayerKind::Null),
            Key::Y if cmd && !m.shift && !m.alt=>make(LayerKind::Solid),
            Key::Y if cmd=>return,
            Key::Z if cmd && m.shift && !m.alt=>Redo,
            Key::C if cmd && m.shift && !m.alt=>OpenDialog("Pre-compose"),
            Key::F3 if !cmd && m.shift && !m.alt=>OpenDialog("Graph Editor"),
            Key::D if cmd=>DuplicateSelectedLayer,
            Key::T if cmd=>SetTool(ActiveTool::Text),
            Key::P if cmd=>SetTool(Puppet),
            Key::I if cmd=>OpenDialog("Import"),
            Key::O if cmd=>OpenDialog("Open"),
            Key::N if cmd=>NewComp,
            _ if cmd||m.alt=>return self.key(k,m),
            Key::Delete|Key::Backspace=>DeleteSelectedLayers,
            Key::V=>SetTool(Select),Key::H=>SetTool(Hand),Key::Z=>SetTool(Zoom),Key::W=>SetTool(Rotate),Key::Y=>SetTool(PanBehind),Key::Q=>SetTool(Shape),Key::G=>SetTool(Pen),
            Key::P|Key::S|Key::R|Key::T|Key::A=>ToggleRevealProp{prop:match k{Key::P=>Prop::Position,Key::S=>Prop::Scale,Key::R=>Prop::Rotation,Key::T=>Prop::Opacity,_=>Prop::Anchor},additive:m.shift},
            Key::U=>{
                if self.last_u.take().is_some_and(|(id,t)|id==self.ed.selected&&t.elapsed()<Duration::from_millis(400)){RevealModified}
                else{self.last_u=Some((self.ed.selected.clone(),Instant::now()));ToggleRevealAnimated{additive:m.shift}}
            }
            Key::M|Key::E=>{
                for l in self.ed.selected_layers(c){
                    let t=self.ae.twirl_mut(&l.id);
                    t.toggle_group(k==Key::M,m.shift);
                    if l.id==self.ed.selected { self.ed.reveal=t.expanded; }
                }
                ctx.request_repaint();
                return
            }
            Key::Comma=>SetZoomPercent((self.actual_zoom*50.).max(1.)),
            Key::Period=>SetZoomPercent((self.actual_zoom*200.).min(3200.)),
            Key::Slash=>SetZoomPercent(100.),
            _=>return self.key(k,m),
        };
        self.action(ctx,s,c,action);
    }
}
fn advance_frame(frame:i64,steps:i64,area:WorkArea)->i64{
    if area.end<=area.start{return 0}
    let current=if (area.start..area.end).contains(&frame){frame}else{area.start};
    area.start+(current-area.start+steps).rem_euclid(area.end-area.start)
}

impl eframe::App for Studio {
    fn update(&mut self,ctx:&egui::Context,_:&mut eframe::Frame){
        self.update_egui(ctx);
    }
}

impl Studio {
    pub(crate) fn update_egui(&mut self,ctx:&egui::Context){
        let s=self.rt.boundary(&mut self.status);
        for notice in self.rt.notices.try_iter(){
            match notice{
                Notice::Message(msg)=>self.status=msg,
                Notice::Templates(t) if !t.is_empty()=>self.templates=t,
                _=>{}
            }
        }
        let Ok(c)=current_comp(&s,&mut self.cid) else {ctx.request_repaint_after(Duration::from_millis(100));return};
        self.ed.frame=self.ed.frame.clamp(0,(c.duration_frames-1).max(0));
        if c.find_layer(&self.ed.selected).is_none(){self.ed.select(c.layers.first().map_or("",|l|&l.id));}
        self.ed.prune_keys(c);
        if !ctx.wants_keyboard_input() && self.dialog.is_none(){
            for e in ctx.input(|i|i.events.clone()){
                if let egui::Event::Key{key,modifiers,pressed,repeat:false,..}=e{
                    if key==Key::Space{
                        if !pressed && self.space_pressed && !self.space_pan{self.ed.playing^=true;}
                        self.space_pressed=pressed; self.space_pan=false;
                    }else if pressed && self.dialog.is_none() {
                        let s=self.rt.sync.read().snapshot();
                        if let Ok(c)=current_comp(&s,&mut self.cid) {
                            self.dispatch_key(ctx,&s,c,key,modifiers);
                        }
                    }
                }
            }
        }else{self.space_pressed=false;self.space_pan=false;}
        let s=self.rt.sync.read().snapshot();
        let (s,view)=self.preview_scene(ctx,s);
        let Ok(c)=current_comp(&s,&mut self.cid) else {return};
        self.ed.prune_keys(c);
        let dt=self.clock.elapsed().as_secs_f64();self.clock=Instant::now();
        if c.duration_frames<=0 { self.ed.frame=0; self.ed.playing=false; }
        if self.ed.playing{
            self.frac+=dt*c.fps.to_f64();
            let steps=self.frac.floor() as i64;
            self.frac=self.frac.fract();
            if side_panels::loop_enabled(ctx){
                self.ed.frame=advance_frame(self.ed.frame,steps,*self.ae.work_area_for(&c.id,c.duration_frames));
            }else{
                self.ed.frame+=steps;
                if self.ed.frame>=c.duration_frames{self.ed.frame=(c.duration_frames-1).max(0);self.ed.playing=false;}
            }
            ctx.request_repaint()
        }else{self.frac=0.;ctx.request_repaint_after(Duration::from_millis(50));}
        let mut actions=vec![];
        let adaptive=ctx.input(|i|i.pointer.primary_down() && i.pointer.is_decidedly_dragging() && !i.key_down(Key::Space))
            && !matches!(self.ae.active_tool,ActiveTool::Hand|ActiveTool::Zoom);
        let view_comp=&view.compositions[&c.id];
        self.render(ctx,&view,view_comp,adaptive);
        #[cfg(test)]
        let panel_start = Instant::now();
        let panel=egui::Frame::new().fill(theme::PANEL_BG);
        egui::TopBottomPanel::top("menu_bar").exact_height(theme::MENU_H).frame(panel).show(ctx,|ui|{
            topbar::draw_menu_bar(ui,&mut self.ae,c,c.find_layer(&self.ed.selected),&self.rt.plugins,&self.templates,&self.rt.gpu,self.rt.server.port(),self.brand.id(),&mut actions);
        });
        egui::TopBottomPanel::top("tool_bar").exact_height(theme::TOOLBAR_H).frame(panel).show(ctx,|ui|{
            topbar::draw_tool_bar(ui,&mut self.ae,&mut actions);
        });
        egui::TopBottomPanel::bottom("timeline").resizable(true).default_height(350.).height_range(210. ..=ctx.screen_rect().height()*0.68).frame(panel).show(ctx,|ui|{
            ae_timeline::draw_ae_timeline(ui,&s,c,&mut self.ed,&mut self.ae,&self.ram_cached_frames,&self.templates,&self.rt.plugins,self.dialog.is_none(),&mut actions);
        });
        if self.ae.workspace!=WorkspacePreset::Minimal{
            if self.ae.left_visible{
                egui::SidePanel::left("left_tabs").default_width(286.).width_range(230. ..=ctx.screen_rect().width()*0.38).frame(panel).show(ctx,|ui|{
                    ui.spacing_mut().item_spacing.y=0.;
                    let rect=ui.max_rect();
                    let project=self.ae.left_tab==LeftPanelTab::Project;
                    let focus=matches!(self.ae.focused_panel,FocusedPanel::Project|FocusedPanel::EffectControls);
                    if let Some(i)=theme::panel_tab_strip(ui,&[(ui.id().with("project"),"Project",project),(ui.id().with("fx"),"Effect Controls",!project)],focus){
                        self.ae.left_tab=if i==0{LeftPanelTab::Project}else{LeftPanelTab::EffectControls};
                    }
                    if ui.rect_contains_pointer(rect)&&ui.input(|i|i.pointer.any_pressed()){
                        self.ae.focused_panel=if self.ae.left_tab==LeftPanelTab::Project{FocusedPanel::Project}else{FocusedPanel::EffectControls};
                    }
                    match self.ae.left_tab{
                        LeftPanelTab::Project=>project_panel::draw_project_panel(ui,&s,&self.cid,&mut self.ae,&self.templates,&mut self.project_item,&mut self.project_search,&mut actions),
                        LeftPanelTab::EffectControls=>effect_controls_panel::draw_effect_controls_panel(ui,&s,c,c.find_layer(&self.ed.selected),&self.rt.plugins,&mut self.ae,&mut actions),
                    }
                    theme::draw_panel_focus_ring(ui.painter(),rect,focus);
                });
            }
            egui::SidePanel::right("right_drawers").default_width(260.).width_range(230. ..=ctx.screen_rect().width()*0.38).frame(panel).show(ctx,|ui|{
                side_panels::draw_right_drawer_stack(ui,&s,c,c.find_layer(&self.ed.selected),self.ed.frame,self.ed.playing,self.fps,self.last_render_ms,&self.rt.plugins,&self.templates,&mut self.ae,&mut self.effects_search,&mut actions);
            });
        }
        egui::CentralPanel::default().frame(panel).show(ctx,|ui|{
            ui.spacing_mut().item_spacing.y=0.;
            let rect=ui.max_rect();
            if ui.rect_contains_pointer(rect)&&ui.input(|i|i.pointer.any_pressed()){self.ae.focused_panel=FocusedPanel::CompViewer;}
            let focus=self.ae.focused_panel==FocusedPanel::CompViewer;
            theme::panel_tab_strip(ui,&[(ui.id().with("comp"),&format!("Composition: {}",c.name),true)],focus);
            self.viewer(ui,&view,view_comp,&mut actions);
            theme::draw_panel_focus_ring(ui.painter(),rect,focus);
        });
        #[cfg(test)]
        { self.panel_time += panel_start.elapsed(); }
        for action in actions {
            let s=self.rt.sync.read().snapshot();
            let Ok(c)=current_comp(&s,&mut self.cid) else {break};
            self.action(ctx,&s,c,action);
        }
        let s=self.rt.sync.read().snapshot();
        let Ok(c)=current_comp(&s,&mut self.cid) else {return};
        self.dialog(ctx,&s,c);
        self.ed.prune_keys(c);
        *self.rt.gui.write()=GuiState{playhead_frame:self.ed.frame,selected_layer_ids:self.ed.selected_layers(c).into_iter().map(|l|l.id.clone()).collect(),active_tool:self.ae.active_tool.as_str().into(),viewport_zoom:self.actual_zoom,comp_id:self.cid.clone()};
        self.capture(ctx);
    }
}

#[cfg(test)]
mod playback_tests {
    use super::*;

    #[test]
    fn prune_only_keys_missing_from_current_layer() {
        let mut scene=starter();
        let comp=scene.active_comp_mut().unwrap();
        let mut editor=Editor{selected:comp.layers[0].id.clone(),..Default::default()};
        editor.pick(Prop::Scale,0,false);
        editor.pick(Prop::Scale,65,true);
        comp.layers[0].transform.scale.keyframes.retain(|key| key.frame!=65);
        editor.prune_keys(comp);
        assert_eq!(editor.keys,BTreeSet::from([(Prop::Scale,0)]));
        comp.layers.remove(0);
        editor.prune_keys(comp);
        assert!(editor.keys.is_empty());
    }

    #[test]
    fn empty_area_and_last_frame_are_safe() {
        assert_eq!(advance_frame(0, 1, WorkArea::default()), 0);
        let area=WorkArea{start:20,end:300};
        assert_eq!(advance_frame(298,1,area),299);
        assert_eq!(advance_frame(299,1,area),20);
    }
}
