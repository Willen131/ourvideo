use super::*;
fn time(frame: i64, fps: FrameRate) -> V {
    json!({"OTIO_SCHEMA":"RationalTime.1","rate":fps.to_f64(),"value":frame})
}
fn range(start: i64, length: i64, fps: FrameRate) -> V {
    json!({"OTIO_SCHEMA":"TimeRange.1","start_time":time(start,fps),"duration":time(length,fps)})
}
// OTIO recursively interprets descriptors even inside dictionaries. Escape
// reserved user keys (including escape prefixes) without touching schema keys.
fn bindings(v: &mut V, encode: bool) {
    match v {
        V::Object(m) => {
            for (mut k, mut x) in std::mem::take(m) {
                if encode && (k.starts_with("OTIO_") || k.starts_with('~')) {
                    k.insert(0, '~')
                } else if !encode && k.starts_with('~') {
                    k.remove(0);
                }
                bindings(&mut x, encode);
                m.insert(k, x);
            }
        }
        V::Array(a) => {
            for x in a {
                bindings(x, encode)
            }
        }
        _ => {}
    }
}
pub fn export_otio(scene: &SceneIr, path: impl AsRef<Path>) -> Result<()> {
    let mut project = checked(scene)?;
    let c = scene.active_comp()?;
    let fps = c.fps;
    let mut tracks = vec![];
    let mut add = |kind: &str,
                   name: &str,
                   enabled: bool,
                   at: i64,
                   src: i64,
                   len: i64,
                   id: Option<&String>,
                   mut meta: V| {
        let mut items = vec![];
        if at > 0 {
            items.push(json!({"OTIO_SCHEMA":"Gap.1","source_range":range(0,at,fps)}))
        }
        let reference = match id.and_then(|i| scene.assets.get(i)) {
            Some(a) => {
                json!({"OTIO_SCHEMA":"ExternalReference.1","target_url":a.path,"name":a.name,"available_range":range(0,a.duration_frames,a.fps)})
            }
            None => json!({"OTIO_SCHEMA":"MissingReference.1"}),
        };
        bindings(&mut meta, true);
        items.push(json!({"OTIO_SCHEMA":"Clip.2","name":name,"enabled":enabled,"metadata":{"symbiosis":meta},
            "source_range":range(src,len,fps),"media_references":{"DEFAULT_MEDIA":reference},"active_media_reference_key":"DEFAULT_MEDIA"}));
        tracks.push(json!({"OTIO_SCHEMA":"Track.1","name":name,"kind":kind,"children":items}));
    };
    for l in c.layers.iter().rev() {
        let src = l
            .in_frame
            .checked_sub(l.start_frame)
            .and_then(|n| n.checked_add(l.media_in_frame))
            .ok_or_else(|| error("layer offset overflow"))?;
        add(
            "Video",
            &l.name,
            l.enabled,
            l.in_frame,
            src,
            l.out_frame
                .checked_sub(l.in_frame)
                .ok_or_else(|| error("duration overflow"))?,
            l.asset_id.as_ref(),
            json!({"layer":l}),
        );
    }
    for a in &c.audio_tracks {
        add(
            "Audio",
            &a.id,
            !a.muted,
            a.start_frame,
            a.in_frame,
            a.out_frame
                .checked_sub(a.in_frame)
                .ok_or_else(|| error("duration overflow"))?,
            Some(&a.asset_id),
            json!({"audio":a}),
        );
    }
    let active = &mut project["compositions"][&scene.active_comp_id];
    active["layers"] = json!([]);
    active["audioTracks"] = json!([]);
    bindings(&mut project, true);
    let timeline = json!({"OTIO_SCHEMA":"Timeline.1","name":scene.name,"global_start_time":time(0,fps),
        "metadata":{"symbiosis":{"project":project,"fps":fps}},
        "tracks":{"OTIO_SCHEMA":"Stack.1","name":c.name,"source_range":range(0,c.duration_frames,fps),"children":tracks}});
    atomic(path.as_ref(), |f| {
        serde_json::to_writer_pretty(f, &timeline)?;
        Ok(())
    })
}

