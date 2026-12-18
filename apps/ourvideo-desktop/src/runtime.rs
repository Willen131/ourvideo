use super::*;
use crossbeam_channel::{Receiver, Sender, bounded, unbounded};
use ourvideo_sync::{ControlServer, HotSwapMailbox, SharedEngine, SyncConfig, SyncEngine};
use parking_lot::RwLock;
use std::{fs, thread};
#[path = "../../../crates/ourvideo-mcp/src/proxy.rs"]
mod proxy;

pub fn cache() -> PathBuf {
    std::env::var_os("OURVIDEO_CACHE_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| Path::new(env!("CARGO_MANIFEST_DIR")).join("../../_cache"))
}
#[derive(Clone, Default, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GuiState {
    pub playhead_frame: i64,
    pub selected_layer_ids: Vec<String>,
    pub active_tool: String,
    pub viewport_zoom: f32,
    pub comp_id: String,
}
pub fn serve(
    port: u16,
    dir: &Path,
    sync: SharedEngine,
    mail: HotSwapMailbox,
    engine: Arc<RenderEngine>,
    gui: Arc<RwLock<GuiState>>,
) -> Result<ControlServer> {
    ControlServer::with_desktop(port, dir, sync.clone(), mail, move |request| {
        let p = &request.params;
        if request.method == "gui.state" {
            return Ok(serde_json::to_value(&*gui.read())?);
        }
        let scene = sync.read().snapshot();
        let comp = p["compId"].as_str().unwrap_or(&scene.active_comp_id);
        let c = scene
            .compositions
            .get(comp)
            .ok_or_else(|| OurVideoError::NotFound(comp.into()))?;
        let output = p["outputPath"].as_str().map(PathBuf::from);
        if request.method == "render.preview" {
            let frames: Vec<i64> = serde::Deserialize::deserialize(&p["frames"])?;
            let cell = p
                .get("cellSize")
                .map(serde::Deserialize::deserialize)
                .transpose()?
                .unwrap_or(320);
            let mut sheet = engine.render_contact_sheet(&scene, comp, &frames, cell)?;
            let path =
                output.unwrap_or_else(|| cache().join("previews").join(format!("{}.png", uid())));
            if let Some(dir) = path.parent() {
                fs::create_dir_all(dir)?;
            }
            fs::write(&path, &sheet.png_bytes)?;
            sheet.output_path = Some(path.to_string_lossy().into_owned());
            return Ok(serde_json::to_value(sheet)?);
        }
        let path = output.ok_or_else(|| OurVideoError::Protocol("outputPath required".into()))?;
        let proxy;
        let (scene, comp) = if p["quality"] == "proxy" {
            proxy = proxy::proxy_scene(&scene, c);
            (&proxy.0, proxy.1.as_str())
        } else {
            (scene.as_ref(), comp)
        };
        if p["format"] == "mp4" {
            engine.export_mp4(scene, comp, 0, c.duration_frames, &path)?;
        } else {
            engine.export_png_sequence(scene, comp, 0, c.duration_frames, &path)?;
        }
        Ok(json!({"outputPath":path,"frames":c.duration_frames}))
    })
}
#[derive(Clone, Debug, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Template {
    pub name: String,
    pub engine: SmartPrecompEngine,
    pub template_id: String,
    pub default_props: std::collections::BTreeMap<String, Value>,
    #[serde(default)]
    pub vector_fallback_lottie: bool,
}
pub fn local_templates() -> Vec<Template> {
    serde_json::from_value(json!([
        {"name":"Kinetic typography","templateId":"kinetic-type","engine":"remotion","defaultProps":{"title":"OurVideo","label":"MOTION STUDY","accent":"#2DD4BF"}},
        {"name":"Metric counter","templateId":"metric-counter","engine":"hyperframes","defaultProps":{"label":"PROGRESS","value":86,"suffix":"%","accent":"#F59E0B"}},
        {"name":"Vector badge","templateId":"vector-badge","engine":"remotion","defaultProps":{"accent":"#2DD4BF"},"vectorFallbackLottie":true}
    ])).unwrap()
}
pub enum BakeTask {
    Registry,
    Bake(String, String, BakeRequest),
}
pub enum Notice {
    Templates(Vec<Template>),
    Message(String),
}
pub fn request(c: &Composition, spec: &SmartPrecompSpec) -> BakeRequest {
    BakeRequest {
        engine: spec.engine,
        template_id: spec.template_id.clone(),
        source_path: spec.source_path.clone(),
        props: spec.props.clone(),
        width: c.width,
        height: c.height,
        fps_num: c.fps.num,
        fps_den: c.fps.den,
        duration_frames: c.duration_frames,
        handle_before: spec.handle_before,
        handle_after: spec.handle_after,
        quality_tier: spec.quality_tier,
        content_hash: spec.content_hash.clone(),
    }
}
fn bake(client: &io::BakerClient, req: BakeRequest) -> Result<HotSwapMedia> {
    let r = client.bake(&req)?;
    // The pool hashes the physical output separately from SyncEngine's generator revision.
    let asset = MediaAsset {
        id: format!("bake-{}", r.content_hash),
        name: req.template_id,
        kind: MediaAssetKind::PrebakedAlpha,
        path: r.frame_dir,
        width: r.width,
        height: r.height,
        duration_frames: req.duration_frames,
        fps: FrameRate::new(req.fps_num, req.fps_den)?,
        alpha_mode: AlphaMode::Premultiplied,
        content_hash: Some(req.content_hash.clone()),
        handle_before: r.handle_before,
        handle_after: r.handle_after,
    };
    Ok(HotSwapMedia {
        asset,
        content_hash: req.content_hash,
        handle_before: r.handle_before,
        handle_after: r.handle_after,
        expected_epoch: None,
    })
}
pub fn baker(mail: HotSwapMailbox, port: u16) -> (Sender<BakeTask>, Receiver<Notice>) {
    let (tx, rx) = unbounded();
    let (post, notices) = unbounded();
    thread::spawn(move || {
        let client = io::BakerClient::new(port);
        for task in rx {
            let result = match task {
                BakeTask::Registry => match client.registry() {
                    Ok(v) => serde::Deserialize::deserialize(&v["blocks"])
                        .map(Notice::Templates)
                        .map_err(Into::into),
                    Err(_) => Ok(Notice::Message(
                        "Local templates   /   Baker offline".into(),
                    )),
                },
                BakeTask::Bake(c, l, q) => bake(&client, q)
                    .and_then(|m| mail.enqueue(c, l, m))
                    .map(|_| Notice::Message("Bake ready".into())),
            };
            if post
                .send(result.unwrap_or_else(|e| Notice::Message(e.to_string())))
                .is_err()
            {
                break;
            }
        }
    });
    (tx, notices)
}

