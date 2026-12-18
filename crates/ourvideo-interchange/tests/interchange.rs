use ourvideo_interchange::*;
use serde_json::{Value, json};
use std::{fs, path::PathBuf};

fn path(ext: &str) -> PathBuf {
    let dir = PathBuf::from(
        std::env::var_os("OURVIDEO_CACHE_DIR").unwrap_or_else(|| "../../_cache".into()),
    )
    .join("lane-c-tests");
    fs::create_dir_all(&dir).unwrap();
    dir.join(format!("{}.{ext}", generate_random_hex_token(8)))
}
fn rich() -> SceneIr {
    let mut s = SceneIr::new_default("Round trip");
    s.metadata
        .insert("OTIO_SCHEMA".into(), json!({"~key":true}));
    let c = s.active_comp_mut().unwrap();
    c.fps = FrameRate::FPS_29_97;
    let l = &mut c.layers[0];
    l.in_frame = 41;
    l.out_frame = 142;
    l.start_frame = 30;
    l.media_in_frame = 8;
    l.handle_before = 12;
    l.handle_after = 23;
    l.property_locks
        .insert("transform".into(), LockOwner::Human);
    l.transform.rotation.locked_by = Some(LockOwner::Human);
    l.transform
        .rotation
        .keyframes
        .push(serde_json::from_value(json!({"frame":45,"value":12.54321})).unwrap());
    l.masks.push(serde_json::from_value(json!({"id":"m","name":"Mask","mode":"subtract","vertices":[{"pos":[1,2],"inHandle":[1,0],"outHandle":[2,4]}]})).unwrap());
    l.effects.push(
        serde_json::from_value(json!({"id":"fx","kind":"glow","params":{"OTIO_SCHEMA":"bad"}}))
            .unwrap(),
    );
    l.smart_precomp = Some(
        serde_json::from_value(
            json!({"engine":"hyperframes","templateId":"lower-third","props":{"text":"測試"}}),
        )
        .unwrap(),
    );
    c.audio_tracks.push(AudioClip {
        id: "clip".into(),
        asset_id: "source".into(),
        start_frame: 8,
        in_frame: 0,
        out_frame: 45,
        gain_db: -6.,
        muted: true,
    });
    s
}
#[test]
fn otio_roundtrip() {
    let s = rich();
    let p = path("otio");
    export_otio(&s, &p).unwrap();
    let data: Value = serde_json::from_slice(&fs::read(&p).unwrap()).unwrap();
    let clip = &data["tracks"]["children"][1]["children"][1];
    assert_eq!(clip["OTIO_SCHEMA"], "Clip.2");
    assert_eq!(clip["source_range"]["start_time"]["value"], 19);
    assert_eq!(clip["source_range"]["duration"]["value"], 101);
    let copy = import_otio(&p).unwrap();
    assert_eq!(copy, s);
    let l = &copy.active_comp().unwrap().layers[0];
    for f in -20..200 {
        assert_eq!(
            l.layer_frame_to_comp_frame(l.comp_frame_to_layer_frame(f)),
            f
        )
    }
}
#[test]
fn handles_are_half_open() {
    let s = rich();
    let l = &s.active_comp().unwrap().layers[0];
    assert!(can_trim_without_rebake(l, 29, 165));
    for (a, b) in [(28, 165), (29, 166), (44, 44), (45, 44)] {
        assert!(!can_trim_without_rebake(l, a, b))
    }
}
#[test]
fn native_atomic() {
    let mut s = rich();
    let p = path("ovproj");
    save_ovproj(&s, &p).unwrap();
    s.mutation_epoch = 8;
    save_ovproj(&s, &p).unwrap();
    let copy = load_ovproj(&p).unwrap();
    assert_eq!(copy, s);
    s.active_comp_mut().unwrap().width = 17000;
    assert!(save_ovproj(&s, &p).is_err());
    assert_eq!(load_ovproj(&p).unwrap(), copy);
    let mut invalid = json!(copy);
    invalid.as_object_mut().unwrap().remove("assets");
    fs::write(&p, invalid.to_string()).unwrap();
    assert!(load_ovproj(&p).is_err());
}
#[test]
fn stored_media() {
    let mut s = rich();
    let p = path("ectemplate");
    let src = path("wav");
    fs::write(&src, b"audio payload").unwrap();
    s.assets.insert(
        "source".into(),
        serde_json::from_value(json!({"id":"source","name":"Music","kind":"audio","path":src}))
            .unwrap(),
    );
    export_ectemplate(&s, &p).unwrap();
    let mut copy = import_ecproj(&p).unwrap();
    let a = copy.assets.get_mut("source").unwrap();
    assert_eq!(fs::read(&a.path).unwrap(), b"audio payload");
    a.path = src.to_string_lossy().into_owned();
    assert_eq!(copy, s)
}
#[test]
fn rejects_deflated_json_with_understated_size() {
    use std::io::{Read, Write};

    let p = path("lottie");
    let mut z = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let options = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated);
    z.start_file("manifest.json", options).unwrap();
    z.write_all(br#"{"project":"animations/main.json","animations":[{"id":"main"}]}"#)
        .unwrap();
    z.start_file("animations/main.json", options).unwrap();
    z.write_all(b"{}").unwrap();
    std::io::copy(&mut std::io::repeat(b' ').take(16 << 20), &mut z).unwrap();
    let mut bytes = z.finish().unwrap().into_inner();
    // Understate the uncompressed length in both records, keeping DEFLATE and CRC intact.
    for (signature, offset) in [(b"PK\x03\x04", 22), (b"PK\x01\x02", 24)] {
        let pos = bytes.windows(4).rposition(|w| w == signature).unwrap() + offset;
        bytes[pos..pos + 4].copy_from_slice(&2u32.to_le_bytes());
    }
    fs::write(&p, bytes).unwrap();
    let results = [import_ectemplate(&p), import_lottie(&p)];
    fs::remove_file(p).unwrap();
    for result in results {
        assert!(
            matches!(
                result,
                Err(OurVideoError::Interchange(ref message)) if message == "zip entry exceeds size cap"
            ),
            "{result:?}"
        );
    }
}
#[test]
fn rejects_zip_traversal() {
    for name in ["../x", "D:/x", "\\server\\share", "media/../poster.png"] {
        let p = path("ectemplate");
        let mut z = zip::ZipWriter::new(fs::File::create(&p).unwrap());
        z.start_file(name, zip::write::SimpleFileOptions::default())
            .unwrap();
        drop(z.finish().unwrap());
        assert!(matches!(
            import_ectemplate(&p),
            Err(OurVideoError::PathViolation(_))
        ));
    }
}
#[test]
fn vector_zip_and_json() {
    let mut s = rich();
    let c = s.active_comp_mut().unwrap();
    let mut layer = c.layers[1].clone();
    layer.kind = LayerKind::Shape;
    layer.id = "ellipse".into();
    layer.blend_mode = BlendMode::Multiply;
    layer.shape_spec = Some(
        serde_json::from_value(json!({"shapeKind":"ellipse","size":[50,60],"fillRgba":[1,0,0,1]}))
            .unwrap(),
    );
    c.layers.push(layer);
    for ext in ["json", "lottie"] {
        let p = path(ext);
        assert!(!export_lottie(&s, &p).unwrap().is_empty());
        let scene = import_lottie(&p).unwrap();
        let layers = &scene.active_comp().unwrap().layers;
        assert_eq!(layers[0].transform.rotation.keyframes[0].frame, 45);
        assert_eq!(layers[0].masks[0].mode, MaskMode::Subtract);
        assert_eq!(layers[2].blend_mode, BlendMode::Multiply);
        assert_eq!(layers[2].shape_spec.as_ref().unwrap().size, [50., 60.]);
    }
}

