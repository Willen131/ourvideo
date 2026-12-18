use ourvideo_sync::*;
use parking_lot::RwLock;
use serde_json::{Value, json};
use std::{
    fs,
    io::{BufRead, BufReader, Write},
    net::{Ipv4Addr, TcpStream},
    sync::{Arc, Barrier},
    thread,
    time::{Duration, Instant},
};

const C: &str = "comp_main";
const L: &str = "layer_hero_title";
const B: &str = "layer_bg";
const P: &str = "transform.opacity";
use CommandOrigin::{Agent, Gui};

struct Project(std::path::PathBuf);
impl Project {
    fn new() -> Self {
        let dir = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("tests")
            .join(uuid::Uuid::new_v4().to_string());
        fs::create_dir(&dir).unwrap();
        Self(dir)
    }
    fn config(&self) -> SyncConfig {
        SyncConfig::new(&self.0)
    }
    fn engine(&self) -> SyncEngine {
        SyncEngine::new(SceneIr::new_default("OurVideo"), self.config()).unwrap()
    }
}
impl Drop for Project {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}
fn opacity(layer: &str, value: f64, frame: Option<i64>) -> CommandOp {
    CommandOp::SetScalarProperty {
        comp_id: C.into(),
        layer_id: layer.into(),
        property_path: P.into(),
        value,
        frame,
        interpolation: Some(InterpolationKind::Bezier),
        in_tangent: None,
        out_tangent: Some(BezierHandle { dx: 0.35, dy: 0.1 }),
    }
}
fn get<'a>(e: &'a SyncEngine, id: &str) -> &'a Layer {
    e.scene().active_comp().unwrap().find_layer(id).unwrap()
}
fn batch(id: &str, ops: Vec<CommandOp>) -> CommandBatch {
    CommandBatch {
        batch_id: id.into(),
        label: "Agent edits".into(),
        atomic: true,
        ops,
    }
}
fn effect() -> CommandOp {
    CommandOp::UpsertEffect {
        comp_id: C.into(),
        layer_id: L.into(),
        effect: serde_json::from_value(
            json!({"id":"fx","kind":"ofx_plugin","pluginId":"OurVideo.Glow","params":{"gain":5}}),
        )
        .unwrap(),
    }
}
fn mask() -> CommandOp {
    CommandOp::UpsertMask {
        comp_id: C.into(),
        layer_id: L.into(),
        mask: serde_json::from_value(json!({"id":"m","name":"Mask","mode":"add","vertices":[]}))
            .unwrap(),
    }
}
#[test]
fn human_lock_survives_all_agent_entrypoints() {
    let dir = Project::new();
    let mut e = dir.engine();
    let ops = vec![
        opacity(L, 27., Some(10)),
        effect(),
        mask(),
        CommandOp::SetVec2Property {
            comp_id: C.into(),
            layer_id: L.into(),
            property_path: "transform.scale".into(),
            value: [2., 3.],
            frame: None,
            interpolation: None,
            in_tangent: None,
            out_tangent: None,
        },
        CommandOp::SetLayerTiming {
            comp_id: C.into(),
            layer_id: L.into(),
            in_frame: Some(3),
            out_frame: None,
            start_frame: None,
            media_in_frame: None,
        },
        CommandOp::SetLayerParent {
            comp_id: C.into(),
            layer_id: L.into(),
            parent_id: Some(B.into()),
        },
        CommandOp::SetLayerTrackMatte {
            comp_id: C.into(),
            layer_id: L.into(),
            track_matte: Some(TrackMatte::default()),
        },
        CommandOp::SetLayerBlendMode {
            comp_id: C.into(),
            layer_id: L.into(),
            blend_mode: BlendMode::Screen,
        },
    ];
    for op in &ops {
        e.apply_command(Gui, op.clone()).unwrap();
    }
    assert_eq!(get(&e, L).effects[0].locked_by, Some(LockOwner::Human));
    assert_eq!(
        get(&e, L).transform.opacity.locked_by,
        Some(LockOwner::Human)
    );
    let snapshot = e.snapshot();
    let unlock = CommandOp::SetPropertyLock {
        comp_id: C.into(),
        layer_id: L.into(),
        property_path: P.into(),
        locked_by: None,
    };
    let mut attacks = ops;
    attacks.extend([
        opacity(L, 98., Some(10)),
        unlock.clone(),
        CommandOp::ApplyEasyEase {
            comp_id: C.into(),
            layer_id: L.into(),
            property_path: P.into(),
            frame: 10,
        },
        CommandOp::RemoveLayer {
            comp_id: C.into(),
            layer_id: L.into(),
        },
    ]);
    let n = attacks.len();
    let receipt = e.apply_batch(Agent, batch("denied", attacks)).unwrap();
    assert_eq!(receipt.skipped_human_locks.len(), n);
    assert_eq!(receipt.applied_ops, 0);
    assert_eq!(snapshot, e.snapshot());
    assert!(e.should_ignore_echo(Gui, e.mutation_epoch()));
    assert!(!e.should_ignore_echo(Agent, e.mutation_epoch()));
    e.apply_command(Gui, unlock).unwrap();
    assert!(
        e.apply_command(Agent, opacity(L, 98., Some(10)))
            .unwrap()
            .applied
    );
}
#[test]
fn atomic_undo_redo_and_durable_rollback() {
    let dir = Project::new();
    let mut e = dir.engine();
    let before = e.snapshot();
    let ops = vec![opacity(L, 17., None), opacity(B, 40., None)];
    e.apply_batch(Agent, batch("one", ops.clone())).unwrap();
    let after = e.snapshot();
    assert!(e.apply_batch(Agent, batch("one", ops)).is_err());
    assert_eq!(e.undo().unwrap().remaining_undo, 0);
    assert_eq!(e.scene().compositions, before.compositions);
    assert!(e.recover_batch("one").unwrap().rolled_back);
    assert_eq!(e.redo().unwrap().epoch, 3);
    assert_eq!(e.scene().compositions, after.compositions);
    e.rollback_batch("one").unwrap();
    assert_eq!(e.scene().compositions, before.compositions);
    assert!(e.recover_batch("one").unwrap().rolled_back);
    assert_eq!(e.mutation_epoch(), 4);
}
#[test]
fn journal_index_detects_other_writers_and_incomplete_tails() {
    let dir = Project::new();
    let mut first = dir.engine();
    let mut other = SyncEngine::new(first.scene().clone(), dir.config()).unwrap();
    let edit = |id: &str| batch(id, vec![opacity(B, 31., None)]);
    first.apply_batch(Agent, edit("one")).unwrap();
    other.apply_batch(Agent, edit("two")).unwrap();
    assert!(first.apply_batch(Agent, edit("two")).is_err());
    fs::OpenOptions::new()
        .append(true)
        .open(dir.config().journal_path)
        .unwrap()
        .write_all(b"{\"receipt\":")
        .unwrap();
    first.apply_batch(Agent, edit("three")).unwrap();
    assert!(other.apply_batch(Agent, edit("three")).is_err());
    assert!(other.apply_batch(Agent, edit("one")).is_err());
    assert!(first.recover_batch("three").is_ok());
}

