use super::*;
use std::time::Instant;

fn shape(size: [f32; 2], stroke: f32, color: [f32; 4]) -> ShapeSpec {
    ShapeSpec {
        shape_kind: "ellipse".into(),
        size,
        corner_radius: 0.,
        fill_rgba: if stroke > 0. { [0.; 4] } else { color },
        stroke_width: stroke,
        stroke_rgba: color,
        vertices: vec![],
    }
}
fn simple_scene(w: u32, h: u32) -> SceneIr {
    let mut s = SceneIr::new_default("preview");
    let c = s.active_comp_mut().unwrap();
    c.width = w;
    c.height = h;
    c.background_rgba = [0., 0., 1., 1.];
    let mut l = Layer::new_solid("dot", "dot", [0.; 4], 100, w, h);
    l.kind = LayerKind::Shape;
    l.in_frame = -1;
    l.shape_spec = Some(shape([48., 36.], 0., [1., 0., 0., 1.]));
    l.transform.position.expression = Some("[48+frame*12,48]".into());
    c.layers = vec![l];
    s
}

#[test]
fn viewport_wgpu_zero_readback_and_resolution_div() {
    let host = pollster::block_on(Gpu::new(1 << 20)).unwrap();
    let engine = RenderEngine::new_with_wgpu(
        Default::default(),
        host.device.clone(),
        host.queue.clone(),
        host.name.clone(),
    )
    .unwrap();
    assert_eq!(engine.gpu_name().as_deref(), Some(host.name.as_str()));
    let mut s = simple_scene(1920, 1080);
    let id = s.active_comp_id.clone();
    let mut target = None;
    for div in 1..=4 {
        let stats = engine
            .render_viewport_wgpu(&s, &id, 0, div, &mut target)
            .unwrap();
        assert!(!stats.cached);
        assert_eq!((stats.width, stats.height), (1920 / div, 1080 / div));
        let display = target.as_ref().unwrap();
        assert_eq!(display.size(), (stats.width, stats.height));
        assert_eq!(display.texture().format(), wgpu::TextureFormat::Rgba8Unorm);
        let view = display.view().clone();
        assert!(
            !engine
                .render_viewport_wgpu(&s, &id, 8, div, &mut target)
                .unwrap()
                .cached
        );
        let start = Instant::now();
        for _ in 0..20 {
            let hit = engine
                .render_viewport_wgpu(&s, &id, 0, div, &mut target)
                .unwrap();
            assert!(hit.cached);
            assert_eq!(target.as_ref().unwrap().view(), &view);
        }
        let ms = start.elapsed().as_secs_f64() * 1000. / 20.;
        eprintln!("{} /{div} 1080p cached {ms:.4} ms", host.name);
        assert!(ms < 16.6);
        assert_eq!(engine.cached_frames(&s, &id), [0, 8]);
    }
    assert!(
        engine
            .render_viewport_wgpu(&s, &id, 0, 99, &mut target)
            .unwrap()
            .cached
    );
    {
        let mut lock = engine.gpu.lock();
        let gpu = lock.as_mut().unwrap();
        assert!(gpu.encoder.is_none() && gpu.staging.is_none());
        // Test-only synchronization: verify the cache restored frame 0 over 8.
        let image = gpu.download(target.as_ref().unwrap().texture()).unwrap();
        assert_eq!(&image.rgba8[(12 * 480 + 12) * 4..][..4], &[255, 0, 0, 255]);
        assert_eq!(&image.rgba8[(12 * 480 + 36) * 4..][..4], &[0, 0, 255, 255]);
    }
    assert_eq!(
        engine.sample_pixel_approx(&s, &id, 0, 48., 48.),
        Some([255, 0, 0, 255])
    );
    s.active_comp_mut().unwrap().layers[0]
        .shape_spec
        .as_mut()
        .unwrap()
        .fill_rgba = [0., 1., 0., 1.];
    assert!(engine.cached_frames(&s, &id).is_empty());
    let changed = engine
        .render_viewport_wgpu(&s, &id, 0, 0, &mut target)
        .unwrap();
    assert_eq!(changed.resolution_div, 1);
    assert!(!changed.cached);
    assert_eq!(
        engine.sample_pixel_approx(&s, &id, 0, 48., 48.),
        Some([0, 255, 0, 255])
    );
}

#[test]
fn preview_eviction_and_cpu_samples() {
    let mut s = simple_scene(192, 96);
    let id = s.active_comp_id.clone();
    let engine = RenderEngine::new(EngineConfig {
        gpu_cache_bytes: 192 * 96 * 4 * 5,
        ram_cache_bytes: 192 * 96 * 4 * 4,
        ..Default::default()
    })
    .unwrap();
    let mut target = None;
    for frame in 0..8 {
        engine
            .render_viewport_wgpu(&s, &id, frame, 1, &mut target)
            .unwrap();
    }
    let frames = engine.cached_frames(&s, &id);
    assert!(!frames.contains(&0) && frames.contains(&7));
    assert!(engine.cache_usage_bytes().1 <= 192 * 96 * 4 * 5);
    for div in 1..=4 {
        let f = engine.render_viewport_cpu(&s, &id, -1, div).unwrap();
        assert_eq!((f.width, f.height), (192 / div, 96 / div));
        let i = 4 * ((48 / div) * f.width + 36 / div) as usize;
        assert_eq!(&f.rgba8[i..i + 4], &[255, 0, 0, 255]);
        assert_eq!(
            engine.sample_pixel_approx(&s, &id, -1, 36., 48.),
            Some([255, 0, 0, 255])
        );
        assert_eq!(engine.sample_pixel_approx(&s, &id, -1, 192., 0.), None);
    }
    let mut all = vec![-1];
    all.extend(frames);
    assert_eq!(engine.cached_frames(&s, &id), all);
    s.metadata
        .insert("v".into(), serde_json::json!({"a":[1,2]}));
    assert!(engine.cached_frames(&s, &id).is_empty());
    let cpu = RenderEngine::new(EngineConfig {
        use_gpu: false,
        ..Default::default()
    })
    .unwrap();
    assert!(
        cpu.render_viewport_wgpu(&s, &id, 0, 4, &mut target)
            .is_err()
    );
    assert_eq!(cpu.render_viewport_cpu(&s, &id, 0, 4).unwrap().width, 48);
}

