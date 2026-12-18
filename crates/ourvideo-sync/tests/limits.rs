use ourvideo_sync::*;
use parking_lot::RwLock;
use serde_json::json;
use std::{fs, path::PathBuf, sync::Arc};

#[test]
fn sixteen_clients_and_no_remote_human_history_override() {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join(uuid::Uuid::new_v4().to_string());
    let scene = SceneIr::new_default("OurVideo");
    let engine = Arc::new(RwLock::new(
        SyncEngine::new(scene, SyncConfig::new(&dir)).unwrap(),
    ));
    let mut server =
        ControlServer::start(47414, &dir, engine.clone(), HotSwapMailbox::new()).unwrap();
    let mut clients: Vec<_> = (0..16)
        .map(|_| ControlClient::connect(server.port(), &dir).unwrap())
        .collect();
    assert!(ControlClient::connect(server.port(), &dir).is_err());
    engine
        .write()
        .apply_command(
            CommandOrigin::Gui,
            CommandOp::SetLayerBlendMode {
                comp_id: "comp_main".into(),
                layer_id: "layer_bg".into(),
                blend_mode: BlendMode::Multiply,
            },
        )
        .unwrap();
    assert!(clients[0].call("history.undo", json!({})).is_err());
    assert_eq!(engine.read().mutation_epoch(), 1);
    assert_eq!(clients[15].call("ping", json!({})).unwrap()["pong"], true);
    server.shutdown();
    fs::remove_dir(&dir).unwrap();
}