#[test]
fn rollback_after_restart_and_crash_tail() {
    let dir = Project::new();
    let mut e = dir.engine();
    e.apply_batch(Agent, batch("one", vec![opacity(B, 27., None)]))
        .unwrap();
    let snapshot = e.scene().clone();
    drop(e);
    let mut file = fs::OpenOptions::new()
        .append(true)
        .open(dir.config().journal_path)
        .unwrap();
    file.write_all(b"{\"receipt\":").unwrap();
    drop(file);
    let mut e = SyncEngine::new(snapshot, dir.config()).unwrap();
    e.rollback_batch("one").unwrap();
    assert_eq!(get(&e, B).transform.opacity.default_value, 100.);
    assert!(e.recover_batch("one").unwrap().rolled_back);
}
#[test]
fn failed_batch_and_failed_journal_do_not_mutate_or_schedule() {
    let dir = Project::new();
    let mut e = dir.engine();
    let snapshot = e.snapshot();
    let text = CommandOp::SetTextContent {
        comp_id: C.into(),
        layer_id: L.into(),
        text: "Changed".into(),
        font_size: None,
        color_rgba: None,
    };
    assert!(
        e.apply_batch(
            Agent,
            batch("bad", vec![text.clone(), opacity("missing", 5., None)])
        )
        .is_err()
    );
    fs::create_dir(dir.config().journal_path).unwrap();
    assert!(e.apply_batch(Agent, batch("io", vec![text])).is_err());
    assert_eq!(e.snapshot(), snapshot);
    assert!(
        e.drain_due_bakes(Instant::now() + Duration::from_secs(1))
            .is_empty()
    );
    assert!(e.undo().is_err());
}
#[test]
fn rollback_cannot_destroy_later_human_edits() {
    let dir = Project::new();
    let mut e = dir.engine();
    e.apply_batch(Agent, batch("early", vec![opacity(B, 3., None)]))
        .unwrap();
    e.apply_command(Gui, opacity(B, 77., None)).unwrap();
    assert!(e.rollback_batch("early").is_err());
    assert_eq!(get(&e, B).transform.opacity.default_value, 77.);
}

