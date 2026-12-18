use crate::scene::{
    BezierHandle, BlendMode, EffectInstance, EssentialControl, InterpolationKind, Layer, LockOwner,
    MaskPath, MediaAsset, MutationOrigin, TrackMatte,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum CommandOp {
    AddLayer {
        comp_id: String,
        layer: Box<Layer>,
        #[serde(default)]
        index: Option<usize>,
    },
    RemoveLayer {
        comp_id: String,
        layer_id: String,
    },
    ReorderLayer {
        comp_id: String,
        layer_id: String,
        new_index: usize,
    },
    SetLayerTiming {
        comp_id: String,
        layer_id: String,
        in_frame: Option<i64>,
        out_frame: Option<i64>,
        start_frame: Option<i64>,
        media_in_frame: Option<i64>,
    },
    SetLayerParent {
        comp_id: String,
        layer_id: String,
        parent_id: Option<String>,
    },
    SetLayerBlendMode {
        comp_id: String,
        layer_id: String,
        blend_mode: BlendMode,
    },
    SetLayerTrackMatte {
        comp_id: String,
        layer_id: String,
        track_matte: Option<TrackMatte>,
    },
    SetScalarProperty {
        comp_id: String,
        layer_id: String,
        property_path: String, // e.g. "transform.rotation" | "transform.opacity"
        value: f64,
        #[serde(default)]
        frame: Option<i64>,
        #[serde(default)]
        interpolation: Option<InterpolationKind>,
        #[serde(default)]
        in_tangent: Option<BezierHandle>,
        #[serde(default)]
        out_tangent: Option<BezierHandle>,
    },
    SetVec2Property {
        comp_id: String,
        layer_id: String,
        property_path: String, // e.g. "transform.position" | "transform.scale" | "transform.anchor"
        value: [f64; 2],
        #[serde(default)]
        frame: Option<i64>,
        #[serde(default)]
        interpolation: Option<InterpolationKind>,
        #[serde(default)]
        in_tangent: Option<BezierHandle>,
        #[serde(default)]
        out_tangent: Option<BezierHandle>,
    },
    ApplyEasyEase {
        comp_id: String,
        layer_id: String,
        property_path: String,
        frame: i64,
    },
    SetPropertyLock {
        comp_id: String,
        layer_id: String,
        property_path: String,
        locked_by: Option<LockOwner>,
    },
    UpsertMask {
        comp_id: String,
        layer_id: String,
        mask: MaskPath,
    },
    UpsertEffect {
        comp_id: String,
        layer_id: String,
        effect: EffectInstance,
    },
    SetSmartPrecompProps {
        comp_id: String,
        layer_id: String,
        props_patch: BTreeMap<String, serde_json::Value>,
    },
    SetTextContent {
        comp_id: String,
        layer_id: String,
        text: String,
        #[serde(default)]
        font_size: Option<f32>,
        #[serde(default)]
        color_rgba: Option<[f32; 4]>,
    },
    UpsertEssentialControl {
        control: EssentialControl,
    },
    SetEssentialControlValue {
        control_id: String,
        value: serde_json::Value,
    },
    UpsertAsset {
        asset: MediaAsset,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CommandBatch {
    pub batch_id: String,
    pub label: String,
    #[serde(default = "default_true")]
    pub atomic: bool,
    pub ops: Vec<CommandOp>,
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MutationReceipt {
    pub epoch: u64,
    pub origin: MutationOrigin,
    pub applied: bool,
    pub skipped_human_locks: Vec<String>,
    pub dirty_generator_layers: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BatchReceipt {
    pub batch_id: String,
    pub label: String,
    pub pre_epoch: u64,
    pub post_epoch: u64,
    pub origin: MutationOrigin,
    pub applied_ops: usize,
    pub skipped_human_locks: Vec<String>,
    pub dirty_generator_layers: Vec<String>,
    pub rolled_back: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UndoResult {
    pub epoch: u64,
    pub label: String,
    pub remaining_undo: usize,
    pub remaining_redo: usize,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HotSwapMedia {
    pub asset: MediaAsset,
    pub content_hash: String,
    pub handle_before: u32,
    pub handle_after: u32,
    #[serde(default)]
    pub expected_epoch: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CurveSample {
    pub layer_id: String,
    pub property_path: String,
    pub keyframe_frames: Vec<i64>,
    pub interpolations: Vec<InterpolationKind>,
    pub in_tangents: Vec<BezierHandle>,
    pub out_tangents: Vec<BezierHandle>,
    pub human_locked: bool,
}
