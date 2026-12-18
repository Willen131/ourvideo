#![cfg(windows)]
use ourvideo_engine::{EngineConfig, RenderEngine};
use ourvideo_sync::*;
use parking_lot::RwLock;
use rand::{SeedableRng, seq::SliceRandom};
use serde_json::{Value, json};
use std::{
    fs,
    net::{TcpListener, TcpStream},
    path::{Path, PathBuf},
    process::Command,
    sync::{Arc, Barrier},
    thread,
    time::{Duration, Instant},
};

const MAIN: &str = "comp_main";
const HERO: &str = "layer_hero_title";
const N: i64 = 132;
fn log(name: &str) -> PathBuf {
    Path::new(env!("OURVIDEO_ROOT"))
        .join("_work/logs")
        .join(name)
}
fn record(file: &str, metrics: Value) {
    println!("{file} {metrics}");
    fs::write(log(file), serde_json::to_vec_pretty(&metrics).unwrap()).unwrap();
}
fn fx(kind: EffectKind, p: Value) -> EffectInstance {
    EffectInstance {
        id: format!("{kind:?}"),
        kind,
        enabled: true,
        plugin_id: None,
        locked_by: None,
        params: serde_json::from_value(p).unwrap(),
    }
}
fn build_scene() -> SceneIr {
    let baker = Command::new("node")
        .current_dir(env!("OURVIDEO_ROOT"))
        .arg("scripts/stage5_bake.mjs")
        .output()
        .unwrap();
    assert!(
        baker.status.success(),
        "{}",
        String::from_utf8_lossy(&baker.stderr)
    );
    let b: Value = serde_json::from_slice(&baker.stdout).unwrap();
    let mut s = SceneIr::new_default("OurVideo / Signal");
    let mut sub = s.active_comp().unwrap().clone();
    sub.id = "caption".into();
    sub.width = 640;
    sub.height = 180;
    sub.background_rgba = [0.; 4];
    sub.duration_frames = N;
    let mut title = sub.layers.remove(0);
    let mut group = Layer::new_solid("group", "Title rig", [0.; 4], N, 640, 180);
    group.kind = LayerKind::Null;
    group.transform.position.keyframes=serde_json::from_value(json!([
      {"frame":0,"value":[280,102],"interpolation":"bezier"},{"frame":60,"value":[320,90],"interpolation":"bezier"},
      {"frame":131,"value":[329,90],"interpolation":"bezier"}])).unwrap();
    title.parent_id = Some(group.id.clone());
    title.transform.position.default_value = [0., -8.];
    title.text_spec.as_mut().unwrap().text = "OurVideo".into();
    title.effects.push(fx(
        EffectKind::Glow,
        json!({"radius":4,"threshold":0.75,"intensity":0.35}),
    ));
    title.track_matte = Some(TrackMatte {
        mode: TrackMatteMode::Alpha,
        matte_layer_id: Some("matte".into()),
    });
    let mut matte = Layer::new_solid("matte", "Title window", [1.; 4], N, 640, 180);
    matte.transform.scale.default_value = [90., 85.];
    let mut shape = Layer::new_solid("line", "Underline", [1.; 4], N, 640, 180);
    shape.kind = LayerKind::Shape;
    shape.shape_spec = Some(
        serde_json::from_value(
            json!({"shapeKind":"rect","size":[370,5],"fillRgba":[0.51,0.92,0.85,1]}),
        )
        .unwrap(),
    );
    shape.parent_id = Some(group.id.clone());
    shape.transform.position.default_value = [0., 52.];
    shape.transform.rotation.expression = Some("frame * 0.01".into());
    shape.effects.push(fx(
        EffectKind::DirectionalBlur,
        json!({"length":4,"angle":0}),
    ));
    sub.layers = vec![title, shape, matte, group];
    s.compositions.insert(sub.id.clone(), sub);
    let mut layers = vec![];
    let layer = |id: &str, kind: LayerKind, x: f64, y: f64| {
        let mut l = Layer::new_solid(id, id, [1.; 4], N, 1920, 1080);
        l.kind = kind;
        l.transform.position.default_value = [x, y];
        l
    };
    let mut grade = layer("grade", LayerKind::Adjustment, 960., 540.);
    grade.effects.push(fx(
        EffectKind::ColorCurves,
        json!({"gamma":1.06,"contrast":1.08}),
    ));
    layers.push(grade);
    let mut caption = layer("heading", LayerKind::Precomp, 960., 440.);
    caption.precomp_id = Some("caption".into());
    caption.transform.scale.default_value = [160., 160.];
    layers.push(caption);
    for (i, id) in ["badge", "chart", "vector"].into_iter().enumerate() {
        let result = &b[i % 2];
        let vector = i == 2;
        let mut l = layer(
            id,
            if vector {
                LayerKind::Lottie
            } else {
                LayerKind::SmartPrecomp
            },
            [270., 960., 1650.][i],
            [220., 766., 220.][i],
        );
        let asset = MediaAsset {
            id: id.into(),
            name: id.into(),
            kind: if vector {
                MediaAssetKind::Lottie
            } else {
                MediaAssetKind::PrebakedAlpha
            },
            path: result[if vector { "lottiePath" } else { "rawPath" }]
                .as_str()
                .unwrap()
                .into(),
            width: 320,
            height: 180,
            duration_frames: N,
            fps: FrameRate::FPS_60,
            alpha_mode: AlphaMode::Premultiplied,
            content_hash: None,
            handle_before: if vector { 0 } else { 3 },
            handle_after: if vector { 0 } else { 3 },
        };
        l.asset_id = Some(asset.id.clone());
        if !vector {
            let mut spec = result["job"].clone();
            spec["bakedAssetId"] = json!(id);
            l.smart_precomp = Some(serde_json::from_value(spec).unwrap());
            l.handle_before = 3;
            l.handle_after = 3;
        }
        s.assets.insert(asset.id.clone(), asset);
        if i == 0 {
            l.masks.push(MaskPath {
                id: "window".into(),
                name: "Cut".into(),
                mode: MaskMode::Add,
                inverted: false,
                feather_px: 0.,
                opacity: 1.,
                closed: true,
                vertices: [[8., 4.], [312., 4.], [300., 176.], [10., 176.]]
                    .map(|pos| MaskVertex {
                        pos,
                        in_handle: [0.; 2],
                        out_handle: [0.; 2],
                    })
                    .into(),
            });
            l.effects
                .push(fx(EffectKind::GaussianBlur, json!({"radius":1})));
        } else if i == 1 {
            l.transform.scale.default_value = [185., 185.];
            l.effects.push(fx(
                EffectKind::ChromaKey,
                json!({"color":[0,1,0],"tolerance":0.12,"softness":0.1}),
            ));
        } else {
            l.effects
                .push(fx(EffectKind::Displacement, json!({"amount":2})));
        }
        layers.push(l);
    }
    // A bank of animated equalizer bars in one contiguous GPU solid batch.
    for i in 0..49 {
        let t = i as f64 - 24.;
        let mut bar = layer(&format!("bar-{i}"), LayerKind::Solid, 960. + t * 39., 1070.);
        bar.solid_color_rgba = Some([0.15, 0.64, 0.65, 0.42]);
        bar.transform.scale.default_value = [1.1, 8. + 34. * (t * 0.42).sin().abs()];
        bar.transform.rotation.expression = Some(format!("frame * {}", t * 0.002));
        layers.push(bar);
    }
    layers.push(Layer::new_solid(
        "back",
        "Ink",
        [0.032, 0.07, 0.11, 1.],
        N,
        1920,
        1080,
    ));
    let c = s.active_comp_mut().unwrap();
    c.layers = layers;
    c.duration_frames = N;
    assert_eq!(c.layers.len(), 55);
    assert!(
        c.layers
            .iter()
            .all(|l| l.is_active_at_frame(0) && l.is_active_at_frame(N - 1))
    );
    s.validate().unwrap();
    s
}

