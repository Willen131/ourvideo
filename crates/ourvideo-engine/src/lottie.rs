//! Lottie shape layers with animated geometry, fills and group transforms.
use crate::*;
use serde_json::Value as V;
fn num(v: &V, t: f32, i: usize, default: f32) -> f32 {
    let k = v.get("k").unwrap_or(v);
    let component = |a: &V| a[i].as_f64().or_else(|| a.as_f64()).map(|x| x as f32);
    if let Some(x) = component(k) {
        return x;
    }
    let Some(keys) = k.as_array().filter(|a| !a.is_empty()) else {
        return default;
    };
    let index = keys
        .partition_point(|q| q["t"].as_f64().unwrap_or_default() <= t as f64)
        .saturating_sub(1);
    let a = &keys[index];
    let start = component(&a["s"])
        .or_else(|| index.checked_sub(1).and_then(|i| component(&keys[i]["e"])))
        .unwrap_or(default);
    if a["h"] == 1 || index + 1 == keys.len() {
        return start;
    }
    let b = &keys[index + 1];
    let end = component(&b["s"])
        .or_else(|| component(&a["e"]))
        .unwrap_or(start);
    let from = a["t"].as_f64().unwrap_or_default() as f32;
    let to = b["t"].as_f64().unwrap_or_default() as f32;
    start + (end - start) * ((t - from) / (to - from).max(0.001)).clamp(0., 1.)
}
fn point(v: &V, t: f32, d: f32) -> [f32; 2] {
    [num(v, t, 0, d), num(v, t, 1, d)]
}
#[derive(Clone, Copy)]
struct Transform {
    origin: [f32; 2],
    scale: [f32; 2],
    angle: f32,
    alpha: f32,
}
impl Transform {
    fn map(self, p: [f32; 2]) -> [f32; 2] {
        let (s, c) = self.angle.to_radians().sin_cos();
        let (x, y) = (p[0] * self.scale[0], p[1] * self.scale[1]);
        [
            self.origin[0] + c * x - s * y,
            self.origin[1] + s * x + c * y,
        ]
    }
    fn child(self, v: &V, t: f32) -> Self {
        let s = point(&v["s"], t, 100.);
        let mut out = Self {
            origin: self.map(point(&v["p"], t, 0.)),
            scale: [self.scale[0] * s[0] / 100., self.scale[1] * s[1] / 100.],
            angle: self.angle + num(&v["r"], t, 0, 0.),
            alpha: self.alpha * num(&v["o"], t, 0, 100.) / 100.,
        };
        out.origin = out.map(point(&v["a"], t, 0.).map(|x| -x));
        out
    }
}
fn draw(f: &mut FrameBuffer, items: &V, t: f32, tr: Transform) {
    let Some(list) = items.as_array() else { return };
    let tr = list
        .iter()
        .find(|q| q["ty"] == "tr")
        .map_or(tr, |q| tr.child(q, t));
    let style = |kind: &str| list.iter().find(|q| q["ty"] == kind);
    let color = |kind: &str| {
        style(kind).map_or([0.; 4], |q| {
            let mut c = std::array::from_fn(|i| num(&q["c"], t, i, 1.));
            c[3] *= tr.alpha * num(&q["o"], t, 0, 100.) / 100.;
            c
        })
    };
    for q in list.iter().rev() {
        if q["hd"] == true {
            continue;
        }
        let kind = match q["ty"].as_str() {
            Some("gr") => {
                draw(f, &q["it"], t, tr);
                continue;
            }
            Some("rc") => "rounded_rect",
            Some("el") => "ellipse",
            Some("sh") => "path",
            _ => continue,
        };
        let size = point(&q["s"], t, 0.);
        let mut vertices = Vec::new();
        let path = &q["ks"]["k"];
        if let Some(pts) = path["v"].as_array() {
            for (i, v) in pts.iter().enumerate() {
                let coord =
                    |a: &V| std::array::from_fn(|j| (num(a, t, j, 0.) * tr.scale[j]) as f64);
                vertices.push(MaskVertex {
                    pos: coord(v),
                    in_handle: coord(&path["i"][i]),
                    out_handle: coord(&path["o"][i]),
                })
            }
        }
        raster::shape(
            f,
            &ShapeSpec {
                shape_kind: kind.into(),
                size: [size[0] * tr.scale[0], size[1] * tr.scale[1]],
                corner_radius: num(&q["r"], t, 0, 0.),
                fill_rgba: color("fl"),
                stroke_rgba: color("st"),
                stroke_width: style("st").map_or(0., |s| num(&s["w"], t, 0, 0.)),
                vertices,
            },
            tr.map(point(&q["p"], t, 0.)),
            tr.angle,
        );
    }
}
pub fn render(path: &Path, frame: i64, (w, h): (u32, u32)) -> Result<FrameBuffer> {
    let doc: V = serde_json::from_reader(std::fs::File::open(path)?)?;
    let w = doc["w"].as_u64().unwrap_or(w as u64) as u32;
    let h = doc["h"].as_u64().unwrap_or(h as u64) as u32;
    bytes(w, h)?;
    let mut f = FrameBuffer::new_empty(w, h);
    let root = Transform {
        origin: [0.; 2],
        scale: [1.; 2],
        angle: 0.,
        alpha: 1.,
    };
    let t = frame as f32 + num(&doc["ip"], 0., 0, 0.);
    for l in doc["layers"]
        .as_array()
        .ok_or_else(|| err("Lottie layers"))?
        .iter()
        .rev()
    {
        if l["hd"] == true || t < num(&l["ip"], t, 0, 0.) || t >= num(&l["op"], t, 0, f32::INFINITY)
        {
            continue;
        }
        let local = t - num(&l["st"], t, 0, 0.);
        draw(&mut f, &l["shapes"], local, root.child(&l["ks"], local))
    }
    Ok(f)
}
