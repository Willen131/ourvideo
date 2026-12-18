use crate::{linter, reverse};
use anyhow::{Context, Result, bail, ensure};
use ourvideo_core::*;
use ourvideo_engine::RenderEngine;
use ourvideo_interchange::{BakerClient, load_ovproj, save_ovproj};
use ourvideo_sync::{ControlClient, SyncConfig, SyncEngine};
use serde::Deserialize;
use serde_json::{Value as V, json};
use std::{
    fs,
    io::{self, BufRead, Write},
    panic::{AssertUnwindSafe, catch_unwind},
    path::{Path, PathBuf},
    sync::Arc,
};
use uuid::Uuid;
#[path = "proxy.rs"]
mod proxy;

pub fn cache() -> PathBuf {
    std::env::var_os("OURVIDEO_CACHE_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| Path::new(env!("CARGO_MANIFEST_DIR")).join("../../_cache"))
}
pub fn control(port: u16, method: &str, params: V) -> Result<V> {
    let dir = std::env::var_os("OURVIDEO_TOKEN_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| cache().join("control"));
    Ok(ControlClient::connect(port, &dir)?.call(method, params)?)
}

fn schema(name: &str) -> V {
    let s = json!({"type":"string","minLength":1});
    let frames =
        json!({"type":"array","items":{"type":"integer","minimum":0},"minItems":1,"maxItems":64});
    let strings = json!({"type":"array","items":s,"minItems":1});
    let ops = json!({"type":"array","minItems":1,"items":{"type":"object","required":["op"],"properties":{
 "op":{"enum":["add_layer","remove_layer","reorder_layer","set_layer_timing","set_layer_parent","set_layer_blend_mode","set_layer_track_matte","set_scalar_property","set_vec2_property","apply_easy_ease","set_property_lock","upsert_mask","upsert_effect","set_smart_precomp_props","set_text_content","upsert_essential_control","set_essential_control_value","upsert_asset"]},
 "comp_id":s,"layer_id":s,"property_path":s,"frame":{"type":"integer"},"interpolation":{"enum":["linear","bezier","hold"]},"value":{},"layer":{"$ref":"#/$defs/Layer"},
 "index":{"type":"integer","minimum":0},"new_index":{"type":"integer","minimum":0},
 "in_frame":{"type":"integer"},"out_frame":{"type":"integer"},"start_frame":{"type":"integer"},"media_in_frame":{"type":"integer"},
 "parent_id":{"type":["string","null"]},"blend_mode":{"$ref":"#/$defs/Layer/properties/blendMode"},
 "track_matte":{"$ref":"#/$defs/Layer/properties/trackMatte"},"in_tangent":{"$ref":"#/$defs/BezierHandle"},"out_tangent":{"$ref":"#/$defs/BezierHandle"},
 "locked_by":{"enum":["agent",null]},"mask":{"$ref":"#/$defs/MaskPath"},"effect":{"$ref":"#/$defs/EffectInstance"},
 "props_patch":{"type":"object"},"text":{"type":"string"},"font_size":{"type":"number"},"color_rgba":{"type":"array","items":{"type":"number"},"minItems":4,"maxItems":4},
 "control":{"$ref":"#/$defs/EssentialControl"},"control_id":s,"asset":{"$ref":"#/$defs/MediaAsset"}
 },"description":"Scene CommandOp, snake_case fields. E.g. set_scalar_property takes comp_id, layer_id, property_path, value, optional frame."}});
    let (properties, required) = match name {
        "scene_build" => (
            json!({"compId":s,"layers":{"type":"array","minItems":1,"items":{"$ref":"#/$defs/Layer"}},"batchId":s,"label":s}),
            vec!["layers"],
        ),
        "scene_update" | "command_batch" => (
            json!({"ops":ops,"batchId":s,"label":s,"atomic":{"const":true}}),
            vec!["ops"],
        ),
        "batch_rollback" => (json!({"batchId":s}), vec!["batchId"]),
        "layer_inspect" | "curve_sample_human" | "baker_bake_layer" => {
            (json!({"compId":s,"layerId":s}), vec!["layerId"])
        }
        "curve_generalize" => (
            json!({"compId":s,"sourceLayerId":s,"targetLayerIds":strings,"propertyPaths":strings}),
            vec!["sourceLayerId", "targetLayerIds", "propertyPaths"],
        ),
        "render_preview" => (
            json!({"compId":s,"frames":frames,"cellSize":{"type":"integer","minimum":1},"outputPath":s}),
            vec!["frames"],
        ),
        "render_export" => (
            json!({"compId":s,"outputPath":s,"start":{"type":"integer"},"end":{"type":"integer"},"format":{"enum":["mp4","png_seq"]},"quality":{"enum":["proxy","master"],"default":"master"}}),
            vec!["outputPath"],
        ),
        "reverse_analyze_video" => (json!({"videoPath":s,"workDir":s}), vec!["videoPath"]),
        "reverse_diff_loop" => (
            json!({"reference":s,"rendered":s,"sampleFrames":frames,"outputPath":s}),
            vec!["reference", "rendered", "outputPath"],
        ),
        "motion_lint" => (json!({"compId":s,"allowJitter":{"type":"boolean"}}), vec![]),
        _ => (json!({}), vec![]),
    };
    let mut schema = json!({"type":"object","properties":properties,"required":required,"additionalProperties":false});
    if matches!(name, "scene_build" | "scene_update" | "command_batch") {
        schema["$defs"] =
            serde_json::from_str::<V>(include_str!("../../../contracts/scene.ir.schema.json"))
                .unwrap()["$defs"]
                .take();
    }
    schema
}
fn tools() -> V {
    let mut list = serde_json::from_str::<V>(include_str!("../../../contracts/mcp-tools.json"))
        .unwrap()["tools"]
        .take();
    for t in list.as_array_mut().unwrap() {
        t["inputSchema"] = schema(t["name"].as_str().unwrap());
        t.as_object_mut().unwrap().remove("category");
    }
    json!({"tools":list})
}
fn field<'a>(p: &'a V, key: &str) -> Result<&'a str> {
    p[key]
        .as_str()
        .filter(|s| !s.is_empty())
        .with_context(|| format!("expected {key}"))
}
pub fn render(scene: &SceneIr, comp: &Composition, preview: bool, p: &V) -> Result<V> {
    let engine = RenderEngine::new(Default::default())?;
    let output = p
        .get("outputPath")
        .map(|_| field(p, "outputPath").map(PathBuf::from))
        .transpose()?;
    if preview {
        let frames: Vec<i64> = Vec::deserialize(&p["frames"])?;
        ensure!(
            (1..=64).contains(&frames.len())
                && frames.iter().all(|f| (0..comp.duration_frames).contains(f)),
            "expected 1..64 in-range frames"
        );
        let cell = p
            .get("cellSize")
            .map(Deserialize::deserialize)
            .transpose()?
            .unwrap_or(320);
        let mut sheet = engine.render_contact_sheet(scene, &comp.id, &frames, cell)?;
        let path =
            output.unwrap_or_else(|| cache().join(format!("preview-{}.png", Uuid::new_v4())));
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(&path, &sheet.png_bytes)?;
        sheet.output_path = Some(path.display().to_string());
        return Ok(json!(sheet));
    }
    let path = output.context("missing outputPath")?;
    let start = p
        .get("start")
        .map(Deserialize::deserialize)
        .transpose()?
        .unwrap_or(0);
    let end = p
        .get("end")
        .map(Deserialize::deserialize)
        .transpose()?
        .unwrap_or(comp.duration_frames);
    ensure!(
        0 <= start && start < end && end <= comp.duration_frames,
        "expected 0 <= start < end <= duration"
    );
    let format = p["format"].as_str().unwrap_or(
        if path
            .extension()
            .is_some_and(|s| s.eq_ignore_ascii_case("mp4"))
        {
            "mp4"
        } else {
            "png_seq"
        },
    );
    let quality = p
        .get("quality")
        .map(Deserialize::deserialize)
        .transpose()?
        .unwrap_or(QualityTier::Master);
    let proxy;
    let (scene, id) = match quality {
        QualityTier::Master => (scene, &comp.id),
        QualityTier::Proxy => {
            proxy = proxy::proxy_scene(scene, comp);
            (&proxy.0, &proxy.1)
        }
    };
    match format {
        "mp4" => engine.export_mp4(scene, id, start, end, &path)?,
        "png_seq" => engine.export_png_sequence(scene, id, start, end, &path)?,
        _ => bail!("unknown format"),
    }
    Ok(json!({"outputPath":path,"format":format,"start":start,"end":end}))
}