#[test]
fn precise_floats() {
    let mut scene = rich();
    scene.metadata.insert(
        "samples".into(),
        json!((1..200).map(|n| n as f64 / 37.).collect::<Vec<_>>()),
    );
    let p = path("otio");
    export_otio(&scene, &p).unwrap();
    let copy = import_otio(&p).unwrap();
    for i in 0..199 {
        assert_eq!(scene.metadata["samples"][i], copy.metadata["samples"][i])
    }
}

#[test]
fn client_loopback() -> Result<()> {
    let Ok(port) = std::env::var("OURVIDEO_TEST_BAKER_PORT") else {
        return Ok(());
    };
    let client = BakerClient::new(port.parse().unwrap());
    assert_eq!(client.health()?["status"], "ok");
    assert_eq!(client.prewarm()?["browserReady"], true);
    assert_eq!(client.registry()?["blocks"].as_array().unwrap().len(), 16);
    client.evict_cache()?;
    let req = BakeRequest {
        engine: SmartPrecompEngine::Remotion,
        template_id: "code-card".into(),
        props: Default::default(),
        width: 320,
        height: 180,
        duration_frames: 3,
        handle_before: 1,
        handle_after: 1,
        fps_num: 24,
        fps_den: 1,
        quality_tier: QualityTier::Master,
        source_path: None,
        content_hash: "rust-client".into(),
    };
    let first = client.bake(&req)?;
    assert!(!first.cache_hit && first.total_frames == 5);
    assert!(client.bake(req)?.cache_hit);
    assert_eq!(client.evict_cache()?["cacheBytes"], 0);
    assert_eq!(client.shutdown()?["ok"], true);
    Ok(())
}