pub(crate) fn rate(n: f64) -> Result<FrameRate> {
    if !(0.0..=10000.).contains(&n) {
        return Err(error("invalid frame rate"));
    }
    for den in [1, 1001, 1000, 100000] {
        let num = (n * den as f64).round() as u32;
        if (num as f64 / den as f64 - n).abs() < 1e-7 || den == 100000 {
            return FrameRate::new(num, den);
        }
    }
    Err(error("invalid frame rate"))
}
fn frames(t: &V, fps: FrameRate) -> Result<i64> {
    let r = t["rate"]
        .as_f64()
        .filter(|x| *x > 0.)
        .ok_or_else(|| error("invalid rational rate"))?;
    if r == fps.to_f64()
        && let Some(n) = t["value"].as_i64()
    {
        return Ok(n);
    }
    Ok((t["value"]
        .as_f64()
        .ok_or_else(|| error("invalid rational value"))?
        * fps.to_f64()
        / r)
        .round() as i64)
}
pub fn import_otio(path: impl AsRef<Path>) -> Result<SceneIr> {
    let mut t: V = parse_json(&fs::read(path)?)?;
    if t["OTIO_SCHEMA"] != "Timeline.1"
        || t["tracks"]["OTIO_SCHEMA"] != "Stack.1"
        || !t["tracks"]["children"].is_array()
    {
        return Err(error("expected Timeline.1 with Stack.1 tracks"));
    }
    let mut project = t
        .pointer_mut("/metadata/symbiosis/project")
        .map(V::take)
        .unwrap_or_default();
    let native = !project.is_null();
    let mut scene = if native {
        bindings(&mut project, false);
        decode_scene(project)?
    } else {
        let mut s = SceneIr::new_default(
            t["name"]
                .as_str()
                .filter(|s| !s.is_empty())
                .unwrap_or("Timeline"),
        );
        let c = s.active_comp_mut()?;
        c.layers.clear();
        c.markers.clear();
        c.duration_frames = 1;
        c.fps = rate(
            t["global_start_time"]["rate"]
                .as_f64()
                .or_else(|| {
                    t["tracks"]["children"][0]["children"][0]["source_range"]["duration"]["rate"]
                        .as_f64()
                })
                .unwrap_or(30.),
        )?;
        s
    };
    let fps = scene.active_comp()?.fps;
    for (i, track) in array(&t["tracks"]["children"]).iter().enumerate() {
        if track["OTIO_SCHEMA"] != "Track.1" {
            return Err(error("unsupported OTIO track"));
        }
        let mut cursor = 0i64;
        for (j, item) in array(&track["children"]).iter().enumerate() {
            let r = &item["source_range"];
            let len = frames(&r["duration"], fps)?;
            let end = cursor
                .checked_add(len)
                .ok_or_else(|| error("track overflow"))?;
            if item["OTIO_SCHEMA"] == "Gap.1" {
                cursor = end;
                continue;
            }
            if item["OTIO_SCHEMA"] != "Clip.2" && item["OTIO_SCHEMA"] != "Clip.1" {
                return Err(error("unsupported OTIO item"));
            }
            let source = frames(&r["start_time"], fps)?;
            let mut m = item["metadata"]["symbiosis"].clone();
            if native && !m.is_object() {
                return Err(error("missing clip binding"));
            }
            bindings(&mut m, false);
            let audio = track["kind"] == "Audio";
            let key = format!("clip-{i}-{j}");
            let name = item["name"].as_str().unwrap_or(&key);
            let external = if item["media_reference"].is_object() {
                &item["media_reference"]
            } else {
                &item["media_references"][item["active_media_reference_key"]
                    .as_str()
                    .unwrap_or("DEFAULT_MEDIA")]
            };
            if !native && let Some(url) = external["target_url"].as_str() {
                scene.assets.insert(key.clone(),serde_json::from_value(json!({"id":key,"name":name,"kind":if audio{"audio"}else{"video"},"fps":fps,"path":url}))?);
            }
            let c = scene.active_comp_mut()?;
            if !native {
                c.duration_frames = c.duration_frames.max(end)
            }
            if audio {
                let a = if native {
                    let mut audio: AudioClip = serde_json::from_value(m["audio"].take())?;
                    if cursor != 0 || audio.start_frame >= 0 {
                        audio.start_frame = cursor;
                    }
                    audio.in_frame = source;
                    audio.out_frame = source
                        .checked_add(len)
                        .ok_or_else(|| error("audio overflow"))?;
                    audio.muted = item["enabled"] == false;
                    audio
                } else {
                    AudioClip {
                        id: key.clone(),
                        asset_id: key,
                        start_frame: cursor,
                        in_frame: source,
                        out_frame: source
                            .checked_add(len)
                            .ok_or_else(|| error("audio overflow"))?,
                        muted: item["enabled"] == false,
                        gain_db: 0.,
                    }
                };
                c.audio_tracks.push(a);
            } else {
                let mut l: Layer = if native {
                    serde_json::from_value(m["layer"].take())?
                } else {
                    let mut l = Layer::new_solid(&key, name, [0.; 4], end, c.width, c.height);
                    l.kind = LayerKind::Media;
                    l.solid_color_rgba = None;
                    l.start_frame = cursor;
                    l.asset_id = Some(key.clone());
                    l.media_in_frame = source;
                    l
                };
                let at = if cursor == 0 && l.in_frame < 0 {
                    l.in_frame
                } else {
                    cursor
                };
                // Respect edits to standard OTIO source trims and leading gaps.
                l.media_in_frame =
                    i64::try_from(source as i128 - at as i128 + l.start_frame as i128)
                        .map_err(error)?;
                l.in_frame = at;
                l.out_frame = at.checked_add(len).ok_or_else(|| error("clip overflow"))?;
                l.enabled = item["enabled"] != false;
                l.name = name.into();
                c.layers.push(l);
            }
            cursor = end;
        }
    }
    scene.active_comp_mut()?.layers.reverse();
    checked(&scene)?;
    Ok(scene)
}
