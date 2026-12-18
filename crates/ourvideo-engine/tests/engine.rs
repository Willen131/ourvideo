use ourvideo_engine::*;
use serde_json::{Value, json};
use std::{collections::BTreeMap, fs, path::PathBuf, time::Instant};

fn cache() -> PathBuf {
    PathBuf::from(env!("OURVIDEO_CACHE_DIR"))
}
fn scene(w: u32, h: u32) -> SceneIr {
    let mut s = SceneIr::new_default("OurVideo");
    let c = s.active_comp_mut().unwrap();
    c.width = w;
    c.height = h;
    c.background_rgba = [0.; 4];
    c.layers = vec![Layer::new_solid("fg", "fg", [1., 0., 0., 0.5], 300, w, h)];
    s
}
fn cpu() -> RenderEngine {
    RenderEngine::new(EngineConfig {
        use_gpu: false,
        ..Default::default()
    })
    .unwrap()
}
fn frame(e: &RenderEngine, s: &SceneIr, i: i64) -> FrameBuffer {
    e.render_frame(s, "comp_main", i).unwrap()
}
fn effect(kind: EffectKind, p: Value) -> EffectInstance {
    EffectInstance {
        id: "fx".into(),
        kind,
        enabled: true,
        plugin_id: None,
        locked_by: None,
        params: serde_json::from_value(p).unwrap(),
    }
}
fn check(f: &FrameBuffer) {
    assert_eq!(f.alpha_mode, AlphaMode::Premultiplied);
    assert!(
        f.rgba8
            .chunks_exact(4)
            .all(|p| p[..3].iter().all(|v| *v <= p[3]))
    );
}
#[test]
fn native_filters() {
    let root = cache().join("ofx");
    let mut b = OfxHostBridge::new(&root.join("ourvideo_ofx_bridge.dll")).unwrap();
    assert!(
        b.load_plugin(&root.join("ourvideo_ofx_bridge.dll"))
            .is_err()
    );
    let mut src = FrameBuffer::from_solid(64, 16, [0.4, 0.5, 0.6, 0.5]);
    for (i, p) in src.rgba8.chunks_exact_mut(4).enumerate() {
        p[0] = (i % 64 * 2) as u8;
        if i % 13 == 0 {
            p.fill(0)
        }
    }
    for name in ["ov_film_grain.ofx", "ov_chromatic_aberration.ofx"] {
        let i = b.load_plugin(&root.join(name)).unwrap();
        assert_eq!(i.params[0].name, "amount");
        let p = BTreeMap::new();
        let a = b.render_frame(&i.plugin_id, 42., &p, &src).unwrap();
        let c = b.render_frame(&i.plugin_id, 42., &p, &src).unwrap();
        check(&a);
        assert_eq!(a.rgba8, c.rgba8);
        assert_ne!(a.rgba8, src.rgba8);
        assert!(
            a.rgba8
                .iter()
                .skip(3)
                .step_by(4)
                .eq(src.rgba8.iter().skip(3).step_by(4))
        );
        if name.contains("grain") {
            assert_ne!(
                a.rgba8,
                b.render_frame(&i.plugin_id, 43., &p, &src).unwrap().rgba8
            )
        }
        let zero = BTreeMap::from([("amount".into(), json!(0))]);
        assert_eq!(
            b.render_frame(&i.plugin_id, 0., &zero, &src).unwrap().rgba8,
            src.rgba8
        );
        let mut broken = src.clone();
        broken.rgba8.pop();
        assert!(b.render_frame(&i.plugin_id, 0., &p, &broken).is_err());
        eprintln!(
            "{} changed {} bytes",
            i.plugin_id,
            a.rgba8
                .iter()
                .zip(&src.rgba8)
                .filter(|(x, y)| x != y)
                .count()
        );
    }
}
#[test]
fn gpu_blends_effects_and_edges() {
    let e = RenderEngine::new(Default::default()).unwrap();
    assert!(e.gpu_name().is_some());
    let reference = cpu();
    let mut s = scene(33, 21);
    let c = s.active_comp_mut().unwrap();
    c.layers[0].solid_color_rgba = Some([0.8, 0.1, 0.6, 0.72]);
    c.layers.push(Layer::new_solid(
        "bg",
        "bg",
        [0.15, 0.9, 0.55, 0.81],
        300,
        33,
        21,
    ));
    let compare = |s: &SceneIr| {
        let f = frame(&e, s, 0);
        let r = frame(&reference, s, 0);
        check(&f);
        let max = f
            .rgba8
            .iter()
            .zip(&r.rgba8)
            .map(|(a, b)| a.abs_diff(*b))
            .max()
            .unwrap();
        assert!(
            max <= 2,
            "CPU/GPU diff {max} in {:?}",
            s.active_comp().unwrap().layers[0].effects
        );
        f
    };
    for mode in BlendMode::ALL {
        s.active_comp_mut().unwrap().layers[0].blend_mode = mode;
        compare(&s);
    }
    let mut s = scene(33, 21);
    let l = &mut s.active_comp_mut().unwrap().layers[0];
    l.kind = LayerKind::Shape;
    l.shape_spec = Some(
        serde_json::from_value(
            json!({"shapeKind":"ellipse","size":[13,13],"fillRgba":[1.0,0.0,0.0,0.8]}),
        )
        .unwrap(),
    );
    let original = compare(&s);
    for fx in [
        effect(EffectKind::GaussianBlur, json!({"radius":4})),
        effect(EffectKind::DirectionalBlur, json!({"angle":32})),
        effect(EffectKind::Glow, json!({"threshold":0.1})),
        effect(EffectKind::ColorCurves, json!({"red":[[0,0],[1,0.4]]})),
        effect(EffectKind::Displacement, json!({"amount":4})),
        effect(EffectKind::ChromaKey, json!({"color":[1,0,0]})),
        effect(
            EffectKind::LutCube,
            json!({"cube":"LUT_3D_SIZE 2\n0 0 0\n0 1 0\n1 0 0\n1 1 0\n0 0 1\n0 1 1\n1 0 1\n1 1 1"}),
        ),
    ] {
        let k = fx.kind;
        s.active_comp_mut().unwrap().layers[0].effects = vec![fx];
        let f = compare(&s);
        assert_ne!(f.rgba8, original.rgba8, "{k:?}");
        if matches!(k, EffectKind::GaussianBlur | EffectKind::DirectionalBlur) {
            for p in f.rgba8.chunks_exact(4) {
                assert_eq!(p[0], p[3]);
                assert_eq!(&p[1..3], &[0, 0]);
            }
        }
    }
}
#[test]
fn benchmark_gpu() {
    let e = RenderEngine::new(EngineConfig {
        ram_cache_bytes: 64 << 20,
        ..Default::default()
    })
    .unwrap();
    assert!(e.gpu_name().is_some());
    let s = SceneIr::new_default("OurVideo");
    let first = frame(&e, &s, 0);
    assert!(first.rgba8.chunks_exact(4).any(|p| p[0] > 180));
    for i in 1..6 {
        frame(&e, &s, i);
    }
    let start = Instant::now();
    for i in 6..36 {
        std::hint::black_box(frame(&e, &s, i));
    }
    let ms = start.elapsed().as_secs_f64() * 1000. / 30.;
    eprintln!("1080p GPU title over solid, 30 unique frames {ms:.3} ms/frame");
    let mut small = scene(640, 360);
    small.active_comp_mut().unwrap().layers[0]
        .transform
        .rotation
        .expression = Some("frame*2".into());
    frame(&e, &small, 0);
    let start = Instant::now();
    for i in 1..31 {
        std::hint::black_box(frame(&e, &small, i));
    }
    let ms = start.elapsed().as_secs_f64() * 1000. / 30.;
    eprintln!("640x360 animated GPU 30 unique frames {ms:.3} ms/frame");
    assert!(ms < 16.6);
}

