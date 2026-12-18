use anyhow::{Context, Result, bail, ensure};
use clap::{Parser, Subcommand};
use ourvideo_core::{Layer, SceneIr};
use ourvideo_engine::RenderEngine;
use ourvideo_interchange as interchange;
use ourvideo_mcp::{linter, reverse, server};
use serde_json::{Value, json};
use std::{
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
    time::Instant,
};

#[derive(Parser)]
#[command(version, about = "OurVideo headless composition and calibration tools")]
struct Cli {
    #[command(subcommand)]
    cmd: Action,
}
#[derive(Subcommand)]
enum Action {
    /// Render [start,end) in composition frames.
    Render {
        #[arg(long)]
        project: PathBuf,
        #[arg(long)]
        out: PathBuf,
        #[arg(long)]
        comp: Option<String>,
        #[arg(long, default_value_t = 0)]
        start: i64,
        #[arg(long)]
        end: Option<i64>,
        #[arg(long,value_parser=["mp4","png_seq"])]
        format: Option<String>,
        #[arg(long, default_value = "master", value_parser = ["master", "proxy"])]
        quality: String,
    },
    /// Save a labeled contact sheet.
    Preview {
        #[arg(long)]
        project: PathBuf,
        #[arg(long, value_delimiter = ',', required = true)]
        frames: Vec<i64>,
        #[arg(long)]
        out: PathBuf,
        #[arg(long, default_value_t = 320)]
        cell_size: u32,
    },
    /// Convert ovproj, otio, ecproj, ectemplate or lottie files.
    Convert {
        #[arg(long = "in")]
        input: PathBuf,
        #[arg(long)]
        out: PathBuf,
    },
    ReverseAnalyze {
        #[arg(long)]
        video: PathBuf,
        #[arg(long)]
        out: PathBuf,
    },
    ReverseDiff {
        #[arg(long)]
        reference: PathBuf,
        #[arg(long)]
        rendered: PathBuf,
        #[arg(long)]
        out: PathBuf,
        #[arg(long)]
        report: Option<PathBuf>,
        #[arg(long, value_delimiter = ',')]
        frames: Vec<i64>,
    },
    Lint {
        #[arg(long)]
        project: PathBuf,
    },
    Control {
        #[arg(long)]
        port: u16,
        method: String,
        #[arg(long, default_value = "{}")]
        params: String,
    },
    Bench {
        #[arg(long)]
        layers: u32,
        #[arg(long)]
        frames: u32,
        #[arg(long, default_value_t = 1920)]
        width: u32,
        #[arg(long, default_value_t = 1080)]
        height: u32,
    },
}

