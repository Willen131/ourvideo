use crate::*;
use serde_json::Value;

fn curve(v: Option<&Value>, x: f32) -> f32 {
    let Some(a) = v.and_then(Value::as_array) else {
        return x;
    };
    let mut prev = [0., 0.];
    for pt in a {
        let (Some(u), Some(y)) = (pt[0].as_f64(), pt[1].as_f64()) else {
            continue;
        };
        let (u, y) = (u as f32, y as f32);
        if u >= x {
            return if u <= prev[0] {
                y
            } else {
                prev[1] + (y - prev[1]) * (x - prev[0]) / (u - prev[0])
            };
        }
        prev = [u, y];
    }
    if prev[0] >= 1. {
        prev[1]
    } else {
        prev[1] + (1. - prev[1]) * (x - prev[0]) / (1. - prev[0])
    }
}
fn cube(text: &str) -> Result<Vec<f32>> {
    let mut p = vec![23., 0., 0., 0., 0., 1., 1., 1.];
    let mut n = 0;
    for line in text.lines() {
        let line = line.split('#').next().unwrap().trim();
        if line.is_empty() || line.starts_with("TITLE") {
            continue;
        }
        let mut parts = line.split_whitespace();
        let first = parts.next().unwrap();
        if first == "LUT_3D_SIZE" {
            n = parts
                .next()
                .and_then(|s| s.parse::<usize>().ok())
                .filter(|x| (2..=128).contains(x))
                .ok_or_else(|| err("LUT size"))?;
            p[1] = n as f32;
            continue;
        }
        let mut triplet = [0.; 3];
        let domain = matches!(first, "DOMAIN_MIN" | "DOMAIN_MAX");
        let mut nums = (!domain).then_some(first).into_iter().chain(parts);
        for x in &mut triplet {
            *x = nums
                .next()
                .and_then(|s| s.parse::<f32>().ok())
                .filter(|x| x.is_finite())
                .ok_or_else(|| err("invalid .cube triplet"))?
        }
        if domain {
            let i = if first == "DOMAIN_MIN" { 2 } else { 5 };
            p[i..i + 3].copy_from_slice(&triplet)
        } else if p.len() < 8 + 3 * n * n * n {
            p.extend(triplet)
        } else {
            return Err(err("extra LUT data"));
        }
    }
    if n == 0 || p.len() != 8 + 3 * n * n * n {
        return Err(err("truncated LUT"));
    }
    for j in 2..5 {
        p[j + 3] -= p[j];
        if p[j + 3] <= 0. {
            return Err(err("LUT domain"));
        }
    }
    Ok(p)
}
impl RenderEngine {
    pub(crate) fn effects(
        &self,
        b: &mut Backend,
        mut s: Surface,
        layer: &Layer,
        frame: i64,
        scene: &SceneIr,
        div: u32,
    ) -> Result<Surface> {
        for fx in layer.effects.iter().filter(|fx| fx.enabled) {
            let p = &fx.params;
            let get = |k: &str, d: f32| {
                p.get(k)
                    .and_then(Value::as_f64)
                    .map(|x| x as f32)
                    .filter(|x| x.is_finite())
                    .unwrap_or(d)
            };
            let radius = (get("radius", get("length", 6.)).clamp(0., 128.) / div as f32).round();
            use EffectKind::*;
            s = match fx.kind {
                GaussianBlur | Glow => {
                    let thresh = if fx.kind == Glow {
                        get("threshold", 0.6)
                    } else {
                        0.
                    };
                    let k = 4.5 / (radius * radius).max(1.);
                    let x = b.apply(&s, None, &[20., radius, 1., 0., k, thresh])?;
                    let y = b.apply(&x, None, &[20., radius, 0., 1., k, 0.])?;
                    if fx.kind == Glow {
                        b.apply(&y, Some(&s), &[21., get("intensity", 1.).max(0.)])?
                    } else {
                        y
                    }
                }
                DirectionalBlur => {
                    let (y, x) = get("angle", 0.).to_radians().sin_cos();
                    b.apply(&s, None, &[20., radius, x, y, 0., 0.])?
                }
                ColorCurves => {
                    let mut lut = [0.; 769];
                    lut[0] = 22.;
                    let mut idx = 1;
                    for channel in ["red", "green", "blue"] {
                        for i in 0..256 {
                            let v = curve(p.get("points").or(p.get("rgb")), i as f32 / 255.);
                            let y = curve(p.get(channel), v)
                                .max(0.)
                                .powf(1. / get("gamma", 1.).max(0.001));
                            lut[idx] =
                                ((y - 0.5) * get("contrast", 1.) + 0.5 + get("brightness", 0.))
                                    .clamp(0., 1.);
                            idx += 1;
                        }
                    }
                    b.apply(&s, None, &lut)?
                }
                LutCube => {
                    let path = p.get("path").and_then(Value::as_str).or_else(|| {
                        scene
                            .assets
                            .get(p.get("assetId")?.as_str()?)
                            .map(|a| a.path.as_str())
                    });
                    let text = if let Some(path) = path {
                        std::fs::read_to_string(media_path::resolve(Path::new(path))?)?
                    } else {
                        p.get("cube")
                            .and_then(Value::as_str)
                            .ok_or_else(|| err("missing LUT"))?
                            .into()
                    };
                    b.apply(&s, None, &cube(&text)?)?
                }
                Displacement => {
                    let map = if let Some(id) = p.get("assetId").and_then(Value::as_str) {
                        let a = scene
                            .assets
                            .get(id)
                            .ok_or_else(|| err("missing displacement asset"))?;
                        let f = raster::media(a, frame, s.size())?;
                        Some(b.upload(Arc::new(f))?)
                    } else {
                        None
                    };
                    let a = get("amount", 10.);
                    b.apply(
                        &s,
                        map.as_ref(),
                        &[
                            24.,
                            get("amountX", a) / div as f32,
                            get("amountY", a) / div as f32,
                        ],
                    )?
                }
                ChromaKey => {
                    let mut key = [0., 1., 0.];
                    if let Some(v) = p.get("color").or(p.get("keyColor")) {
                        for i in 0..3 {
                            if let Some(x) = v[i].as_f64() {
                                key[i] = x as f32
                            }
                        }
                    }
                    b.apply(
                        &s,
                        None,
                        &[
                            25.,
                            key[0],
                            key[1],
                            key[2],
                            get("tolerance", get("threshold", 0.2)),
                            get("softness", 0.1).max(0.0001),
                        ],
                    )?
                }
                OfxPlugin => {
                    let input = b.read(&s)?;
                    // Only this surface crosses the host boundary. A stateful
                    // plugin must never run twice on a fallback replay.
                    if let Some(gpu) = b.0.as_mut() {
                        gpu.invoked_ofx = true;
                    }
                    let pixels = self
                        .ofx
                        .lock()
                        .as_mut()
                        .ok_or_else(|| err("OFX host not loaded"))?
                        .render_frame(
                            fx.plugin_id
                                .as_deref()
                                .ok_or_else(|| err("missing plugin id"))?,
                            frame as f64,
                            p,
                            &input,
                        )?;
                    b.upload(Arc::new(pixels))?
                }
            }
        }
        Ok(s)
    }
}
