use super::*;
use egui::Modifiers;
use ourvideo_sync::{ControlClient, HotSwapMailbox, SyncConfig, SyncEngine};
use parking_lot::RwLock;
use std::{
    fs,
    io::{BufRead, BufReader, Write},
    net::TcpStream,
};
fn dir() -> PathBuf {
    cache().join("lane-b2-tests").join(uid())
}
fn setup() -> (SyncEngine, Editor) {
    let mut s = starter();
    let c = s.active_comp_mut().unwrap();
    // Start editing tests without the Orbit demo effect.
    c.layers[0].effects.clear();
    c.width = 112;
    c.height = 64;
    let ed = Editor {
        selected: c.layers[0].id.clone(),
        frame: 65,
        ..Default::default()
    };
    (SyncEngine::new(s, SyncConfig::new(dir())).unwrap(), ed)
}
fn press(sync: &mut SyncEngine, ed: &mut Editor, k: Key, m: Modifiers) {
    ed.shortcut(sync, "comp_main", k, m, Path::new("")).unwrap();
}
fn first(sync: &SyncEngine) -> &Layer {
    &sync.scene().active_comp().unwrap().layers[0]
}
#[test]
fn u_reveals_animation() {
    let (mut e, mut ed) = setup();
    for state in [true, false] {
        press(&mut e, &mut ed, Key::U, Modifiers::NONE);
        assert_eq!(ed.reveal, state);
    }
}
#[test]
fn f9_multi_key_ease() {
    let (mut e, mut ed) = setup();
    ed.pick(Prop::Scale, 0, false);
    ed.pick(Prop::Scale, 65, true);
    press(&mut e, &mut ed, Key::F9, Modifiers::NONE);
    let l = first(&e);
    assert!(l.is_property_human_locked("transform.scale"));
    for k in &l.transform.scale.keyframes[..2] {
        assert_eq!(
            [
                k.out_tangent.dx,
                k.out_tangent.dy,
                1. + k.in_tangent.dx,
                1. + k.in_tangent.dy
            ],
            [0.22, 0., 0.25, 1.]
        );
    }
    assert_eq!(e.mutation_epoch(), 1);
}
#[test]
fn j_k_jump() {
    let (mut e, mut ed) = setup();
    for (key, f) in [(Key::K, 180), (Key::J, 65), (Key::J, 0), (Key::J, 0)] {
        press(&mut e, &mut ed, key, Modifiers::NONE);
        assert_eq!(ed.frame, f);
    }
}
#[test]
fn brackets_align() {
    let (mut e, mut ed) = setup();
    press(&mut e, &mut ed, Key::OpenBracket, Modifiers::NONE);
    assert_eq!((first(&e).in_frame, first(&e).start_frame), (65, 65));
    press(&mut e, &mut ed, Key::CloseBracket, Modifiers::NONE);
    assert_eq!((first(&e).out_frame, first(&e).start_frame), (65, -235));
}
#[test]
fn alt_brackets_trim() {
    let (mut e, mut ed) = setup();
    press(&mut e, &mut ed, Key::OpenBracket, Modifiers::ALT);
    ed.frame = 140;
    press(&mut e, &mut ed, Key::CloseBracket, Modifiers::ALT);
    let l = first(&e);
    assert_eq!((l.in_frame, l.out_frame, l.start_frame), (65, 140, 0));
    assert!(l.is_property_human_locked("in_frame") && l.is_property_human_locked("out_frame"));
}
#[test]
fn space_numpad_preview() {
    let (mut e, mut ed) = setup();
    press(&mut e, &mut ed, Key::Space, Modifiers::NONE);
    assert!(ed.playing);
    press(&mut e, &mut ed, Key::Num0, Modifiers::NONE);
    assert!(!ed.playing);
}
#[test]
fn undo_agent_batch_and_both_redos() {
    let (mut e, mut ed) = setup();
    let c = e.scene().active_comp().unwrap();
    let ops = [Prop::Opacity, Prop::Rotation].map(|p| p.set(c, first(&e), 0, [22., 0.], false));
    e.apply_batch(
        MutationOrigin::Agent,
        CommandBatch {
            batch_id: uid(),
            label: "Agent edit".into(),
            atomic: true,
            ops: ops.into(),
        },
    )
    .unwrap();
    for key in [Key::Y, Key::Z] {
        press(&mut e, &mut ed, Key::Z, Modifiers::CTRL);
        assert_eq!(first(&e).transform.opacity.default_value, 100.);
        assert_eq!(first(&e).transform.rotation.default_value, 0.);
        press(
            &mut e,
            &mut ed,
            key,
            Modifiers {
                shift: key == Key::Z,
                ..Modifiers::CTRL
            },
        );
        assert_eq!(first(&e).transform.opacity.default_value, 22.);
        assert_eq!(first(&e).transform.rotation.default_value, 22.);
    }
}
#[test]
fn ctrl_s_reload() {
    let (mut e, mut ed) = setup();
    let path = dir().join("test.ovproj");
    for _ in 0..2 {
        ed.shortcut(&mut e, "comp_main", Key::S, Modifiers::CTRL, &path)
            .unwrap();
    }
    assert_eq!(&io::load_ovproj(path).unwrap(), e.scene());
}
#[test]
fn gizmo_anchor_compensates_and_locks() {
    let (mut e, _) = setup();
    let s = e.snapshot();
    let c = s.active_comp().unwrap();
    let l = first(&e);
    let ops = canvas::move_layer(&s, c, l, 65, Prop::Anchor, vec2(15., -8.));
    let old = RenderEngine::eval_layer_transform(&s, l, 65).matrix;
    commit(&mut e, ops).unwrap();
    assert_eq!(
        RenderEngine::eval_layer_transform(e.scene(), first(&e), 65).matrix,
        old
    );
    for p in [Prop::Scale, Prop::Rotation] {
        let op = p.set(c, first(&e), 65, [120., 121.], false);
        commit(&mut e, vec![op]).unwrap();
    }
    for p in [Prop::Position, Prop::Anchor, Prop::Scale, Prop::Rotation] {
        assert!(first(&e).is_property_human_locked(p.path()));
    }
    assert_eq!(first(&e).transform.anchor.default_value, [15., -8.]);
}
#[test]
fn mask_tangents_and_lock() {
    let (mut e, _) = setup();
    let mut m = canvas::new_mask(0);
    m.closed = true;
    m.inverted = true;
    m.mode = MaskMode::Subtract;
    m.feather_px = 6.;
    m.vertices = [[0., 0.], [20., 15.], [30., 0.]]
        .map(|pos| MaskVertex {
            pos,
            in_handle: [-2., 1.],
            out_handle: [2., -1.],
        })
        .into();
    let op = canvas::mask_op(e.scene().active_comp().unwrap(), first(&e), m.clone());
    commit(&mut e, vec![op]).unwrap();
    assert_eq!(first(&e).masks[0], m);
    assert!(first(&e).is_property_human_locked(&format!("masks.{}", m.id)));
}
#[test]
fn missing_composition_recovers_selection() {
    let mut s = starter();
    let mut cid = "removed".to_string();
    assert_eq!(
        current_comp(&s, &mut cid).unwrap(),
        s.active_comp().unwrap()
    );
    assert_eq!(cid, s.active_comp_id);
    s.compositions.clear();
    assert!(current_comp(&s, &mut cid).is_err());
}
#[test]
fn switches_clear_only_the_layer_lock_and_preserve_bakes() {
    let (mut e, _) = setup();
    assert!(ae_timeline::human_badge(first(&e)));
    smart(&mut e);
    let before = first(&e).clone();
    let toggle = |e: &mut SyncEngine, path| {
        e.edit_gui_layer("comp_main", &before.id, |l| toggle_switch(l, path))
            .unwrap()
    };
    toggle(&mut e, "locked");
    assert!(first(&e).locked && ae_timeline::human_badge(first(&e)));
    toggle(&mut e, "locked");
    assert_eq!(first(&e), &before);
    assert!(!ae_timeline::human_badge(first(&e)));
    e.undo().unwrap();
    assert!(first(&e).locked);
    e.redo().unwrap();
    let due = || Instant::now() + Duration::from_secs(1);
    assert_eq!(e.drain_due_bakes(due()).len(), 1);
    for path in ["enabled", "solo", "shy", "locked", "locked"] {
        toggle(&mut e, path);
    }
    let l = first(&e);
    assert!(!l.enabled && l.solo && l.shy && !l.locked);
    assert!(!l.property_locks.contains_key("locked"));
    assert!(l.is_property_human_locked("solo") && ae_timeline::human_badge(l));
    assert_eq!(l.smart_precomp, before.smart_precomp);
    assert!(e.drain_due_bakes(due()).is_empty());
    let c = e.scene().active_comp().unwrap();
    assert_eq!(
        edit::bounds(e.scene(), c, first(&e)),
        -24..c.duration_frames + 24
    );
}
#[test]
fn graph_edits_only_the_selected_property() {
    let (mut e, _) = setup();
    smart(&mut e);
    let due = || Instant::now() + Duration::from_secs(1);
    e.drain_due_bakes(due());
    let original = first(&e).smart_precomp.clone();
    for prop in [Prop::Position, Prop::Rotation] {
        let s = e.snapshot();
        let c = s.active_comp().unwrap();
        let op = prop.set(c, first(&e), 10, [33., 42.], true);
        commit(&mut e, vec![op]).unwrap();
        let mut key = prop.track(first(&e), 1).get(0).unwrap();
        key.in_tangent = BezierHandle {
            dx: -0.32,
            dy: -0.1,
        };
        key.value = 44.;
        let op = prop.key_op(c, first(&e), 0, 1, &key);
        let receipt = e.apply_command(MutationOrigin::Gui, op).unwrap();
        assert!(receipt.dirty_generator_layers.is_empty());
        assert_eq!(prop.track(first(&e), 1).len(), 1);
        assert_eq!(prop.track(first(&e), 1).get(0), Some(key));
        assert!(first(&e).is_property_human_locked(prop.path()));
    }
    assert_eq!(first(&e).transform.position.keyframes[0].value, [33., 44.]);
    assert_eq!(original, first(&e).smart_precomp);
    assert!(e.drain_due_bakes(due()).is_empty());
}
#[test]
fn graph_retime_tangents_and_undo() {
    let (mut e, _) = setup();
    let s = e.snapshot();
    let c = s.active_comp().unwrap();
    let l = &c.layers[0];
    let mut k = Prop::Scale.track(l, 0).get(1).unwrap();
    k.frame = 60;
    k.value = 122.;
    k.in_tangent.dy = 0.25;
    k.out_tangent.dy = -0.12;
    e.edit_gui_layer(&c.id, &l.id, |a| Prop::Scale.move_key(a, 1, 0, k.clone()))
        .unwrap();
    assert_eq!(first(&e).transform.scale.keyframes.len(), 4);
    assert!(
        first(&e)
            .transform
            .scale
            .keyframes
            .iter()
            .all(|k| k.frame != 65)
    );
    assert!(
        e.drain_due_bakes(Instant::now() + Duration::from_secs(1))
            .is_empty()
    );
    assert_eq!(Prop::Scale.track(first(&e), 0).get(1), Some(k));
    assert!(first(&e).is_property_human_locked("transform.scale"));
    assert!(eval_vec2_speed(&first(&e).transform.scale, 20.) > 0.);
    e.undo().unwrap();
    assert_eq!(first(&e), &c.layers[0]);
}
fn smart(e: &mut SyncEngine) {
    let c = e.scene().active_comp().unwrap();
    let l = layer(c, LayerKind::SmartPrecomp, Some(&local_templates()[0]));
    let op = CommandOp::AddLayer {
        comp_id: c.id.clone(),
        layer: Box::new(l),
        index: Some(0),
    };
    commit(e, vec![op]).unwrap();
}
#[test]
fn debounce_and_handle_trim() {
    let (mut e, mut ed) = setup();
    smart(&mut e);
    ed.select(&first(&e).id);
    let due = || Instant::now() + Duration::from_secs(1);
    for n in [1, 2, 3] {
        commit(
            &mut e,
            vec![CommandOp::SetSmartPrecompProps {
                comp_id: "comp_main".into(),
                layer_id: ed.selected.clone(),
                props_patch: [("value".into(), json!(n))].into(),
            }],
        )
        .unwrap();
    }
    assert_eq!(e.drain_due_bakes(due()).len(), 1);
    ed.frame = -12;
    press(&mut e, &mut ed, Key::OpenBracket, Modifiers::ALT);
    assert!(e.drain_due_bakes(due()).is_empty());
    ed.frame = -25;
    press(&mut e, &mut ed, Key::OpenBracket, Modifiers::ALT);
    assert_eq!(e.drain_due_bakes(due()).len(), 1);
    ed.frame = -80;
    press(&mut e, &mut ed, Key::OpenBracket, Modifiers::ALT);
    assert_eq!(e.drain_due_bakes(due()).len(), 1);
}
#[test]
fn seven_effects_apply_and_lock() {
    let (mut e, _) = setup();
    let id = first(&e).id.clone();
    for (kind, _) in effect_controls_panel::BUILTINS {
        let effect = effect_controls_panel::effect(kind, None);
        commit(
            &mut e,
            vec![CommandOp::UpsertEffect {
                comp_id: "comp_main".into(),
                layer_id: id.clone(),
                effect,
            }],
        )
        .unwrap();
    }
    assert_eq!(first(&e).effects.len(), 7);
    assert!(
        first(&e)
            .effects
            .iter()
            .all(|fx| fx.locked_by == Some(LockOwner::Human))
    );
}
#[test]
fn native_ofx_render() {
    let mut engine = RenderEngine::new(EngineConfig {
        use_gpu: false,
        ..Default::default()
    })
    .unwrap();
    let (e, _) = setup();
    let mut s = e.scene().clone();
    let c = s.active_comp_mut().unwrap();
    c.layers = vec![Layer::new_solid(
        "solid",
        "Solid",
        [0.5, 0.6, 0.7, 1.],
        300,
        c.width,
        c.height,
    )];
    for name in ["ov_film_grain.ofx", "ov_chromatic_aberration.ofx"] {
        let info = engine
            .load_ofx_plugin(&cache().join("ofx").join(name))
            .unwrap();
        assert!(!info.params.is_empty());
        let fx = effect_controls_panel::effect(EffectKind::OfxPlugin, Some(&info));
        s.active_comp_mut().unwrap().layers[0].effects.push(fx);
        assert_eq!(
            engine.render_frame(&s, "comp_main", 0).unwrap().rgba8.len(),
            112 * 64 * 4
        );
    }
}
#[test]
fn desktop_proxy_keeps_the_full_canvas_and_master_size() {
    let mut scene = starter();
    let c = scene.active_comp_mut().unwrap();
    c.width = 80;
    c.height = 24;
    c.duration_frames = 1;
    c.layers = vec![Layer::new_solid(
        "full",
        "full",
        [1., 0., 0., 1.],
        1,
        80,
        24,
    )];
    c.layers[0].transform.scale.default_value = [50., 100.];
    c.background_rgba = [0., 0., 1., 1.];
    let dir = dir();
    let sync = Arc::new(RwLock::new(
        SyncEngine::new(scene, SyncConfig::new(&dir)).unwrap(),
    ));
    let engine = RenderEngine::new(EngineConfig {
        use_gpu: false,
        ..Default::default()
    })
    .unwrap();
    let server = serve(
        0,
        &dir,
        sync,
        HotSwapMailbox::new(),
        Arc::new(engine),
        Default::default(),
    )
    .unwrap();
    let mut client = ControlClient::connect(server.port(), &dir).unwrap();
    for (quality, size) in [("proxy", (40, 16)), ("master", (80, 24))] {
        let path = dir.join(quality);
        client
            .call(
                "render.export",
                json!({"quality":quality,"format":"png_seq","outputPath":path}),
            )
            .unwrap();
        let frame = image::open(path.join("frame_000000.png"))
            .unwrap()
            .into_rgba8();
        assert_eq!(frame.dimensions(), size);
        assert_eq!(frame.get_pixel(1, 1).0, [0, 0, 255, 255]);
        assert_eq!(frame.get_pixel(size.0 / 2, size.1 / 2).0, [255, 0, 0, 255]);
        assert_eq!(frame.get_pixel(size.0 - 2, size.1 - 2).0, [0, 0, 255, 255]);
    }
}
#[test]
fn tcp_auth_preview_and_frame_boundary() {
    let (mut e, _) = setup();
    smart(&mut e);
    let c = e.scene().active_comp().unwrap();
    let l = &c.layers[0];
    let id = l.id.clone();
    let ops = vec![
        Prop::Position.set(c, l, 3, [56., 32.], true),
        CommandOp::UpsertEffect {
            comp_id: c.id.clone(),
            layer_id: id.clone(),
            effect: effect_controls_panel::effect(EffectKind::Glow, None),
        },
    ];
    commit(&mut e, ops).unwrap();
    let before = first(&e).clone();
    let sync = Arc::new(RwLock::new(e));
    let mail = HotSwapMailbox::new();
    let engine = Arc::new(
        RenderEngine::new(EngineConfig {
            use_gpu: false,
            ..Default::default()
        })
        .unwrap(),
    );
    let dir = dir();
    let server = serve(
        47284,
        &dir,
        sync.clone(),
        mail.clone(),
        engine,
        Arc::new(RwLock::new(GuiState {
            playhead_frame: 3,
            ..Default::default()
        })),
    )
    .unwrap();
    let mut raw = TcpStream::connect(("127.0.0.1", server.port())).unwrap();
    writeln!(
        raw,
        "{}",
        json!({"id":"1","method":"gui.state","params":{}})
    )
    .unwrap();
    let mut response = String::new();
    BufReader::new(raw).read_line(&mut response).unwrap();
    assert!(response.contains("UNAUTHORIZED"));
    let mut client = ControlClient::connect(server.port(), &dir).unwrap();
    assert_eq!(
        client.call("gui.state", json!({})).unwrap()["playheadFrame"],
        3
    );
    let path = dir.join("nested/preview.png");
    let sheet = client
        .call(
            "render.preview",
            json!({"frames":[0,3],"cellSize":80,"outputPath":path}),
        )
        .unwrap();
    assert_eq!(sheet["frames"], json!([0, 3]));
    assert_eq!(&fs::read(&path).unwrap()[..8], b"\x89PNG\r\n\x1a\n");
    let hash = before.smart_precomp.as_ref().unwrap().content_hash.clone();
    let asset = MediaAsset {
        id: "baked".into(),
        name: "Baked".into(),
        kind: MediaAssetKind::PrebakedAlpha,
        path: path.display().to_string(),
        width: 112,
        height: 64,
        duration_frames: 300,
        fps: FrameRate::FPS_60,
        alpha_mode: AlphaMode::Premultiplied,
        content_hash: Some(hash.clone()),
        handle_before: 24,
        handle_after: 24,
    };
    client.call("layer.hot_swap_media",json!({"compId":"comp_main","layerId":id,"asset":asset,"contentHash":hash,"handleBefore":24,"handleAfter":24})).unwrap();
    assert_eq!(first(&sync.read()), &before);
    assert!(
        mail.apply_at_frame_boundary(&mut sync.write())
            .pop()
            .unwrap()
            .is_ok()
    );
    let current = first(&sync.read()).clone();
    assert_eq!(current.asset_id.as_deref(), Some("baked"));
    assert_eq!(current.transform, before.transform);
    assert_eq!(current.effects, before.effects);
}