fn convert(input: &Path, out: &Path) -> Result<Value> {
    let ext = |path: &Path| {
        path.extension()
            .unwrap_or_default()
            .to_string_lossy()
            .to_ascii_lowercase()
    };
    let mut warnings = vec![];
    let scene = match ext(input).as_str() {
        "ovproj" => interchange::load_ovproj(input)?,
        "otio" => interchange::import_otio(input)?,
        "ecproj" => interchange::import_ecproj(input)?,
        "ectemplate" => interchange::import_ectemplate(input)?,
        "lottie" => {
            let (s, w) = interchange::import_lottie_with_warnings(input)?;
            warnings = w;
            s
        }
        _ => bail!("unsupported input extension"),
    };
    match ext(out).as_str() {
        "ovproj" => interchange::save_ovproj(&scene, out)?,
        "otio" => interchange::export_otio(&scene, out)?,
        "ecproj" => interchange::export_ecproj(&scene, out)?,
        "ectemplate" => interchange::export_ectemplate(&scene, out)?,
        "lottie" => warnings.extend(interchange::export_lottie(&scene, out)?),
        _ => bail!("unsupported output extension"),
    }
    Ok(json!({"outputPath":out,"warnings":warnings}))
}
fn bench(layers: u32, frames: u32, width: u32, height: u32) -> Result<Value> {
    ensure!(
        layers > 0 && frames > 0 && width >= 16 && height >= 16,
        "need positive counts and at least 16x16"
    );
    let mut scene = SceneIr::new_default("OurVideo Benchmark");
    let comp = scene.active_comp_mut()?;
    comp.width = width;
    comp.height = height;
    comp.duration_frames = i64::from(frames) + 1;
    comp.layers = (0..layers)
        .map(|i| {
            let k = (i + 1) as f32 / layers as f32;
            let mut l = Layer::new_solid(
                format!("solid-{i}"),
                "Benchmark",
                [k, 0.42, 1. - k, 0.4],
                comp.duration_frames,
                width,
                height,
            );
            l.transform.rotation.expression = Some(format!("frame * {}", 0.1 + k));
            l
        })
        .collect();
    let engine = RenderEngine::new(Default::default())?;
    let draw = |n| engine.render_frame(&scene, &scene.active_comp_id, n);
    draw(0)?;
    let mut times = Vec::with_capacity(frames as usize);
    for n in 1..=frames {
        let start = Instant::now();
        let image = draw(i64::from(n))?;
        times.push(start.elapsed().as_secs_f64() * 1000.);
        std::hint::black_box(image);
    }
    times.sort_unstable_by(f64::total_cmp);
    let percentile = |p: usize| times[(times.len() * p).div_ceil(100) - 1];
    Ok(json!({
        "layers": layers,
        "frames": frames,
        "width": width,
        "height": height,
        "gpu": engine.gpu_name(),
        "p50Ms": percentile(50),
        "p95Ms": percentile(95),
        "p99Ms": percentile(99),
        "avgMs": times.iter().sum::<f64>() / f64::from(frames),
        "minMs": times[0],
        "maxMs": times[times.len() - 1],
    }))
}
fn main() -> Result<()> {
    let result = match Cli::parse().cmd {
        Action::Render {
            project,
            out,
            comp,
            start,
            end,
            format,
            quality,
        } => {
            let s = interchange::load_ovproj(project)?;
            let c = s
                .compositions
                .get(comp.as_ref().unwrap_or(&s.active_comp_id))
                .context("unknown composition")?;
            server::render(
                &s,
                c,
                false,
                &json!({"outputPath":out,"start":start,"end":end.unwrap_or(c.duration_frames),"format":format,"quality":quality}),
            )?
        }
        Action::Preview {
            project,
            out,
            frames,
            cell_size,
        } => {
            let s = interchange::load_ovproj(project)?;
            server::render(
                &s,
                s.active_comp()?,
                true,
                &json!({"frames":frames,"outputPath":out,"cellSize":cell_size}),
            )?
        }
        Action::Convert { input, out } => convert(&input, &out)?,
        Action::ReverseAnalyze { video, out } => {
            let report =
                reverse::analyze_reference_video(&video, &server::cache().join("reverse"))?;
            fs::write(out, serde_json::to_vec_pretty(&report)?)?;
            json!(report)
        }
        Action::ReverseDiff {
            reference,
            rendered,
            out,
            report,
            frames,
        } => {
            let diff = reverse::diff_rendered_vs_reference(&reference, &rendered, &frames, &out)?;
            if let Some(report) = report {
                fs::write(report, serde_json::to_vec_pretty(&diff)?)?;
            }
            json!(diff)
        }
        Action::Lint { project } => {
            let s = interchange::load_ovproj(project)?;
            json!(linter::lint(&s, s.active_comp()?, false))
        }
        Action::Control {
            port,
            method,
            params,
        } => server::control(port, &method, serde_json::from_str(&params)?)?,
        Action::Bench {
            layers,
            frames,
            width,
            height,
        } => bench(layers, frames, width, height)?,
    };
    let mut out = io::stdout().lock();
    serde_json::to_writer_pretty(&mut out, &result)?;
    writeln!(out)?;
    Ok(())
}
