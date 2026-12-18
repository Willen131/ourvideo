use ourvideo_core::{Composition, Layer, LayerKind, SceneIr};

/// Scale the composited image, keeping pixel-space animation, masks and effects
/// in the original canvas. The outer composition carries the original audio.
pub fn proxy_scene(scene: &SceneIr, source: &Composition) -> (SceneIr, String) {
    let mut scene = scene.clone();
    let id = uuid::Uuid::new_v4().to_string();
    let (w, h) = ((source.width / 2).max(16), (source.height / 2).max(16));
    let mut layer = Layer::new_solid("proxy", "Proxy", [0.; 4], source.duration_frames, w, h);
    layer.kind = LayerKind::Precomp;
    layer.solid_color_rgba = None;
    layer.precomp_id = Some(source.id.clone());
    layer.transform.scale.default_value = [
        100. * w as f64 / source.width as f64,
        100. * h as f64 / source.height as f64,
    ];
    scene.compositions.insert(
        id.clone(),
        Composition {
            id: id.clone(),
            name: "Proxy".into(),
            width: w,
            height: h,
            fps: source.fps,
            duration_frames: source.duration_frames,
            background_rgba: [0.; 4],
            layers: vec![layer],
            audio_tracks: source.audio_tracks.clone(),
            markers: vec![],
        },
    );
    (scene, id)
}