#[test]
fn live_baker_essential_controls() {
    use std::process::{Command, Stdio};
    let pool = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packages/baker-pool");
    let port = std::env::var("OURVIDEO_DESKTOP_TEST_PORT")
        .map(|s| s.parse::<u16>().unwrap())
        .unwrap_or(47287);
    let mut cmd = Command::new("node");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000);
    }
    let child = cmd
        .current_dir(pool)
        .arg("src/server.ts")
        .env("OURVIDEO_CACHE_DIR", cache())
        .env("OURVIDEO_BAKER_PORT", port.to_string())
        .env("OURVIDEO_CDP_PORT", (port + 1).to_string())
        .env("OURVIDEO_BAKER_WORKERS", "1")
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    struct Service(std::process::Child, Option<u16>);
    impl Drop for Service {
        fn drop(&mut self) {
            if let Some(port) = self.1.take()
                && self.0.try_wait().unwrap().is_none()
            {
                let _ = io::BakerClient::new(port).shutdown();
            }
            let _ = self.0.wait();
        }
    }
    let mut service = Service(child, None);
    let mut line = String::new();
    BufReader::new(service.0.stdout.take().unwrap())
        .read_line(&mut line)
        .unwrap();
    assert!(line.contains(&format!("listening on 127.0.0.1:{port}")), "{line}");
    service.1 = Some(port);
    let mail = HotSwapMailbox::new();
    let (jobs, notices) = baker(mail.clone(), port);
    jobs.send(BakeTask::Registry).unwrap();
    let Notice::Templates(templates) = notices.recv_timeout(Duration::from_secs(10)).unwrap()
    else {
        panic!("Registry unavailable")
    };
    let template = templates
        .iter()
        .find(|t| t.template_id == "vector-badge")
        .unwrap();
    let mut scene = SceneIr::new_default("Bake");
    let c = scene.active_comp_mut().unwrap();
    c.width = 240;
    c.height = 135;
    c.duration_frames = 4;
    c.layers.clear();
    c.background_rgba = [0.; 4];
    let mut l = layer(c, LayerKind::SmartPrecomp, Some(template));
    let id = l.id.clone();
    let cid = c.id.clone();
    let spec = l.smart_precomp.as_mut().unwrap();
    spec.handle_before = 1;
    spec.handle_after = 1;
    spec.quality_tier = QualityTier::Master;
    let mut sync = SyncEngine::new(scene, SyncConfig::new(dir())).unwrap();
    let control = EssentialControl {
        id: uid(),
        label: "Accent".into(),
        control_type: EssentialControlType::Color,
        target_layer_id: id.clone(),
        target_path: "smart_precomp.props.accent".into(),
        domain: OwnershipDomain::Generator,
        min: None,
        max: None,
        options: None,
        value: json!("#FFFFFF"),
    };
    let control_id = control.id.clone();
    commit(
        &mut sync,
        vec![
            CommandOp::AddLayer {
                comp_id: cid.clone(),
                layer: Box::new(l),
                index: None,
            },
            CommandOp::UpsertEssentialControl { control },
        ],
    )
    .unwrap();
    let c = sync.scene().active_comp().unwrap();
    let ops = vec![
        Prop::Rotation.set(c, first(&sync), 1, [8., 0.], true),
        CommandOp::UpsertEffect {
            comp_id: cid.clone(),
            layer_id: id.clone(),
            effect: effect_controls_panel::effect(EffectKind::ColorCurves, None),
        },
    ];
    commit(&mut sync, ops).unwrap();
    let render = RenderEngine::new(EngineConfig {
        use_gpu: false,
        ..Default::default()
    })
    .unwrap();
    let mut rendered = vec![];
    for color in ["#FF4000", "#00FFC0"] {
        commit(
            &mut sync,
            vec![CommandOp::SetEssentialControlValue {
                control_id: control_id.clone(),
                value: json!(color),
            }],
        )
        .unwrap();
        let before = first(&sync).clone();
        let due = sync.drain_due_bakes(Instant::now() + Duration::from_secs(1));
        assert_eq!(due.len(), 1);
        let req = request(
            sync.scene().active_comp().unwrap(),
            before.smart_precomp.as_ref().unwrap(),
        );
        jobs.send(BakeTask::Bake(cid.clone(), id.clone(), req))
            .unwrap();
        let Notice::Message(msg) = notices.recv_timeout(Duration::from_secs(50)).unwrap() else {
            panic!("Expected bake")
        };
        assert_eq!(msg, "Bake ready");
        assert_eq!(first(&sync), &before);
        mail.apply_at_frame_boundary(&mut sync)
            .pop()
            .unwrap()
            .unwrap();
        let after = first(&sync);
        assert_eq!(after.transform, before.transform);
        assert_eq!(after.effects, before.effects);
        rendered.push(render.render_frame(sync.scene(), &cid, 3).unwrap().rgba8);
    }
    assert!(
        rendered[0] != rendered[1],
        "Baked accent did not change pixels"
    );
    io::BakerClient::new(port).shutdown().unwrap();
    service.1 = None;
}