fn smart(dir: &Project) -> SyncEngine {
    let mut scene = SceneIr::new_default("OurVideo");
    let layer = scene.active_comp_mut().unwrap().find_layer_mut(B).unwrap();
    layer.kind = LayerKind::SmartPrecomp;
    layer.smart_precomp =
        Some(serde_json::from_value(json!({"engine":"remotion","templateId":"title"})).unwrap());
    scene.essential_controls.push(serde_json::from_value(json!({"id":"slider","label":"Size","controlType":"slider","targetLayerId":B,"targetPath":"smart_precomp.props.size","domain":"generator","value":0})).unwrap());
    SyncEngine::new(scene, dir.config()).unwrap()
}
fn slider(n: i64) -> CommandOp {
    CommandOp::SetEssentialControlValue {
        control_id: "slider".into(),
        value: json!(n),
    }
}
#[test]
fn gui_scene_edit_preserves_history_and_pending_bake_deadline() {
    let dir = Project::new();
    let mut sync = smart(&dir);
    let original = sync.snapshot();
    let earliest = Instant::now() + sync.config().debounce;
    let prior = sync.apply_command(Agent, slider(42)).unwrap();
    let deadline = Instant::now() + sync.config().debounce;
    let hash = get(&sync, B)
        .smart_precomp
        .as_ref()
        .unwrap()
        .content_hash
        .clone();
    let epoch = sync
        .edit_gui_scene(|scene| {
            let mut comp = scene.active_comp()?.clone();
            comp.id = "extra".into();
            comp.layers.clear();
            scene.compositions.insert(comp.id.clone(), comp);
            Ok(())
        })
        .unwrap();
    assert_eq!(epoch, prior.epoch + 1);
    assert_eq!(sync.last_origin(), Gui);
    assert!(sync.scene().compositions.contains_key("extra"));
    assert!(
        sync.drain_due_bakes(earliest - Duration::from_nanos(1))
            .is_empty()
    );
    assert_eq!(
        sync.drain_due_bakes(deadline),
        [BakeJob {
            comp_id: C.into(),
            layer_id: B.into(),
            content_hash: hash,
        }]
    );

    assert_eq!(sync.undo().unwrap().remaining_undo, 1);
    assert!(!sync.scene().compositions.contains_key("extra"));
    let edited = sync.snapshot();
    assert_eq!(
        get(&sync, B).smart_precomp.as_ref().unwrap().props["size"],
        42
    );
    assert_eq!(sync.undo().unwrap().remaining_undo, 0);
    assert_eq!(sync.scene().compositions, original.compositions);
    sync.redo().unwrap();
    assert_eq!(sync.scene().compositions, edited.compositions);
    sync.redo().unwrap();
    assert!(sync.scene().compositions.contains_key("extra"));
}

#[test]
fn invalid_gui_scene_edit_keeps_redo_until_a_valid_branch() {
    let dir = Project::new();
    let mut sync = dir.engine();
    sync.apply_command(Gui, opacity(L, 25., None)).unwrap();
    sync.undo().unwrap();
    let before = sync.snapshot();
    let invalid = sync.edit_gui_scene(|scene| {
        scene.active_comp_id.clear();
        Ok(())
    });
    assert!(invalid.is_err());
    assert!(Arc::ptr_eq(&before, &sync.snapshot()));
    sync.redo().unwrap();
    sync.undo().unwrap();
    let previous_epoch = sync.mutation_epoch();
    let epoch = sync
        .edit_gui_scene(|scene| {
            scene.mutation_epoch = 0;
            scene.active_comp_mut()?.name = "Renamed".into();
            Ok(())
        })
        .unwrap();
    assert_eq!(epoch, previous_epoch + 1);
    assert!(sync.redo().is_err());
}

#[test]
fn latest_generator_job_per_layer_and_undo() {
    let dir = Project::new();
    let mut e = smart(&dir);
    for i in 0..50 {
        let r = e.apply_command(Gui, slider(i)).unwrap();
        assert_eq!(r.dirty_generator_layers, [B]);
    }
    e.apply_command(
        Gui,
        CommandOp::SetTextContent {
            comp_id: C.into(),
            layer_id: L.into(),
            text: "OurVideo".into(),
            font_size: Some(16.),
            color_rgba: None,
        },
    )
    .unwrap();
    assert!(e.drain_due_bakes(Instant::now()).is_empty());
    let jobs = e.drain_due_bakes(Instant::now() + Duration::from_secs(1));
    assert_eq!(jobs.len(), 2);
    let spec = get(&e, B).smart_precomp.as_ref().unwrap();
    assert_eq!(spec.props["size"], 49);
    assert_eq!(
        jobs.iter().find(|j| j.layer_id == B).unwrap().content_hash,
        spec.compute_content_hash(1920, 1080, FrameRate::FPS_60, 300)
    );
    e.undo().unwrap();
    assert_eq!(
        e.drain_due_bakes(Instant::now() + Duration::from_secs(1))
            .len(),
        1
    );
}
fn media(hash: &str) -> HotSwapMedia {
    serde_json::from_value(json!({"asset":{"id":"baked","path":"ourvideo.rgba","kind":"prebaked_alpha","name":"OurVideo"},"contentHash":hash,"handleBefore":12,"handleAfter":16})).unwrap()
}

