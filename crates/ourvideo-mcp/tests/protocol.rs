mod common;
use common::*;
use ourvideo_core::*;
use ourvideo_interchange::{BakerClient, load_ovproj, save_ovproj};
use ourvideo_mcp::reverse::*;
use ourvideo_sync::{ControlServer, HotSwapMailbox, SharedEngine, SyncConfig, SyncEngine};
use serde_json::{Value as V, json};
use std::{
    io::{BufRead, BufReader, Write},
    path::Path,
    process::{Child, ChildStdout, Command, Stdio},
    sync::Arc,
};
struct Rpc {
    child: Child,
    reader: BufReader<ChildStdout>,
}
impl Drop for Rpc {
    fn drop(&mut self) {
        drop(self.child.stdin.take());
        let _ = self.child.wait();
    }
}
impl Rpc {
    fn start(args: &[&str], cache: &Path) -> Self {
        let mut child = Command::new(env!("CARGO_BIN_EXE_ourvideo-mcp"))
            .args(args)
            .env("OURVIDEO_TOKEN_DIR", cache)
            .env("OURVIDEO_CACHE_DIR", cache)
            .env("OURVIDEO_BAKER_PORT", BAKER_PORT.to_string())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let reader = BufReader::new(child.stdout.take().unwrap());
        let mut rpc = Self { child, reader };
        assert_eq!(
            rpc.send("initialize", json!({"protocolVersion":"2025-06-18"}))["serverInfo"]["name"],
            "ourvideo-mcp"
        );
        writeln!(
            rpc.child.stdin.as_mut().unwrap(),
            "{}",
            json!({"jsonrpc":"2.0","method":"notifications/initialized"})
        )
        .unwrap();
        rpc
    }
    fn send(&mut self, method: &str, params: V) -> V {
        let q = json!({"jsonrpc":"2.0","id":7,"method":method,"params":params});
        writeln!(self.child.stdin.as_mut().unwrap(), "{q}").unwrap();
        let mut line = String::new();
        self.reader.read_line(&mut line).unwrap();
        let r: V = serde_json::from_str(&line).unwrap();
        assert_eq!(r["id"], 7);
        assert_eq!(r["jsonrpc"], "2.0");
        assert!(r.get("error").is_none(), "{r}");
        r["result"].clone()
    }
    fn tool(&mut self, name: &str, p: V) -> V {
        let r = self.send("tools/call", json!({"name":name,"arguments":p}));
        assert_eq!(r["isError"], false, "{name}: {r}");
        serde_json::from_str(r["content"][0]["text"].as_str().unwrap()).unwrap()
    }
}
const BAKER_PORT: u16 = 47587;
struct Pool(Child);
impl Pool {
    fn start(cache: &Path) -> Self {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packages/baker-pool");
        let mut child = Command::new("node")
            .current_dir(root)
            .arg("src/server.ts")
            .env("OURVIDEO_CACHE_DIR", cache)
            .env("OURVIDEO_BAKER_PORT", BAKER_PORT.to_string())
            .env("OURVIDEO_CDP_PORT", (BAKER_PORT + 1).to_string())
            .env("OURVIDEO_BAKER_WORKERS", "1")
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut line = String::new();
        BufReader::new(child.stdout.take().unwrap()).read_line(&mut line).unwrap();
        assert!(line.contains(&format!("listening on 127.0.0.1:{BAKER_PORT}")), "{line}");
        Self(child)
    }
}
impl Drop for Pool {
    fn drop(&mut self) {
        if self.0.try_wait().unwrap().is_none() {
            let _ = BakerClient::new(BAKER_PORT).shutdown();
        }
        let _ = self.0.wait();
    }
}
fn hero(id: &str, locked: bool) -> Layer {
    let mut l = Layer::new_solid(id, "Hero", [0.3, 0.5, 0.1, 0.5], 90, 320, 180);
    let t = &mut l.transform.rotation;
    t.locked_by = locked.then_some(LockOwner::Human);
    t.keyframes=serde_json::from_value(json!([{"frame":0,"value":0,"interpolation":if locked{"bezier"}else{"linear"}},{"frame":15,"value":12}])).unwrap();
    l
}
#[test]
fn stdio_edits_curves_render_and_bake() {
    let d = dir();
    let path = d.join("studio.ovproj");
    let mut s = scene();
    let c = s.active_comp_mut().unwrap();
    c.layers = vec![hero("guide", true), hero("locked", true)];
    c.duration_frames = 18;
    save_ovproj(&s, &path).unwrap();
    let mut rpc = Rpc::start(&["--project", path.to_str().unwrap()], &d);
    let list = rpc.send("tools/list", json!({}));
    let tools = list["tools"].as_array().unwrap();
    assert_eq!(tools.len(), 15);
    assert!(tools.iter().all(|t| t["inputSchema"]["type"] == "object"));
    assert_eq!(
        rpc.tool("project_info", json!({}))["projectId"],
        s.project_id
    );
    let mut card = hero("badge", false);
    card.kind = LayerKind::SmartPrecomp;
    card.in_frame = 1;
    card.out_frame = 3;
    card.smart_precomp=Some(serde_json::from_value(json!({"engine":"remotion","templateId":"vector-badge","handleBefore":1,"handleAfter":1,"qualityTier":"master"})).unwrap());
    let result = rpc.tool("scene_build", json!({"layers":[hero("target",false),card]}));
    assert_eq!(result["appliedOps"], 2);
    let audit = rpc.tool("motion_lint", json!({}));
    assert!(audit["score"].as_i64().unwrap() < 100);
    assert_eq!(audit["autoFixBatch"]["ops"].as_array().unwrap().len(), 2);
    let batch = rpc.tool("command_batch", audit["autoFixBatch"].clone());
    assert_eq!(batch["appliedOps"], 2);
    rpc.tool("batch_rollback", json!({"batchId":batch["batchId"]}));
    let inspect = |rpc: &mut Rpc, id: &str| rpc.tool("layer_inspect", json!({"layerId":id}));
    assert_eq!(
        inspect(&mut rpc, "target")["transform"]["rotation"]["keyframes"][0]["interpolation"],
        "linear"
    );
    let locked = inspect(&mut rpc, "locked");
    let op = json!({"op":"set_scalar_property","comp_id":"comp_main","layer_id":"target","property_path":"transform.opacity","value":0.8});
    assert_eq!(
        rpc.tool("scene_update", json!({"ops":[op]}))["appliedOps"],
        1
    );
    assert_eq!(
        rpc.tool("curve_sample_human", json!({"layerId":"guide"}))[0]["humanLocked"],
        true
    );
    let result=rpc.tool("curve_generalize",json!({"sourceLayerId":"guide","targetLayerIds":["locked","target"],"propertyPaths":["transform.rotation"]}));
    assert_eq!(result["skippedHumanLocks"][0], "locked.transform.rotation");
    assert_eq!(inspect(&mut rpc, "locked"), locked);
    assert_eq!(
        inspect(&mut rpc, "target")["transform"]["rotation"]["keyframes"][0]["interpolation"],
        "bezier"
    );
    let _pool = Pool::start(&d);
    assert!(
        !rpc.tool("baker_registry", json!({}))["blocks"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    let baked = rpc.tool("baker_bake_layer", json!({"layerId":"badge"}));
    assert_eq!(baked["bake"]["totalFrames"], 20);
    let updated = load_ovproj(&path).unwrap();
    let badge = updated.active_comp().unwrap().find_layer("badge").unwrap();
    let asset = &updated.assets[badge.asset_id.as_ref().unwrap()];
    assert_eq!(asset.duration_frames, 18);
    assert_eq!(
        asset.content_hash.as_ref(),
        Some(&badge.smart_precomp.as_ref().unwrap().content_hash)
    );
    let sheet = d.join("nested/previews/sheet.png");
    rpc.tool(
        "render_preview",
        json!({"frames":[0,1,2],"outputPath":sheet}),
    );
    assert!(image::open(sheet).unwrap().width() > 0);
    rpc.tool(
        "render_export",
        json!({"outputPath":d.join("seq"),"format":"png_seq","start":0,"end":3}),
    );
    assert!(d.join("seq/frame_000002.png").is_file());
    rpc.tool(
        "render_export",
        json!({"outputPath":d.join("proxy"),"quality":"proxy","end":1}),
    );
    assert_eq!(
        image::image_dimensions(d.join("proxy/frame_000000.png")).unwrap(),
        (160, 90)
    );
}
#[test]
fn live_export_defaults_to_master_and_forwards_proxy() {
    let d = dir();
    let server = ControlServer::bind(0, &d, |r| {
        assert_eq!(r.method, "render.export");
        Ok(r.params.clone())
    })
    .unwrap();
    let mut rpc = Rpc::start(&["--control-port", &server.port().to_string()], &d);
    let result = rpc.tool("render_export", json!({"outputPath":"clip.mp4"}));
    assert_eq!(result["quality"], "master");
    assert_eq!(result["format"], "mp4");
    let result = rpc.tool(
        "render_export",
        json!({"outputPath":"clip","quality":"proxy","format":"png_seq"}),
    );
    assert_eq!(result["quality"], "proxy");
}
#[test]
fn authenticated_live_mutations() {
    let d = dir();
    let engine: SharedEngine = Arc::new(
        SyncEngine::new(scene(), SyncConfig::new(&d))
            .unwrap()
            .into(),
    );
    let _server = ControlServer::start(47563, &d, engine.clone(), HotSwapMailbox::new()).unwrap();
    let mut rpc = Rpc::start(&["--control-port", "47563"], &d);
    let result = rpc.tool("scene_build", json!({"layers":[hero("live",false)]}));
    assert_eq!(rpc.tool("project_info", json!({}))["mutationEpoch"], 1);
    assert_eq!(engine.read().scene().active_comp().unwrap().layers.len(), 1);
    rpc.tool("batch_rollback", json!({"batchId":result["batchId"]}));
    assert!(
        engine
            .read()
            .scene()
            .active_comp()
            .unwrap()
            .layers
            .is_empty()
    );
}
#[test]
fn reference_analysis_and_calibration() {
    let d = dir();
    let reference = d.join("reference.mp4");
    let project = d.join("calibration.ovproj");
    video(&reference, 40, true);
    save_ovproj(&scene(), &project).unwrap();
    let mut rpc = Rpc::start(&["--project", project.to_str().unwrap()], &d);
    let a = rpc.tool("reverse_analyze_video", json!({"videoPath":reference}));
    println!("analysis {a}");
    assert_eq!(a["cutFrames"], json!([30, 60]));
    assert_eq!(a["beatFrames"], json!([0, 15, 30, 45, 60, 75]));
    assert_eq!(a["fps"], json!({"num":30,"den":1}));
    assert_eq!(a["frameCount"], 90);
    let ink = &a["textInk"][0];
    let near = |key: &str, n: f64, tol: f64| {
        assert!((ink[key].as_f64().unwrap() - n).abs() <= tol, "{ink}")
    };
    near("x", 40., 3.);
    near("y", 60., 2.);
    near("fontSizePx", 32., 5.);
    near("capHeightPx", 23., 3.);
    assert!(ink["w"].as_u64().unwrap() > 120);
    assert!(ink["strokeWeightRatio"].as_f64().unwrap() > 0.);
    let mut title = Layer::new_solid("type", "OURVIDEO", [1.; 4], 90, 320, 180);
    title.kind = LayerKind::Text;
    title.solid_color_rgba = None;
    title.text_spec = Some(TextSpec {
        text: "OURVIDEO".into(),
        font_family: "Arial".into(),
        font_size: ink["fontSizePx"].as_f64().unwrap().round() as f32,
        font_weight: 400,
        ..Default::default()
    });
    let mut layers = vec![title];
    for (i, color) in [[0., 0., 0., 1.], [0., 0., 0.992, 1.], [0.99, 0., 0., 1.]]
        .into_iter()
        .enumerate()
    {
        let mut layer = Layer::new_solid(
            format!("shot-{i}"),
            "Shot",
            color,
            a["cutFrames"][i].as_i64().unwrap_or(90),
            320,
            180,
        );
        if i > 0 {
            layer.in_frame = a["cutFrames"][i - 1].as_i64().unwrap();
        }
        layers.push(layer);
    }
    rpc.tool("scene_build", json!({"layers":layers}));
    let out = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../_work/logs/reverse-diff-sheet.png");
    let diff = |rpc: &mut Rpc, path: &Path, out: &Path| {
        rpc.tool("reverse_diff_loop",json!({"reference":reference,"rendered":path,"sampleFrames":[0,29,30,59,60,89],"outputPath":out}))
    };
    let first = diff(&mut rpc, &project, &d.join("nested/before.png"));
    let draft = d.join("draft.mp4");
    rpc.tool(
        "render_export",
        json!({"outputPath":draft,"format":"mp4","end":2}),
    );
    let measured = analyze_reference_video(&draft, &d).unwrap();
    assert!(measured.beat_frames.is_empty());
    let initial = &measured.text_ink[0];
    let x = 160 + ink["x"].as_i64().unwrap() - initial.x as i64;
    let y = 90 + ink["y"].as_i64().unwrap() - initial.y as i64;
    rpc.tool("command_batch",json!({"ops":[{"op":"set_vec2_property","comp_id":"comp_main","layer_id":"type","property_path":"transform.position","value":[x,y]}]}));
    let corrected = diff(&mut rpc, &project, &out);
    for key in ["meanMae", "meanPsnrDb", "meanSsim"] {
        let a = first[key].as_f64().unwrap();
        let b = corrected[key].as_f64().unwrap();
        println!("{key}: {a:.6} -> {b:.6}");
        assert!(if key == "meanMae" { b < a } else { b > a });
    }
    assert_eq!(first["worstFrames"].as_array().unwrap().len(), 5);
    assert_eq!(image::open(out).unwrap().width(), 1440);
}

#[test]
fn craft_guards_at_fractional_rate() {
    let mut s = scene();
    let c = s.active_comp_mut().unwrap();
    c.fps = FrameRate::FPS_29_97;
    c.layers = vec![
        hero("left", false),
        hero("center", false),
        hero("right", false),
        hero("next", false),
    ];
    c.layers[3].in_frame = 3;
    c.layers[0].transform.rotation.locked_by = Some(LockOwner::Human);
    c.layers[1].transform.position.expression = Some("wiggle (2, 6)".into());
    let report = ourvideo_mcp::linter::lint(&s, s.active_comp().unwrap(), false);
    let count = |name: &str| report.violations.iter().filter(|v| v.rule == name).count();
    assert_eq!(count("linear_motion"), 4);
    assert_eq!(count("random_jitter"), 1);
    assert_eq!(count("simultaneous_start"), 1);
    assert_eq!(count("stagger"), 1);
    assert_eq!(report.auto_fix_batch.ops.len(), 3);
    let mut sync = SyncEngine::new(s, SyncConfig::new(dir())).unwrap();
    sync.apply_batch(MutationOrigin::Agent, report.auto_fix_batch)
        .unwrap();
    let s = sync.scene();
    let fixed = ourvideo_mcp::linter::lint(s, s.active_comp().unwrap(), true);
    assert!(fixed.auto_fix_batch.ops.is_empty());
    assert!(!fixed.violations.iter().any(|v| v.rule == "random_jitter"));
    assert_eq!(
        s.active_comp().unwrap().layers[0]
            .transform
            .rotation
            .keyframes[0]
            .interpolation,
        InterpolationKind::Linear
    );
}

#[test]
fn malformed_rpc_and_atomic_failure() {
    let d = dir();
    let path = d.join("atomic.ovproj");
    let mut rpc = Rpc::start(&["--project", path.to_str().unwrap()], &d);
    writeln!(rpc.child.stdin.as_mut().unwrap(), "{{").unwrap();
    let mut reply = String::new();
    rpc.reader.read_line(&mut reply).unwrap();
    assert_eq!(
        serde_json::from_str::<V>(&reply).unwrap()["error"]["code"],
        -32700
    );
    let layer = hero("dup", false);
    let res = rpc.send(
        "tools/call",
        json!({"name":"scene_build","arguments":{"layers":[layer,layer]}}),
    );
    assert_eq!(res["isError"], true);
    assert_eq!(rpc.tool("project_info", json!({}))["mutationEpoch"], 0);
    assert!(
        load_ovproj(&path)
            .unwrap()
            .active_comp()
            .unwrap()
            .layers
            .is_empty()
    );
}
#[test]
fn fractional_silent_video_and_sequence() {
    let d = dir();
    let v = d.join("exact fps.mp4");
    assert!(
        Command::new("ffmpeg")
            .args([
                "-nostdin",
                "-loglevel",
                "error",
                "-f",
                "lavfi",
                "-i",
                "color=black:size=64x64:rate=30000/1001",
                "-frames:v",
                "8",
                "-c:v",
                "libx264"
            ])
            .arg(&v)
            .status()
            .unwrap()
            .success()
    );
    let analysis = analyze_reference_video(&v, &d).unwrap();
    assert_eq!(analysis.fps, FrameRate::FPS_29_97);
    assert_eq!(analysis.frame_count, 8);
    assert!(
        analysis.cut_frames.is_empty()
            && analysis.beat_frames.is_empty()
            && analysis.text_ink.is_empty()
    );
    let mut im = image::RgbImage::new(64, 64);
    im.save(d.join("frame_000000.png")).unwrap();
    im.put_pixel(63, 63, image::Rgb([255; 3]));
    im.save(d.join("frame_000007.png")).unwrap();
    let out = d.join("nested/reverse/sequence.png");
    let diff = diff_rendered_vs_reference(&v, &d, &[0, 7], &out).unwrap();
    assert!(out.is_file());
    let err = diff_rendered_vs_reference(&v, &d, &[0], &out.join("invalid.png")).unwrap_err();
    assert!(!err.to_string().contains("drawtext"));
    assert_eq!(diff.worst_frames[0], 7);
    assert_eq!(diff.frames[0].mae, 0.);
    assert!((diff.frames[1].mae - 255. / 4096.).abs() < 1e-9);
    assert_eq!(diff.frames[1].region_mae[0][0], 0.);
    assert!(diff.frames[1].region_mae[5][7] > 0.);
}
