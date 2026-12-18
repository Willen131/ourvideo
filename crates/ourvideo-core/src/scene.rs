use crate::error::{OurVideoError, Result};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

pub const SCENE_SCHEMA_VERSION: &str = "ourvideo.scene.v1";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct FrameRate {
    pub num: u32,
    pub den: u32,
}

impl FrameRate {
    pub const FPS_24: Self = Self { num: 24, den: 1 };
    pub const FPS_30: Self = Self { num: 30, den: 1 };
    pub const FPS_60: Self = Self { num: 60, den: 1 };
    pub const FPS_29_97: Self = Self {
        num: 30000,
        den: 1001,
    };

    pub fn new(num: u32, den: u32) -> Result<Self> {
        if num == 0 || den == 0 {
            return Err(OurVideoError::InvalidScene(
                "frame rate num and den must be >= 1".into(),
            ));
        }
        Ok(Self { num, den })
    }

    #[inline]
    pub fn to_f64(self) -> f64 {
        self.num as f64 / self.den as f64
    }

    #[inline]
    pub fn frame_to_seconds(self, frame: i64) -> f64 {
        (frame as f64) * (self.den as f64) / (self.num as f64)
    }

    #[inline]
    pub fn seconds_to_frame(self, seconds: f64) -> i64 {
        (seconds * self.to_f64()).round() as i64
    }
}