#[test]
fn protected_asset_references_block_agent_upserts_and_other_layers_bakes() {
    let dir = Project::new();
    for baked_only in [false, true] {
        let mut scene = smart(&dir).scene().clone();
        let mut other = scene.active_comp().unwrap().clone();
        other.id = "other".into();
        let owner = other.find_layer_mut(B).unwrap();
        if baked_only {
            owner.smart_precomp.as_mut().unwrap().baked_asset_id = Some("baked".into());
            owner.transform.opacity.locked_by = Some(LockOwner::Human);
        } else {
            owner.asset_id = Some("baked".into());
            owner.locked = true;
        }
        scene.compositions.insert(other.id.clone(), other);
        scene.assets.insert("baked".into(), media("old").asset);
        let mut engine = SyncEngine::new(scene, dir.config()).unwrap();
        engine.apply_command(Agent, slider(1)).unwrap();
        let hash = &get(&engine, B).smart_precomp.as_ref().unwrap().content_hash;
        let mut replacement = media(hash);
        replacement.asset.name = "replacement".into();
        let op = CommandOp::UpsertAsset {
            asset: replacement.asset.clone(),
        };
        let before = engine.snapshot();
        let receipt = engine.apply_command(Agent, op.clone()).unwrap();
        assert!(!receipt.applied);
        assert!(!receipt.skipped_human_locks.is_empty());
        assert!(matches!(
            engine.hot_swap_layer_media(C, B, replacement),
            Err(OurVideoError::HumanLocked { .. })
        ));
        assert_eq!(engine.scene(), &*before);
        assert!(engine.apply_command(Gui, op).unwrap().applied);
        assert_eq!(engine.scene().assets["baked"].name, "replacement");
    }
}

#[test]
fn add_layer_rejects_duplicates_and_nonfinite_tracks_and_orders_keys() {
    let dir = Project::new();
    let mut engine = dir.engine();
    let add = |layer| CommandOp::AddLayer {
        comp_id: C.into(),
        layer: Box::new(layer),
        index: None,
    };
    let mut layer = get(&engine, B).clone();
    assert!(matches!(
        engine.apply_command(Agent, add(layer.clone())),
        Err(OurVideoError::InvalidScene(_))
    ));
    layer.id = "new".into();
    let t = &mut layer.transform;
    for track in [&mut t.anchor, &mut t.position, &mut t.scale] {
        track.keyframes = serde_json::from_value(json!([
            {"frame":9,"value":[1,2]}, {"frame":1,"value":[3,4]}
        ]))
        .unwrap();
    }
    for track in [&mut t.rotation, &mut t.opacity] {
        track.keyframes = serde_json::from_value(json!([
            {"frame":9,"value":1}, {"frame":1,"value":2}
        ]))
        .unwrap();
    }
    let mut invalid = layer.clone();
    invalid.transform.position.keyframes[0].out_tangent.dy = f64::INFINITY;
    assert!(matches!(
        engine.apply_command(Agent, add(invalid)),
        Err(OurVideoError::InvalidScene(_))
    ));
    assert_eq!(engine.mutation_epoch(), 0);
    engine
        .apply_batch(
            Agent,
            batch("add", vec![add(layer), opacity("new", 7., Some(9))]),
        )
        .unwrap();
    let t = &get(&engine, "new").transform;
    assert_eq!(t.opacity.keyframes.len(), 2);
    assert_eq!(t.opacity.keyframes[1].value, 7.);
    engine.scene().validate().unwrap();
}

