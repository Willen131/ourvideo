//! Hash borrowed scene fields, including exact floating-point bits. Exhaustive
//! struct patterns make new IR fields a compile-time cache invalidation check.
use crate::*;
use std::hash::{DefaultHasher, Hash, Hasher};

trait Fields {
    fn feed(&self, h: &mut DefaultHasher);
}
macro_rules! scalar {
    ($($ty:ty),*) => {$(
        impl Fields for $ty {
            fn feed(&self, h: &mut DefaultHasher) { self.hash(h); }
        }
    )*};
}
scalar!(u16, u32, u64, i64, bool, String, serde_json::Value);
impl Fields for f32 {
    fn feed(&self, h: &mut DefaultHasher) {
        h.write_u32(self.to_bits());
    }
}
impl Fields for f64 {
    fn feed(&self, h: &mut DefaultHasher) {
        h.write_u64(self.to_bits());
    }
}
impl<T: Fields> Fields for Option<T> {
    fn feed(&self, h: &mut DefaultHasher) {
        self.is_some().hash(h);
        if let Some(v) = self {
            v.feed(h);
        }
    }
}
impl<T: Fields> Fields for [T] {
    fn feed(&self, h: &mut DefaultHasher) {
        self.len().hash(h);
        for v in self {
            v.feed(h);
        }
    }
}
impl<T: Fields, const N: usize> Fields for [T; N] {
    fn feed(&self, h: &mut DefaultHasher) {
        for v in self {
            v.feed(h);
        }
    }
}
impl<T: Fields> Fields for Vec<T> {
    fn feed(&self, h: &mut DefaultHasher) {
        self.as_slice().feed(h);
    }
}
impl<T: Fields> Fields for BTreeMap<String, T> {
    fn feed(&self, h: &mut DefaultHasher) {
        self.len().hash(h);
        for (k, v) in self {
            k.hash(h);
            v.feed(h);
        }
    }
}
macro_rules! enums {
    ($($ty:ty),*) => {$(
        impl Fields for $ty {
            fn feed(&self, h: &mut DefaultHasher) { std::mem::discriminant(self).hash(h); }
        }
    )*};
}
macro_rules! fields {
    ($ty:ident { $($field:ident),* $(,)? }) => {
        impl Fields for $ty {
            fn feed(&self,h:&mut DefaultHasher){
                let Self { $($field),* }=self;
                $($field.feed(h);)*
            }
        }
    };
}
enums!(
    AlphaMode,
    MediaAssetKind,
    OwnershipDomain,
    LockOwner,
    MutationOrigin,
    BlendMode,
    TrackMatteMode,
    InterpolationKind,
    MaskMode,
    EffectKind,
    SmartPrecompEngine,
    QualityTier,
    LayerKind,
    EssentialControlType
);
fields!(FrameRate { num, den });
fields!(MediaAsset {
    id,
    name,
    kind,
    path,
    width,
    height,
    duration_frames,
    fps,
    alpha_mode,
    content_hash,
    handle_before,
    handle_after
});
fields!(TrackMatte {
    mode,
    matte_layer_id
});
fields!(BezierHandle { dx, dy });
fields!(ScalarKeyframe {
    frame,
    value,
    interpolation,
    in_tangent,
    out_tangent
});
fields!(Vec2Keyframe {
    frame,
    value,
    interpolation,
    in_tangent,
    out_tangent
});
fields!(AnimatedScalar {
    domain,
    locked_by,
    default_value,
    expression,
    keyframes
});
fields!(AnimatedVec2 {
    domain,
    locked_by,
    default_value,
    expression,
    keyframes
});
fields!(Transform2D {
    anchor,
    position,
    scale,
    rotation,
    opacity
});
fields!(MaskVertex {
    pos,
    in_handle,
    out_handle
});
fields!(MaskPath {
    id,
    name,
    mode,
    inverted,
    feather_px,
    opacity,
    closed,
    vertices
});
fields!(EffectInstance {
    id,
    kind,
    plugin_id,
    enabled,
    locked_by,
    params
});
fields!(SmartPrecompSpec {
    engine,
    template_id,
    source_path,
    props,
    content_hash,
    quality_tier,
    baked_asset_id,
    handle_before,
    handle_after,
    vector_fallback_lottie
});
fields!(TextSpec {
    text,
    font_family,
    font_size,
    font_weight,
    letter_spacing,
    line_height,
    color_rgba,
    align
});
fields!(ShapeSpec {
    shape_kind,
    size,
    corner_radius,
    fill_rgba,
    stroke_rgba,
    stroke_width,
    vertices
});
fields!(Layer {
    id,
    name,
    kind,
    enabled,
    solo,
    shy,
    locked,
    parent_id,
    in_frame,
    out_frame,
    start_frame,
    media_in_frame,
    handle_before,
    handle_after,
    blend_mode,
    track_matte,
    asset_id,
    precomp_id,
    solid_color_rgba,
    text_spec,
    shape_spec,
    smart_precomp,
    transform,
    masks,
    effects,
    property_locks
});
fields!(AudioClip {
    id,
    asset_id,
    start_frame,
    in_frame,
    out_frame,
    gain_db,
    muted
});
fields!(TimelineMarker {
    frame,
    label,
    color_hex
});
fields!(Composition {
    id,
    name,
    width,
    height,
    fps,
    duration_frames,
    background_rgba,
    layers,
    audio_tracks,
    markers
});
fields!(EssentialControl {
    id,
    label,
    control_type,
    target_layer_id,
    target_path,
    domain,
    min,
    max,
    options,
    value
});
fields!(SceneIr {
    schema_version,
    project_id,
    name,
    mutation_epoch,
    last_origin,
    active_comp_id,
    assets,
    compositions,
    essential_controls,
    metadata
});

pub(crate) fn fast_scene_hash(scene: &SceneIr, comp_id: &str) -> u64 {
    let mut h = DefaultHasher::new();
    comp_id.hash(&mut h);
    scene.feed(&mut h);
    h.finish()
}
pub(crate) fn fast_raster_key(size: (u32, u32), div: u32, layer: &Layer, crop: bool) -> u64 {
    let mut h = DefaultHasher::new();
    (0u8, size, div, crop).hash(&mut h);
    layer.kind.feed(&mut h);
    layer.text_spec.feed(&mut h);
    layer.shape_spec.feed(&mut h);
    h.finish()
}
pub(crate) fn mask_key(size: (u32, u32), div: u32, masks: &[MaskPath]) -> u64 {
    let mut h = DefaultHasher::new();
    (1u8, size, div).hash(&mut h);
    masks.feed(&mut h);
    h.finish()
}