enum Backend {
    Local {
        path: PathBuf,
        sync: Box<SyncEngine>,
    },
    Live(u16),
}
pub struct Server {
    backend: Backend,
}
impl Server {
    pub fn project(path: PathBuf) -> Result<Self> {
        let scene = if path.try_exists()? {
            load_ovproj(&path)?
        } else {
            let mut s = SceneIr::new_default(
                path.file_stem()
                    .context("invalid project path")?
                    .to_string_lossy(),
            );
            s.active_comp_mut()?.layers.clear();
            save_ovproj(&s, &path)?;
            s
        };
        Ok(Self {
            backend: Backend::Local {
                path,
                sync: Box::new(SyncEngine::new(scene, SyncConfig::default())?),
            },
        })
    }
    pub fn live(port: u16) -> Self {
        Self {
            backend: Backend::Live(port),
        }
    }
    fn snapshot(&self) -> Result<Arc<SceneIr>> {
        match &self.backend {
            Backend::Local { sync, .. } => Ok(sync.snapshot()),
            Backend::Live(port) => Ok(Arc::new(serde_json::from_value(
                control(*port, "state.snapshot", json!({}))?["scene"].take(),
            )?)),
        }
    }
    fn dispatch(&mut self, method: &str, p: V) -> Result<V> {
        let (path, sync) = match &mut self.backend {
            Backend::Local { path, sync } => (path, sync),
            Backend::Live(port) => return control(*port, method, p),
        };
        let before = sync.snapshot();
        let comp = || field(&p, "compId");
        let layer = || field(&p, "layerId");
        let result = match method {
            "batch.rollback" => {
                let id = field(&p, "batchId")?;
                ensure!(
                    sync.recover_batch(id)?.origin == MutationOrigin::Agent,
                    "cannot roll back human edits"
                );
                json!(sync.rollback_batch(id)?)
            }
            "curve.sample_human" => return Ok(json!(sync.sample_human_curves(comp()?, layer()?))),
            "curve.generalize" => json!(sync.generalize_curve_to_unlocked(
                comp()?,
                field(&p, "sourceLayerId")?,
                &Vec::<String>::deserialize(&p["targetLayerIds"])?,
                &Vec::<String>::deserialize(&p["propertyPaths"])?
            )?),
            "layer.hot_swap_media" => json!(sync.hot_swap_layer_media(
                comp()?,
                layer()?,
                HotSwapMedia::deserialize(&p)?
            )?),
            _ => bail!("unknown method"),
        };
        if let Err(e) = save_ovproj(sync.scene(), &*path) {
            // Never carry an unsaved edit into the next request.
            **sync = SyncEngine::new(Arc::unwrap_or_clone(before), sync.config().clone())?;
            return Err(e.into());
        }
        Ok(result)
    }
    fn call(&mut self, name: &str, mut p: V) -> Result<V> {
        ensure!(p.is_object(), "expected object arguments");
        match name {
            "reverse_analyze_video" => {
                return Ok(json!(reverse::analyze_reference_video(
                    Path::new(field(&p, "videoPath")?),
                    &p["workDir"]
                        .as_str()
                        .map(PathBuf::from)
                        .unwrap_or_else(|| cache().join("reverse"))
                )?));
            }
            "reverse_diff_loop" => {
                return Ok(json!(reverse::diff_rendered_vs_reference(
                    Path::new(field(&p, "reference")?),
                    Path::new(field(&p, "rendered")?),
                    &p.get("sampleFrames")
                        .map(Vec::<i64>::deserialize)
                        .transpose()?
                        .unwrap_or_default(),
                    Path::new(field(&p, "outputPath")?)
                )?));
            }
            "baker_registry" => return Ok(BakerClient::default().registry()?),
            "batch_rollback" => return self.dispatch("batch.rollback", p),
            "scene_update" | "command_batch" => {
                let ops = serde_json::from_value(p["ops"].take())?;
                return self.batch(name, &p, ops);
            }
            _ => {}
        }
        // Desktop renders on its existing engine. A standalone sync daemon has
        // no renderer, so render its authenticated snapshot here instead.
        if let Backend::Live(port) = self.backend
            && matches!(name, "render_preview" | "render_export")
            && p.get("start").is_none()
            && p.get("end").is_none()
        {
            let method = if name == "render_preview" {
                "render.preview"
            } else {
                "render.export"
            };
            if name == "render_export" && p.get("quality").is_none() {
                p["quality"] = json!("master");
            }
            if name == "render_export" && p.get("format").is_none() {
                p["format"] = json!(if field(&p, "outputPath")?
                    .to_ascii_lowercase()
                    .ends_with(".mp4")
                {
                    "mp4"
                } else {
                    "png_seq"
                });
            }
            match control(port, method, p.clone()) {
                Err(e) if matches!(e.downcast_ref::<OurVideoError>(),Some(OurVideoError::Protocol(m)) if m.starts_with("METHOD_NOT_FOUND:")) =>
                    {}
                result => return result,
            }
        }
        let scene = self.snapshot()?;
        if name == "project_info" {
            return Ok(json!(scene.as_ref()));
        }
        let id = p["compId"].as_str().unwrap_or(&scene.active_comp_id);
        let (id, comp) = scene.compositions.get_key_value(id).context("unknown compId")?;
        match name {
            "scene_build" => {
                let layers: Vec<Layer> = serde_json::from_value(p["layers"].take())?;
                let ops = layers
                    .into_iter()
                    .map(|layer| CommandOp::AddLayer {
                        comp_id: id.clone(),
                        layer: Box::new(layer),
                        index: None,
                    })
                    .collect();
                self.batch(name, &p, ops)
            }
            "layer_inspect" => Ok(json!(
                comp.find_layer(field(&p, "layerId")?)
                    .context("missing layer")?
            )),
            "curve_sample_human" | "curve_generalize" => {
                let method = if name == "curve_sample_human" {
                    "curve.sample_human"
                } else {
                    "curve.generalize"
                };
                p["compId"] = json!(id);
                self.dispatch(method, p)
            }
            "baker_bake_layer" => {
                let l = comp
                    .find_layer(field(&p, "layerId")?)
                    .context("missing layer")?;
                let spec = l
                    .smart_precomp
                    .as_ref()
                    .context("expected Smart Pre-comp")?;
                ensure!(
                    !l.locked
                        && !l.is_property_human_locked("assetId")
                        && !l.is_property_human_locked("asset_id"),
                    "locked media"
                );
                // Trimming changes the visible interval, not the generator revision.
                let duration = comp.duration_frames;
                let hash = if spec.content_hash.is_empty() {
                    spec.compute_content_hash(comp.width, comp.height, comp.fps, duration)
                } else {
                    spec.content_hash.clone()
                };
                let r = BakerClient::default().bake(BakeRequest {
                    engine: spec.engine,
                    template_id: spec.template_id.clone(),
                    source_path: spec.source_path.clone(),
                    props: spec.props.clone(),
                    width: comp.width,
                    height: comp.height,
                    fps_num: comp.fps.num,
                    fps_den: comp.fps.den,
                    duration_frames: duration,
                    handle_before: spec.handle_before,
                    handle_after: spec.handle_after,
                    quality_tier: spec.quality_tier,
                    content_hash: hash.clone(),
                })?;
                ensure!(r.content_hash == hash, "stale bake hash");
                let asset = MediaAsset {
                    id: format!("bake-{hash}"),
                    name: l.name.clone(),
                    kind: MediaAssetKind::PrebakedAlpha,
                    path: r.frame_dir.clone(),
                    width: r.width,
                    height: r.height,
                    duration_frames: duration,
                    fps: comp.fps,
                    alpha_mode: AlphaMode::Premultiplied,
                    content_hash: Some(hash.clone()),
                    handle_before: r.handle_before,
                    handle_after: r.handle_after,
                };
                let receipt=self.dispatch("layer.hot_swap_media",json!({"compId":id,"layerId":l.id,"asset":asset,"contentHash":hash,"handleBefore":r.handle_before,"handleAfter":r.handle_after,"expectedEpoch":scene.mutation_epoch}))?;
                Ok(json!({"bake":r,"swap":receipt}))
            }
            "render_preview" | "render_export" => {
                render(&scene, comp, name == "render_preview", &p)
            }
            "motion_lint" => Ok(json!(linter::lint(
                &scene,
                comp,
                p["allowJitter"].as_bool().unwrap_or(false)
            ))),
            _ => bail!("unknown tool {name}"),
        }
    }
    fn batch(&mut self, name: &str, p: &V, ops: Vec<CommandOp>) -> Result<V> {
        ensure!(p.get("atomic").is_none_or(|x| x == true), "atomic required");
        ensure!(!ops.is_empty(), "empty batch");
        let batch = CommandBatch {
            batch_id: p["batchId"]
                .as_str()
                .map(str::to_owned)
                .unwrap_or_else(|| Uuid::new_v4().to_string()),
            label: p["label"].as_str().unwrap_or(name).to_owned(),
            atomic: true,
            ops,
        };
        match &mut self.backend {
            Backend::Local { path, sync } => {
                let receipt = sync.apply_batch(MutationOrigin::Agent, batch)?;
                if let Err(e) = save_ovproj(sync.scene(), &*path) {
                    sync.rollback_batch(&receipt.batch_id)?;
                    return Err(e.into());
                }
                Ok(json!(receipt))
            }
            Backend::Live(port) => {
                let mut payload = json!(batch);
                payload["origin"] = json!("agent");
                control(*port, "command.batch", payload)
            }
        }
    }

