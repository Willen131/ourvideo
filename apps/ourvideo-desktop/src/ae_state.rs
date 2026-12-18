//! Transient desktop state. Never serialized into a scene or synchronized as edits.
use crate::{
    edit::{PROPS, Prop, Track},
    icons::AeIcon,
    theme::LabelColor,
};
use ourvideo_core::{Layer, Transform2D};
use std::collections::{BTreeMap, BTreeSet, HashMap};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ActiveTool {
    #[default]
    Select,
    Hand,
    Zoom,
    Rotate,
    PanBehind,
    Shape,
    Pen,
    Text,
    Puppet,
}

impl ActiveTool {
    fn description(self) -> (&'static str, &'static str, AeIcon) {
        match self {
            Self::Select => ("Selection", "V", AeIcon::ToolSelect),
            Self::Hand => ("Hand", "H", AeIcon::ToolHand),
            Self::Zoom => ("Zoom", "Z", AeIcon::ToolZoom),
            Self::Rotate => ("Rotation", "W", AeIcon::ToolRotate),
            Self::PanBehind => ("Pan Behind (Anchor Point)", "Y", AeIcon::ToolPanBehind),
            Self::Shape => ("Rectangle", "Q", AeIcon::ToolShape),
            Self::Pen => ("Pen", "G", AeIcon::ToolPen),
            Self::Text => ("Horizontal Type", "Ctrl+T", AeIcon::ToolText),
            Self::Puppet => ("Puppet Position Pin", "Ctrl+P", AeIcon::ToolPuppet),
        }
    }
    pub fn shortcut_hint(self) -> &'static str {
        self.description().1
    }
    pub fn icon(self) -> AeIcon {
        self.description().2
    }
    pub fn as_str(self) -> &'static str {
        self.description().0
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum WorkspacePreset {
    #[default]
    Default,
    Animation,
    Effects,
    Minimal,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum LeftPanelTab {
    #[default]
    Project,
    EffectControls,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum RightDrawerId {
    #[default]
    Info,
    Preview,
    EffectsPresets,
    EssentialGraphics,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum FocusedPanel {
    Project,
    EffectControls,
    #[default]
    CompViewer,
    Timeline,
    Info,
    Preview,
    EffectsPresets,
    EssentialGraphics,
}

#[repr(u32)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum PreviewResolution {
    #[default]
    Full = 1,
    Half = 2,
    Third = 3,
    Quarter = 4,
}

impl PreviewResolution {
    pub fn divisor(self) -> u32 {
        self as u32
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::Full => "Full",
            Self::Half => "Half",
            Self::Third => "Third",
            Self::Quarter => "Quarter",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ViewerOverlays {
    pub transparency_grid: bool,
    pub guides: bool,
    pub safe_zones: bool,
    pub grid: bool,
    pub view_3d: bool,
    pub fast_preview_adaptive: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LayerUiFlags {
    pub label: LabelColor,
    pub audio_muted: bool,
    pub collapse_transform: bool,
    pub quality_draft: bool,
    pub frame_blend: bool,
    pub motion_blur: bool,
    pub is_3d: bool,
}

impl Default for LayerUiFlags {
    fn default() -> Self {
        Self {
            label: LabelColor::None,
            audio_muted: false,
            collapse_transform: false,
            quality_draft: false,
            frame_blend: false,
            motion_blur: false,
            is_3d: false,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LayerTwirlState {
    pub expanded: bool,
    pub masks_open: bool,
    pub effects_open: bool,
    pub transform_open: bool,
    pub essential_open: bool,
    pub revealed_props: BTreeSet<Prop>,
    pub filtered_mode: bool,
    pub separate_dimensions: bool,
}

fn animated(layer: &Layer, p: Prop) -> bool {
    let track = p.track(layer, 0);
    let expression = match track {
        Track::Scalar(t) => &t.expression,
        Track::Vector(t, _) => &t.expression,
    };
    track.len() != 0 || expression.as_deref().is_some_and(|s| !s.trim().is_empty())
}

impl LayerTwirlState {
    fn filter(&mut self, props: BTreeSet<Prop>) {
        self.revealed_props = props;
        self.filtered_mode = !self.revealed_props.is_empty();
        self.transform_open = self.filtered_mode;
        self.filtered_mode |= self.effects_open || self.masks_open;
        self.expanded = self.filtered_mode;
    }

    pub fn toggle_group(&mut self, masks: bool, additive: bool) {
        let open = self.expanded
            && if masks {
                self.masks_open
            } else {
                self.effects_open
            };
        let only_group =
            self.filtered_mode && !self.transform_open && self.masks_open != self.effects_open;
        let show = !open || (!additive && !only_group);
        if !additive || !self.expanded {
            self.transform_open = false;
            self.revealed_props.clear();
            self.masks_open = false;
            self.effects_open = false;
        }
        if masks {
            self.masks_open = show;
        } else {
            self.effects_open = show;
        }
        self.expanded = self.masks_open || self.effects_open || self.transform_open;
        self.filtered_mode =
            self.expanded && (!self.transform_open || !self.revealed_props.is_empty());
    }

    pub fn toggle_prop_shortcut(&mut self, prop: Prop, shift_additive: bool) {
        if !shift_additive || !self.expanded {
            self.effects_open = false;
            self.masks_open = false;
        }
        let mut props = BTreeSet::new();
        if self.expanded && self.transform_open && self.filtered_mode {
            if shift_additive {
                props = self.revealed_props.clone();
            } else if self.revealed_props == BTreeSet::from([prop]) {
                self.filter(props);
                return;
            }
        }
        if !props.insert(prop) {
            props.remove(&prop);
        }
        self.filter(props);
    }

    pub fn reveal_animated(&mut self, layer: &Layer, shift_additive: bool) {
        if !shift_additive || !self.expanded {
            self.effects_open = false;
            self.masks_open = false;
        }
        let mut props: BTreeSet<_> = PROPS.into_iter().filter(|&p| animated(layer, p)).collect();
        if self.expanded && self.filtered_mode && self.transform_open {
            if shift_additive {
                props.extend(&self.revealed_props);
            } else if props == self.revealed_props {
                props.clear();
            }
        }
        self.filter(props);
    }

    pub fn reveal_modified_in(&mut self, layer: &Layer, width: u32, height: u32) {
        self.modified_from(layer, &Transform2D::centered(width, height));
    }

    fn modified_from(&mut self, layer: &Layer, base: &Transform2D) {
        let t = &layer.transform;
        let props = PROPS
            .into_iter()
            .filter(|&p| {
                animated(layer, p)
                    || match p {
                        Prop::Position => t.position.default_value != base.position.default_value,
                        Prop::Anchor => t.anchor.default_value != base.anchor.default_value,
                        Prop::Scale => t.scale.default_value != base.scale.default_value,
                        Prop::Rotation => t.rotation.default_value != base.rotation.default_value,
                        Prop::Opacity => t.opacity.default_value != base.opacity.default_value,
                    }
            })
            .collect();
        self.effects_open = !layer.effects.is_empty();
        self.masks_open = !layer.masks.is_empty();
        self.filter(props);
    }

    pub fn toggle_main(&mut self) {
        self.expanded = !self.expanded;
        self.filtered_mode = false;
        self.revealed_props.clear();
    }
}

/// Half-open [start, end) in composition frames.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WorkArea {
    pub start: i64,
    pub end: i64,
}

impl WorkArea {
    pub fn clamp(&mut self, duration: i64) {
        if duration <= 0 {
            *self = Self::default();
            return;
        }
        self.start = self.start.clamp(0, duration - 1);
        self.end = self.end.clamp(self.start + 1, duration);
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct PickWhipState {
    pub source_layer_id: String,
    pub source_prop: Option<Prop>,
    pub origin: egui::Pos2,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DragPayload {
    BuiltinEffect(String),
    OfxEffect(String),
    SmartTemplate(String),
    Asset(String),
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct InfoPixelSample {
    pub comp_pos: Option<[f32; 2]>,
    pub rgba: Option<[u8; 4]>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SnapshotScenario {
    #[default]
    Default,
    TimelineTwirl,
    GraphEditor,
    EffectsTabs,
    PickWhipGizmo,
}

impl SnapshotScenario {
    pub fn from_str(s: &str) -> Option<Self> {
        match s
            .trim()
            .to_ascii_lowercase()
            .replace(['-', '_'], "")
            .as_str()
        {
            "default" => Some(Self::Default),
            "timelinetwirl" => Some(Self::TimelineTwirl),
            "grapheditor" => Some(Self::GraphEditor),
            "effectstabs" => Some(Self::EffectsTabs),
            "pickwhipgizmo" => Some(Self::PickWhipGizmo),
            _ => None,
        }
    }
}

#[derive(Clone, Debug)]
pub struct AeUiState {
    pub active_tool: ActiveTool,
    pub workspace: WorkspacePreset,
    pub left_tab: LeftPanelTab,
    pub left_visible: bool,
    pub open_drawers: BTreeSet<RightDrawerId>,
    pub focused_panel: FocusedPanel,
    pub preview_resolution: PreviewResolution,
    pub overlays: ViewerOverlays,
    pub layer_flags: HashMap<String, LayerUiFlags>,
    twirls: HashMap<String, LayerTwirlState>,
    twirls_revision: u64,
    pub work_areas: BTreeMap<String, WorkArea>,
    pub pick_whip: Option<PickWhipState>,
    pub drag_payload: Option<DragPayload>,
    pub info_pixel: InfoPixelSample,
    pub snapshot_scenario: SnapshotScenario,
}

impl Default for AeUiState {
    fn default() -> Self {
        Self {
            active_tool: ActiveTool::Select,
            workspace: WorkspacePreset::Default,
            left_tab: LeftPanelTab::Project,
            left_visible: true,
            open_drawers: Self::default_drawers(),
            focused_panel: FocusedPanel::CompViewer,
            preview_resolution: PreviewResolution::Full,
            overlays: ViewerOverlays::default(),
            layer_flags: HashMap::new(),
            twirls: HashMap::new(),
            twirls_revision: 0,
            work_areas: BTreeMap::new(),
            pick_whip: None,
            drag_payload: None,
            info_pixel: InfoPixelSample::default(),
            snapshot_scenario: SnapshotScenario::Default,
        }
    }
}

impl AeUiState {
    pub fn layer_flags_mut(&mut self, layer: &Layer) -> &mut LayerUiFlags {
        self.layer_flags
            .entry(layer.id.clone())
            .or_insert_with(|| LayerUiFlags {
                label: LabelColor::default_for_kind(layer.kind),
                ..Default::default()
            })
    }

    pub fn twirl(&self, layer_id: &str) -> Option<&LayerTwirlState> {
        self.twirls.get(layer_id)
    }

    pub fn twirls_revision(&self) -> u64 {
        self.twirls_revision
    }

    pub fn twirl_mut(&mut self, layer_id: &str) -> &mut LayerTwirlState {
        self.twirls_revision = self.twirls_revision.wrapping_add(1);
        self.twirls.entry(layer_id.into()).or_default()
    }

    pub fn work_area_for(&mut self, comp_id: &str, duration: i64) -> &mut WorkArea {
        let area = self.work_areas.entry(comp_id.into()).or_insert(WorkArea {
            start: 0,
            end: duration,
        });
        area.clamp(duration);
        area
    }

    fn default_drawers() -> BTreeSet<RightDrawerId> {
        use RightDrawerId::*;
        [Info, Preview, EffectsPresets].into()
    }

    pub fn toggle_drawer(&mut self, drawer: RightDrawerId) {
        if !self.open_drawers.remove(&drawer) {
            self.open_drawers.insert(drawer);
        }
    }

    /// Layout changes preserve per-layer choices, playback bounds and viewer settings.
    pub fn apply_workspace_preset(&mut self, preset: WorkspacePreset) {
        self.workspace = preset;
        self.left_visible = preset != WorkspacePreset::Minimal;
        (self.left_tab, self.open_drawers, self.focused_panel) = match preset {
            WorkspacePreset::Default => (
                LeftPanelTab::Project,
                Self::default_drawers(),
                FocusedPanel::CompViewer,
            ),
            WorkspacePreset::Animation => (
                LeftPanelTab::Project,
                [RightDrawerId::Preview, RightDrawerId::EssentialGraphics].into(),
                FocusedPanel::Timeline,
            ),
            WorkspacePreset::Effects => (
                LeftPanelTab::EffectControls,
                [RightDrawerId::EffectsPresets].into(),
                FocusedPanel::EffectControls,
            ),
            WorkspacePreset::Minimal => (
                LeftPanelTab::Project,
                BTreeSet::new(),
                FocusedPanel::CompViewer,
            ),
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shortcuts_toggle_individual_properties_and_clear_filters() {
        let mut state = LayerTwirlState::default();
        state.toggle_prop_shortcut(Prop::Scale, false);
        assert!(state.expanded && state.transform_open && state.filtered_mode);
        state.toggle_prop_shortcut(Prop::Opacity, true);
        state.toggle_prop_shortcut(Prop::Scale, true);
        assert_eq!(state.revealed_props, BTreeSet::from([Prop::Opacity]));
        state.toggle_prop_shortcut(Prop::Opacity, false);
        assert!(!state.expanded && !state.filtered_mode);
        state.toggle_prop_shortcut(Prop::Rotation, false);
        state.toggle_main();
        assert!(state.revealed_props.is_empty() && !state.expanded);
    }

    #[test]
    fn motion_and_modified_filters_include_expressions_and_respect_comp_size() {
        let mut l = Layer::new_solid("id", "layer", [0.0; 4], 100, 800, 600);
        l.transform.opacity.expression = Some("time".into());
        l.transform.scale.default_value = [75.0, 100.0];
        l.transform
            .rotation
            .keyframes
            .push(serde_json::from_str(r#"{"frame":4,"value":10}"#).unwrap());
        let mut state = LayerTwirlState::default();
        state.reveal_animated(&l, false);
        assert_eq!(
            state.revealed_props,
            BTreeSet::from([Prop::Rotation, Prop::Opacity])
        );
        state.reveal_animated(&l, false);
        assert!(!state.expanded);
        state.toggle_prop_shortcut(Prop::Anchor, false);
        state.reveal_animated(&l, true);
        assert!(state.revealed_props.contains(&Prop::Anchor));
        state.reveal_modified_in(&l, 800, 600);
        assert_eq!(
            state.revealed_props,
            BTreeSet::from([Prop::Rotation, Prop::Opacity, Prop::Scale])
        );
    }

    #[test]
    fn work_areas_stay_local_and_presets_preserve_choices() {
        let mut ui = AeUiState::default();
        let layer = Layer::new_solid("id", "layer", [0.0; 4], 100, 800, 600);
        assert_eq!(ui.open_drawers.len(), 3);
        ui.layer_flags_mut(&layer).label = LabelColor::Orange;
        ui.work_area_for("a", 100).start = 45;
        assert_eq!(*ui.work_area_for("b", 50), WorkArea { start: 0, end: 50 });
        assert_eq!(*ui.work_area_for("a", 30), WorkArea { start: 29, end: 30 });
        assert_eq!(*ui.work_area_for("b", 0), WorkArea::default());
        ui.apply_workspace_preset(WorkspacePreset::Minimal);
        assert!(!ui.left_visible && ui.open_drawers.is_empty());
        ui.apply_workspace_preset(WorkspacePreset::Effects);
        assert_eq!(ui.left_tab, LeftPanelTab::EffectControls);
        assert_eq!(ui.layer_flags_mut(&layer).label, LabelColor::Orange);
        assert_eq!(
            SnapshotScenario::from_str("pick-whip-gizmo"),
            Some(SnapshotScenario::PickWhipGizmo)
        );
        assert_eq!(SnapshotScenario::from_str("unexpected"), None);
    }
}
