use crate::*;
type Color = [f32; 3];
type Pixel = [f32; 4];
fn lum(c: Color) -> f32 {
    c[0] * 0.3 + c[1] * 0.59 + c[2] * 0.11
}
fn lo(c: Color) -> f32 {
    c[0].min(c[1]).min(c[2])
}
fn hi(c: Color) -> f32 {
    c[0].max(c[1]).max(c[2])
}
fn sat(c: Color) -> f32 {
    hi(c) - lo(c)
}
fn set_sat(c: Color, s: f32) -> Color {
    c.map(|x| (x - lo(c)) * s / sat(c).max(1e-6))
}
fn set_lum(c: Color, l: f32) -> Color {
    let mut v = c.map(|x| x + (l - lum(c)));
    let a = lo(v);
    let b = hi(v);
    if a < 0. {
        v = v.map(|x| l + (x - l) * l / (l - a).max(1e-6))
    }
    if b > 1. {
        v = v.map(|x| l + (x - l) * (1. - l) / (b - l).max(1e-6))
    }
    v
}
fn hard(b: f32, s: f32) -> f32 {
    if s > 0.5 {
        1. - 2. * (1. - b) * (1. - s)
    } else {
        2. * s * b
    }
}
fn blend(b: Color, s: Color, m: i32) -> Color {
    match m {
        13 => set_lum(set_sat(s, sat(b)), lum(b)),
        14 => set_lum(set_sat(b, sat(s)), lum(b)),
        15 => set_lum(s, lum(b)),
        16 => set_lum(b, lum(s)),
        _ => std::array::from_fn(|i| {
            let (b, s) = (b[i], s[i]);
            match m {
                1 => (b + s).min(1.),
                2 => b * s,
                3 => b + s - b * s,
                4 => hard(s, b),
                5 => b.min(s),
                6 => b.max(s),
                7 => (b / (1. - s).max(1e-6)).min(1.),
                8 => 1. - ((1. - b) / s.max(1e-6)).min(1.),
                9 => hard(b, s),
                10 => {
                    if s > 0.5 {
                        let d = if b > 0.25 {
                            b.sqrt()
                        } else {
                            ((16. * b - 12.) * b + 4.) * b
                        };
                        b + (2. * s - 1.) * (d - b)
                    } else {
                        b - (1. - 2. * s) * b * (1. - b)
                    }
                }
                11 => (b - s).abs(),
                12 => b + s - 2. * b * s,
                _ => s,
            }
        }),
    }
}
fn straight(c: Pixel) -> Color {
    std::array::from_fn(|i| c[i] / c[3].max(1e-6))
}
fn pixel(f: &FrameBuffer, x: i32, y: i32) -> Pixel {
    if x < 0 || y < 0 || x >= f.width as i32 || y >= f.height as i32 {
        return [0.; 4];
    }
    let j = (y as usize * f.width as usize + x as usize) * 4;
    std::array::from_fn(|i| f.rgba8[j + i] as f32 / 255.)
}
pub(crate) fn sample(f: &FrameBuffer, x: f32, y: f32) -> Pixel {
    if !(x >= -1. && y >= -1. && x < f.width as f32 && y < f.height as f32) {
        return [0.; 4];
    }
    let (u, v) = (x.floor() as i32, y.floor() as i32);
    let (a, b) = (x - u as f32, y - v as f32);
    let q = [
        pixel(f, u, v),
        pixel(f, u + 1, v),
        pixel(f, u, v + 1),
        pixel(f, u + 1, v + 1),
    ];
    std::array::from_fn(|i| {
        (q[0][i] * (1. - a) + q[1][i] * a) * (1. - b) + (q[2][i] * (1. - a) + q[3][i] * a) * b
    })
}
fn lookup(c: Color, p: &[f32]) -> Color {
    let n = p[1] as usize;
    let u: Color =
        std::array::from_fn(|i| ((c[i] - p[i + 2]) / p[5 + i]).clamp(0., 1.) * (n - 1) as f32);
    let base = u.map(|x| (x as usize).min(n - 2));
    let mut out = [0.; 3];
    for d in 0..8 {
        let mut j = 0;
        let mut w = 1.;
        for i in (0..3).rev() {
            let bit = (d >> i) & 1;
            j = j * n + base[i] + bit;
            let t = u[i] - base[i] as f32;
            w *= if bit == 1 { t } else { 1. - t };
        }
        for i in 0..3 {
            out[i] += w * p[8 + 3 * j + i]
        }
    }
    out
}
pub(crate) fn composite_pixel(s: Pixel, b: Pixel, m: i32) -> Pixel {
    let c = straight(s);
    match m {
        0 => std::array::from_fn(|i| s[i] + b[i] * (1. - s[3])),
        17 => b.map(|x| x * s[3]),
        _ => {
            let v = blend(straight(b), c, m);
            std::array::from_fn(|i| {
                if i == 3 {
                    s[3] + b[3] * (1. - s[3])
                } else {
                    s[i] * (1. - b[3]) + b[i] * (1. - s[3]) + s[3] * b[3] * v[i]
                }
            })
        }
    }
}
fn shade(
    f: &FrameBuffer,
    bg: &FrameBuffer,
    coverage: Option<&FrameBuffer>,
    x: i32,
    y: i32,
    p: &[f32],
) -> Pixel {
    let s = pixel(f, x, y);
    if p[0] == 24. {
        // floor((x + 0.5) / source_size * map_size), exactly as in WGSL.
        let coord = |x: i32, src: u32, map: u32| {
            (((2 * x as u32 + 1) * map / (2 * src)).min(map - 1)) as i32
        };
        let b = pixel(
            bg,
            coord(x, f.width, bg.width),
            coord(y, f.height, bg.height),
        );
        if b[3] == 0. {
            return s;
        }
        let q = straight(b);
        return sample(
            f,
            x as f32 + (q[0] - 0.5) * b[3] * p[1],
            y as f32 + (q[1] - 0.5) * b[3] * p[2],
        );
    }
    let b = pixel(bg, x, y);
    if p[0] == 30. {
        let alpha = p[1] * coverage.map_or(1., |mask| pixel(mask, x, y)[3]);
        return std::array::from_fn(|i| b[i] + (s[i] - b[i]) * alpha);
    }
    let c = straight(s);
    let m = p[0] as i32;
    let (x, y) = (x as f32, y as f32);
    match m {
        0..=17 => composite_pixel(s, b, m),
        19 => {
            let (u, v) = (x + 0.5 - p[5], y + 0.5 - p[6]);
            sample(
                f,
                u * p[1] + v * p[3] + f.width as f32 * 0.5 - 0.5,
                u * p[2] + v * p[4] + f.height as f32 * 0.5 - 0.5,
            )
            .map(|q| q * p[7])
        }
        20 => {
            let mut sum = [0.; 4];
            let mut total = 0.;
            for i in -(p[1] as i32)..=p[1] as i32 {
                let q = sample(f, x + p[2] * i as f32, y + p[3] * i as f32);
                let w = (-(i * i) as f32 * p[4]).exp();
                total += w;
                if lum(straight(q)) >= p[5] {
                    for j in 0..4 {
                        sum[j] += w * q[j]
                    }
                }
            }
            sum.map(|z| z / total)
        }
        21 => std::array::from_fn(|i| {
            b[i] + (s[i] * p[1]).min(1.) * (1. - b[3])
                + if i == 3 { 0. } else { s[i] * p[1] * b[3] }
        }),
        22 => std::array::from_fn(|i| {
            if i == 3 {
                s[3]
            } else {
                p[1 + 256 * i + (c[i] * 255.).round() as usize] * s[3]
            }
        }),
        23 => {
            let [r, g, b] = lookup(c, p);
            [r * s[3], g * s[3], b * s[3], s[3]]
        }
        25 => {
            let d = (0..3)
                .map(|i| (c[i] - p[1 + i]).powi(2))
                .sum::<f32>()
                .sqrt();
            let t = ((d - p[4]) / p[5]).clamp(0., 1.);
            s.map(|v| v * t * t * (3. - 2. * t))
        }
        _ => {
            let mask = if m >= 28 {
                b[0] * 0.2126 + b[1] * 0.7152 + b[2] * 0.0722
            } else {
                b[3]
            };
            s.map(|v| v * if m == 27 || m == 29 { 1. - mask } else { mask })
        }
    }
}
pub(crate) fn run(
    (w, h): (u32, u32),
    a: Option<Arc<FrameBuffer>>,
    b: Option<Arc<FrameBuffer>>,
    coverage: Option<Arc<FrameBuffer>>,
    p: &[f32],
) -> FrameBuffer {
    if p[0] == 18. {
        return FrameBuffer::from_solid(w, h, [p[1], p[2], p[3], p[4]]);
    }
    let f = a.unwrap();
    let bg = b.as_ref().unwrap_or(&f);
    let mut out = FrameBuffer::new_empty(w, h);
    for (k, px) in out.rgba8.chunks_exact_mut(4).enumerate() {
        let c = shade(
            &f,
            bg,
            coverage.as_deref(),
            k as i32 % w as i32,
            k as i32 / w as i32,
            p,
        );
        let alpha = c[3].clamp(0., 1.);
        for i in 0..4 {
            px[i] = (c[i].clamp(0., alpha) * 255.).round() as u8
        }
    }
    out
}
