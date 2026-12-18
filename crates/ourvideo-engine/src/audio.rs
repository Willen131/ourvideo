use crate::*;
use std::process::Command;
fn sample(frame: i64, rate: u32, fps: FrameRate) -> i128 {
    (frame as i128 * rate as i128 * fps.den as i128).div_euclid(fps.num as i128)
}
#[derive(Default)]
pub(crate) struct AudioCache {
    entries: std::collections::VecDeque<((PathBuf, Option<String>, u32, u64), Arc<Vec<f32>>)>,
    bytes: usize,
}
impl AudioCache {
    fn load(&mut self, a: &MediaAsset, rate: u32, block: u64) -> Result<Arc<Vec<f32>>> {
        let key = (
            media_path::resolve(Path::new(&a.path))?,
            a.content_hash.clone(),
            rate,
            block,
        );
        if let Some(i) = self.entries.iter().position(|(k, _)| k == &key) {
            let (_, f) = self.entries.remove(i).unwrap();
            self.entries.push_back((key, f.clone()));
            return Ok(f);
        }
        // Decode bounded eight-second windows, including for very long media.
        let out = Command::new("ffmpeg")
            .args([
                "-nostdin",
                "-v",
                "error",
                "-protocol_whitelist",
                "file",
                "-ss",
                &(block * 8).to_string(),
                "-i",
            ])
            .arg(&key.0)
            .args([
                "-vn",
                "-t",
                "8",
                "-ac",
                "2",
                "-ar",
                &rate.to_string(),
                "-f",
                "f32le",
                "pipe:1",
            ])
            .output()?;
        if !out.status.success() || out.stdout.len() % 8 != 0 {
            return Err(err(format!("audio decode {}", a.name)));
        }
        let f = Arc::new(
            out.stdout
                .chunks_exact(4)
                .map(|b| f32::from_le_bytes(b.try_into().unwrap()))
                .collect::<Vec<_>>(),
        );
        let len = f.capacity() * 4;
        if len <= 128 << 20 {
            while self.bytes + len > 128 << 20 || self.entries.len() >= 64 {
                if let Some((_, v)) = self.entries.pop_front() {
                    self.bytes -= v.capacity() * 4
                } else {
                    break;
                }
            }
            self.bytes += len;
            self.entries.push_back((key, f.clone()));
        }
        Ok(f)
    }
}
impl RenderEngine {
    pub fn mix_audio_frame(&self, s: &SceneIr, id: &str, frame: i64, rate: u32) -> Vec<f32> {
        let Ok(c) = scene_render::comp(s, id) else {
            return vec![];
        };
        self.mix(s, c, frame, rate, false).unwrap_or_default()
    }
    pub(crate) fn mix(
        &self,
        s: &SceneIr,
        c: &Composition,
        frame: i64,
        rate: u32,
        strict: bool,
    ) -> Result<Vec<f32>> {
        if rate == 0 || rate > 768000 {
            return Err(err("audio sample rate"));
        }
        let start = sample(frame, rate, c.fps);
        let count = sample(
            frame.checked_add(1).ok_or_else(|| err("audio time"))?,
            rate,
            c.fps,
        ) - start;
        if count > 4_000_000 {
            return Err(err("too many samples per frame"));
        }
        let mut out = vec![0.; count as usize * 2];
        for clip in &c.audio_tracks {
            if clip.muted || frame < clip.in_frame || frame >= clip.out_frame {
                continue;
            }
            let gain = 10f32.powf(clip.gain_db.clamp(-160., 48.) / 20.);
            let offset = start - sample(clip.start_frame, rate, c.fps);
            let mut cursor = (-offset).clamp(0, count) as usize;
            let span = rate as usize * 8;
            while cursor < count as usize {
                let pos =
                    usize::try_from(offset + cursor as i128).map_err(|_| err("audio offset"))?;
                let block = (pos / span) as u64;
                let data = s
                    .assets
                    .get(&clip.asset_id)
                    .ok_or_else(|| err("missing audio asset"))
                    .and_then(|a| self.audio.lock().load(a, rate, block));
                let input = match data {
                    Ok(v) => v,
                    Err(e) if strict => return Err(e),
                    Err(_) => break,
                };
                let index = pos % span;
                if index * 2 >= input.len() {
                    break;
                }
                let n = (span - index)
                    .min(count as usize - cursor)
                    .min(input.len() / 2 - index);
                for (q, v) in out[2 * cursor..]
                    .iter_mut()
                    .zip(&input[2 * index..2 * (index + n)])
                {
                    *q += v * gain
                }
                cursor += n;
            }
        }
        for v in &mut out {
            *v = if v.is_finite() { v.clamp(-1., 1.) } else { 0. }
        }
        Ok(out)
    }
}