#[test]
fn hot_swap_rechecks_locked_targets_and_requires_a_generator_hash() {
    let dir = Project::new();
    let mut engine = dir.engine();
    assert!(engine.hot_swap_layer_media(C, B, media("fake")).is_err());
    let mut engine = smart(&dir);
    assert!(engine.hot_swap_layer_media(C, B, media("fake")).is_err());
    let mut scene = engine.scene().clone();
    let target = scene.active_comp_mut().unwrap().find_layer_mut(B).unwrap();
    target.smart_precomp.as_mut().unwrap().content_hash = "valid".into();
    target.locked = true;
    let mut engine = SyncEngine::new(scene, dir.config()).unwrap();
    let mailbox = HotSwapMailbox::new();
    mailbox.enqueue(C, B, media("valid")).unwrap();
    assert!(matches!(
        mailbox.apply_at_frame_boundary(&mut engine).as_slice(),
        [Err(OurVideoError::HumanLocked { .. })]
    ));
    assert_eq!(engine.mutation_epoch(), 0);
    assert!(engine.scene().assets.is_empty());
}
#[test]
fn smart_swap_epoch_guard_and_undo_of_an_unrelated_edit() {
    let dir = Project::new();
    let mut engine = smart(&dir);
    engine.apply_command(Gui, slider(40)).unwrap();
    let hash = get(&engine, B)
        .smart_precomp
        .as_ref()
        .unwrap()
        .content_hash
        .clone();
    let mut stale = media(&hash);
    stale.expected_epoch = Some(0);
    assert!(matches!(
        engine.hot_swap_layer_media(C, B, stale),
        Err(OurVideoError::EpochConflict { .. })
    ));
    engine.apply_command(Gui, opacity(B, 32., None)).unwrap();
    engine.hot_swap_layer_media(C, B, media(&hash)).unwrap();
    let spec = get(&engine, B).smart_precomp.as_ref().unwrap();
    assert_eq!(spec.baked_asset_id.as_deref(), Some("baked"));
    assert_eq!(spec.content_hash, hash);
    assert_eq!(get(&engine, B).transform.opacity.default_value, 32.);
    engine.undo().unwrap();
    assert_eq!(get(&engine, B).asset_id.as_deref(), Some("baked"));
    assert_eq!(get(&engine, B).transform.opacity.default_value, 100.);
    assert!(engine.scene().assets.contains_key("baked"));
    engine.undo().unwrap();
    assert!(get(&engine, B).asset_id.is_none());
}
#[test]
fn human_locked_generator_and_compositor_controls_skip_agent_writes() {
    let dir = Project::new();
    let mut engine = smart(&dir);
    engine
        .apply_command(
            Gui,
            CommandOp::SetPropertyLock {
                comp_id: C.into(),
                layer_id: B.into(),
                property_path: "smart_precomp.props.size".into(),
                locked_by: Some(LockOwner::Human),
            },
        )
        .unwrap();
    engine.apply_command(Gui, slider(40)).unwrap();
    let ctl=serde_json::from_value(json!({"id":"opacity","label":"Opacity","controlType":"slider","targetLayerId":B,"targetPath":P,"domain":"compositor","value":100})).unwrap();
    engine
        .apply_command(Gui, CommandOp::UpsertEssentialControl { control: ctl })
        .unwrap();
    engine.apply_command(Gui, opacity(B, 25., None)).unwrap();
    let before = engine.snapshot();
    let receipt = engine
        .apply_batch(
            Agent,
            batch(
                "guard",
                vec![
                    slider(1),
                    CommandOp::SetEssentialControlValue {
                        control_id: "opacity".into(),
                        value: json!(99),
                    },
                ],
            ),
        )
        .unwrap();
    assert_eq!(receipt.skipped_human_locks.len(), 2);
    assert_eq!(before, engine.snapshot());
}
#[test]
fn mailbox_discards_obsolete_bakes_preserves_compositor() {
    let dir = Project::new();
    let mut e = dir.engine();
    e.apply_command(Gui, effect()).unwrap();
    e.apply_command(Gui, mask()).unwrap();
    e.apply_command(Gui, opacity(L, 19., Some(20))).unwrap();
    e.apply_command(
        Gui,
        CommandOp::SetTextContent {
            comp_id: C.into(),
            layer_id: L.into(),
            text: "New".into(),
            font_size: None,
            color_rgba: None,
        },
    )
    .unwrap();
    let job = e
        .drain_due_bakes(Instant::now() + Duration::from_secs(1))
        .pop()
        .unwrap();
    let mut expected = get(&e, L).clone();
    let mailbox = HotSwapMailbox::new();
    let producer = mailbox.clone();
    thread::spawn(move || {
        producer.enqueue(C, L, media("stale")).unwrap();
        producer.enqueue(C, L, media(&job.content_hash)).unwrap();
    })
    .join()
    .unwrap();
    assert_eq!(get(&e, L), &expected);
    let results = mailbox.apply_at_frame_boundary(&mut e);
    assert!(results[0].is_err());
    assert!(results[1].is_ok());
    expected.asset_id = Some("baked".into());
    expected.handle_before = 12;
    expected.handle_after = 16;
    assert_eq!(get(&e, L), &expected);
    assert_eq!(e.last_origin(), CommandOrigin::Baker);
}
#[test]
fn curve_generalization_rescales_and_skips_human_targets() {
    let dir = Project::new();
    let mut e = dir.engine();
    for (f, v) in [(0, 0.), (10, 5.), (40, 10.)] {
        e.apply_command(Gui, opacity(L, v, Some(f))).unwrap();
    }
    for (f, v) in [(10, 20.), (50, 35.), (90, 60.)] {
        e.apply_command(Agent, opacity(B, v, Some(f))).unwrap();
    }
    let samples = e.sample_human_curves(C, L);
    assert_eq!(curves::timing_ratios(&samples[0]), vec![0., 0.25, 1.]);
    let src = get(&e, L).clone();
    let r = e
        .generalize_curve_to_unlocked(C, L, &[L.into(), B.into()], &[P.into()])
        .unwrap();
    assert_eq!(r.skipped_human_locks.len(), 1);
    assert_eq!(&src, get(&e, L));
    let key = &get(&e, B).transform.opacity.keyframes[1];
    assert_eq!((key.frame, key.value, key.out_tangent.dx), (30, 35., 0.35));
    e.undo().unwrap();
    assert_eq!(get(&e, B).transform.opacity.keyframes[1].frame, 50);
}
#[test]
fn checkpoint_rotation_falls_back_from_corrupt_latest() {
    let dir = Project::new();
    let mut cfg = dir.config();
    cfg.max_checkpoints = 2;
    let mut e = SyncEngine::new(SceneIr::new_default("OurVideo"), cfg.clone()).unwrap();
    let oldest = e.save_checkpoint().unwrap();
    e.apply_command(Gui, opacity(B, 30., None)).unwrap();
    e.save_checkpoint().unwrap();
    let previous = e.snapshot();
    e.apply_command(Gui, opacity(B, 40., None)).unwrap();
    let newest = e.save_checkpoint().unwrap();
    assert!(!oldest.exists());
    assert_eq!(
        recover_latest_checkpoint(&cfg.checkpoint_dir)
            .unwrap()
            .unwrap(),
        *e.scene()
    );
    fs::write(newest, b"{").unwrap();
    assert_eq!(
        SyncEngine::recover_latest_checkpoint(&cfg.checkpoint_dir)
            .unwrap()
            .unwrap(),
        *previous
    );
}
fn server(port: u16, dir: &Project) -> (ControlServer, SharedEngine, HotSwapMailbox) {
    let engine = Arc::new(RwLock::new(dir.engine()));
    let mailbox = HotSwapMailbox::new();
    let s = ControlServer::start(port, &dir.0, engine.clone(), mailbox.clone()).unwrap();
    (s, engine, mailbox)
}
fn raw(port: u16) -> BufReader<TcpStream> {
    let socket = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).unwrap();
    socket
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    BufReader::new(socket)
}
fn read(socket: &mut BufReader<TcpStream>) -> Value {
    let mut line = String::new();
    socket.read_line(&mut line).unwrap();
    serde_json::from_str(&line).unwrap()
}
#[test]
fn unauthorized_bad_proof_oversize_and_clean_shutdown() {
    let dir = Project::new();
    let (mut s, engine, _) = server(47411, &dir);
    let mut stream = raw(s.port());
    writeln!(
        stream.get_mut(),
        "{}",
        json!({"id":"xyz","method":"command.apply","params":{}})
    )
    .unwrap();
    let resp = read(&mut stream);
    assert_eq!(resp["id"], "xyz");
    assert_eq!(resp["error"]["code"], "UNAUTHORIZED");
    writeln!(
        stream.get_mut(),
        "{}",
        json!({"id":"a","method":"auth.challenge","params":{"clientNonce":"a".repeat(32)}})
    )
    .unwrap();
    assert_eq!(read(&mut stream)["ok"], true);
    writeln!(
        stream.get_mut(),
        "{}",
        json!({"id":"b","method":"auth.verify","params":{"clientProof":"0".repeat(64)}})
    )
    .unwrap();
    assert_eq!(read(&mut stream)["error"]["code"], "UNAUTHORIZED");
    let mut oversized = raw(s.port());
    oversized
        .get_mut()
        .write_all(&vec![b'x'; MAX_CONTROL_LINE_BYTES + 1])
        .unwrap();
    assert_eq!(read(&mut oversized)["error"]["code"], "LINE_TOO_LARGE");
    assert_eq!(engine.read().mutation_epoch(), 0);
    let _idle = ControlClient::connect(s.port(), &dir.0).unwrap();
    let start = Instant::now();
    s.shutdown();
    assert!(start.elapsed() < Duration::from_secs(2));
    assert!(!token_file_path(&dir.0, s.port()).exists());
    assert!(TcpStream::connect((Ipv4Addr::LOCALHOST, s.port())).is_err());
}
#[test]
fn concurrent_authenticated_commands() {
    let dir = Project::new();
    let (s, engine, _) = server(47412, &dir);
    let barrier = Barrier::new(12);
    thread::scope(|scope| {
        for _ in 0..12 {
            scope.spawn(|| {
                barrier.wait();
                let mut client = ControlClient::connect(s.port(), &dir.0).unwrap();
                for j in 0..20 {
                    let r = client
                        .call(
                            "command.apply",
                            json!({"origin":"agent","op":opacity(B,j as f64,None)}),
                        )
                        .unwrap();
                    assert_eq!(r["applied"], true);
                }
                assert_eq!(client.call("ping", json!({})).unwrap()["pong"], true);
            });
        }
    });
    assert_eq!(engine.read().mutation_epoch(), 240);
}
#[test]
fn wire_batch_recovery_and_frame_boundary() {
    let dir = Project::new();
    let (s, engine, mailbox) = server(47413, &dir);
    let mut client = ControlClient::connect(s.port(), &dir.0).unwrap();
    let r=client.call("command.batch",json!({"batchId":"tcp","origin":"agent","label":"Edit","atomic":true,"ops":[opacity(B,10.,None),opacity(L,2.,None)]})).unwrap();
    assert_eq!(r["appliedOps"], 2);
    assert!(
        client
            .call(
                "command.apply",
                json!({"origin":"gui","op":opacity(B,22.,None)})
            )
            .is_err()
    );
    client
        .call("batch.rollback", json!({"batchId":"tcp"}))
        .unwrap();
    assert_eq!(
        client
            .call("batch.recover", json!({"batchId":"tcp"}))
            .unwrap()["rolledBack"],
        true
    );
    engine
        .write()
        .apply_command(
            Gui,
            CommandOp::SetTextContent {
                comp_id: C.into(),
                layer_id: L.into(),
                text: "Bake".into(),
                font_size: None,
                color_rgba: None,
            },
        )
        .unwrap();
    let job = engine
        .write()
        .drain_due_bakes(Instant::now() + Duration::from_secs(1))
        .pop()
        .unwrap();
    let mut p = serde_json::to_value(media(&job.content_hash)).unwrap();
    p["compId"] = json!(C);
    p["layerId"] = json!(L);
    assert_eq!(
        client.call("layer.hot_swap_media", p).unwrap()["queued"],
        true
    );
    assert!(get(&engine.read(), L).asset_id.is_none());
    assert!(mailbox.apply_at_frame_boundary(&mut engine.write())[0].is_ok());
    assert_eq!(get(&engine.read(), L).asset_id.as_deref(), Some("baked"));
    assert_eq!(
        client.call("state.snapshot", json!({})).unwrap()["lastOrigin"],
        "baker"
    );
}