#[test]
fn ellipse_spans_match_scalar_raster() {
    for (w, h) in [(130, 80), (139, 93)] {
        for dims in [[75.3, 33.7], [48., 48.], [20.5, 2.], [90., 80.]] {
            for stroke in [0., 2., 3.5] {
                let mut spec = shape(dims, stroke, [0.1, 0.6, 0.2, 0.7]);
                spec.fill_rgba = [0.8, 0.4, 0.2, 0.75];
                let mut reference = FrameBuffer::new_empty(w, h);
                raster::shape(&mut reference, &spec, [w as f32 * 0.5, h as f32 * 0.5], 0.);
                let fast = raster::layer_shape((w, h), &spec, 1, true);
                let x = (w - fast.width) / 2;
                let y = (h - fast.height) / 2;
                for j in 0..h {
                    for i in 0..w {
                        let src = if i >= x && i < w - x && j >= y && j < h - y {
                            &fast.rgba8[((j - y) * fast.width + i - x) as usize * 4..][..4]
                        } else {
                            &[0; 4]
                        };
                        assert_eq!(
                            src,
                            &reference.rgba8[((j * w + i) * 4) as usize..][..4],
                            "{i},{j} {dims:?} stroke={stroke}"
                        );
                    }
                }
            }
        }
    }
}

#[cfg(windows)]
#[test]
fn raster_cold_and_warm_speed() {
    let mut scene = SceneIr::new_default("Orbit");
    let c = scene.active_comp_mut().unwrap();
    let bg = c.layers.pop().unwrap();
    let title = &mut c.layers[0];
    let spec = title.text_spec.as_mut().unwrap();
    spec.text = "OurVideo".into();
    spec.font_family = "Arial".into();
    spec.font_size = 223.;
    spec.letter_spacing = -9.;
    title.transform.scale.keyframes = [(0, 72.), (65, 100.), (180, 100.), (286, 112.)]
        .into_iter()
        .map(|(frame, v)| Vec2Keyframe {
            frame,
            value: [v, v],
            interpolation: InterpolationKind::Bezier,
            in_tangent: BezierHandle { dx: -0.65, dy: 0. },
            out_tangent: BezierHandle { dx: 0.32, dy: 0. },
        })
        .collect();
    let layer = |id: &str| Layer::new_solid(id, id, [0.; 4], 300, 1920, 1080);
    let mut sub = layer("caption");
    sub.kind = LayerKind::Text;
    sub.text_spec = Some(TextSpec {
        text: "MOTION    /    STUDY     01".into(),
        letter_spacing: 9.,
        font_size: 31.,
        font_weight: 500,
        ..Default::default()
    });
    sub.transform.position.default_value = [960., 708.];
    c.layers.push(sub);
    for (id, size, pos, rot, stroke) in [
        ("satellite", [60., 60.], [456., 373.], 0., 0.),
        ("orbit", [1510., 440.], [960., 540.], -21., 3.),
        ("solar", [475., 475.], [1445., 398.], 0., 0.),
        ("inner", [982., 982.], [960., 540.], 0., 2.),
        ("horizon", [960., 960.], [385., 953.], 0., 0.),
    ] {
        let mut l = layer(id);
        l.kind = LayerKind::Shape;
        l.shape_spec = Some(shape(size, stroke, [0.52, 0.93, 0.87, 0.7]));
        l.transform.position.default_value = pos;
        l.transform.rotation.default_value = rot;
        c.layers.push(l);
    }
    c.layers.push(bg);
    let engine = RenderEngine::new(Default::default()).unwrap();
    let mut target = None;
    let mut render = |frame| {
        engine
            .render_viewport_wgpu(&scene, &scene.active_comp_id, frame, 1, &mut target)
            .unwrap()
    };
    let cold = render(0);
    assert!(!cold.cached);
    let mut warm = 0.;
    for frame in 1..=30 {
        let stats = render(frame);
        assert!(!stats.cached);
        warm += stats.elapsed_ms / 30.;
    }
    let cached = render(0);
    assert!(cached.cached);
    eprintln!(
        "{} 1080p eight layers: cold {:.3} ms, warm unique {warm:.3} ms, cached {:.4} ms, raster {:.2} MiB",
        engine.gpu_name().unwrap(),
        cold.elapsed_ms,
        cached.elapsed_ms,
        engine.raster.bytes() as f32 / 1048576.
    );
    assert!(warm < 16.6);
    let actual = {
        let mut lock = engine.gpu.lock();
        let gpu = lock.as_mut().unwrap();
        assert!(gpu.staging.is_none());
        gpu.download(target.as_ref().unwrap().texture()).unwrap()
    };
    // Full-resolution export takes the original separate raster, transform,
    // and blend passes. The GPU distance function may differ by one byte.
    let expected = engine
        .render_frame(&scene, &scene.active_comp_id, 0)
        .unwrap();
    let max_diff = actual
        .rgba8
        .iter()
        .zip(&expected.rgba8)
        .map(|(a, b)| a.abs_diff(*b))
        .max()
        .unwrap();
    assert!(
        max_diff <= 2,
        "viewport vs export max channel error {max_diff}"
    );
}
