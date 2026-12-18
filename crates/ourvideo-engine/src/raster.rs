use crate::*;
type Pt = [f32; 2];
fn flatten(v: &[MaskVertex]) -> Vec<Pt> {
    let mut out = Vec::new();
    for (a, b) in v.iter().zip(v.iter().cycle().skip(1)) {
        let steps = if a.out_handle == [0.; 2] && b.in_handle == [0.; 2] {
            1
        } else {
            24
        };
        for i in 0..steps {
            let t = i as f64 / steps as f64;
            let u = 1. - t;
            out.push(std::array::from_fn(|j| {
                (u * u * u * a.pos[j]
                    + 3. * u * u * t * (a.pos[j] + a.out_handle[j])
                    + 3. * u * t * t * (b.pos[j] + b.in_handle[j])
                    + t * t * t * b.pos[j]) as f32
            }))
        }
    }
    out
}
fn distance(poly: &[Pt], x: f32, y: f32) -> f32 {
    let mut inside = false;
    let mut d = f32::INFINITY;
    for (&[ax, ay], &[bx, by]) in poly.iter().zip(poly.iter().cycle().skip(1)) {
        let (u, v) = (bx - ax, by - ay);
        let (a, b) = (x - ax, y - ay);
        if (ay > y) != (by > y) && a < u * b / v {
            inside = !inside
        }
        let t = ((a * u + b * v) / (u * u + v * v).max(1e-10)).clamp(0., 1.);
        d = d.min((a - t * u).powi(2) + (b - t * v).powi(2));
    }
    if inside { -d.sqrt() } else { d.sqrt() }
}
pub fn mask((w, h): (u32, u32), masks: &[MaskPath], div: u32) -> FrameBuffer {
    let mut f = FrameBuffer::new_empty(w, h);
    let mut first = true;
    for m in masks
        .iter()
        .filter(|m| m.closed && m.mode != MaskMode::None && m.vertices.len() >= 3)
    {
        let mut poly = flatten(&m.vertices);
        for point in &mut poly {
            *point = point.map(|x| x / div as f32);
        }
        for (i, q) in f.rgba8.chunks_exact_mut(4).enumerate() {
            let x = (i % w as usize) as f32 + 0.5;
            let y = (i / w as usize) as f32 + 0.5;
            let a = (0.5 - distance(&poly, x, y) / (1. + 2. * m.feather_px.max(0.) / div as f32))
                .clamp(0., 1.);
            let a = (if m.inverted { 1. - a } else { a }) * m.opacity.clamp(0., 1.);
            let old = if first && m.mode != MaskMode::Add {
                1.
            } else {
                q[3] as f32 / 255.
            };
            let v = match m.mode {
                MaskMode::Subtract => old * (1. - a),
                MaskMode::Intersect => old * a,
                _ => old + (1. - old) * a,
            };
            q[3] = (v * 255.).round() as u8;
        }
        first = false;
    }
    if first {
        for a in f.rgba8.iter_mut().skip(3).step_by(4) {
            *a = 255
        }
    }
    f
}
fn paint(q: &mut [u8], c: [f32; 4], coverage: f32) {
    let a = c[3].clamp(0., 1.) * coverage.clamp(0., 1.);
    for i in 0..4 {
        let v = if i == 3 { 1. } else { c[i].clamp(0., 1.) };
        q[i] = (q[i] as f32 * (1. - a) + 255. * v * a).round() as u8
    }
}

