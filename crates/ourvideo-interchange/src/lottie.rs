use super::*;
use crate::archive::{member, open_zip, read_json};
use std::io::Read;

const BLENDS: [BlendMode; 17] = {
    use BlendMode::*;
    [
        Normal, Multiply, Screen, Overlay, Darken, Lighten, ColorDodge, ColorBurn, HardLight,
        SoftLight, Difference, Exclusion, Hue, Saturation, Color, Luminosity, Add,
    ]
};
fn num(v: &V, d: f64) -> f64 {
    v.as_f64().or_else(|| v[0].as_f64()).unwrap_or(d)
}
fn pair(v: &V) -> [f64; 2] {
    [num(&v[0], 0.), num(&v[1], 0.)]
}
fn color(v: &V, opacity: f64) -> [f32; 4] {
    [
        num(&v[0], 0.) as f32,
        num(&v[1], 0.) as f32,
        num(&v[2], 0.) as f32,
        (num(&v[3], 1.) * opacity / 100.) as f32,
    ]
}
fn fixed(v: &V) -> &V {
    let k = &v["k"];
    if k[0]["s"].is_null() { k } else { &k[0]["s"] }
}
fn vertices(path: &V) -> Vec<MaskVertex> {
    array(&path["v"])
        .iter()
        .enumerate()
        .map(|(i, v)| MaskVertex {
            pos: pair(v),
            in_handle: pair(&path["i"][i]),
            out_handle: pair(&path["o"][i]),
        })
        .collect()
}
fn geometry(points: &[MaskVertex], closed: bool) -> V {
    json!({"c":closed,"v":points.iter().map(|v|v.pos).collect::<Vec<_>>(),"i":points.iter().map(|v|v.in_handle).collect::<Vec<_>>(),"o":points.iter().map(|v|v.out_handle).collect::<Vec<_>>()})
}
fn transform(ks: &V, ip: f64, warnings: &mut Vec<String>) -> Result<Transform2D> {
    let mut tr = json!(Transform2D::centered(0, 0));
    for (key, field, vec) in [
        ("p", "position", true),
        ("a", "anchor", true),
        ("s", "scale", true),
        ("r", "rotation", false),
        ("o", "opacity", false),
    ] {
        let prop = &ks[key];
        if prop["s"] == true {
            warnings.push(format!("split dimensions on {field} unsupported"))
        }
        let k = &prop["k"];
        if k.is_null() {
            continue;
        }
        let value = |s: &V| {
            if vec {
                json!(pair(s))
            } else {
                json!(num(s, 0.))
            }
        };
        tr[field]["defaultValue"] = value(fixed(prop));
        if k[0]["t"].is_null() {
            continue;
        }
        let mut keys = Vec::new();
        let mut prev = &V::Null;
        for item in array(k) {
            let s = if item["s"].is_null() {
                &prev["e"]
            } else {
                &item["s"]
            };
            if s.is_null() {
                continue;
            }
            let mode = if item["h"] == 1 {
                "hold"
            } else if item["o"].is_object() {
                "bezier"
            } else {
                "linear"
            };
            keys.push(json!({"frame":(num(&item["t"],0.)-ip).round() as i64,"value":value(s),"interpolation":mode,
                "outTangent":{"dx":num(&item["o"]["x"],0.33),"dy":num(&item["o"]["y"],0.33)},
                "inTangent":{"dx":num(&prev["i"]["x"],0.67)-1.,"dy":num(&prev["i"]["y"],0.67)-1.}}));
            prev = item;
        }
        keys.sort_by_key(|x| x["frame"].as_i64());
        tr[field]["keyframes"] = V::Array(keys)
    }
    Ok(serde_json::from_value(tr)?)
}
fn emit_track(prop: &V) -> V {
    let keys = array(&prop["keyframes"]);
    if keys.is_empty() {
        return json!({"a":0,"k":prop["defaultValue"]});
    }
    let mut out = vec![];
    for (i, k) in keys.iter().enumerate() {
        let v = &k["value"];
        let mut item = json!({"t":k["frame"],"s":if v.is_array(){v.clone()}else{json!([v])}});
        if k["interpolation"] == "hold" {
            item["h"] = json!(1)
        } else if let Some(next) = keys.get(i + 1) {
            if k["interpolation"] == "bezier" {
                item["o"] = json!({"x":[k["outTangent"]["dx"]],"y":[k["outTangent"]["dy"]]});
                item["i"] = json!({"x":[1.+num(&next["inTangent"]["dx"],0.)],"y":[1.+num(&next["inTangent"]["dy"],0.)]});
            } else {
                item["o"] = json!({"x":[0.33],"y":[0.33]});
                item["i"] = json!({"x":[0.67],"y":[0.67]});
            }
        }
        out.push(item)
    }
    json!({"a":1,"k":out})
}
fn shape(shapes: &V, anchor: &mut AnimatedVec2, warnings: &mut Vec<String>) -> ShapeSpec {
    let mut nodes: Vec<_> = array(shapes).iter().collect();
    let mut i = 0;
    while i < nodes.len() {
        if nodes[i]["ty"] == "gr" {
            nodes.extend(array(&nodes[i]["it"]))
        }
        i += 1;
    }
    let paths: Vec<_> = nodes
        .iter()
        .copied()
        .filter(|x| matches!(x["ty"].as_str(), Some("rc" | "el" | "sh")))
        .collect();
    if paths.len() != 1 {
        warnings.push(format!(
            "shape contains {} paths; using first supported geometry",
            paths.len()
        ))
    }
    let p = paths.first().copied().unwrap_or(&V::Null);
    let get = |kind: &str| {
        nodes
            .iter()
            .copied()
            .find(|n| n["ty"] == kind)
            .unwrap_or(&V::Null)
    };
    let f = get("fl");
    let st = get("st");
    let group = get("tr");
    if nodes.iter().any(|n| {
        ["ks", "s", "r", "p", "c", "o"]
            .iter()
            .any(|k| n[*k]["a"] == 1)
    }) {
        warnings.push("animated shape geometry or paint uses the first key".into());
    }
    if !group.is_null()
        && (num(fixed(&group["r"]), 0.) != 0.
            || !fixed(&group["s"]).is_null() && pair(fixed(&group["s"])) != [100., 100.])
    {
        warnings.push("group rotation and scaling are not applied".into());
    }
    let pos = pair(fixed(&p["p"]));
    let group_pos = pair(fixed(&group["p"]));
    let group_anchor = pair(fixed(&group["a"]));
    for value in std::iter::once(&mut anchor.default_value)
        .chain(anchor.keyframes.iter_mut().map(|k| &mut k.value))
    {
        for i in 0..2 {
            value[i] -= pos[i] + group_pos[i] - group_anchor[i];
        }
    }
    let radius = num(fixed(&p["r"]), 0.) as f32;
    let mut path = fixed(&p["ks"]);
    if path.is_array() {
        path = &path[0]
    }
    ShapeSpec {
        shape_kind: match p["ty"].as_str() {
            Some("el") => "ellipse",
            Some("rc") if radius > 0. => "rounded_rect",
            Some("rc") => "rect",
            _ => "path",
        }
        .into(),
        size: pair(fixed(&p["s"])).map(|x| x as f32),
        corner_radius: radius,
        fill_rgba: if f.is_null() {
            [0.; 4]
        } else {
            color(fixed(&f["c"]), num(fixed(&f["o"]), 100.))
        },
        stroke_rgba: color(fixed(&st["c"]), num(fixed(&st["o"]), 100.)),
        stroke_width: num(fixed(&st["w"]), 0.) as f32,
        vertices: vertices(path),
    }
}
fn parse_comp(
    root: &V,
    id: &str,
    base: &Composition,
    warnings: &mut Vec<String>,
) -> Result<Composition> {
    let mut c = base.clone();
    c.id = id.into();
    c.name = root["nm"].as_str().unwrap_or(id).into();
    c.width = num(&root["w"], c.width as f64) as u32;
    c.height = num(&root["h"], c.height as f64) as u32;
    let ip = num(&root["ip"], 0.);
    c.duration_frames = (num(&root["op"], c.duration_frames as f64) - ip).round() as i64;
    c.layers.clear();
    c.markers.clear();
    c.background_rgba = [0.; 4];
    for (i, x) in array(&root["layers"]).iter().enumerate() {
        let index = x["ind"].as_i64().unwrap_or(i as i64 + 1);
        let name = x["nm"].as_str().unwrap_or("Layer");
        let mut l = Layer::new_solid(
            format!("{id}-{index}"),
            name,
            [0.; 4],
            c.duration_frames,
            c.width,
            c.height,
        );
        l.enabled = x["hd"] != true;
        l.solid_color_rgba = None;
        l.in_frame = (num(&x["ip"], ip) - ip).round() as i64;
        l.out_frame = (num(&x["op"], ip + c.duration_frames as f64) - ip).round() as i64;
        l.start_frame = (num(&x["st"], 0.) - ip).round() as i64;
        l.parent_id = x["parent"].as_i64().map(|j| format!("{id}-{j}"));
        l.transform = transform(&x["ks"], ip, warnings)?;
        l.blend_mode = BLENDS
            .get(x["bm"].as_u64().unwrap_or(0) as usize)
            .copied()
            .unwrap_or_else(|| {
                warnings.push(format!("{name}: unknown blend"));
                BlendMode::Normal
            });
        if x["ddd"] == 1 || !array(&x["ef"]).is_empty() || num(&x["sr"], 1.) != 1. {
            warnings.push(format!("{name}: unsupported 3D, effects or time stretch"))
        }
        l.kind = match x["ty"].as_u64() {
            Some(0) => {
                l.precomp_id = x["refId"].as_str().map(String::from);
                LayerKind::Precomp
            }
            Some(1) => {
                let rgb = u32::from_str_radix(
                    x["sc"]
                        .as_str()
                        .unwrap_or("#000000")
                        .trim_start_matches('#'),
                    16,
                )
                .map_err(error)?;
                l.solid_color_rgba = Some([
                    ((rgb >> 16) & 255) as f32 / 255.,
                    ((rgb >> 8) & 255) as f32 / 255.,
                    (rgb & 255) as f32 / 255.,
                    1.,
                ]);
                LayerKind::Solid
            }
            Some(3) => LayerKind::Null,
            Some(4) => {
                l.shape_spec = Some(shape(&x["shapes"], &mut l.transform.anchor, warnings));
                LayerKind::Shape
            }
            Some(5) => {
                let docs = &x["t"]["d"]["k"];
                if array(docs).len() > 1 {
                    warnings.push(format!("{name}: using first text document"))
                }
                let d = &docs[0]["s"];
                l.text_spec = Some(TextSpec {
                    text: d["t"].as_str().unwrap_or("").into(),
                    font_family: d["f"].as_str().unwrap_or("sans-serif").into(),
                    font_size: num(&d["s"], 48.) as f32,
                    color_rgba: color(&d["fc"], 100.),
                    align: match d["j"].as_u64() {
                        Some(1) => "right",
                        Some(2) => "center",
                        _ => "left",
                    }
                    .into(),
                    ..Default::default()
                });
                LayerKind::Text
            }
            _ => {
                warnings.push(format!("{name}: unsupported layer type {}", x["ty"]));
                LayerKind::Null
            }
        };
        for (j, m) in array(&x["masksProperties"]).iter().enumerate() {
            let mut p = fixed(&m["pt"]);
            if p.is_array() {
                warnings.push(format!("{name}: mask uses first path key"));
                p = &p[0]
            }
            l.masks.push(MaskPath {
                id: format!("{}-{j}", l.id),
                name: m["nm"].as_str().unwrap_or("Mask").into(),
                mode: match m["mode"].as_str() {
                    Some("s") => MaskMode::Subtract,
                    Some("i") => MaskMode::Intersect,
                    Some("n") => MaskMode::None,
                    _ => MaskMode::Add,
                },
                inverted: m["inv"] == true,
                feather_px: num(fixed(&m["f"]), 0.) as f32,
                opacity: num(fixed(&m["o"]), 100.) as f32 / 100.,
                closed: p["c"] != false,
                vertices: vertices(p),
            })
        }
        c.layers.push(l)
    }
    Ok(c)
}
/// Returns unsupported-feature warnings explicitly. JSON and dotLottie v1/v2
/// containers share the same native transform and vector compiler.
pub fn import_lottie_with_warnings(path: impl AsRef<Path>) -> Result<(SceneIr, Vec<String>)> {
    let path = path.as_ref();
    let mut magic = [0; 2];
    fs::File::open(path)?.read_exact(&mut magic)?;
    let v: V = if magic == *b"PK" {
        let mut z = open_zip(path)?;
        let m = read_json(&mut z, "manifest.json")?;
        let id = m["animations"][0]["id"]
            .as_str()
            .ok_or_else(|| error("missing animation id"))?;
        let prefix = if m["version"] == "2" || m["version"] == 2 || m["version"] == "2.0" {
            "a"
        } else {
            "animations"
        };
        read_json(&mut z, &format!("{prefix}/{id}.json"))?
    } else {
        parse_json(&fs::read(path)?)?
    };
    if !v["layers"].is_array() {
        return Err(error("missing Lottie layers"));
    }
    let mut warnings = vec![];
    let mut s = SceneIr::new_default(
        v["nm"]
            .as_str()
            .filter(|v| !v.is_empty())
            .unwrap_or("Lottie"),
    );
    let mut base = s.active_comp()?.clone();
    base.fps = rate(num(&v["fr"], 30.))?;
    let main = parse_comp(&v, &s.active_comp_id, &base, &mut warnings)?;
    for asset in array(&v["assets"]) {
        if !asset["layers"].is_array() {
            continue;
        }
        let id = asset["id"]
            .as_str()
            .ok_or_else(|| error("missing precomp id"))?;
        let sub = parse_comp(asset, id, &main, &mut warnings)?;
        if s.compositions.insert(id.into(), sub).is_some() {
            return Err(error("duplicate precomp id"));
        }
    }
    *s.active_comp_mut()? = main;
    checked(&s)?;
    Ok((s, warnings))
}
pub fn import_lottie(path: impl AsRef<Path>) -> Result<SceneIr> {
    let (mut scene, w) = import_lottie_with_warnings(path)?;
    if !w.is_empty() {
        scene.metadata.insert("lottieWarnings".into(), json!(w));
    }
    Ok(scene)
}
fn emit_comp(c: &Composition, w: &mut Vec<String>) -> V {
    let mut layers = vec![];
    for (i, l) in c.layers.iter().enumerate() {
        let tr = json!(l.transform);
        let mut ks = json!({});
        for (key, field) in [
            ("a", "anchor"),
            ("p", "position"),
            ("s", "scale"),
            ("o", "opacity"),
            ("r", "rotation"),
        ] {
            ks[key] = emit_track(&tr[field]);
        }
        let mut item = json!({"ind":i+1,"nm":l.name,"ip":l.in_frame,"op":l.out_frame,"st":l.start_frame.saturating_sub(l.media_in_frame),"hd":!l.enabled,"ks":ks,
            "bm":BLENDS.iter().position(|b|*b==l.blend_mode).unwrap_or(0),"ddd":0,"sr":1});
        if let Some(index) = c
            .layers
            .iter()
            .position(|x| Some(&x.id) == l.parent_id.as_ref())
        {
            item["parent"] = json!(index + 1)
        }
        if !l.effects.is_empty()
            || l.track_matte.is_some()
            || l.blend_mode == BlendMode::StencilAlpha
        {
            w.push(format!("{}: unsupported effects, matte or stencil", l.name))
        }
        let ty = match l.kind {
            LayerKind::Solid => {
                let [r, g, b, a] = l
                    .solid_color_rgba
                    .unwrap_or([0.; 4])
                    .map(|x| (x * 255.).round() as u8);
                item["sc"] = json!(format!("#{r:02x}{g:02x}{b:02x}"));
                item["sw"] = json!(c.width);
                item["sh"] = json!(c.height);
                if a != 255 {
                    w.push(format!("{}: Lottie solids use opaque RGB", l.name))
                }
                1
            }
            LayerKind::Precomp => {
                item["refId"] = json!(l.precomp_id);
                0
            }
            LayerKind::Text => {
                if let Some(t) = &l.text_spec {
                    item["t"] = json!({"d":{"k":[{"t":0,"s":{"t":t.text,"f":t.font_family,"s":t.font_size,"fc":&t.color_rgba[..3],"lh":t.font_size*t.line_height,"j":match t.align.as_str(){"right"=>1,"center"=>2,_=>0}}}]},"a":[]});
                }
                5
            }
            LayerKind::Shape => {
                if let Some(s) = &l.shape_spec {
                    let geom = match s.shape_kind.as_str() {
                        "polygon" | "path" => {
                            json!({"ty":"sh","ks":{"a":0,"k":geometry(&s.vertices,true)}})
                        }
                        _ => {
                            json!({"ty":if s.shape_kind=="ellipse"{"el"}else{"rc"},"p":{"a":0,"k":[0,0]},"s":{"a":0,"k":s.size},"r":{"a":0,"k":s.corner_radius}})
                        }
                    };
                    let mut shapes = vec![
                        geom,
                        json!({"ty":"fl","c":{"a":0,"k":&s.fill_rgba[..3]},"o":{"a":0,"k":s.fill_rgba[3]*100.},"r":1}),
                    ];
                    if s.stroke_width > 0. {
                        shapes.push(json!({"ty":"st","c":{"a":0,"k":&s.stroke_rgba[..3]},"w":{"a":0,"k":s.stroke_width},"o":{"a":0,"k":s.stroke_rgba[3]*100.},"lc":1,"lj":1}))
                    }
                    item["shapes"] = V::Array(shapes)
                }
                4
            }
            LayerKind::Null => 3,
            _ => {
                w.push(format!("{}: exported as a null layer", l.name));
                3
            }
        };
        item["ty"] = json!(ty);
        if !l.masks.is_empty() {
            item["hasMask"] = json!(true);
            item["masksProperties"]=V::Array(l.masks.iter().map(|m|json!({"nm":m.name,"inv":m.inverted,"mode":match m.mode{MaskMode::Add=>"a",MaskMode::Subtract=>"s",MaskMode::Intersect=>"i",MaskMode::None=>"n"},
            "o":{"a":0,"k":m.opacity*100.},"f":{"a":0,"k":[m.feather_px,m.feather_px]},"pt":{"a":0,"k":geometry(&m.vertices,m.closed)}})).collect());
        }
        layers.push(item)
    }
    json!({"id":c.id,"nm":c.name,"w":c.width,"h":c.height,"fr":c.fps.to_f64(),"ip":0,"op":c.duration_frames,"layers":layers})
}
pub fn export_lottie(scene: &SceneIr, path: impl AsRef<Path>) -> Result<Vec<String>> {
    checked(scene)?;
    let mut warnings = vec![];
    let mut v = emit_comp(scene.active_comp()?, &mut warnings);
    v["v"] = json!("5.12.2");
    v["ddd"] = json!(0);
    v["assets"] = V::Array(
        scene
            .compositions
            .iter()
            .filter(|(k, _)| **k != scene.active_comp_id)
            .map(|(_, c)| emit_comp(c, &mut warnings))
            .collect(),
    );
    let fonts: std::collections::BTreeSet<_> = scene
        .compositions
        .values()
        .flat_map(|c| &c.layers)
        .filter_map(|l| l.text_spec.as_ref().map(|t| &t.font_family))
        .collect();
    v["fonts"] = json!({"list":fonts.into_iter().map(|f|json!({"fFamily":f,"fName":f,"fStyle":"Regular"})).collect::<Vec<_>>()});
    let path = path.as_ref();
    atomic(path, |f| {
        if path
            .extension()
            .is_some_and(|s| s.eq_ignore_ascii_case("lottie"))
        {
            let mut z = zip::ZipWriter::new(f);
            member(
                &mut z,
                "manifest.json",
                br#"{"version":"1.0","author":"OurVideo","animations":[{"id":"main"}]}"#,
            )?;
            member(&mut z, "animations/main.json", &serde_json::to_vec(&v)?)?;
            z.finish().map_err(error)?;
        } else {
            serde_json::to_writer(f, &v)?
        }
        Ok(())
    })?;
    Ok(warnings)
}