#[test]
fn wire_missing_journal_is_not_found_for_recover_and_rollback() {
    let dir = Project::new();
    let (s, _, _) = server(0, &dir);
    let mut client = ControlClient::connect(s.port(), &dir.0).unwrap();
    for method in ["batch.recover", "batch.rollback"] {
        let err = client
            .call(method, json!({"batchId":"unknown"}))
            .unwrap_err();
        assert!(
            matches!(err, OurVideoError::Protocol(ref msg) if msg.starts_with("NOT_FOUND:")),
            "{err}"
        );
    }
    assert!(!dir.config().journal_path.exists());
}

#[test]
fn wire_rejects_locked_and_non_generator_swaps_before_queueing() {
    let dir = Project::new();
    let mut scene = SceneIr::new_default("OurVideo");
    let target = scene.active_comp_mut().unwrap().find_layer_mut(L).unwrap();
    target.locked = true;
    let engine = Arc::new(RwLock::new(SyncEngine::new(scene, dir.config()).unwrap()));
    let mailbox = HotSwapMailbox::new();
    let s = ControlServer::start(0, &dir.0, engine.clone(), mailbox.clone()).unwrap();
    let mut client = ControlClient::connect(s.port(), &dir.0).unwrap();
    for (id, code) in [(L, "HUMAN_LOCKED:"), (B, "INVALID_PARAMS:")] {
        let mut p = serde_json::to_value(media("fake")).unwrap();
        p["compId"] = json!(C);
        p["layerId"] = json!(id);
        let err = client.call("layer.hot_swap_media", p).unwrap_err();
        assert!(
            matches!(err, OurVideoError::Protocol(ref msg) if msg.starts_with(code)),
            "{err}"
        );
    }
    assert!(mailbox.apply_at_frame_boundary(&mut engine.write()).is_empty());
}