// Symmetric crops keep the affine sampler's origin at the composition center,
// even for odd sizes. Masks and effects require the entire source canvas.
fn crop_axis(full: u32, half: f32) -> u32 {
    let trim = (full as f32 * 0.5 - half).max(0.) as u32;
    full - 2 * trim.min((full - 1) / 2)
}
pub fn layer_shape(size: (u32, u32), spec: &ShapeSpec, div: u32, crop: bool) -> FrameBuffer {
    let mut scaled;
    let s = if div == 1 {
        spec
    } else {
        scaled = spec.clone();
        scaled.size = spec.size.map(|v| v / div as f32);
        scaled.corner_radius /= div as f32;
        scaled.stroke_width /= div as f32;
        for v in &mut scaled.vertices {
            for p in [&mut v.pos, &mut v.in_handle, &mut v.out_handle] {
                *p = p.map(|x| x / div as f64);
            }
        }
        &scaled
    };
    let [a, b] = s.size.map(|v| v.abs() * 0.5);
    let ellipse = s.shape_kind == "ellipse" && a.min(b) >= 0.001;
    let (w, h) = if crop && !matches!(s.shape_kind.as_str(), "polygon" | "path") {
        let (x, y) = extents(s, a, b, ellipse);
        (crop_axis(size.0, x), crop_axis(size.1, y))
    } else {
        size
    };
    let mut f = FrameBuffer::new_empty(w, h);
    let center = [w as f32 * 0.5, h as f32 * 0.5];
    if ellipse {
        ellipse_rows(&mut f, s, center, a, b);
    } else {
        shape(&mut f, s, center, 0.);
    }
    f
}
fn extents(s: &ShapeSpec, a: f32, b: f32, ellipse: bool) -> (f32, f32) {
    let pad = 1. + s.stroke_width.max(0.) * 0.5;
    if ellipse {
        let k = 1. + pad / a.min(b);
        let bound = a.hypot(b) + s.stroke_width + 1.;
        ((a * k).min(bound), (b * k).min(bound))
    } else if s.shape_kind == "ellipse" {
        let bound = a.hypot(b) + s.stroke_width + 1.;
        (bound, bound)
    } else {
        (a + pad, b + pad)
    }
}

pub fn ellipse_sample(s: &ShapeSpec, x: f32, y: f32) -> [f32; 4] {
    let [a, b] = s.size.map(|v| v.abs() * 0.5);
    let d = ((x / a.max(0.001)).hypot(y / b.max(0.001)) - 1.) * a.min(b);
    let mut q = [0; 4];
    paint(&mut q, s.fill_rgba, 0.5 - d);
    if s.stroke_width > 0. {
        paint(&mut q, s.stroke_rgba, 0.5 + s.stroke_width * 0.5 - d.abs());
    }
    q.map(|v| v as f32 / 255.)
}

// On a blank raster, fill whole interior spans with a single premultiplied
// color. Keep the original SDF and rounding in the stroke/AA bands.
fn ellipse_rows(f: &mut FrameBuffer, s: &ShapeSpec, [cx, cy]: Pt, a: f32, b: f32) {
    let mut fill = [0; 4];
    paint(&mut fill, s.fill_rgba, 1.);
    let band = (1. + s.stroke_width.max(0.) * 0.5) / a.min(b);
    let outer = (1. + band).powi(2);
    let inner = (1. - band).max(0.).powi(2);
    let width = f.width as usize;
    for (j, row) in f.rgba8.chunks_exact_mut(width * 4).enumerate() {
        let y = (j as f32 + 0.5 - cy) / b;
        let yy = y * y;
        if yy >= outer {
            continue;
        }
        let range =
            |half: f32| ((cx - half) as usize).min(width)..((cx + half).ceil() as usize).min(width);
        let span = range(a * (outer - yy).sqrt() + 1.);
        let half = (a * (inner - yy).max(0.).sqrt() - 1.).max(0.);
        let core = if half < 1. {
            let mid = cx as usize;
            mid..mid
        } else {
            range(half)
        };
        if fill[3] != 0 {
            row[core.start * 4..core.end * 4]
                .as_chunks_mut::<4>()
                .0
                .fill(fill);
        }
        for i in (span.start..core.start).chain(core.end..span.end) {
            let x = (i as f32 + 0.5 - cx) / a;
            let d = (x.hypot(y) - 1.) * a.min(b);
            let q = &mut row[i * 4..i * 4 + 4];
            paint(q, s.fill_rgba, 0.5 - d);
            if s.stroke_width > 0. {
                paint(q, s.stroke_rgba, 0.5 + s.stroke_width * 0.5 - d.abs())
            }
        }
    }
}
pub fn shape(f: &mut FrameBuffer, s: &ShapeSpec, center: Pt, rotation: f32) {
    let [a, b] = s.size.map(|v| v.abs() * 0.5);
    let r = s.corner_radius.clamp(0., a.min(b));
    let poly = flatten(&s.vertices);
    let (sin, cos) = rotation.to_radians().sin_cos();
    let radius = if poly.is_empty() {
        a.hypot(b)
    } else {
        poly.iter().map(|p| p[0].hypot(p[1])).fold(0., f32::max)
    } + s.stroke_width
        + 1.;
    let [cx, cy] = center;
    let (rx, ry) = if rotation == 0. && !matches!(s.shape_kind.as_str(), "polygon" | "path") {
        extents(s, a, b, s.shape_kind == "ellipse" && a.min(b) >= 0.001)
    } else {
        (radius, radius)
    };
    for j in (cy - ry) as u32..((cy + ry).ceil() as u32).min(f.height) {
        for i in (cx - rx) as u32..((cx + rx).ceil() as u32).min(f.width) {
            let (u, v) = (i as f32 + 0.5 - cx, j as f32 + 0.5 - cy);
            let (x, y) = (cos * u + sin * v, cos * v - sin * u);
            let d = match s.shape_kind.as_str() {
                "ellipse" => ((x / a.max(0.001)).hypot(y / b.max(0.001)) - 1.) * a.min(b),
                "polygon" | "path" => distance(&poly, x, y),
                _ => {
                    let (x, y) = (x.abs() - a + r, y.abs() - b + r);
                    if x <= 0. || y <= 0. {
                        x.max(y) - r
                    } else {
                        x.hypot(y) - r
                    }
                }
            };
            let k = ((j * f.width + i) * 4) as usize;
            let q = &mut f.rgba8[k..k + 4];
            paint(q, s.fill_rgba, 0.5 - d);
            if s.stroke_width > 0. {
                paint(q, s.stroke_rgba, 0.5 + s.stroke_width * 0.5 - d.abs())
            }
        }
    }
}