fn rss() -> usize {
    // PROCESS_MEMORY_COUNTERS has two DWORDs followed by eight SIZE_T values.
    #[repr(C)]
    #[derive(Default)]
    struct Counters {
        size: u32,
        faults: u32,
        peak: usize,
        working_set: usize,
        rest: [usize; 6],
    }
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetCurrentProcess() -> isize;
        fn K32GetProcessMemoryInfo(process: isize, counters: *mut Counters, size: u32) -> i32;
    }
    let mut c = Counters {
        size: size_of::<Counters>() as u32,
        ..Default::default()
    };
    // SAFETY: the pseudo-handle is valid in this process and c has the Win32 layout.
    assert_ne!(
        unsafe { K32GetProcessMemoryInfo(GetCurrentProcess(), &mut c, c.size) },
        0
    );
    c.working_set
}
fn scrub(e: &RenderEngine, s: &SceneIr) -> Value {
    let mut frames: Vec<i64> = (0..120).collect();
    frames.shuffle(&mut rand::rngs::StdRng::seed_from_u64(47585));
    let render = |i| e.render_frame(s, MAIN, i).unwrap();
    for i in 120..N {
        std::hint::black_box(render(i));
    }
    let mut samples = vec![rss()];
    let mut times = vec![];
    let mut gpu_times = vec![];
    let mut peak = (0, 0);
    for (i, f) in frames.into_iter().enumerate() {
        let start = Instant::now();
        let image = render(f);
        times.push(start.elapsed().as_secs_f64() * 1000.);
        let ns = e.gpu_frame_ns();
        assert!(ns > 0, "GPU timestamp unavailable");
        gpu_times.push(ns as f64 / 1_000_000.);
        std::hint::black_box(image);
        let (ram, gpu) = e.cache_usage_bytes();
        peak = (ram.max(peak.0), gpu.max(peak.1));
        if (i + 1) % 60 == 0 {
            samples.push(rss());
        }
    }
    let percentiles = |mut data: Vec<f64>| {
        data.sort_by(f64::total_cmp);
        let p = |q: usize| data[(data.len() * q).div_ceil(100) - 1];
        json!({"p50Ms":p(50),"p95Ms":p(95),"p99Ms":p(99)})
    };
    let result = json!({"frames":120,"gpuCommands":percentiles(gpu_times),
        "endToEnd":percentiles(times),"rssBytes":samples,
        "peakRamCacheBytes":peak.0,"peakGpuCacheBytes":peak.1});
    println!("scrub {result}");
    assert!(peak.0 <= 128 << 20 && peak.1 > 0 && peak.1 <= 512 << 20);
    assert!(
        samples[2] <= samples[1] + 64 * 1024 * 1024 && samples[2] <= samples[0] + 160 * 1024 * 1024
    );
    result
}
#[test]
fn heavy_55_layer_gpu_load_and_memory_stability() {
    let mut s = build_scene();
    let mut engine = RenderEngine::new_profiled(EngineConfig {
        ram_cache_bytes: 128 << 20,
        ..Default::default()
    })
    .unwrap();
    let gpu = engine.gpu_name().expect("requires hardware GPU");
    let pure = scrub(&engine, &s);
    ourvideo_interchange::save_ovproj(&s, log("stage5-showcase.ovproj")).unwrap();
    let before = engine.render_frame(&s, MAIN, 72).unwrap();
    let plugin = engine
        .load_ofx_plugin(&Path::new(env!("OURVIDEO_CACHE_DIR")).join("ofx/ov_film_grain.ofx"))
        .unwrap();
    let mut grain = fx(EffectKind::OfxPlugin, json!({"amount":0.45}));
    grain.plugin_id = Some(plugin.plugin_id);
    s.active_comp_mut()
        .unwrap()
        .find_layer_mut("chart")
        .unwrap()
        .effects
        .push(grain);
    let ofx = scrub(&engine, &s);
    assert!(
        before.rgba8 != engine.render_frame(&s, MAIN, 72).unwrap().rgba8,
        "OFX did not affect the image"
    );
    let mp4 = log("stage5-stress-export.mp4");
    engine.export_mp4(&s, MAIN, 0, 120, &mp4).unwrap();
    let sheet = engine
        .render_contact_sheet(&s, MAIN, &[0, 15, 30, 45, 60, 75, 90, 105, 119], 320)
        .unwrap();
    fs::write(log("stage5-stress-sheet.png"), sheet.png_bytes).unwrap();
    let probe = Command::new("ffprobe")
        .args([
            "-v",
            "error",
            "-select_streams",
            "v:0",
            "-show_entries",
            "stream=codec_name,width,height,nb_frames",
            "-of",
            "json",
        ])
        .arg(mp4)
        .output()
        .unwrap();
    assert!(probe.status.success());
    let stream = &serde_json::from_slice::<Value>(&probe.stdout).unwrap()["streams"][0];
    assert_eq!(
        stream,
        &json!({"codec_name":"h264","width":1920,"height":1080,"nb_frames":"120"})
    );
    record(
        "stage5-render.json",
        json!({"adapter":gpu,"layers":55,"gpu":pure,"ofx":ofx,"stream":stream,"baker":{"engines":["remotion","hyperframes"],"handles":[3,3],"lingeringEdge":0}}),
    );
    if !cfg!(debug_assertions) {
        assert!(
            pure["gpuCommands"]["p99Ms"].as_f64().unwrap() < 16.6,
            "55-layer GPU commands exceeded budget: {pure}"
        );
    }
}

