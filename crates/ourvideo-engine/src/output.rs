use crate::*;
use image::{ImageEncoder, RgbaImage};
use std::{
    fs,
    io::Write,
    process::{Command, Stdio},
};

fn stamp(sheet: &mut RgbaImage, x: u32, y: u32, w: u32, h: u32, frame: i64, fps: FrameRate) {
    const FONT: [[u8; 6]; 13] = [
        [6, 9, 9, 9, 9, 6],
        [2, 6, 2, 2, 2, 7],
        [14, 1, 1, 6, 8, 15],
        [14, 1, 6, 1, 1, 14],
        [2, 6, 10, 15, 2, 2],
        [15, 8, 14, 1, 1, 14],
        [6, 8, 14, 9, 9, 6],
        [15, 1, 2, 2, 4, 4],
        [6, 9, 6, 9, 9, 6],
        [6, 9, 9, 7, 1, 6],
        [0, 2, 0, 0, 2, 0],
        [0, 0, 15, 0, 0, 0],
        [15, 8, 14, 8, 8, 8],
    ];
    let rate = (fps.to_f64().round() as u64).max(1);
    let n = frame.unsigned_abs();
    let sec = n / rate;
    // Keep total hours unwrapped for timelines longer than a day.
    let clock =
        chrono::NaiveTime::from_num_seconds_from_midnight_opt((sec % 3600) as u32, 0).unwrap();
    let full = format!(
        "{:02}:{}:{:02} F{}",
        sec / 3600,
        clock.format("%M:%S"),
        n % rate,
        frame
    );
    let label = if full.len() as u32 * 5 + 3 <= w {
        full
    } else {
        format!("F{frame}")
    };
    let scale = (w / (label.len() as u32 * 5 + 3)).min(h / 9).clamp(1, 3);
    let height = (8 * scale).min(h);
    let width = ((label.len() as u32 * 5 + 3) * scale).min(w);
    for j in 0..height {
        for i in 0..width {
            let (u, v) = (i / scale, j / scale);
            let ch = label
                .as_bytes()
                .get((u.saturating_sub(2) / 5) as usize)
                .copied();
            let idx = match ch {
                Some(c @ b'0'..=b'9') => Some((c - b'0') as usize),
                Some(b':') => Some(10),
                Some(b'-') => Some(11),
                Some(b'F') => Some(12),
                _ => None,
            };
            let on = u >= 2
                && (1..=6).contains(&v)
                && (u - 2) % 5 < 4
                && idx.is_some_and(|k| FONT[k][v as usize - 1] & (8 >> ((u - 2) % 5)) != 0);
            sheet.put_pixel(
                x + i,
                y + h - height + j,
                image::Rgba(if on { [255; 4] } else { [12, 14, 17, 255] }),
            )
        }
    }
}
struct Temp(PathBuf);
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}
impl RenderEngine {
    pub fn render_contact_sheet(
        &self,
        s: &SceneIr,
        id: &str,
        frames: &[i64],
        cell_width: u32,
    ) -> Result<ContactSheetOutput> {
        if !(1..=64).contains(&frames.len()) || cell_width == 0 || cell_width > 8192 {
            return Err(err("invalid sheet dimensions or count"));
        }
        let c = scene_render::comp(s, id)?;
        let cell_height = ((cell_width as u64 * c.height as u64 + c.width as u64 / 2)
            / c.width as u64)
            .max(1) as u32;
        let cols = (frames.len() as f64).sqrt().ceil() as u32;
        let rows = (frames.len() as u32).div_ceil(cols);
        let (width, height) = (cols * cell_width, rows * cell_height);
        bytes(width, height)?;
        let mut sheet = RgbaImage::new(width, height);
        for (i, &frame) in frames.iter().enumerate() {
            let f = self.render_frame(s, id, frame)?;
            let img = RgbaImage::from_raw(f.width, f.height, f.rgba8)
                .ok_or_else(|| err("sheet frame"))?;
            let thumb = image::imageops::resize(
                &img,
                cell_width,
                cell_height,
                image::imageops::FilterType::Triangle,
            );
            let (x, y) = (i as u32 % cols * cell_width, i as u32 / cols * cell_height);
            image::imageops::replace(&mut sheet, &thumb, x.into(), y.into());
            stamp(&mut sheet, x, y, cell_width, cell_height, frame, c.fps);
        }
        let f = FrameBuffer {
            width,
            height,
            alpha_mode: AlphaMode::Premultiplied,
            rgba8: sheet.into_raw(),
        };
        let mut png_bytes = Vec::new();
        image::codecs::png::PngEncoder::new(&mut png_bytes)
            .write_image(
                &f.to_straight_rgba8(),
                width,
                height,
                image::ExtendedColorType::Rgba8,
            )
            .map_err(|e| err(e.to_string()))?;
        Ok(ContactSheetOutput {
            width,
            height,
            cols,
            rows,
            cell_width,
            cell_height,
            frames: frames.to_vec(),
            output_path: None,
            png_bytes,
        })
    }
    /// Export the half-open interval [start, end). MP4 flattens transparency onto black.
    pub fn export_mp4(
        &self,
        s: &SceneIr,
        id: &str,
        start: i64,
        end: i64,
        path: &Path,
    ) -> Result<()> {
        self.export(s, id, start..end, path, false)
    }
    /// Write straight-alpha frame_000000.png, frame_000001.png, ... to a directory.
    pub fn export_png_sequence(
        &self,
        s: &SceneIr,
        id: &str,
        start: i64,
        end: i64,
        dir: &Path,
    ) -> Result<()> {
        self.export(s, id, start..end, dir, true)
    }
    fn export(
        &self,
        s: &SceneIr,
        id: &str,
        frames: std::ops::Range<i64>,
        path: &Path,
        png: bool,
    ) -> Result<()> {
        let c = scene_render::comp(s, id)?;
        if frames.is_empty() {
            return Err(err("empty export interval"));
        }
        let path = media_path::destination(path)?;
        let mut cmd = Command::new("ffmpeg");
        cmd.args([
            "-nostdin",
            "-v",
            "error",
            "-y",
            "-f",
            "rawvideo",
            "-pix_fmt",
            "rgba",
            "-video_size",
            &format!("{}x{}", c.width, c.height),
            "-framerate",
            &format!("{}/{}", c.fps.num, c.fps.den),
            "-i",
            "pipe:0",
        ]);
        let mut audio = None;
        if !png && c.audio_tracks.iter().any(|a| !a.muted) {
            fs::create_dir_all(cache_dir())?;
            let tmp = cache_dir().join(format!("mix-{}.pcm", generate_random_hex_token(12)));
            let mut file = fs::File::create_new(&tmp)?;
            audio = Some(Temp(tmp.clone()));
            for frame in frames.clone() {
                file.write_all(bytemuck::cast_slice(&self.mix(s, c, frame, 48000, true)?))?
            }
            cmd.args(["-f", "f32le", "-ar", "48000", "-ac", "2", "-i"])
                .arg(tmp)
                .args(["-c:a", "aac"]);
        }
        if png {
            fs::create_dir_all(&path)?;
            cmd.args(["-c:v", "png", "-start_number", "0", "-f", "image2"])
                .arg(path.join("frame_%06d.png"));
        } else {
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent)?
            }
            cmd.args([
                "-vf",
                "pad=ceil(iw/2)*2:ceil(ih/2)*2",
                "-c:v",
                "libx264",
                "-pix_fmt",
                "yuv420p",
                "-movflags",
                "+faststart",
                "-f",
                "mp4",
            ])
            .arg(path);
        }
        let mut child = cmd
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()?;
        let mut pipe = child.stdin.take().unwrap();
        let stderr = child.stderr.take().unwrap();
        let diagnostics = std::thread::spawn(move || {
            use std::io::Read;
            let mut msg = Vec::new();
            let mut stream = stderr;
            let _ = stream.by_ref().take(65536).read_to_end(&mut msg);
            let _ = std::io::copy(&mut stream, &mut std::io::sink());
            msg
        });
        let result = frames.into_iter().try_for_each(|frame| -> Result<()> {
            let f = self.render_frame(s, id, frame)?;
            if png {
                pipe.write_all(&f.to_straight_rgba8())?
            } else {
                pipe.write_all(&f.rgba8)?
            }
            Ok(())
        });
        drop(pipe);
        if result.is_err() {
            let _ = child.kill();
        }
        let status = child.wait()?;
        let message = diagnostics.join().unwrap_or_default();
        drop(audio);
        if !status.success() && !message.is_empty() {
            return Err(err(String::from_utf8_lossy(&message)));
        }
        result?;
        if !status.success() {
            return Err(err(format!("ffmpeg {status}")));
        }
        Ok(())
    }
}