#[cfg(windows)]
pub fn text(size: (u32, u32), t: &TextSpec, div: u32, crop: bool) -> Result<FrameBuffer> {
    use std::ffi::c_void;
    type H = *mut c_void;
    #[link(name = "gdi32")]
    unsafe extern "system" {
        fn CreateCompatibleDC(dc: H) -> H;
        fn DeleteDC(dc: H) -> i32;
        fn CreateDIBSection(
            dc: H,
            info: *const u32,
            usage: u32,
            p: *mut H,
            section: H,
            offset: u32,
        ) -> H;
        fn CreateFontW(
            h: i32,
            w: i32,
            e: i32,
            o: i32,
            weight: i32,
            i: u32,
            u: u32,
            s: u32,
            cs: u32,
            op: u32,
            cp: u32,
            q: u32,
            pf: u32,
            name: *const u16,
        ) -> H;
        fn SelectObject(dc: H, obj: H) -> H;
        fn SetBkMode(dc: H, mode: i32) -> i32;
        fn SetTextColor(dc: H, color: u32) -> u32;
        fn SetTextCharacterExtra(dc: H, extra: i32) -> i32;
        fn GetTextExtentPoint32W(dc: H, text: *const u16, n: i32, size: *mut i32) -> i32;
        fn TextOutW(dc: H, x: i32, y: i32, text: *const u16, n: i32) -> i32;
        fn GdiFlush() -> i32;
        fn DeleteObject(h: H) -> i32;
    }
    let font: Vec<_> = t.font_family.encode_utf16().chain([0]).collect();
    let (w, h) = (size.0 as i32, size.1 as i32);
    let font_size = t.font_size / div as f32;
    let null = std::ptr::null_mut();
    let mut data = null;
    // Top-down 32-bit DIB. Grayscale antialiasing supplies coverage, never subpixel color.
    unsafe {
        let dc = CreateCompatibleDC(null);
        if dc.is_null() {
            return Err(err("text DC"));
        }
        let mut bitmap = null;
        let font = CreateFontW(
            -(font_size.clamp(1., 16384.) as i32),
            0,
            0,
            0,
            t.font_weight as i32,
            0,
            0,
            0,
            1,
            0,
            0,
            4,
            0,
            font.as_ptr(),
        );
        let result = (|| {
            if font.is_null() || SelectObject(dc, font).is_null() {
                return Err(err("GDI font"));
            }
            SetTextColor(dc, 0xffffff);
            SetBkMode(dc, 1);
            SetTextCharacterExtra(dc, (t.letter_spacing / div as f32).round() as i32);
            let pitch = font_size * t.line_height;
            let count = t.text.lines().count() as f32;
            let mut lines = Vec::new();
            let (mut left, mut top, mut right, mut bottom) = (w, h, 0, 0);
            // Account for overhangs and combining marks beyond GDI advance widths.
            let pad = (font_size.clamp(1., 16384.) * 0.25).ceil() as i32 + 4;
            for (i, line) in t.text.lines().enumerate() {
                if line.is_empty() {
                    continue;
                }
                let letters: Vec<_> = line.encode_utf16().collect();
                let mut size = [0; 2];
                if GetTextExtentPoint32W(
                    dc,
                    letters.as_ptr(),
                    letters.len() as i32,
                    size.as_mut_ptr(),
                ) == 0
                {
                    return Err(err("GDI measure text"));
                }
                let x = match t.align.as_str() {
                    "left" => 0,
                    "right" => w - size[0],
                    _ => (w - size[0]) / 2,
                };
                let y = ((h - size[1]) as f32 * 0.5 + (i as f32 - (count - 1.) * 0.5) * pitch)
                    .round() as i32;
                left = left.min(x.saturating_sub(pad).max(0));
                right = right.max(x.saturating_add(size[0]).saturating_add(pad).min(w));
                top = top.min(y.saturating_sub(pad).max(0));
                bottom = bottom.max(y.saturating_add(size[1]).saturating_add(pad).min(h));
                lines.push((x, y, letters));
            }
            if right <= left || bottom <= top {
                return Ok(FrameBuffer::new_empty(size.0, size.1));
            }
            let (dw, dh) = (right - left, bottom - top);
            let info = [
                40,
                dw as u32,
                (-dh) as u32,
                1 | (32 << 16),
                0,
                0,
                0,
                0,
                0,
                0,
            ];
            bitmap = CreateDIBSection(dc, info.as_ptr(), 0, &mut data, null, 0);
            if bitmap.is_null() || data.is_null() || SelectObject(dc, bitmap).is_null() {
                return Err(err("GDI text surface"));
            }
            let row = dw as usize * 4;
            let len = row * dh as usize;
            std::ptr::write_bytes(data.cast::<u8>(), 0, len);
            for (x, y, letters) in lines {
                if TextOutW(
                    dc,
                    x.saturating_sub(left),
                    y.saturating_sub(top),
                    letters.as_ptr(),
                    letters.len() as i32,
                ) == 0
                {
                    return Err(err("GDI draw text"));
                }
            }
            if GdiFlush() == 0 {
                return Err(err("GDI flush"));
            }
            let (dx, dy) = if crop {
                (left.min(w - right), top.min(h - bottom))
            } else {
                (0, 0)
            };
            let mut f = FrameBuffer::new_empty((w - 2 * dx) as u32, (h - 2 * dy) as u32);
            let mut palette = [[0u8; 4]; 256];
            for (i, q) in palette.iter_mut().enumerate() {
                paint(q, t.color_rgba, i as f32 / 255.);
            }
            let pixels = std::slice::from_raw_parts(data.cast::<u8>(), len);
            for (j, src) in pixels.chunks_exact(row).enumerate() {
                let start =
                    4 * ((j + (top - dy) as usize) * f.width as usize + (left - dx) as usize);
                for (q, a) in f.rgba8[start..start + row]
                    .chunks_exact_mut(4)
                    .zip(src.iter().step_by(4))
                {
                    q.copy_from_slice(&palette[*a as usize]);
                }
            }
            Ok(f)
        })();
        DeleteDC(dc);
        if !bitmap.is_null() {
            DeleteObject(bitmap);
        }
        if !font.is_null() {
            DeleteObject(font);
        }
        result
    }
}
#[cfg(not(windows))]
pub fn text(_: (u32, u32), _: &TextSpec, _: u32, _: bool) -> Result<FrameBuffer> {
    Err(err("system font rendering requires Windows GDI"))
}