    fn rpc(&mut self, mut q: V) -> Option<V> {
        let mut p = q.get_mut("params").map(V::take).unwrap_or_default();
        let id = &q["id"];
        let error = |code: i32, message: &str| json!({"jsonrpc":"2.0","id":id,"error":{"code":code,"message":message}});
        if q["jsonrpc"] != "2.0"
            || !q["method"].is_string()
            || !(id.is_null() || id.is_string() || id.is_number())
        {
            return Some(error(-32600, "Invalid Request"));
        }
        q.get("id")?;
        let result = match q["method"].as_str()? {
            "initialize" => {
                let version = match p["protocolVersion"].as_str() {
                    Some(v @ ("2024-11-05" | "2025-03-26" | "2025-06-18" | "2025-11-25")) => v,
                    _ => "2025-06-18",
                };
                json!({"protocolVersion":version,"capabilities":{"tools":{"listChanged":false}},"serverInfo":{"name":"ourvideo-mcp","version":env!("CARGO_PKG_VERSION")}})
            }
            "ping" => json!({}),
            "tools/list" => tools(),
            "tools/call" => {
                let args = p.get_mut("arguments").map(V::take).unwrap_or_else(|| json!({}));
                let Some(name) = p["name"].as_str() else {
                    return Some(error(-32602, "Missing tool name"));
                };
                match self.call(name, args) {
                    Ok(data) => {
                        let mut reply = json!({"isError":false,"content":[{"type":"text"}]});
                        reply["content"][0]["text"] = V::String(data.to_string());
                        if data.is_object() {
                            reply["structuredContent"] = data;
                        } else {
                            reply["structuredContent"]["result"] = data;
                        }
                        reply
                    }
                    Err(e) => {
                        json!({"isError":true,"content":[{"type":"text","text":format!("{e:#}")}]})
                    }
                }
            }
            _ => return Some(error(-32601, "Method not found")),
        };
        let mut reply = json!({"jsonrpc":"2.0","id":id});
        reply["result"] = result;
        Some(reply)
    }
    pub fn run(&mut self) -> Result<()> {
        let mut out = io::stdout().lock();
        for line in io::stdin().lock().lines() {
            let response = match serde_json::from_str::<V>(&line?) {
                Ok(q) => {
                    let id = q["id"].clone();
                    catch_unwind(AssertUnwindSafe(||self.rpc(q))).unwrap_or_else(|_|Some(json!({"jsonrpc":"2.0","id":id,"error":{"code":-32603,"message":"Internal error"}})))
                }
                Err(_) => Some(
                    json!({"jsonrpc":"2.0","id":null,"error":{"code":-32700,"message":"Parse error"}}),
                ),
            };
            if let Some(v) = response {
                writeln!(out, "{v}")?;
                out.flush()?;
            }
        }
        Ok(())
    }
}