#[test]
fn lottie_precomp_offsets_and_hold() {
    let v = json!({"w":320,"h":180,"fr":30,"ip":10,"op":70,
    "assets":[{"id":"sub","w":64,"h":64,"layers":[{"ty":1,"sc":"#ff0000","ind":1,"ip":0,"op":60}]}],
    "layers":[{"ty":0,"refId":"sub","ind":1,"ip":10,"op":70,"ks":{"p":{"a":1,"k":[{"t":10,"s":[20,30],"h":1},{"t":30,"s":[40,50]}]}}}]});
    let p = path("json");
    fs::write(&p, v.to_string()).unwrap();
    let (scene, warnings) = import_lottie_with_warnings(&p).unwrap();
    assert!(warnings.is_empty());
    assert_eq!(scene.compositions.len(), 2);
    let layer = &scene.active_comp().unwrap().layers[0];
    assert_eq!(layer.precomp_id.as_deref(), Some("sub"));
    assert_eq!(eval_vec2(&layer.transform.position, 19.), [20., 30.]);
    assert_eq!(eval_vec2(&layer.transform.position, 20.), [40., 50.]);
    let zip = path("lottie");
    export_lottie(&scene, &zip).unwrap();
    let copy = import_lottie(&zip).unwrap();
    assert_eq!(
        copy.compositions["sub"].layers[0].solid_color_rgba,
        Some([1., 0., 0., 1.])
    );
}
#[test]
fn foreign_timeline_and_standard_trim() {
    let s = rich();
    let p = path("otio");
    export_otio(&s, &p).unwrap();
    let mut root: Value = serde_json::from_slice(&fs::read(&p).unwrap()).unwrap();
    root["tracks"]["children"][1]["children"][1]["source_range"]["start_time"]["value"] = json!(27);
    fs::write(&p, root.to_string()).unwrap();
    let edited = import_otio(&p).unwrap();
    assert_eq!(
        edited.active_comp().unwrap().layers[0].comp_frame_to_layer_frame(41),
        27
    );
    root.as_object_mut().unwrap().remove("metadata");
    fs::write(&p, root.to_string()).unwrap();
    let standard = import_otio(&p).unwrap();
    assert_eq!(standard.active_comp().unwrap().layers.len(), 2);
    assert_eq!(standard.active_comp().unwrap().layers[0].media_in_frame, 27);
}