#[test]
fn bounded_history_retains_journal_and_clears_redo_on_branch() {
    let dir = Project::new();
    let mut config = dir.config();
    assert_eq!(config.max_history, 512);
    config.max_history = 2;
    let mut engine = SyncEngine::new(SceneIr::new_default("OurVideo"), config).unwrap();
    engine.apply_batch(Agent, batch("old", vec![opacity(B, 42., None)])).unwrap();
    let journal_len = fs::metadata(&engine.config().journal_path).unwrap().len();
    engine.apply_command(Gui, opacity(B, 12., None)).unwrap();
    engine.edit_gui_layer(C, L, |l| l.locked = true).unwrap();
    assert_eq!(fs::metadata(&engine.config().journal_path).unwrap().len(), journal_len);
    assert_eq!(engine.undo().unwrap().remaining_undo, 1);
    assert_eq!(engine.undo().unwrap().remaining_undo, 0);
    assert!(engine.undo().is_err());
    assert_eq!(get(&engine, B).transform.opacity.default_value, 42.);
    assert!(!engine.recover_batch("old").unwrap().rolled_back);
    engine.redo().unwrap();
    engine.apply_command(Gui, opacity(B, 11., None)).unwrap();
    assert!(engine.redo().is_err());
}

#[test]
fn zero_history_still_supports_durable_rollback() {
    let dir = Project::new();
    let mut config = dir.config();
    config.max_history = 0;
    let mut engine = SyncEngine::new(SceneIr::new_default("OurVideo"), config).unwrap();
    engine.apply_batch(Agent, batch("saved", vec![opacity(B, 42., None)])).unwrap();
    assert!(engine.undo().is_err());
    assert_eq!(engine.rollback_batch("saved").unwrap().remaining_redo, 0);
    assert!(engine.recover_batch("saved").unwrap().rolled_back);
    assert!(engine.redo().is_err());
}

