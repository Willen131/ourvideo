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
fn speed_handles_keep_direction_and_nonzero_slope() {
    for (incoming, sign) in [(true, -1.), (false, 1.)] {
        for dx in [0., sign * 0.00001, -sign * 0.2] {
            let h = timeline::speed_handle(incoming, dx, 5., 2.);
            assert_eq!(h.dx, sign * 1e-3);
            assert_eq!(h.dy.signum(), sign);
            assert!((2. * h.dy / h.dx - 5.).abs() < 1e-9);
        }
    }
}
#[test]
fn switches_clear_only_the_layer_lock_and_preserve_bakes() {
    let (mut e, _) = setup();
    assert!(timeline::human_badge(first(&e)));
    smart(&mut e);
    let before = first(&e).clone();
    let toggle = |e: &mut SyncEngine, path| {
        e.edit_gui_layer("comp_main", &before.id, |l| toggle_switch(l, path))
            .unwrap()
    };
    toggle(&mut e, "locked");
    assert!(first(&e).locked && timeline::human_badge(first(&e)));
    toggle(&mut e, "locked");
    assert_eq!(first(&e), &before);
    assert!(!timeline::human_badge(first(&e)));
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
    assert!(l.is_property_human_locked("solo") && timeline::human_badge(l));
    assert_eq!(l.smart_precomp, before.smart_precomp);
    assert!(e.drain_due_bakes(due()).is_empty());
    let c = e.scene().active_comp().unwrap();
    assert_eq!(
        timeline::timeline_span(e.scene(), c),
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
    for (kind, _) in controls::BUILTINS {
        let effect = controls::effect(kind, None);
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
        let fx = controls::effect(EffectKind::OfxPlugin, Some(&info));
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
            effect: controls::effect(EffectKind::Glow, None),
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
            effect: controls::effect(EffectKind::ColorCurves, None),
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