fn scalar(id: &str, value: f64, frame: Option<i64>) -> CommandOp {
    CommandOp::SetScalarProperty {
        comp_id: MAIN.into(),
        layer_id: id.into(),
        property_path: "transform.opacity".into(),
        value,
        frame,
        interpolation: Some(InterpolationKind::Bezier),
        in_tangent: None,
        out_tangent: Some(BezierHandle {
            dx: 0.25,
            dy: 0.125,
        }),
    }
}
fn slider(value: i64) -> CommandOp {
    CommandOp::SetEssentialControlValue {
        control_id: "angle".into(),
        value: json!(value),
    }
}
fn hero(e: &SyncEngine) -> &Layer {
    e.scene().active_comp().unwrap().find_layer(HERO).unwrap()
}
fn chaos() {
    let dir = Path::new(env!("OURVIDEO_CACHE_DIR")).join(format!("chaos-{}", uuid::Uuid::new_v4()));
    fs::create_dir(&dir).unwrap();
    let cfg = SyncConfig::new(&dir);
    let mut scene = SceneIr::new_default("Concurrent session");
    scene.essential_controls.push(serde_json::from_value(json!({"id":"angle","label":"Angle","controlType":"slider","domain":"compositor","targetLayerId":HERO,"targetPath":"transform.rotation","value":0})).unwrap());
    let mut smart = Layer::new_solid("smart", "Smart", [0.; 4], 300, 1920, 1080);
    smart.kind = LayerKind::SmartPrecomp;
    smart.smart_precomp = Some(
        serde_json::from_value(
            json!({"engine":"remotion","templateId":"vector-badge","contentHash":"bake-v1"}),
        )
        .unwrap(),
    );
    scene.active_comp_mut().unwrap().layers.push(smart);
    let mut e = SyncEngine::new(scene, cfg.clone()).unwrap();
    for op in [scalar(HERO, 80., Some(0)), slider(1)] {
        e.apply_command(MutationOrigin::Gui, op).unwrap();
    }
    let engine = Arc::new(RwLock::new(e));
    let mailbox = HotSwapMailbox::new();
    let mut server = ControlServer::start(47590, &dir, engine.clone(), mailbox.clone()).unwrap();
    let start = Barrier::new(5);
    let drain = |e: &mut SyncEngine| {
        mailbox
            .apply_at_frame_boundary(e)
            .into_iter()
            .map(|r| {
                assert!(r.unwrap().applied);
                1usize
            })
            .sum::<usize>()
    };
    let (expected, mut swaps) = thread::scope(|scope| {
        for client in 0..4 {
            let (dir, start) = (&dir, &start);
            scope.spawn(move||{
                let mut tcp=ControlClient::connect(47590,dir).unwrap();
                start.wait();
                for n in 0..32{
                    let id=format!("client-{client}-{n}");
                    let r=tcp.call("command.batch",json!({"origin":"agent","batchId":id,"label":"Mixed edit","atomic":true,
                        "ops":[scalar(HERO,0.,Some(0)),slider(-900),scalar("layer_bg",(client*10+n) as f64,None)]})).unwrap();
                    assert_eq!(r["appliedOps"],1);
                    assert_eq!(r["skippedHumanLocks"].as_array().unwrap().len(),2);
                    let r=tcp.call("layer.hot_swap_media",json!({"compId":MAIN,"layerId":"smart","asset":{"id":"baked","path":format!("{id}.rgba"),"kind":"prebaked_alpha","name":"Updated"},"contentHash":"bake-v1","handleBefore":3,"handleAfter":3})).unwrap();
                    assert_eq!(r["queued"],true);
                }
            });
        }
        let gui = scope.spawn(|| {
            let mut swaps = 0;
            let mut expected = hero(&engine.read()).clone();
            start.wait();
            for n in 1..=150 {
                let mut e = engine.write();
                assert_eq!(hero(&e), &expected);
                let op = if n % 2 == 0 {
                    slider(n)
                } else {
                    scalar(HERO, 40. + (n % 50) as f64, Some(n))
                };
                assert!(e.apply_command(MutationOrigin::Gui, op).unwrap().applied);
                expected = hero(&e).clone();
                assert_eq!(expected.transform.opacity.locked_by, Some(LockOwner::Human));
                assert_eq!(
                    expected.transform.rotation.locked_by,
                    Some(LockOwner::Human)
                );
                if n % 10 == 0 {
                    e.undo().unwrap();
                    e.redo().unwrap();
                    assert_eq!(hero(&e), &expected);
                }
                swaps += drain(&mut e);
                e.scene().validate().unwrap();
                drop(e);
                thread::sleep(Duration::from_millis(1));
            }
            (expected, swaps)
        });
        gui.join().unwrap()
    });
    server.shutdown();
    drop(server);
    assert!(TcpStream::connect(("127.0.0.1", 47590)).is_err());
    drop(TcpListener::bind(("127.0.0.1", 47590)).unwrap());
    let mut engine = Arc::try_unwrap(engine)
        .ok()
        .expect("server retained engine")
        .into_inner();
    swaps += drain(&mut engine);
    assert_eq!(swaps, 128);
    assert_eq!(hero(&engine), &expected);
    assert_eq!(engine.scene().essential_controls[0].value, 150);
    engine.scene().validate().unwrap();
    let saved = engine.scene().clone();
    let checkpoint = engine.save_checkpoint().unwrap();
    fs::write(checkpoint.with_extension("tmp"), br#"{"schemaVersion":"#).unwrap();
    drop(engine);
    let recovered = recover_latest_checkpoint(&cfg.checkpoint_dir)
        .unwrap()
        .unwrap();
    recovered.validate().unwrap();
    assert_eq!(recovered, saved);
    fs::remove_dir_all(dir).unwrap();
    record(
        "stage5-chaos.json",
        json!({"clients":4,"guiEdits":150,"undoRedoPairs":15,"batches":128,"blockedWrites":256,"overwrites":0,"swaps":swaps,"losslessRecovery":true,"portRebound":true}),
    );
}
#[test]
fn human_ai_concurrent_chaos_and_crash_recovery() {
    let worker = thread::spawn(chaos);
    let start = Instant::now();
    while !worker.is_finished() {
        assert!(
            start.elapsed() < Duration::from_secs(90),
            "chaos deadlock timeout"
        );
        thread::sleep(Duration::from_millis(25));
    }
    worker.join().unwrap();
}
