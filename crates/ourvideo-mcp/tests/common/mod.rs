use ourvideo_core::SceneIr;
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};
pub fn dir() -> PathBuf {
    let d = ourvideo_mcp::server::cache()
        .join("lane-e")
        .join(ourvideo_core::generate_random_hex_token(8));
    fs::create_dir_all(&d).unwrap();
    d
}
pub fn scene() -> SceneIr {
    let mut s = SceneIr::new_default("OurVideo");
    let c = s.active_comp_mut().unwrap();
    c.width = 320;
    c.height = 180;
    c.layers.clear();
    c.duration_frames = 90;
    c.fps = ourvideo_core::FrameRate::FPS_30;
    s
}
pub fn video(path: &Path, x: i32, audio: bool) {
    let font = if Path::new("C:/Windows/Fonts/arial.ttf").is_file() {
        r"fontfile='C\:/Windows/Fonts/arial.ttf'"
    } else {
        "font=Sans"
    };
    let graph = format!(
        "color=black:size=320x180:rate=30:duration=3,drawbox=color=blue:t=fill:enable='between(n,30,59)',drawbox=color=red:t=fill:enable='gte(n,60)',drawtext={font}:text=OURVIDEO:fontcolor=white:fontsize=32:x={x}:y=60"
    );
    let mut c = Command::new("ffmpeg");
    c.args([
        "-nostdin",
        "-loglevel",
        "error",
        "-f",
        "lavfi",
        "-i",
        &graph,
    ]);
    if audio {
        c.args([
            "-f",
            "lavfi",
            "-i",
            "aevalsrc=if(lt(mod(t\\,0.5)\\,0.04)\\,0.7*sin(2*PI*660*t)\\,0):s=48000:d=3",
            "-c:a",
            "aac",
        ]);
    }
    assert!(
        c.args(["-c:v", "libx264", "-crf", "15", "-pix_fmt", "yuv420p", "-y"])
            .arg(path)
            .status()
            .unwrap()
            .success()
    );
}