#[test]
fn nearest_key_checks_both_neighbors_and_outer_edges() {
    let (sync, _) = setup();
    let keys = Prop::Scale.track(first(&sync), 0);
    let x = |f: i64| f as f32;
    for (target, expected) in [(-2., 0), (64., 1), (66., 1), (175., 2), (300., 3)] {
        assert_eq!(keys.nearest(x, target), Some(expected));
    }
    assert_eq!(Prop::Rotation.track(first(&sync), 0).nearest(x, 10.), None);
}

#[cfg(windows)]
mod stage5 {
    use super::*;
    use crate::{
        ae_state::{PreviewResolution, SnapshotScenario},
        ae_timeline::ScrollProbe,
    };
    use std::collections::BTreeSet;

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
    fn composition() -> SceneIr {
        let mut scene = SceneIr::new_default("AE interactive stress");
        let c = scene.active_comp_mut().unwrap();
        assert_eq!((c.width, c.height, c.fps), (1920, 1080, FrameRate::FPS_60));
        let templates = local_templates();
        c.layers.clear();
        for i in 0..120 {
            let kind = match i % 30 {
                0 => LayerKind::Adjustment,
                1 => LayerKind::Text,
                2..=5 => LayerKind::Shape,
                6 => LayerKind::SmartPrecomp,
                _ => LayerKind::Solid,
            };
            let mut l = layer(c, kind, Some(&templates[0]));
            if let Some(t) = &mut l.text_spec {
                t.text = format!("Layer {i}");
            }
            if let Some(shape) = &mut l.shape_spec {
                shape.shape_kind = "ellipse".into();
            }
            if kind == LayerKind::Adjustment {
                let mut curves = effect_controls_panel::effect(EffectKind::ColorCurves, None);
                curves.params.insert("contrast".into(), json!(1.1));
                l.effects.push(curves);
                l.effects
                    .push(effect_controls_panel::effect(EffectKind::ChromaKey, None));
            }
            let x = 80. + (i % 12) as f64 * 160.;
            let y = 54. + (i / 12) as f64 * 108.;
            for frame in [0, 60, 120] {
                let p = frame as f64 / 60.;
                let scale = if kind == LayerKind::Solid {
                    6. + p
                } else {
                    70. + p * 10.
                };
                let key = |value| {
                    serde_json::from_value::<Vec2Keyframe>(json!({"frame":frame,"value":value}))
                        .unwrap()
                };
                let scalar = |value| {
                    serde_json::from_value::<ScalarKeyframe>(json!({"frame":frame,"value":value}))
                        .unwrap()
                };
                l.transform
                    .position
                    .keyframes
                    .push(key([x + p * 22., y - p * 12.]));
                l.transform.scale.keyframes.push(key([scale, scale]));
                l.transform.rotation.keyframes.push(scalar(p * 25.));
                l.transform.opacity.keyframes.push(scalar(70. + p * 10.));
            }
            if i % 2 == 0 {
                l.transform.opacity.locked_by = Some(LockOwner::Human);
            }
            c.layers.push(l);
        }
        scene
    }