pub fn media(a: &MediaAsset, frame: i64, size: (u32, u32)) -> Result<FrameBuffer> {
    let mut path = media_path::resolve(Path::new(&a.path))?;
    let mut n = frame.saturating_add(a.handle_before as i64);
    if a.kind == MediaAssetKind::PrebakedAlpha
        && path.file_name().is_some_and(|n| n == "manifest.json")
    {
        let manifest: serde_json::Value = serde_json::from_reader(std::fs::File::open(&path)?)?;
        let first = manifest["firstFrame"]
            .as_i64()
            .unwrap_or(-(a.handle_before as i64));
        n = frame
            .checked_sub(first)
            .ok_or_else(|| err("baked frame offset"))?;
        path.pop();
    }
    if a.kind == MediaAssetKind::Lottie || path.extension().is_some_and(|x| x == "lottie") {
        return crate::lottie::render(&path, frame, size);
    }
    if path.is_dir() {
        path = [
            format!("frame_{n:06}.png"),
            format!("{n:06}.png"),
            format!("{n:08}.png"),
            format!("frame_{n:06}.rgba"),
            format!("{n:06}.rgba"),
            String::from("frames.rgba"),
        ]
        .into_iter()
        .filter_map(|name| media_path::resolve(&path.join(name)).ok())
        .find(|p| p.is_file())
        .ok_or_else(|| err(format!("missing baked frame {n}")))?;
    }
    let ext = path.extension().and_then(|x| x.to_str()).unwrap_or("");
    let (w, h, mut data) = if matches!(ext, "rgba" | "rgba8" | "raw") {
        use std::io::{Read, Seek, SeekFrom};
        let len = bytes(a.width, a.height)?;
        let mut file = std::fs::File::open(&path)?;
        if n < 0 && a.kind == MediaAssetKind::PrebakedAlpha {
            return Err(err("baked frame before handles"));
        }
        if file.metadata()?.len() > len as u64 {
            file.seek(SeekFrom::Start(
                (n as u64)
                    .checked_mul(len as u64)
                    .ok_or_else(|| err("frame offset"))?,
            ))?;
        }
        let mut buf = vec![0; len];
        file.read_exact(&mut buf)?;
        (a.width, a.height, buf)
    } else if a.kind == MediaAssetKind::Video {
        bytes(a.width, a.height)?;
        let output = std::process::Command::new("ffmpeg")
            .args([
                "-nostdin",
                "-v",
                "error",
                "-protocol_whitelist",
                "file",
                "-ss",
                &a.fps.frame_to_seconds(n).to_string(),
                "-i",
            ])
            .arg(path)
            .args([
                "-frames:v",
                "1",
                "-f",
                "rawvideo",
                "-pix_fmt",
                "rgba",
                "pipe:1",
            ])
            .output()?;
        if !output.status.success() {
            return Err(err(String::from_utf8_lossy(&output.stderr)));
        }
        (a.width, a.height, output.stdout)
    } else {
        let reader = image::ImageReader::open(&path)?.with_guessed_format()?;
        let (w, h) = reader.into_dimensions().map_err(|e| err(e.to_string()))?;
        bytes(w, h)?;
        let rgba = image::open(&path)
            .map_err(|e| err(e.to_string()))?
            .into_rgba8();
        (w, h, rgba.into_raw())
    };
    if data.len() != bytes(w, h)? {
        return Err(err("media byte count"));
    }
    let f = match a.alpha_mode {
        AlphaMode::Straight => FrameBuffer::from_straight_rgba8(w, h, &data),
        mode => {
            for q in data.chunks_exact_mut(4) {
                if mode == AlphaMode::Opaque {
                    q[3] = 255
                }
                for i in 0..3 {
                    q[i] = q[i].min(q[3])
                }
            }
            FrameBuffer {
                width: w,
                height: h,
                rgba8: data,
                alpha_mode: AlphaMode::Premultiplied,
            }
        }
    };
    Ok(f)
}