impl Default for FrameRate {
    fn default() -> Self {
        Self::FPS_60
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AlphaMode {
    Opaque,
    Straight,
    Premultiplied,
}

impl Default for AlphaMode {
    fn default() -> Self {
        Self::Premultiplied
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MediaAssetKind {
    Video,
    Image,
    Audio,
    Lottie,
    PrebakedAlpha,
    LutCube,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MediaAsset {
    pub id: String,
    pub name: String,
    pub kind: MediaAssetKind,
    pub path: String,
    #[serde(default)]
    pub width: u32,
    #[serde(default)]
    pub height: u32,
    #[serde(default)]
    pub duration_frames: i64,
    #[serde(default)]
    pub fps: FrameRate,
    #[serde(default)]
    pub alpha_mode: AlphaMode,
    #[serde(default)]
    pub content_hash: Option<String>,
    #[serde(default)]
    pub handle_before: u32,
    #[serde(default)]
    pub handle_after: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OwnershipDomain {
    Compositor,
    Generator,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LockOwner {
    Human,
    Agent,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MutationOrigin {
    Gui,
    Agent,
    Baker,
    System,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum BlendMode {
    #[default]
    Normal,
    Add,
    Multiply,
    Screen,
    Overlay,
    Darken,
    Lighten,
    ColorDodge,
    ColorBurn,
    HardLight,
    SoftLight,
    Difference,
    Exclusion,
    Hue,
    Saturation,
    Color,
    Luminosity,
    StencilAlpha,
}

impl BlendMode {
    pub const ALL: [BlendMode; 18] = [
        BlendMode::Normal,
        BlendMode::Add,
        BlendMode::Multiply,
        BlendMode::Screen,
        BlendMode::Overlay,
        BlendMode::Darken,
        BlendMode::Lighten,
        BlendMode::ColorDodge,
        BlendMode::ColorBurn,
        BlendMode::HardLight,
        BlendMode::SoftLight,
        BlendMode::Difference,
        BlendMode::Exclusion,
        BlendMode::Hue,
        BlendMode::Saturation,
        BlendMode::Color,
        BlendMode::Luminosity,
        BlendMode::StencilAlpha,
    ];
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum TrackMatteMode {
    #[default]
    None,
    Alpha,
    AlphaInverted,
    Luma,
    LumaInverted,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct TrackMatte {
    pub mode: TrackMatteMode,
    pub matte_layer_id: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum InterpolationKind {
    Linear,
    #[default]
    Bezier,
    Hold,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct BezierHandle {
    pub dx: f64,
    pub dy: f64,
}

impl Default for BezierHandle {
    fn default() -> Self {
        Self { dx: 0.25, dy: 0.0 }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScalarKeyframe {
    pub frame: i64,
    pub value: f64,
    #[serde(default)]
    pub interpolation: InterpolationKind,
    #[serde(default = "default_in_handle")]
    pub in_tangent: BezierHandle,
    #[serde(default = "default_out_handle")]
    pub out_tangent: BezierHandle,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Vec2Keyframe {
    pub frame: i64,
    pub value: [f64; 2],
    #[serde(default)]
    pub interpolation: InterpolationKind,
    #[serde(default = "default_in_handle")]
    pub in_tangent: BezierHandle,
    #[serde(default = "default_out_handle")]
    pub out_tangent: BezierHandle,
}

fn default_in_handle() -> BezierHandle {
    // House Settle cubic Bezier (.22, 0, .25, 1) -> in handle offset from (1,1) is (-0.75, 0.0)
    BezierHandle { dx: -0.75, dy: 0.0 }
}

fn default_out_handle() -> BezierHandle {
    BezierHandle { dx: 0.22, dy: 0.0 }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AnimatedScalar {
    pub domain: OwnershipDomain,
    #[serde(default)]
    pub locked_by: Option<LockOwner>,
    pub default_value: f64,
    #[serde(default)]
    pub expression: Option<String>,
    #[serde(default)]
    pub keyframes: Vec<ScalarKeyframe>,
}

impl AnimatedScalar {
    pub fn compositor(default_value: f64) -> Self {
        Self {
            domain: OwnershipDomain::Compositor,
            locked_by: None,
            default_value,
            expression: None,
            keyframes: Vec::new(),
        }
    }

    pub fn sort_keyframes(&mut self) {
        self.keyframes.sort_by_key(|k| k.frame);
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AnimatedVec2 {
    pub domain: OwnershipDomain,
    #[serde(default)]
    pub locked_by: Option<LockOwner>,
    pub default_value: [f64; 2],
    #[serde(default)]
    pub expression: Option<String>,
    #[serde(default)]
    pub keyframes: Vec<Vec2Keyframe>,
}

impl AnimatedVec2 {
    pub fn compositor(default_value: [f64; 2]) -> Self {
        Self {
            domain: OwnershipDomain::Compositor,
            locked_by: None,
            default_value,
            expression: None,
            keyframes: Vec::new(),
        }
    }

    pub fn sort_keyframes(&mut self) {
        self.keyframes.sort_by_key(|k| k.frame);
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Transform2D {
    pub anchor: AnimatedVec2,
    pub position: AnimatedVec2,
    pub scale: AnimatedVec2,
    pub rotation: AnimatedScalar,
    pub opacity: AnimatedScalar,
}

impl Transform2D {
    pub fn centered(width: u32, height: u32) -> Self {
        let cx = width as f64 * 0.5;
        let cy = height as f64 * 0.5;
        Self {
            anchor: AnimatedVec2::compositor([0.0, 0.0]),
            position: AnimatedVec2::compositor([cx, cy]),
            scale: AnimatedVec2::compositor([100.0, 100.0]),
            rotation: AnimatedScalar::compositor(0.0),
            opacity: AnimatedScalar::compositor(100.0),
        }
    }
}

impl Default for Transform2D {
    fn default() -> Self {
        Self::centered(1920, 1080)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum MaskMode {
    #[default]
    Add,
    Subtract,
    Intersect,
    None,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MaskVertex {
    pub pos: [f64; 2],
    pub in_handle: [f64; 2],
    pub out_handle: [f64; 2],
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MaskPath {
    pub id: String,
    pub name: String,
    pub mode: MaskMode,
    #[serde(default)]
    pub inverted: bool,
    #[serde(default)]
    pub feather_px: f32,
    #[serde(default = "default_one_f32")]
    pub opacity: f32,
    #[serde(default = "default_true")]
    pub closed: bool,
    pub vertices: Vec<MaskVertex>,
}

fn default_one_f32() -> f32 {
    1.0
}
fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EffectKind {
    Glow,
    GaussianBlur,
    DirectionalBlur,
    ColorCurves,
    LutCube,
    Displacement,
    ChromaKey,
    OfxPlugin,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EffectInstance {
    pub id: String,
    pub kind: EffectKind,
    #[serde(default)]
    pub plugin_id: Option<String>,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default)]
    pub locked_by: Option<LockOwner>,
    #[serde(default)]
    pub params: BTreeMap<String, serde_json::Value>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SmartPrecompEngine {
    Remotion,
    Hyperframes,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum QualityTier {
    #[default]
    Proxy,
    Master,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SmartPrecompSpec {
    pub engine: SmartPrecompEngine,
    pub template_id: String,
    #[serde(default)]
    pub source_path: Option<String>,
    #[serde(default)]
    pub props: BTreeMap<String, serde_json::Value>,
    #[serde(default)]
    pub content_hash: String,
    #[serde(default)]
    pub quality_tier: QualityTier,
    #[serde(default)]
    pub baked_asset_id: Option<String>,
    #[serde(default = "default_handle_frames")]
    pub handle_before: u32,
    #[serde(default = "default_handle_frames")]
    pub handle_after: u32,
    #[serde(default)]
    pub vector_fallback_lottie: bool,
}

fn default_handle_frames() -> u32 {
    24
}

impl SmartPrecompSpec {
    pub fn compute_content_hash(
        &self,
        width: u32,
        height: u32,
        fps: FrameRate,
        duration_frames: i64,
    ) -> String {
        let mut hasher = Sha256::new();
        hasher.update(format!(
            "{:?}|{}|{:?}|{}x{}|{}/{}|{}|{}|{}",
            self.engine,
            self.template_id,
            self.quality_tier,
            width,
            height,
            fps.num,
            fps.den,
            duration_frames,
            self.handle_before,
            self.handle_after
        ));
        if let Ok(props_json) = serde_json::to_string(&self.props) {
            hasher.update(props_json.as_bytes());
        }
        hex::encode(hasher.finalize())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TextSpec {
    pub text: String,
    pub font_family: String,
    pub font_size: f32,
    pub font_weight: u16,
    pub letter_spacing: f32,
    pub line_height: f32,
    pub color_rgba: [f32; 4],
    #[serde(default)]
    pub align: String,
}

impl Default for TextSpec {
    fn default() -> Self {
        Self {
            text: "OurVideo".into(),
            font_family: "Inter".into(),
            font_size: 72.0,
            font_weight: 600,
            letter_spacing: 0.0,
            line_height: 1.15,
            color_rgba: [1.0, 1.0, 1.0, 1.0],
            align: "center".into(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ShapeSpec {
    pub shape_kind: String, // "rect" | "ellipse" | "rounded_rect" | "polygon" | "path"
    pub size: [f32; 2],
    #[serde(default)]
    pub corner_radius: f32,
    pub fill_rgba: [f32; 4],
    #[serde(default)]
    pub stroke_rgba: [f32; 4],
    #[serde(default)]
    pub stroke_width: f32,
    #[serde(default)]
    pub vertices: Vec<MaskVertex>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LayerKind {
    Solid,
    Media,
    Text,
    Shape,
    Lottie,
    Precomp,
    SmartPrecomp,
    Null,
    Adjustment,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Layer {
    pub id: String,
    pub name: String,
    pub kind: LayerKind,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default)]
    pub solo: bool,
    #[serde(default)]
    pub shy: bool,
    #[serde(default)]
    pub locked: bool,
    #[serde(default)]
    pub parent_id: Option<String>,
    pub in_frame: i64,
    pub out_frame: i64,
    pub start_frame: i64,
    #[serde(default)]
    pub media_in_frame: i64,
    #[serde(default)]
    pub handle_before: u32,
    #[serde(default)]
    pub handle_after: u32,
    #[serde(default)]
    pub blend_mode: BlendMode,
    #[serde(default)]
    pub track_matte: Option<TrackMatte>,
    #[serde(default)]
    pub asset_id: Option<String>,
    #[serde(default)]
    pub precomp_id: Option<String>,
    #[serde(default)]
    pub solid_color_rgba: Option<[f32; 4]>,
    #[serde(default)]
    pub text_spec: Option<TextSpec>,
    #[serde(default)]
    pub shape_spec: Option<ShapeSpec>,
    #[serde(default)]
    pub smart_precomp: Option<SmartPrecompSpec>,
    #[serde(default)]
    pub transform: Transform2D,
    #[serde(default)]
    pub masks: Vec<MaskPath>,
    #[serde(default)]
    pub effects: Vec<EffectInstance>,
    #[serde(default)]
    pub property_locks: BTreeMap<String, LockOwner>,
}

impl Layer {
    pub fn new_solid(id: impl Into<String>, name: impl Into<String>, color: [f32; 4], out_frame: i64, w: u32, h: u32) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            kind: LayerKind::Solid,
            enabled: true,
            solo: false,
            shy: false,
            locked: false,
            parent_id: None,
            in_frame: 0,
            out_frame,
            start_frame: 0,
            media_in_frame: 0,
            handle_before: 0,
            handle_after: 0,
            blend_mode: BlendMode::Normal,
            track_matte: None,
            asset_id: None,
            precomp_id: None,
            solid_color_rgba: Some(color),
            text_spec: None,
            shape_spec: None,
            smart_precomp: None,
            transform: Transform2D::centered(w, h),
            masks: Vec::new(),
            effects: Vec::new(),
            property_locks: BTreeMap::new(),
        }
    }

    #[inline]
    pub fn is_active_at_frame(&self, comp_frame: i64) -> bool {
        self.enabled && comp_frame >= self.in_frame && comp_frame < self.out_frame
    }

    /// Exact conversion from Composition global frame to Layer local media frame.
    #[inline]
    pub fn comp_frame_to_layer_frame(&self, comp_frame: i64) -> i64 {
        (comp_frame - self.start_frame) + self.media_in_frame
    }

    /// Inverse conversion from Layer local media frame to Composition global frame.
    #[inline]
    pub fn layer_frame_to_comp_frame(&self, layer_frame: i64) -> i64 {
        (layer_frame - self.media_in_frame) + self.start_frame
    }

    /// Returns true if sliding `[in_frame, out_frame]` stays inside already-baked
    /// `handle_before` / `handle_after` bounds (0ms zero-rebake).
    pub fn can_trim_without_rebake(&self, new_in: i64, new_out: i64) -> bool {
        if new_out <= new_in {
            return false;
        }
        let min_in = self.in_frame.saturating_sub(self.handle_before as i64);
        let max_out = self.out_frame.saturating_add(self.handle_after as i64);
        new_in >= min_in && new_out <= max_out
    }

    pub fn is_property_human_locked(&self, prop_path: &str) -> bool {
        if self.property_locks.get(prop_path) == Some(&LockOwner::Human) {
            return true;
        }
        match prop_path {
            "transform.anchor" => self.transform.anchor.locked_by == Some(LockOwner::Human),
            "transform.position" => self.transform.position.locked_by == Some(LockOwner::Human),
            "transform.scale" => self.transform.scale.locked_by == Some(LockOwner::Human),
            "transform.rotation" => self.transform.rotation.locked_by == Some(LockOwner::Human),
            "transform.opacity" => self.transform.opacity.locked_by == Some(LockOwner::Human),
            _ => false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AudioClip {
    pub id: String,
    pub asset_id: String,
    pub start_frame: i64,
    pub in_frame: i64,
    pub out_frame: i64,
    #[serde(default)]
    pub gain_db: f32,
    #[serde(default)]
    pub muted: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TimelineMarker {
    pub frame: i64,
    pub label: String,
    #[serde(default = "default_marker_hex")]
    pub color_hex: String,
}

fn default_marker_hex() -> String {
    "#D97706".into()
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Composition {
    pub id: String,
    pub name: String,
    pub width: u32,
    pub height: u32,
    pub fps: FrameRate,
    pub duration_frames: i64,
    pub background_rgba: [f32; 4],
    pub layers: Vec<Layer>,
    #[serde(default)]
    pub audio_tracks: Vec<AudioClip>,
    #[serde(default)]
    pub markers: Vec<TimelineMarker>,
}

impl Composition {
    pub fn find_layer(&self, layer_id: &str) -> Option<&Layer> {
        self.layers.iter().find(|l| l.id == layer_id)
    }

    pub fn find_layer_mut(&mut self, layer_id: &str) -> Option<&mut Layer> {
        self.layers.iter_mut().find(|l| l.id == layer_id)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EssentialControlType {
    Slider,
    Color,
    Text,
    Checkbox,
    Dropdown,
    Point2d,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EssentialControl {
    pub id: String,
    pub label: String,
    pub control_type: EssentialControlType,
    pub target_layer_id: String,
    pub target_path: String,
    pub domain: OwnershipDomain,
    #[serde(default)]
    pub min: Option<f64>,
    #[serde(default)]
    pub max: Option<f64>,
    #[serde(default)]
    pub options: Option<Vec<String>>,
    pub value: serde_json::Value,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SceneIr {
    pub schema_version: String,
    pub project_id: String,
    pub name: String,
    pub mutation_epoch: u64,
    pub last_origin: MutationOrigin,
    pub active_comp_id: String,
    #[serde(default)]
    pub assets: BTreeMap<String, MediaAsset>,
    pub compositions: BTreeMap<String, Composition>,
    #[serde(default)]
    pub essential_controls: Vec<EssentialControl>,
    #[serde(default)]
    pub metadata: BTreeMap<String, serde_json::Value>,
}

impl SceneIr {
    pub fn new_default(project_name: impl Into<String>) -> Self {
        let comp_id = "comp_main".to_string();
        let mut bg = Layer::new_solid(
            "layer_bg",
            "Backdrop Solid",
            [0.06, 0.065, 0.075, 1.0],
            300,
            1920,
            1080,
        );
        bg.transform.position = AnimatedVec2::compositor([960.0, 540.0]);

        let mut title = Layer::new_solid(
            "layer_hero_title",
            "OurVideo Title",
            [0.95, 0.96, 0.98, 1.0],
            300,
            1920,
            1080,
        );
        title.kind = LayerKind::Text;
        title.solid_color_rgba = None;
        title.text_spec = Some(TextSpec {
            text: "OurVideo Studio".into(),
            font_family: "Inter".into(),
            font_size: 84.0,
            font_weight: 700,
            letter_spacing: -1.5,
            line_height: 1.1,
            color_rgba: [0.96, 0.97, 0.99, 1.0],
            align: "center".into(),
        });

        let comp = Composition {
            id: comp_id.clone(),
            name: "Main Composition".into(),
            width: 1920,
            height: 1080,
            fps: FrameRate::FPS_60,
            duration_frames: 300,
            background_rgba: [0.05, 0.055, 0.065, 1.0],
            layers: vec![title, bg],
            audio_tracks: Vec::new(),
            markers: vec![TimelineMarker {
                frame: 0,
                label: "Intro".into(),
                color_hex: "#E59A2E".into(),
            }],
        };

        let mut compositions = BTreeMap::new();
        compositions.insert(comp_id.clone(), comp);

        Self {
            schema_version: SCENE_SCHEMA_VERSION.into(),
            project_id: uuid::Uuid::new_v4().to_string(),
            name: project_name.into(),
            mutation_epoch: 0,
            last_origin: MutationOrigin::System,
            active_comp_id: comp_id,
            assets: BTreeMap::new(),
            compositions,
            essential_controls: Vec::new(),
            metadata: BTreeMap::new(),
        }
    }

    pub fn active_comp(&self) -> Result<&Composition> {
        self.compositions
            .get(&self.active_comp_id)
            .ok_or_else(|| OurVideoError::NotFound(format!("active comp {}", self.active_comp_id)))
    }

    pub fn active_comp_mut(&mut self) -> Result<&mut Composition> {
        let id = self.active_comp_id.clone();
        self.compositions
            .get_mut(&id)
            .ok_or_else(|| OurVideoError::NotFound(format!("active comp {id}")))
    }

    pub fn validate(&self) -> Result<()> {
        if self.schema_version != SCENE_SCHEMA_VERSION {
            return Err(OurVideoError::InvalidScene(format!(
                "unsupported schemaVersion: {}",
                self.schema_version
            )));
        }
        if !self.compositions.contains_key(&self.active_comp_id) {
            return Err(OurVideoError::InvalidScene(format!(
                "activeCompId '{}' missing in compositions",
                self.active_comp_id
            )));
        }
        for (aid, asset) in &self.assets {
            if asset.fps.num == 0 || asset.fps.den == 0 {
                return Err(OurVideoError::InvalidScene(format!(
                    "asset '{aid}' has zero fps component"
                )));
            }
        }
        for (cid, comp) in &self.compositions {
            if comp.width < 16 || comp.height < 16 || comp.duration_frames < 1 {
                return Err(OurVideoError::InvalidScene(format!(
                    "composition '{cid}' has invalid dimensions or duration"
                )));
            }
            if comp.fps.num == 0 || comp.fps.den == 0 {
                return Err(OurVideoError::InvalidScene(format!(
                    "composition '{cid}' has zero fps component"
                )));
            }
            let mut seen_ids = std::collections::HashSet::with_capacity(comp.layers.len());
            for layer in &comp.layers {
                if !seen_ids.insert(layer.id.as_str()) {
                    return Err(OurVideoError::InvalidScene(format!(
                        "duplicate layer id '{}' in composition '{cid}'",
                        layer.id
                    )));
                }
                validate_vec2_track(&layer.id, "anchor", &layer.transform.anchor)?;
                validate_vec2_track(&layer.id, "position", &layer.transform.position)?;
                validate_vec2_track(&layer.id, "scale", &layer.transform.scale)?;
                validate_scalar_track(&layer.id, "rotation", &layer.transform.rotation)?;
                validate_scalar_track(&layer.id, "opacity", &layer.transform.opacity)?;
            }
            // Detect parent cycles cleanly
            for layer in &comp.layers {
                let mut cur = layer.parent_id.as_deref();
                let mut hops = 0usize;
                while let Some(pid) = cur {
                    if pid == layer.id {
                        return Err(OurVideoError::InvalidScene(format!(
                            "parent cycle detected on layer '{}'",
                            layer.id
                        )));
                    }
                    hops += 1;
                    if hops > comp.layers.len() + 1 {
                        return Err(OurVideoError::InvalidScene(format!(
                            "parent cycle detected near layer '{}'",
                            layer.id
                        )));
                    }
                    cur = comp.find_layer(pid).and_then(|p| p.parent_id.as_deref());
                }
            }
        }
        Ok(())
    }
}

fn validate_scalar_track(layer_id: &str, name: &str, track: &AnimatedScalar) -> Result<()> {
    if !track.default_value.is_finite() {
        return Err(OurVideoError::InvalidScene(format!(
            "layer '{layer_id}' {name} default value is non-finite"
        )));
    }
    let mut prev: Option<i64> = None;
    for kf in &track.keyframes {
        if !kf.value.is_finite() || !kf.in_tangent.dx.is_finite() || !kf.in_tangent.dy.is_finite() || !kf.out_tangent.dx.is_finite() || !kf.out_tangent.dy.is_finite() {
            return Err(OurVideoError::InvalidScene(format!(
                "layer '{layer_id}' {name} keyframe at {} has non-finite value",
                kf.frame
            )));
        }
        if let Some(p) = prev
            && kf.frame < p
        {
            return Err(OurVideoError::InvalidScene(format!(
                "layer '{layer_id}' {name} keyframes unsorted ({p} -> {})",
                kf.frame
            )));
        }
        prev = Some(kf.frame);
    }
    Ok(())
}

fn validate_vec2_track(layer_id: &str, name: &str, track: &AnimatedVec2) -> Result<()> {
    if !track.default_value[0].is_finite() || !track.default_value[1].is_finite() {
        return Err(OurVideoError::InvalidScene(format!(
            "layer '{layer_id}' {name} default value is non-finite"
        )));
    }
    let mut prev: Option<i64> = None;
    for kf in &track.keyframes {
        if !kf.value[0].is_finite()
            || !kf.value[1].is_finite()
            || !kf.in_tangent.dx.is_finite()
            || !kf.in_tangent.dy.is_finite()
            || !kf.out_tangent.dx.is_finite()
            || !kf.out_tangent.dy.is_finite()
        {
            return Err(OurVideoError::InvalidScene(format!(
                "layer '{layer_id}' {name} keyframe at {} has non-finite value",
                kf.frame
            )));
        }
        if let Some(p) = prev
            && kf.frame < p
        {
            return Err(OurVideoError::InvalidScene(format!(
                "layer '{layer_id}' {name} keyframes unsorted ({p} -> {})",
                kf.frame
            )));
        }
        prev = Some(kf.frame);
    }
    Ok(())
}
