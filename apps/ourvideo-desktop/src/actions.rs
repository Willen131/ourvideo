//! Decoupled UI action contract emitted by AE panels, topbar, timeline, and graph editor.
//! Executed centrally by `Studio` against `SyncEngine` and `AeUiState`.
use crate::{
    ae_state::{ActiveTool, FocusedPanel, PreviewResolution, WorkspacePreset},
    edit::Prop,
    runtime::Template,
};
use ourvideo_core::{CommandOp, EffectInstance, Layer, LayerKind};

pub enum UiAction {
    ApplyOps(Vec<CommandOp>),
    EditLayer {
        layer_id: String,
        edit: Box<dyn FnOnce(&mut Layer)>,
    },
    SelectLayer {
        layer_id: String,
        additive: bool,
    },
    SelectComp(String),
    NewComp,
    AddMedia(String),
    SelectMask {
        layer_id: String,
        index: usize,
    },
    AddLayer {
        kind: LayerKind,
        template: Option<Template>,
    },
    DeleteSelectedLayers,
    DuplicateSelectedLayer,
    AddEffectToLayer {
        layer_id: String,
        effect: EffectInstance,
    },
    RemoveEffect {
        layer_id: String,
        effect_id: String,
    },
    ToggleEffectEnabled {
        layer_id: String,
        effect_id: String,
    },
    ResetEffect {
        layer_id: String,
        effect_id: String,
    },
    SetFrame(i64),
    TogglePlay,
    StepFrame(i64),
    JumpStart,
    JumpEnd,
    SetWorkArea {
        start: i64,
        end: i64,
    },
    SetTool(ActiveTool),
    SetWorkspace(WorkspacePreset),
    SetFocus(FocusedPanel),
    SetPreviewRes(PreviewResolution),
    SetZoomFit,
    SetZoomPercent(f32),
    Undo,
    Redo,
    Save,
    OpenDialog(&'static str),
    RefreshTemplates,
    ApplyEasyEaseSelected {
        mode: EaseMode,
    },
    ToggleRevealProp {
        prop: Prop,
        additive: bool,
    },
    ToggleRevealAnimated {
        additive: bool,
    },
    RevealModified,
    Status(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EaseMode {
    EasyEase,
    EasyEaseIn,
    EasyEaseOut,
    Linear,
    Hold,
    AutoBezier,
}
