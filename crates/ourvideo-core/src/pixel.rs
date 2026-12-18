use crate::scene::AlphaMode;
use serde::{Deserialize, Serialize};

/// Deterministic RGBA frame buffer stored in **premultiplied** RGBA8 or RGBA32F.
#[derive(Debug, Clone)]
pub struct FrameBuffer {
    pub width: u32,
    pub height: u32,
    pub alpha_mode: AlphaMode,
    /// Tightly packed RGBA8 premultiplied pixels (`width * height * 4` bytes).
    pub rgba8: Vec<u8>,
}

impl FrameBuffer {
    pub fn new_empty(width: u32, height: u32) -> Self {
        Self {
            width,
            height,
            alpha_mode: AlphaMode::Premultiplied,
            rgba8: vec![0u8; (width as usize) * (height as usize) * 4],
        }
    }

    pub fn from_solid(width: u32, height: u32, rgba_straight: [f32; 4]) -> Self {
        let a = rgba_straight[3].clamp(0.0, 1.0);
        let pr = (rgba_straight[0].clamp(0.0, 1.0) * a * 255.0).round() as u8;
        let pg = (rgba_straight[1].clamp(0.0, 1.0) * a * 255.0).round() as u8;
        let pb = (rgba_straight[2].clamp(0.0, 1.0) * a * 255.0).round() as u8;
        let pa = (a * 255.0).round() as u8;
        let count = (width as usize) * (height as usize);
        let mut rgba8 = Vec::with_capacity(count * 4);
        for _ in 0..count {
            rgba8.extend_from_slice(&[pr, pg, pb, pa]);
        }
        Self {
            width,
            height,
            alpha_mode: AlphaMode::Premultiplied,
            rgba8,
        }
    }

    /// Convert premultiplied RGBA8 to premultiplied RGBA32F (for C++ OFX bridge).
    pub fn to_rgba32f_premult(&self) -> Vec<f32> {
        let mut out = Vec::with_capacity(self.rgba8.len());
        for &b in &self.rgba8 {
            out.push(b as f32 / 255.0);
        }
        out
    }

    /// Convert premultiplied RGBA32F back into premultiplied RGBA8.
    pub fn from_rgba32f_premult(width: u32, height: u32, data: &[f32]) -> Self {
        let mut rgba8 = Vec::with_capacity(data.len());
        for px in data.chunks_exact(4) {
            let a = px[3].clamp(0.0, 1.0);
            // Enforce premultiplied invariant: rgb <= a to guarantee zero bright halo artifacts
            let r = px[0].clamp(0.0, a);
            let g = px[1].clamp(0.0, a);
            let b = px[2].clamp(0.0, a);
            rgba8.push((r * 255.0).round() as u8);
            rgba8.push((g * 255.0).round() as u8);
            rgba8.push((b * 255.0).round() as u8);
            rgba8.push((a * 255.0).round() as u8);
        }
        Self {
            width,
            height,
            alpha_mode: AlphaMode::Premultiplied,
            rgba8,
        }
    }

    /// Convert premultiplied RGBA8 to straight RGBA8 for PNG disk encoding (zero black/white fringe).
    pub fn to_straight_rgba8(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(self.rgba8.len());
        for px in self.rgba8.chunks_exact(4) {
            let a = px[3];
            if a == 0 {
                out.extend_from_slice(&[0, 0, 0, 0]);
            } else if a == 255 {
                out.extend_from_slice(px);
            } else {
                let af = a as f32 / 255.0;
                let r = ((px[0] as f32 / 255.0) / af).clamp(0.0, 1.0);
                let g = ((px[1] as f32 / 255.0) / af).clamp(0.0, 1.0);
                let b = ((px[2] as f32 / 255.0) / af).clamp(0.0, 1.0);
                out.push((r * 255.0).round() as u8);
                out.push((g * 255.0).round() as u8);
                out.push((b * 255.0).round() as u8);
                out.push(a);
            }
        }
        out
    }

    /// Convert straight RGBA8 (e.g. PNG decoded pixels) to premultiplied RGBA8.
    pub fn from_straight_rgba8(width: u32, height: u32, straight: &[u8]) -> Self {
        let mut rgba8 = Vec::with_capacity(straight.len());
        for px in straight.chunks_exact(4) {
            let a = px[3] as f32 / 255.0;
            rgba8.push(((px[0] as f32) * a).round() as u8);
            rgba8.push(((px[1] as f32) * a).round() as u8);
            rgba8.push(((px[2] as f32) * a).round() as u8);
            rgba8.push(px[3]);
        }
        Self {
            width,
            height,
            alpha_mode: AlphaMode::Premultiplied,
            rgba8,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ContactSheetOutput {
    pub width: u32,
    pub height: u32,
    pub cols: u32,
    pub rows: u32,
    pub cell_width: u32,
    pub cell_height: u32,
    pub frames: Vec<i64>,
    pub output_path: Option<String>,
    #[serde(skip)]
    pub png_bytes: Vec<u8>,
}
