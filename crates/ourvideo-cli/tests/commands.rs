#[path = "../../ourvideo-mcp/tests/common/mod.rs"]
mod common;
use common::*;
use ourvideo_interchange::{load_ovproj, save_ovproj};
use ourvideo_sync::{ControlServer, HotSwapMailbox, SyncConfig, SyncEngine};
use serde_json::Value;
use std::{path::Path, process::Command, sync::Arc};
fn run(d: &Path, args: &[&str]) -> Value {
    let output = Command::new(env!("CARGO_BIN_EXE_ourvideo-cli"))
        .current_dir(d)
        .env("OURVIDEO_CACHE_DIR", d)
        .env("OURVIDEO_TOKEN_DIR", d)
        .args(args)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).unwrap()
}
#[test]
fn preview_render_lint_and_bench() {
    let d = dir();
    save_ovproj(&scene(), d.join("s.ovproj")).unwrap();
    run(
        &d,
        &[
            "preview",
            "--project",
            "s.ovproj",
            "--frames",
            "0,15,30,45",
            "--out",
            "sheet.png",
            "--cell-size",
            "160",
        ],
    );
    assert!(d.join("sheet.png").metadata().unwrap().len() > 100);
    run(
        &d,
        &[
            "render",
            "--project",
            "s.ovproj",
            "--start",
            "0",
            "--end",
            "3",
            "--out",
            "master.mp4",
        ],
    );
    assert!(d.join("master.mp4").is_file());
    run(
        &d,
        &[
            "render",
            "--project",
            "s.ovproj",
            "--end",
            "1",
            "--quality",
            "proxy",
            "--out",
            "proxy",
        ],
    );
    let png = std::fs::read(d.join("proxy/frame_000000.png")).unwrap();
    assert_eq!(&png[16..24], &[0, 0, 0, 160, 0, 0, 0, 90]);
    assert_eq!(run(&d, &["lint", "--project", "s.ovproj"])["score"], 100);
    let metrics = run(
        &d,
        &[
            "bench", "--layers", "3", "--frames", "6", "--width", "160", "--height", "90",
        ],
    );
    let p = |k: &str| metrics[k].as_f64().unwrap();
    assert_eq!((metrics["layers"].as_u64(), metrics["frames"].as_u64()), (Some(3), Some(6)));
    assert_eq!((metrics["width"].as_u64(), metrics["height"].as_u64()), (Some(160), Some(90)));
    assert!(metrics.get("gpu").is_some());
    assert!(0. < p("minMs") && p("minMs") <= p("p50Ms"));
    assert!(p("p50Ms") <= p("p95Ms") && p("p95Ms") <= p("p99Ms"));
    assert_eq!(p("p99Ms"), p("maxMs"));
    assert!((p("minMs")..=p("maxMs")).contains(&p("avgMs")));
}
#[test]
fn interchange_formats() {
    let d = dir();
    let s = scene();
    save_ovproj(&s, d.join("s.ovproj")).unwrap();
    for ext in ["otio", "ecproj", "ectemplate", "lottie"] {
        let file = format!("s.{ext}");
        run(&d, &["convert", "--in", "s.ovproj", "--out", &file]);
        run(&d, &["convert", "--in", &file, "--out", "back.ovproj"]);
        let back = load_ovproj(d.join("back.ovproj")).unwrap();
        assert_eq!(back.active_comp().unwrap().width, 320);
    }
}
#[test]
fn analyze_and_diff() {
    let d = dir();
    video(&d.join("v.mp4"), 40, true);
    let a = run(
        &d,
        &["reverse-analyze", "--video", "v.mp4", "--out", "a.json"],
    );
    assert_eq!(a["frameCount"], 90);
    assert!(d.join("a.json").is_file());
    let r = run(
        &d,
        &[
            "reverse-diff",
            "--reference",
            "v.mp4",
            "--rendered",
            "v.mp4",
            "--out",
            "sheet.png",
            "--report",
            "d.json",
            "--frames",
            "0,30,60",
        ],
    );
    assert_eq!(r["meanMae"], 0.);
    assert_eq!(r["meanSsim"], 1.);
    assert!(d.join("d.json").is_file() && d.join("sheet.png").is_file());
    save_ovproj(&scene(), d.join("s.ovproj")).unwrap();
    let r = run(
        &d,
        &[
            "reverse-diff",
            "--reference",
            "v.mp4",
            "--rendered",
            "s.ovproj",
            "--out",
            "project.png",
            "--frames",
            "0,30",
        ],
    );
    assert!(r["meanMae"].as_f64().unwrap() > 0.);
}
#[test]
fn authenticated_control() {
    let d = dir();
    let engine = SyncEngine::new(scene(), SyncConfig::new(&d)).unwrap();
    let _server =
        ControlServer::start(47564, &d, Arc::new(engine.into()), HotSwapMailbox::new()).unwrap();
    assert_eq!(
        run(
            &d,
            &["control", "--port", "47564", "ping", "--params", "{}"]
        )["pong"],
        true
    );
}