    fn desktop(ctx: &egui::Context, scene: SceneIr) -> Studio {
        let instance = wgpu::Instance::default();
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            ..Default::default()
        }))
        .unwrap();
        assert_ne!(adapter.get_info().device_type, wgpu::DeviceType::Cpu);
        let (device, queue) =
            pollster::block_on(adapter.request_device(&Default::default(), None)).unwrap();
        let renderer = eframe::egui_wgpu::Renderer::new(
            &device,
            wgpu::TextureFormat::Bgra8Unorm,
            None,
            1,
            false,
        );
        let rt = Runtime::new_with_wgpu(
            scene,
            0,
            device,
            queue,
            adapter.get_info().name,
            Arc::new(egui::epaint::mutex::RwLock::new(renderer)),
        )
        .unwrap();
        let mut app = Studio::new(
            ctx,
            rt,
            None,
            None,
            Default::default(),
            SnapshotScenario::Default,
        );
        {
            let sync = app.rt.sync.read();
            let c = sync.scene().active_comp().unwrap();
            app.ed.select(&c.layers[1].id);
            for l in &c.layers {
                let t = app.ae.twirl_mut(&l.id);
                t.expanded = true;
                t.transform_open = true;
                t.effects_open = !l.effects.is_empty();
                t.essential_open = l.smart_precomp.is_some();
                t.separate_dimensions = true;
            }
        }
        app
    }

    fn chaos(
        mut client: ControlClient,
        original: Arc<SceneIr>,
        ticks: crossbeam_channel::Receiver<usize>,
    ) -> Value {
        let c = original.active_comp().unwrap();
        let mut reads = BTreeSet::new();
        let mut blocked = 0;
        let mut accepted = 0;
        for (i, pair) in c.layers.chunks_exact(2).enumerate() {
            assert_eq!(ticks.recv_timeout(Duration::from_secs(10)).unwrap(), 2 * i);
            let locked = &pair[0];
            let editable = &pair[1];
            let batch = json!({
                "origin": "agent", "batchId": format!("scrub-{i}"),
                "label": "Opacity", "atomic": true,
                "ops": [
                    Prop::Opacity.set(c, editable, 60, [30., 0.], true),
                    Prop::Opacity.set(c, locked, 60, [0., 0.], true)
                ]
            });
            let receipt = client.call("command.batch", batch).unwrap();
            assert_eq!(receipt["postEpoch"], original.mutation_epoch + i as u64 + 1);
            assert_eq!(receipt["appliedOps"], 1);
            assert_eq!(
                receipt["skippedHumanLocks"],
                json!([format!("{}.transform.opacity", locked.id)])
            );
            accepted += receipt["appliedOps"].as_u64().unwrap();
            blocked += receipt["skippedHumanLocks"].as_array().unwrap().len();
            let gui = client.call("gui.state", json!({})).unwrap();
            assert_eq!(gui["compId"], c.id);
            let playhead = gui["playheadFrame"].as_i64().unwrap();
            assert!((0..120).contains(&playhead));
            reads.insert(playhead);
        }
        assert_eq!((accepted, blocked), (60, 60));
        assert!(reads.len() > 1);
        json!({"applied":accepted,"blocked":blocked,"guiReads":60,"distinctPlayheads":reads.len(),"lastPlayhead":reads.last()})
    }

    fn percentile(mut values: Vec<f64>) -> Value {
        values.sort_by(f64::total_cmp);
        let p = |n: usize| values[(n * values.len()).div_ceil(100) - 1];
        json!({"p50":p(50),"p95":p(95),"p99":p(99)})
    }

    fn memory(engine: &RenderEngine, frame: usize) -> Value {
        let (ram, gpu) = engine.cache_usage_bytes();
        let mib = |n: usize| n as f64 / 1048576.;
        json!({"frame":frame,"rssMiB":mib(rss()),"ramCacheMiB":mib(ram),"gpuPoolMiB":mib(gpu)})
    }

    fn scrub(ctx: &egui::Context, app: &mut Studio, frame: usize) -> (ScrollProbe, f64, f64, f64) {
        app.ed.frame = frame as i64;
        app.ed.graph = frame % 2 == 1;
        // Simulate a drag across the menu's non-interactive logo area. The
        // production adaptive-preview logic must choose the actual divisor.
        app.ae.preview_resolution = PreviewResolution::Full;
        app.ae.overlays.fast_preview_adaptive = true;
        let phase = frame % 4;
        let pos = pos2([24., 2., 14., 24.][phase], 2.);
        let mut events = vec![egui::Event::PointerMoved(pos)];
        if phase < 2 {
            events.push(egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed: phase == 1,
                modifiers: Modifiers::NONE,
            });
        }
        let fraction = [0., 0.5, 1.][frame % 3];
        ctx.data_mut(|d| {
            d.insert_temp(
                ScrollProbe::id(),
                ScrollProbe {
                    fraction,
                    ..Default::default()
                },
            )
        });
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1520., 954.))),
            events,
            ..Default::default()
        };
        app.panel_time = Duration::ZERO;
        let start = Instant::now();
        let output = ctx.run(input, |ctx| app.update_egui(ctx));
        let paint = Instant::now();
        let meshes = ctx.tessellate(output.shapes, output.pixels_per_point);
        let ui = (app.panel_time + paint.elapsed()).as_secs_f64() * 1000.;
        let combined = start.elapsed().as_secs_f64() * 1000.;
        assert!(
            !meshes.is_empty() && app.texture.is_some(),
            "{}",
            app.status
        );
        let size = if phase < 2 { (1920, 1080) } else { (960, 540) };
        assert_eq!(app.rt.viewport_size(), Some(size), "frame {frame}");
        let probe = ctx.data(|d| d.get_temp::<ScrollProbe>(ScrollProbe::id()).unwrap());
        assert!(probe.total >= 840 && (1..=25).contains(&probe.rows.len()));
        assert!(
            probe
                .rows
                .contains(&(((probe.total - 1) as f32 * fraction) as usize))
        );
        (probe, ui, app.last_render_ms as f64, combined)
    }

    #[test]
    fn stage5_ae_120_layer_scrub_and_mcp_chaos() {
        let ctx = egui::Context::default();
        let mut app = desktop(&ctx, composition());
        let original = app.rt.sync.read().snapshot();
        let config = app.rt.sync.read().config().clone();
        // Initialize glyphs, both resolutions and pipelines on frames outside the measured range.
        for f in 120..124 {
            scrub(&ctx, &mut app, f);
        }
        app.rt.gui.write().playhead_frame = 0;
        let tokens = std::env::var_os("OURVIDEO_TOKEN_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|| cache().join("control"));
        let client = ControlClient::connect(app.rt.server.port(), &tokens).unwrap();
        let mut samples = vec![memory(&app.rt.engine, 0)];
        let before = original.clone();
        // Keep edits concurrent throughout the scrub, without making the GUI
        // wait for an RPC to complete between frames.
        let (tick, ticks) = crossbeam_channel::unbounded();
        let worker = std::thread::spawn(move || chaos(client, before, ticks));
        let mut epochs = BTreeSet::new();
        let mut peak = 0;
        let mut rows = 0;
        let mut ui = Vec::new();
        let mut gpu = Vec::new();
        let mut total = Vec::new();
        let mut timings = Vec::with_capacity(120);
        let limits = EngineConfig::default();
        for frame in 0..120 {
            if frame % 2 == 0 {
                tick.send(frame).unwrap();
            }
            let (probe, layout, submit, combined) = scrub(&ctx, &mut app, frame);
            peak = peak.max(probe.rows.len());
            rows = probe.total;
            epochs.insert(probe.epoch);
            ui.push(layout);
            gpu.push(submit);
            total.push(combined);
            timings.push(json!({
                "frame": frame, "epoch": probe.epoch, "rows": probe.rows.len(),
                "uiMs": layout, "submitMs": submit, "combinedMs": combined
            }));
            let (ram, vram) = app.rt.engine.cache_usage_bytes();
            assert!(ram <= limits.ram_cache_bytes && vram <= limits.gpu_cache_bytes);
            if (frame + 1) % 60 == 0 {
                samples.push(memory(&app.rt.engine, frame + 1));
            }
        }
        let mcp = worker.join().unwrap();
        assert!(epochs.len() > 1 && mcp["lastPlayhead"].as_i64().unwrap() >= 117);
        let scene = app.rt.sync.read().snapshot();
        scene.validate().unwrap();
        assert_eq!(scene.mutation_epoch, original.mutation_epoch + 60);
        let layers = &scene.active_comp().unwrap().layers;
        assert_eq!(layers.len(), 120);
        for (i, l) in layers.iter().enumerate() {
            if i % 2 == 0 {
                assert_eq!(l, &original.active_comp().unwrap().layers[i]);
            } else {
                assert_eq!(l.transform.opacity.keyframes[1].value, 30.);
            }
        }
        #[derive(serde::Deserialize)]
        struct Record {
            before: SceneIr,
            after: SceneIr,
        }
        let mut count = 0;
        for line in BufReader::new(fs::File::open(&config.journal_path).unwrap()).lines() {
            let rec: Record = serde_json::from_str(&line.unwrap()).unwrap();
            rec.before.validate().unwrap();
            rec.after.validate().unwrap();
            assert_eq!(rec.before.mutation_epoch, original.mutation_epoch + count);
            count += 1;
            assert_eq!(rec.after.mutation_epoch, original.mutation_epoch + count);
            for (a, b) in rec
                .after
                .active_comp()
                .unwrap()
                .layers
                .iter()
                .zip(&original.active_comp().unwrap().layers)
                .step_by(2)
            {
                assert_eq!(a, b);
            }
        }
        assert_eq!(count, 60);
        let report = json!({
            "adapter": app.rt.gpu, "frames": total.len(), "full": 60, "adaptiveHalf": 60,
            "layers": layers.len(), "virtualRows": rows, "maxRowsDrawn": peak,
            "rowIndexEpochs": epochs.len(), "lastVisibleEpoch": epochs.last(),
            "mcp": mcp, "humanOverwrites": 0, "validatedJournalEntries": count,
            "memory": samples, "uiLayoutPaintMs": percentile(ui),
            "viewportSubmitMs": percentile(gpu), "combinedMs": percentile(total)
        });
        let logs = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../_work/logs");
        fs::create_dir_all(&logs).unwrap();
        fs::write(
            logs.join("ae-stage5-metrics.json"),
            serde_json::to_vec_pretty(&report).unwrap(),
        )
        .unwrap();
        println!("{report}");
        fs::write(
            logs.join("ae-stage5-frames.json"),
            serde_json::to_vec(&timings).unwrap(),
        )
        .unwrap();
        assert!(
            samples[2]["rssMiB"].as_f64().unwrap() - samples[1]["rssMiB"].as_f64().unwrap() < 256.
        );
        if !cfg!(debug_assertions) {
            assert!(
                report["combinedMs"]["p95"].as_f64().unwrap() < 16.6,
                "{report}"
            );
        }
    }
}