#[test]
fn transforms_and_expressions() {
    let mut s = scene(32, 32);
    let c = s.active_comp_mut().unwrap();
    let mut parent = Layer::new_solid("parent", "parent", [0.; 4], 30, 32, 32);
    parent.kind = LayerKind::Null;
    parent.transform.rotation.default_value = 90.;
    parent.transform.position.default_value = [3., 4.];
    let l = &mut c.layers[0];
    l.parent_id = Some("parent".into());
    l.transform.position.expression = Some("[frame*2, time*60]".into());
    l.transform.opacity.keyframes =
        serde_json::from_value(json!([{"frame":0,"value":0},{"frame":10,"value":100}])).unwrap();
    c.layers.push(parent);
    let t = RenderEngine::eval_layer_transform(&s, &s.active_comp().unwrap().layers[0], 5);
    assert!(
        (t.position[0] + 2.).abs() < 1e-6 && (t.position[1] - 14.).abs() < 1e-6 && t.opacity > 70.
    );
    s.active_comp_mut().unwrap().layers[1].parent_id = Some("fg".into());
    assert_eq!(
        RenderEngine::eval_layer_transform(&s, &s.active_comp().unwrap().layers[0], 5).matrix,
        t.matrix
    );
    let eval = |x: &str| eval_expression(x, 0.5, 30, 20.);
    assert_eq!(
        eval("clamp(linear(time,0,10),1,9)+sin(0)+cos(0)").unwrap(),
        6.
    );
    assert_eq!(eval("smoothstep(0,1,time)+ease(time,0,1,0,1)").unwrap(), 1.);
    assert_eq!(eval("wiggle(2,1)").unwrap(), eval("wiggle(2,1)").unwrap());
    for bad in [
        "1/0",
        "exec(1)",
        "clamp(1,3,2)",
        "cos()",
        "1; frame",
        &"-".repeat(1000),
    ] {
        assert!(eval(bad).is_err())
    }
}
fn left_half_mask() -> MaskPath {
    MaskPath {
        id: "path".into(),
        name: "path".into(),
        mode: MaskMode::Add,
        inverted: false,
        feather_px: 0.,
        opacity: 1.,
        closed: true,
        vertices: [[0., 0.], [8., 0.], [8., 16.], [0., 16.]]
            .map(|pos| MaskVertex {
                pos,
                in_handle: [0.; 2],
                out_handle: [0.; 2],
            })
            .into(),
    }
}
#[test]
fn adjustment_blend_is_limited_by_mask_matte_and_opacity() {
    let mut s = scene(16, 16);
    let c = s.active_comp_mut().unwrap();
    c.background_rgba = [0.8, 0., 0., 1.];
    let adj = &mut c.layers[0];
    adj.kind = LayerKind::Adjustment;
    adj.effects.push(effect(
        EffectKind::ColorCurves,
        json!({"red":[[0,0],[1,0.5]]}),
    ));
    adj.blend_mode = BlendMode::Multiply;
    adj.transform.opacity.default_value = 50.;
    adj.masks.push(left_half_mask());
    adj.track_matte = Some(TrackMatte {
        mode: TrackMatteMode::Alpha,
        matte_layer_id: Some("matte".into()),
    });
    c.layers.push(Layer::new_solid(
        "matte",
        "matte",
        [1., 1., 1., 0.5],
        30,
        16,
        16,
    ));
    let gpu = RenderEngine::new(Default::default()).unwrap();
    assert!(gpu.gpu_name().is_some());
    for engine in [cpu(), gpu] {
        let f = frame(&engine, &s, 0);
        // 204 * 102 / 255 rounds to 82. Matte and opacity yield 25% coverage.
        assert_eq!(&f.rgba8[..4], &[173, 0, 0, 255]);
        assert_eq!(&f.rgba8[60..64], &[204, 0, 0, 255]);
    }
}
#[test]
fn masks_mattes_and_precomp() {
    let e = cpu();
    let mut s = scene(16, 16);
    let c = s.active_comp_mut().unwrap();
    c.layers[0].masks.push(left_half_mask());
    let f = frame(&e, &s, 0);
    assert_eq!(f.rgba8[3], 128);
    assert_eq!(f.rgba8[63], 0);
    let c = s.active_comp_mut().unwrap();
    let mut m = c.layers[0].masks[0].clone();
    m.mode = MaskMode::Subtract;
    c.layers[0].masks.push(m);
    assert_eq!(frame(&e, &s, 0).rgba8[3], 0);
    let c = s.active_comp_mut().unwrap();
    let m = &mut c.layers[0].masks[1];
    m.mode = MaskMode::Intersect;
    m.inverted = true;
    m.feather_px = 4.;
    let f = frame(&e, &s, 0);
    assert!((1..128).contains(&f.rgba8[31]));
    let c = s.active_comp_mut().unwrap();
    c.layers[0].masks.clear();
    c.layers
        .push(Layer::new_solid("m", "m", [1., 0., 0., 0.25], 30, 16, 16));
    use TrackMatteMode::{Alpha, AlphaInverted, Luma, LumaInverted};
    for (mode, alpha) in [
        (Alpha, 32),
        (AlphaInverted, 96),
        (Luma, 7),
        (LumaInverted, 121),
    ] {
        s.active_comp_mut().unwrap().layers[0].track_matte = Some(TrackMatte {
            mode,
            matte_layer_id: Some("m".into()),
        });
        assert_eq!(frame(&e, &s, 0).rgba8[3], alpha);
    }
    let child = s.active_comp().unwrap().clone();
    s.compositions.insert("sub".into(), child);
    let c = s.active_comp_mut().unwrap();
    c.layers.truncate(1);
    let l = &mut c.layers[0];
    l.track_matte = None;
    l.kind = LayerKind::Precomp;
    l.precomp_id = Some("sub".into());
    assert_eq!(frame(&e, &s, 0).rgba8[3], 121);
    s.active_comp_mut().unwrap().layers[0].precomp_id = Some("comp_main".into());
    assert!(e.render_frame(&s, "comp_main", 0).is_err());
}
fn asset(path: &std::path::Path, kind: MediaAssetKind) -> MediaAsset {
    MediaAsset {
        id: "media".into(),
        name: "media".into(),
        kind,
        path: path.to_string_lossy().into_owned(),
        width: 16,
        height: 16,
        duration_frames: 2,
        fps: FrameRate::FPS_60,
        alpha_mode: AlphaMode::Premultiplied,
        content_hash: None,
        handle_before: 0,
        handle_after: 0,
    }
}
#[test]
fn lut_and_media_reject_unc_before_reading() {
    let e = cpu();
    let mut s = scene(16, 16);
    let path = r"\\?\UNC\host\share\file.cube";
    s.active_comp_mut().unwrap().layers[0]
        .effects
        .push(effect(EffectKind::LutCube, json!({"path": path})));
    assert!(matches!(
        e.render_frame(&s, "comp_main", 0),
        Err(OurVideoError::PathViolation(_))
    ));
    s.assets.insert(
        "media".into(),
        asset(
            std::path::Path::new("//host/share/video.mp4"),
            MediaAssetKind::Video,
        ),
    );
    let l = &mut s.active_comp_mut().unwrap().layers[0];
    l.kind = LayerKind::Media;
    l.asset_id = Some("media".into());
    l.effects.clear();
    assert!(matches!(
        e.render_frame(&s, "comp_main", 0),
        Err(OurVideoError::PathViolation(_))
    ));
}
#[test]
fn ffmpeg_rejects_unc_audio_and_export_destinations() {
    let e = cpu();
    let mut s = scene(16, 16);
    let remote = std::path::Path::new(r"\\host\share\clip.wav");
    assert!(matches!(
        e.export_mp4(&s, "comp_main", 0, 1, remote),
        Err(OurVideoError::PathViolation(_))
    ));
    s.assets
        .insert("media".into(), asset(remote, MediaAssetKind::Audio));
    s.active_comp_mut().unwrap().audio_tracks.push(AudioClip {
        id: "audio".into(),
        asset_id: "media".into(),
        start_frame: 0,
        in_frame: 0,
        out_frame: 1,
        gain_db: 0.,
        muted: false,
    });
    assert!(matches!(
        e.export_mp4(&s, "comp_main", 0, 1, &cache().join("invalid-audio.mp4")),
        Err(OurVideoError::PathViolation(_))
    ));
}
#[test]
fn baked_and_lottie() {
    let e = cpu();
    let mut s = scene(16, 16);
    let path = cache().join("lane-a-baked");
    fs::create_dir_all(&path).unwrap();
    let f = FrameBuffer::from_solid(16, 16, [1., 1., 0., 0.5]);
    image::save_buffer(
        path.join("000001.png"),
        &f.rgba8,
        16,
        16,
        image::ColorType::Rgba8,
    )
    .unwrap();
    let mut a = asset(&path, MediaAssetKind::PrebakedAlpha);
    a.handle_before = 1;
    s.assets.insert(a.id.clone(), a);
    let l = &mut s.active_comp_mut().unwrap().layers[0];
    l.kind = LayerKind::SmartPrecomp;
    l.asset_id = Some("media".into());
    assert_eq!(frame(&e, &s, 0).rgba8, f.rgba8);
    let file = path.join("badge.json");
    fs::write(&file,json!({"w":16,"h":16,"layers":[{"ty":4,"shapes":[{"ty":"rc","p":{"k":[8,8]},"s":{"k":[8,8]}},{"ty":"fl","c":{"k":[0,1,0,1]}}]}]}).to_string()).unwrap();
    s.assets
        .insert("media".into(), asset(&file, MediaAssetKind::Lottie));
    s.active_comp_mut().unwrap().layers[0].kind = LayerKind::Lottie;
    let k = (8 * 16 + 8) * 4;
    assert_eq!(&frame(&e, &s, 0).rgba8[k..k + 4], &[0, 255, 0, 255]);
}
#[test]
fn audio_sheet_and_exports() {
    let mut s = scene(128, 72);
    let e = cpu();
    let folder = cache().join("lane-a-export test");
    fs::create_dir_all(&folder).unwrap();
    let path = folder.join("sample.wav");
    let mut wav = b"RIFF".to_vec();
    wav.extend(192036u32.to_le_bytes());
    wav.extend(b"WAVEfmt ");
    for x in [16u32, 131073, 48000, 192000, 1048580] {
        wav.extend(x.to_le_bytes())
    }
    wav.extend(b"data");
    wav.extend(192000u32.to_le_bytes());
    for _ in 0..48000 {
        wav.extend(8192i16.to_le_bytes());
        wav.extend((-8192i16).to_le_bytes())
    }
    fs::write(&path, wav).unwrap();
    s.assets
        .insert("media".into(), asset(&path, MediaAssetKind::Audio));
    let c = s.active_comp_mut().unwrap();
    c.fps = FrameRate::FPS_29_97;
    for i in 0..3 {
        c.audio_tracks.push(AudioClip {
            id: i.to_string(),
            asset_id: "media".into(),
            start_frame: 0,
            in_frame: 0,
            out_frame: 30,
            gain_db: -6.0206,
            muted: i == 2,
        });
    }
    let mix = e.mix_audio_frame(&s, "comp_main", 0, 48000);
    assert!((mix[0] - 0.25).abs() < 1e-5 && (mix[1] + 0.25).abs() < 1e-5);
    assert_eq!(
        (0..5)
            .map(|i| e.mix_audio_frame(&s, "comp_main", i, 48000).len())
            .sum::<usize>(),
        16016
    );
    let sheet = |f: &[i64]| e.render_contact_sheet(&s, "comp_main", f, 96);
    assert!(sheet(&[]).is_err() && sheet(&[0; 65]).is_err());
    let a = sheet(&[0, 1, 2, 3, 4]).unwrap();
    assert_eq!((a.cols, a.rows), (3, 2));
    assert_eq!(a.png_bytes, sheet(&[0, 1, 2, 3, 4]).unwrap().png_bytes);
    fs::write(folder.join("sheet.png"), &a.png_bytes).unwrap();
    assert_eq!(image::load_from_memory(&a.png_bytes).unwrap().width(), 288);
    e.export_png_sequence(&s, "comp_main", 0, 3, &folder)
        .unwrap();
    let png = image::open(folder.join("frame_000002.png"))
        .unwrap()
        .into_rgba8();
    assert_eq!(png.get_pixel(30, 30).0, [255, 0, 0, 128]);
    let mp4 = folder.join("movie.mp4");
    e.export_mp4(&s, "comp_main", 0, 3, &mp4).unwrap();
    assert_eq!(&fs::read(mp4).unwrap()[4..8], b"ftyp");
}