#[test]
fn mixed_batch_updates_positions_and_asset_protection() {
    let dir = Project::new();
    let mut scene = SceneIr::new_default("OurVideo");
    scene.active_comp_mut().unwrap().find_layer_mut(B).unwrap().asset_id = Some("baked".into());
    scene.assets.insert("baked".into(), media("old").asset);
    let mut engine = SyncEngine::new(scene, dir.config()).unwrap();
    let asset = CommandOp::UpsertAsset { asset: media("new").asset };
    let mut ops = vec![asset.clone()];
    for i in 0..64 {
        let mut layer = get(&engine, L).clone();
        layer.id = format!("l{i}");
        ops.push(CommandOp::AddLayer {
            comp_id: C.into(),
            layer: Box::new(layer),
            index: Some(i),
        });
    }
    ops.extend([
        CommandOp::ReorderLayer { comp_id: C.into(), layer_id: B.into(), new_index: 0 },
        CommandOp::RemoveLayer { comp_id: C.into(), layer_id: "l0".into() },
        opacity("l1", 19., None),
        opacity(L, 51., None),
        CommandOp::SetPropertyLock {
            comp_id: C.into(),
            layer_id: B.into(),
            property_path: P.into(),
            locked_by: Some(LockOwner::Human),
        },
        asset,
    ]);
    let receipt = engine.apply_batch(Agent, batch("mixed", ops)).unwrap();
    assert_eq!(receipt.skipped_human_locks, [format!("{B}.asset_id")]);
    assert_eq!(get(&engine, "l1").transform.opacity.default_value, 19.);
    assert_eq!(get(&engine, L).transform.opacity.default_value, 51.);
    assert_eq!(engine.scene().active_comp().unwrap().layers[0].id, B);
    engine.undo().unwrap();
    assert!(engine.scene().active_comp().unwrap().find_layer("l1").is_none());
}

#[test]
fn swap_index_follows_gui_locks_and_undo() {
    let dir = Project::new();
    let mut engine = smart(&dir);
    engine.apply_command(Agent, slider(2)).unwrap();
    let hash = get(&engine, B).smart_precomp.as_ref().unwrap().content_hash.clone();
    engine.hot_swap_layer_media(C, B, media(&hash)).unwrap();
    engine.edit_gui_layer(C, L, |layer| {
        layer.asset_id = Some("baked".into());
        layer.locked = true;
    }).unwrap();
    assert!(matches!(
        engine.hot_swap_layer_media(C, B, media(&hash)),
        Err(OurVideoError::HumanLocked { .. })
    ));
    engine.undo().unwrap();
    engine.hot_swap_layer_media(C, B, media(&hash)).unwrap();
}
