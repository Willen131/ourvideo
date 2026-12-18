//! Exact frame indices are decoded in display order, without fps resampling.
use anyhow::{Context, Result, ensure};
use image::{RgbImage, imageops};
use ourvideo_core::FrameRate;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    io::{Read, Write},
    path::Path,
    process::{Child, Command, Stdio},
};

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VideoAnalysis {
    pub width: u32,
    pub height: u32,
    pub fps: FrameRate,
    pub frame_count: i64,
    pub duration_seconds: f64,
    pub cut_frames: Vec<i64>,
    pub beat_frames: Vec<i64>,
    pub text_ink: Vec<Ink>,
}
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Ink {
    pub frame: i64,
    pub x: u32,
    pub y: u32,
    pub w: u32,
    pub h: u32,
    pub cap_height_px: u32,
    pub font_size_px: f64,
    pub stroke_weight_ratio: f64,
    pub foreground: String,
    pub background: String,
}

fn probe(path: &Path) -> Result<(VideoAnalysis, Option<f64>)> {
    ensure!(path.is_file(), "missing video {}", path.display());
    let out = Command::new("ffprobe")
        .args([
            "-v",
            "error",
            "-show_streams",
            "-show_format",
            "-of",
            "json",
            "-i",
        ])
        .arg(std::path::absolute(path)?)
        .output()?;
    ensure!(
        out.status.success(),
        "ffprobe: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let data: Value = serde_json::from_slice(&out.stdout)?;
    let streams = data["streams"].as_array().context("no streams")?;
    let stream = |kind: &str| streams.iter().find(|s| s["codec_type"] == kind);
    let v = stream("video").context("no video")?;
    let seconds = |s: &Value| s.as_str()?.parse::<f64>().ok();
    let offset = stream("audio").map(|a| {
        seconds(&a["start_time"]).unwrap_or_default()
            - seconds(&v["start_time"]).unwrap_or_default()
    });
    let fps = ["avg_frame_rate", "r_frame_rate"]
        .iter()
        .find_map(|k| {
            let (n, d) = v[*k].as_str()?.split_once('/')?;
            FrameRate::new(n.parse().ok()?, d.parse().ok()?).ok()
        })
        .context("missing frame rate")?;
    let count = if let Some(n) = v["nb_frames"].as_str().and_then(|s| s.parse().ok()) {
        n
    } else {
        let out = Command::new("ffprobe")
            .args([
                "-v",
                "error",
                "-select_streams",
                "v:0",
                "-count_frames",
                "-show_entries",
                "stream=nb_read_frames",
                "-of",
                "csv=p=0",
                "-i",
            ])
            .arg(std::path::absolute(path)?)
            .output()?;
        std::str::from_utf8(&out.stdout)?.trim().parse()?
    };
    let width: u32 = u32::deserialize(&v["width"])?;
    let height: u32 = u32::deserialize(&v["height"])?;
    ensure!(
        count > 0 && (1..=67108864).contains(&(width as u64 * height as u64)),
        "invalid video dimensions or length"
    );
    Ok((
        VideoAnalysis {
            width,
            height,
            fps,
            frame_count: count,
            duration_seconds: seconds(&v["duration"])
                .or_else(|| seconds(&data["format"]["duration"]))
                .unwrap_or(fps.frame_to_seconds(count)),
            cut_frames: vec![],
            beat_frames: vec![],
            text_ink: vec![],
        },
        offset,
    ))
}
fn ffmpeg() -> Command {
    let mut c = Command::new("ffmpeg");
    c.args(["-nostdin", "-loglevel", "error"]);
    c
}
struct Decoder(Child);
impl Drop for Decoder {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}
impl Decoder {
    fn open(path: &Path, frames: &[i64]) -> Result<Self> {
        let mut c = ffmpeg();
        c.args(["-noautorotate", "-i"])
            .arg(std::path::absolute(path)?)
            .args(["-map", "0:v:0"]);
        if !frames.is_empty() {
            let select = frames
                .iter()
                .map(|n| format!("eq(n\\,{n})"))
                .collect::<Vec<_>>()
                .join("+");
            c.args([
                "-vf",
                &format!("select={select}"),
                "-frames:v",
                &frames.len().to_string(),
            ]);
        }
        Ok(Self(
            c.args([
                "-fps_mode",
                "passthrough",
                "-f",
                "rawvideo",
                "-pix_fmt",
                "rgb24",
                "pipe:1",
            ])
            .stdout(Stdio::piped())
            .spawn()?,
        ))
    }
    fn read(&mut self, im: &mut RgbImage) -> Result<()> {
        self.0
            .stdout
            .as_mut()
            .unwrap()
            .read_exact(im.as_mut())
            .context("incomplete decoded frame")
    }
}
fn luma(p: &[u8]) -> u8 {
    ((77 * p[0] as u32 + 150 * p[1] as u32 + 29 * p[2] as u32) >> 8) as u8
}
fn hex(p: &[u8]) -> String {
    format!("#{:02X}{:02X}{:02X}", p[0], p[1], p[2])
}
fn dominant(colors: impl Iterator<Item = [u8; 3]>) -> [u8; 3] {
    let mut bins = vec![[0u64; 4]; 4096];
    for p in colors {
        let b = &mut bins
            [((p[0] as usize >> 4) << 8) + ((p[1] as usize >> 4) << 4) + (p[2] as usize >> 4)];
        b[3] += 1;
        for i in 0..3 {
            b[i] += p[i] as u64;
        }
    }
    let b = bins.iter().max_by_key(|b| b[3]).unwrap();
    std::array::from_fn(|i| (b[i] / b[3].max(1)) as u8)
}
fn measure(im: &RgbImage, frame: i64, out: &mut Vec<Ink>) {
    let (w, h) = im.dimensions();
    let bg = dominant(im.pixels().step_by(7).map(|p| p.0));
    let lum = luma(&bg);
    let ink = |x, y| luma(&im.get_pixel(x, y).0).abs_diff(lum) > 72;
    let mut top = None;
    for y in 0..=h {
        let active = y < h && (0..w).filter(|&x| ink(x, y)).take(3).count() >= 3;
        if active {
            top.get_or_insert(y);
            continue;
        }
        let Some(t) = top.take() else { continue };
        let height = y - t;
        if height < 5 || height > h * 3 / 4 {
            continue;
        }
        let mut runs = vec![];
        for row in t..y {
            let mut start = None;
            for x in 0..=w {
                if x < w && ink(x, row) {
                    start.get_or_insert(x);
                } else if let Some(s) = start.take() {
                    runs.push((s, x, row));
                }
            }
        }
        let left = runs.iter().map(|r| r.0).min().unwrap();
        let right = runs.iter().map(|r| r.1).max().unwrap();
        let count: u64 = runs.iter().map(|r| (r.1 - r.0) as u64).sum();
        if right - left < height / 3 || count as f64 > 0.85 * (right - left) as f64 * height as f64
        {
            continue;
        }
        runs.sort_unstable_by_key(|r| r.1 - r.0);
        let (a, b, _) = runs[runs.len() / 2];
        let fg = dominant(
            runs.iter()
                .flat_map(|&(a, b, y)| (a..b).map(move |x| im.get_pixel(x, y).0)),
        );
        out.push(Ink {
            frame,
            x: left,
            y: t,
            w: right - left,
            h: height,
            cap_height_px: height,
            font_size_px: height as f64 / 0.72,
            stroke_weight_ratio: (b - a) as f64 / height as f64,
            foreground: hex(&fg),
            background: hex(&bg),
        });
    }
}

// Positive short-time energy flux in low and high bands, 5 ms hop.
fn beats(path: &Path, offset: f64, info: &VideoAnalysis) -> Result<Vec<i64>> {
    let mut child = Decoder(
        ffmpeg()
            .arg("-i")
            .arg(std::path::absolute(path)?)
            .args([
                "-map", "0:a:0", "-ac", "1", "-ar", "16000", "-f", "s16le", "pipe:1",
            ])
            .stdout(Stdio::piped())
            .spawn()?,
    );
    let mut buf = [0; 160];
    let mut flux = vec![];
    let mut prev = [0.0; 2];
    let mut low = 0.;
    let mut pcm = std::io::BufReader::new(child.0.stdout.take().unwrap());
    while pcm.read_exact(&mut buf).is_ok() {
        let mut e = [0f64; 2];
        for p in buf.chunks_exact(2) {
            let x = i16::from_le_bytes([p[0], p[1]]) as f64 / 32768.;
            low += 0.18 * (x - low);
            e[0] += low * low;
            e[1] += (x - low).powi(2);
        }
        let energy = e.map(|x| (x / 80.).sqrt());
        flux.push((energy[0] - prev[0]).max(0.) + (energy[1] - prev[1]).max(0.));
        prev = energy;
    }
    ensure!(child.0.wait()?.success(), "audio decode failed");
    let mut result = vec![];
    let peak = flux.iter().copied().fold(0f64, f64::max);
    for (i, &x) in flux.iter().enumerate() {
        let win = &flux[i.saturating_sub(24)..(i + 25).min(flux.len())];
        if x > 0.003f64.max(peak * 0.1)
            && x > 3. * win.iter().sum::<f64>() / win.len() as f64
            && win.iter().all(|&v| v <= x)
        {
            let f = info.fps.seconds_to_frame(offset + i as f64 / 200.);
            if (0..info.frame_count).contains(&f)
                && result
                    .last()
                    .is_none_or(|&n| f - n >= info.fps.seconds_to_frame(0.14).max(1))
            {
                result.push(f);
            }
        }
    }
    Ok(result)
}

pub fn analyze_reference_video(video_path: &Path, work_dir: &Path) -> Result<VideoAnalysis> {
    std::fs::create_dir_all(work_dir)?;
    let (mut v, audio) = probe(video_path)?;
    let mut decoder = Decoder::open(video_path, &[])?;
    let mut im = RgbImage::new(v.width, v.height);
    let mut prev = Vec::<[u8; 3]>::new();
    let mut old = [0i64; 64];
    let stride = (v.width.min(v.height) / 160).max(1) as usize;
    for n in 0..v.frame_count {
        decoder.read(&mut im)?;
        let mut hist = [0i64; 64];
        let mut delta = 0u64;
        let mut i = 0;
        for row in im.rows().step_by(stride) {
            for p in row.step_by(stride) {
                for (k, c) in [p[0], p[1], p[2], luma(&p.0)].iter().enumerate() {
                    hist[16 * k + (*c >> 4) as usize] += 1;
                }
                if n == 0 {
                    prev.push(p.0);
                } else {
                    for k in 0..3 {
                        delta += prev[i][k].abs_diff(p[k]) as u64;
                    }
                    prev[i] = p.0;
                }
                i += 1;
            }
        }
        let mae = delta as f64 / (765. * i as f64);
        let distance = hist
            .iter()
            .zip(old)
            .map(|(x, y)| (x - y).abs())
            .sum::<i64>() as f64
            / (8. * i as f64);
        let cut = mae > 0.34 || (distance > 0.22 && mae > 0.07);
        if cut {
            v.cut_frames.push(n);
        }
        if cut || n % v.fps.seconds_to_frame(0.5).max(1) == 0 {
            measure(&im, n, &mut v.text_ink);
        }
        old = hist;
    }
    drop(decoder);
    if let Some(offset) = audio {
        v.beat_frames = beats(video_path, offset, &v)?;
    }
    Ok(v)
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FrameDiffReport {
    pub frames: Vec<FrameDiff>,
    pub worst_frames: Vec<i64>,
    pub contact_sheet: String,
    pub mean_mae: f64,
    pub mean_psnr_db: f64,
    pub mean_ssim: f64,
}
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FrameDiff {
    pub frame: i64,
    pub mae: f64,
    pub rmse: f64,
    pub psnr_db: f64,
    pub ssim: f64,
    pub region_mae: [[f64; 8]; 6],
}
fn compare(frame: i64, a: &RgbImage, b: &RgbImage) -> (FrameDiff, RgbImage) {
    let (w, h) = a.dimensions();
    let mut diff = RgbImage::new(w, h);
    let mut region_mae = [[0.; 8]; 6];
    let mut counts = [[0u64; 8]; 6];
    let (mut sum, mut squares, mut ssim, mut blocks) = (0u64, 0u64, 0., 0.);
    // Mean local SSIM on non-overlapping 8x8 luminance windows.
    for top in (0..h).step_by(8) {
        for left in (0..w).step_by(8) {
            let (mut sx, mut sy, mut xx, mut yy, mut xy, mut n) = (0., 0., 0., 0., 0., 0.);
            for y in top..(top + 8).min(h) {
                for x in left..(left + 8).min(w) {
                    let (p, q) = (a.get_pixel(x, y), b.get_pixel(x, y));
                    let (r, c) = ((y * 6 / h) as usize, (x * 8 / w) as usize);
                    let d = diff.get_pixel_mut(x, y);
                    for k in 0..3 {
                        let err = p[k].abs_diff(q[k]) as u64;
                        d[k] = (err * 4).min(255) as u8;
                        sum += err;
                        squares += err * err;
                        region_mae[r][c] += err as f64;
                        counts[r][c] += 1;
                    }
                    let (u, v) = (luma(&p.0) as f64, luma(&q.0) as f64);
                    sx += u;
                    sy += v;
                    xx += u * u;
                    yy += v * v;
                    xy += u * v;
                    n += 1.;
                }
            }
            let (u, v) = (sx / n, sy / n);
            ssim += (2. * u * v + 6.5025) * (2. * (xy / n - u * v) + 58.5225)
                / ((u * u + v * v + 6.5025) * ((xx + yy) / n - u * u - v * v + 58.5225));
            blocks += 1.;
        }
    }
    for r in 0..6 {
        for c in 0..8 {
            region_mae[r][c] /= counts[r][c].max(1) as f64;
        }
    }
    let len = a.as_raw().len() as f64;
    let rmse = (squares as f64 / len).sqrt();
    // JSON has no infinity. Use 120 dB for identical samples.
    let psnr_db = (20. * (255. / rmse).log10()).min(120.);
    (
        FrameDiff {
            frame,
            mae: sum as f64 / len,
            rmse,
            psnr_db,
            ssim: (ssim / blocks).clamp(-1., 1.),
            region_mae,
        },
        diff,
    )
}
fn label_sheet(im: RgbImage, filters: Vec<String>, out: &Path) -> Result<()> {
    if let Some(parent) = out.parent() {
        std::fs::create_dir_all(parent)
            .with_context(|| format!("creating output directory {}", parent.display()))?;
    }
    let mut child = Decoder(
        ffmpeg()
            .args([
                "-f",
                "rawvideo",
                "-pix_fmt",
                "rgb24",
                "-video_size",
                &format!("{}x{}", im.width(), im.height()),
                "-i",
                "pipe:0",
                "-vf",
                &filters.join(","),
                "-frames:v",
                "1",
                "-c:v",
                "png",
                "-f",
                "image2",
                "-update",
                "1",
                "-y",
            ])
            .arg(std::path::absolute(out)?)
            .stdin(Stdio::piped())
            .spawn()?,
    );
    child.0.stdin.take().unwrap().write_all(im.as_raw())?;
    ensure!(
        child.0.wait()?.success(),
        "ffmpeg failed to write contact sheet {}",
        out.display()
    );
    Ok(())
}
pub fn diff_rendered_vs_reference(
    reference: &Path,
    rendered: &Path,
    sample_frames: &[i64],
    out: &Path,
) -> Result<FrameDiffReport> {
    let (v, _) = probe(reference)?;
    let (w, h) = (v.width, v.height);
    let mut frames = if sample_frames.is_empty() {
        (0..8).map(|i| i * (v.frame_count - 1) / 7).collect()
    } else {
        sample_frames.to_vec()
    };
    frames.sort_unstable();
    frames.dedup();
    ensure!(
        frames.len() <= 64 && frames.iter().all(|&f| (0..v.frame_count).contains(&f)),
        "expected up to 64 valid frame indices"
    );
    let mut source = Decoder::open(reference, &frames)?;
    let project = if rendered
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("ovproj"))
    {
        let s = ourvideo_interchange::load_ovproj(rendered)?;
        let comp = s.active_comp()?;
        ensure!(
            (comp.width, comp.height) == (w, h) && frames.last().unwrap() < &comp.duration_frames,
            "composition dimensions or range mismatch"
        );
        Some((s, ourvideo_engine::RenderEngine::new(Default::default())?))
    } else {
        None
    };
    let mut video = if project.is_none() && !rendered.is_dir() {
        let (b, _) = probe(rendered)?;
        ensure!((b.width, b.height) == (w, h), "video dimensions mismatch");
        Some(Decoder::open(rendered, &frames)?)
    } else {
        None
    };
    let cw = w.clamp(480, 960);
    let ch = (h as u64 * cw as u64 / w as u64).clamp(1, 960) as u32;
    let cw = cw.min((w as u64 * ch as u64 / h as u64).max(1) as u32);
    let col = cw.max(480);
    let mut sheet = RgbImage::from_pixel(
        col * 3,
        (ch + 44) * frames.len() as u32,
        image::Rgb([16, 22, 32]),
    );
    let mut labels = Vec::with_capacity(3 * frames.len());
    let mut metrics = Vec::with_capacity(frames.len());
    let mut a = RgbImage::new(w, h);
    let mut b = RgbImage::new(w, h);
    for (i, &f) in frames.iter().enumerate() {
        source.read(&mut a)?;
        if let Some(d) = &mut video {
            d.read(&mut b)?;
        } else if let Some((s, e)) = &project {
            let buf = e.render_frame(s, &s.active_comp_id, f)?;
            for (p, r) in b.pixels_mut().zip(buf.to_straight_rgba8().chunks_exact(4)) {
                p.0.copy_from_slice(&r[..3]);
            }
        } else {
            let file = [
                format!("frame_{f:06}.png"),
                format!("{f:06}.png"),
                format!("{f}.png"),
            ]
            .into_iter()
            .map(|name| rendered.join(name))
            .find(|p| p.is_file())
            .with_context(|| format!("missing frame {f}"))?;
            b = image::open(file)?.into_rgb8();
            ensure!(b.dimensions() == (w, h), "frame {f} dimensions mismatch");
        }
        let (m, d) = compare(f, &a, &b);
        let y = i as u32 * (ch + 44);
        for (j, (im, title)) in [
            (&a, format!("REFERENCE    F{f}")),
            (&b, format!("OURVIDEO    MAE {:.3}", m.mae)),
            (&d, format!("DIFF x4    PSNR {:.2} dB", m.psnr_db)),
        ]
        .into_iter()
        .enumerate()
        {
            let x = j as u32 * col;
            imageops::replace(
                &mut sheet,
                &imageops::resize(im, cw, ch, imageops::FilterType::Triangle),
                (x + (col - cw) / 2).into(),
                (y + 44).into(),
            );
            let font = if Path::new("C:/Windows/Fonts/arial.ttf").is_file() {
                r"fontfile='C\:/Windows/Fonts/arial.ttf'"
            } else {
                "font=Sans"
            };
            labels.push(format!(
                "drawtext={font}:fontsize=21:fontcolor=white:x={}:y={}:text='{title}'",
                x + 14,
                y + 11
            ));
        }
        metrics.push(m);
    }
    label_sheet(sheet, labels, out)?;
    let mut worst = metrics.iter().collect::<Vec<_>>();
    worst.sort_by(|a, b| b.mae.total_cmp(&a.mae));
    let worst_frames = worst.iter().take(5).map(|m| m.frame).collect();
    let mean =
        |pick: fn(&FrameDiff) -> f64| metrics.iter().map(pick).sum::<f64>() / metrics.len() as f64;
    Ok(FrameDiffReport {
        mean_mae: mean(|m| m.mae),
        mean_psnr_db: mean(|m| m.psnr_db),
        mean_ssim: mean(|m| m.ssim),
        frames: metrics,
        worst_frames,
        contact_sheet: out.display().to_string(),
    })
}