pub struct FrameId {
    pub project: String,
    pub comp: String,
    pub epoch: u64,
    pub frame: i64,
    pub zoom: u32,
}
pub struct Frame {
    pub id: Arc<FrameId>,
    pub image: Result<egui::ColorImage>,
    pub ms: f32,
}
pub struct Runtime {
    pub sync: SharedEngine,
    pub gui: Arc<RwLock<GuiState>>,
    pub mail: HotSwapMailbox,
    pub jobs: Sender<BakeTask>,
    pub notices: Receiver<Notice>,
    pub plugins: Vec<OfxPluginInfo>,
    pub render: Sender<(Arc<FrameId>, Arc<SceneIr>)>,
    pub frames: Receiver<Frame>,
    pub gpu: String,
    pub server: ControlServer,
}
impl Runtime {
    pub fn new(scene: SceneIr, port: u16, ctx: egui::Context) -> Result<Self> {
        let sync = Arc::new(RwLock::new(SyncEngine::new(scene, SyncConfig::default())?));
        let gui = Arc::new(RwLock::new(GuiState::default()));
        let mail = HotSwapMailbox::new();
        let mut engine = RenderEngine::new(EngineConfig::default())?;
        let gpu = engine.gpu_name().unwrap_or_else(|| "CPU compositor".into());
        let mut plugins = vec![];
        let dirs = std::env::var_os("OURVIDEO_OFX_PATH").unwrap_or_default();
        for dir in std::iter::once(cache().join("ofx")).chain(std::env::split_paths(&dirs)) {
            for e in fs::read_dir(dir).into_iter().flatten().flatten() {
                let path = e.path();
                if path.is_file()
                    && path
                        .extension()
                        .is_some_and(|v| v.eq_ignore_ascii_case("ofx"))
                {
                    match engine.load_ofx_plugin(&path) {
                        Ok(info) => plugins.push(info),
                        Err(e) => eprintln!("{}: {e}", path.display()),
                    }
                }
            }
        }
        let engine = Arc::new(engine);
        let dir = std::env::var_os("OURVIDEO_TOKEN_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|| cache().join("control"));
        let server = serve(
            port,
            &dir,
            sync.clone(),
            mail.clone(),
            engine.clone(),
            gui.clone(),
        )?;
        let baker_port = std::env::var("OURVIDEO_BAKER_PORT")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(DEFAULT_BAKER_PORT);
        let (jobs, notices) = baker(mail.clone(), baker_port);
        let (render, rx) = bounded::<(Arc<FrameId>, Arc<SceneIr>)>(1);
        let (post, frames) = bounded(2);
        thread::spawn(move || {
            for (id, s) in rx {
                let start = Instant::now();
                let image = engine.render_frame(&s, &id.comp, id.frame).map(|f| {
                    egui::ColorImage::from_rgba_premultiplied(
                        [f.width as usize, f.height as usize],
                        &f.rgba8,
                    )
                });
                if post
                    .send(Frame {
                        id,
                        image,
                        ms: start.elapsed().as_secs_f32() * 1000.,
                    })
                    .is_err()
                {
                    break;
                }
                ctx.request_repaint();
            }
        });
        Ok(Self {
            sync,
            gui,
            mail,
            jobs,
            notices,
            plugins,
            render,
            frames,
            gpu,
            server,
        })
    }
    pub fn boundary(&self, status: &mut String) -> Arc<SceneIr> {
        let mut sync = self.sync.write();
        for swap in self.mail.apply_at_frame_boundary(&mut sync) {
            if let Err(e) = swap {
                *status = e.to_string();
            }
        }
        for job in sync.drain_due_bakes(Instant::now()) {
            if let Some(c) = sync.scene().compositions.get(&job.comp_id)
                && let Some(spec) = c
                    .find_layer(&job.layer_id)
                    .and_then(|l| l.smart_precomp.as_ref())
                && spec.content_hash == job.content_hash
            {
                *status = format!("Baking {}", spec.template_id);
                let _ = self
                    .jobs
                    .send(BakeTask::Bake(job.comp_id, job.layer_id, request(c, spec)));
            }
        }
        sync.snapshot()
    }
}