#[test]
fn ofx_scene_and_low_memory_fallback() {
    let mut e = RenderEngine::new(EngineConfig {
        gpu_cache_bytes: 16,
        ..Default::default()
    })
    .unwrap();
    let i = e
        .load_ofx_plugin(&cache().join("ofx/ov_film_grain.ofx"))
        .unwrap();
    let mut s = scene(16, 16);
    let base = frame(&e, &s, 0);
    let mut fx = effect(EffectKind::OfxPlugin, json!({"amount":0.4}));
    fx.plugin_id = Some(i.plugin_id);
    s.active_comp_mut().unwrap().layers[0].effects.push(fx);
    let result = frame(&e, &s, 0);
    check(&result);
    assert_ne!(result.rgba8, base.rgba8);
}

#[test]
fn full_sheet_and_matte_cycle() {
    let engine = cpu();
    let mut s = scene(16, 16);
    let sheet = engine
        .render_contact_sheet(&s, "comp_main", &[0; 64], 32)
        .unwrap();
    assert_eq!((sheet.cols, sheet.rows), (8, 8));
    let c = s.active_comp_mut().unwrap();
    c.layers
        .push(Layer::new_solid("m", "m", [1.; 4], 4, 16, 16));
    for (l, id) in c.layers.iter_mut().zip(["m", "fg"]) {
        l.track_matte = Some(TrackMatte {
            mode: TrackMatteMode::Alpha,
            matte_layer_id: Some(id.into()),
        });
    }
    assert!(engine.render_frame(&s, "comp_main", 0).is_err());
}
