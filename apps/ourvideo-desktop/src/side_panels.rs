//! Right-hand accordion. Body scrolling stays inside the open drawer.
use crate::{
    actions::UiAction,
    ae_state::{AeUiState, DragPayload, RightDrawerId},
    effect_controls_panel::BUILTINS,
    effect_controls_panel::{field, resolve_effect},
    icons::{AeIcon, icon_button, paint_icon},
    project_panel::{drag_item, engine_label, folder, line, search, stripe},
    runtime::Template,
    theme::*,
    topbar::{DRAWERS, RESOLUTIONS},
};
use egui::{
    Align, Align2, Color32, FontId, Id, Layout, Rect, RichText, Sense, Ui, UiBuilder, vec2,
};
use ourvideo_core::{CommandOp, Composition, EffectKind, Layer, LayerKind, SceneIr};
use ourvideo_engine::OfxPluginInfo;
use serde_json::json;

fn mono(value: impl ToString) -> RichText {
    RichText::new(value.to_string())
        .monospace()
        .size(FONT_SMALL)
        .color(TEXT_MAIN)
}
fn info(ui: &mut Ui, ae: &AeUiState, layer: Option<&Layer>, frame: i64, ms: f32) {
    let sample = ae.info_pixel;
    let mut row = line(ui, 42., PANEL_BG);
    let (r, response) = row.allocate_exact_size(vec2(30., 30.), Sense::hover());
    let color = sample
        .rgba
        .map(|[r, g, b, a]| Color32::from_rgba_unmultiplied(r, g, b, a))
        .unwrap_or(BG_DEEP);
    row.painter()
        .rect(r, 1., color, (1., SPLITTER), egui::StrokeKind::Inside);
    response.on_hover_text("Composition pixel");
    let origin = r.right_center() + vec2(12., -9.);
    for i in 0..2 {
        let pos = origin + vec2(0., i as f32 * 18.);
        for j in 0..2 {
            let k = i * 2 + j;
            let value = sample
                .rgba
                .map(|rgba| rgba[k].to_string())
                .unwrap_or_else(|| "—".into());
            row.painter().text(
                pos + vec2(j as f32 * 53., 0.),
                Align2::LEFT_CENTER,
                format!("{} {value:>3}", ["R", "G", "B", "A"][k]),
                FontId::monospace(FONT_SMALL),
                TEXT_MAIN,
            );
        }
        let coord = sample
            .comp_pos
            .map(|xy| format!("{:.0}", xy[i]))
            .unwrap_or_else(|| "—".into());
        row.painter().text(
            pos + vec2(106., 0.),
            Align2::LEFT_CENTER,
            format!("{} {coord}", ["X", "Y"][i]),
            FontId::monospace(FONT_SMALL),
            TEXT_MAIN,
        );
    }
    let name = layer.map_or("—", |l| &l.name);
    let mut row = line(ui, 20., ROW_EVEN);
    row.weak("Layer");
    row.add(egui::Label::new(name).truncate())
        .on_hover_text(name);
    let mut row = line(ui, 20., ROW_ODD);
    row.label(mono(format!("Frame {frame}")));
    row.with_layout(Layout::right_to_left(Align::Center), |ui| {
        ui.label(mono(format!("Render {ms:.1} ms")));
    });
}

pub(crate) fn loop_enabled(ctx: &egui::Context) -> bool {
    ctx.data(|d| d.get_temp::<bool>(Id::new("ae-preview-loop")))
        .unwrap_or(true)
}

fn preview(
    ui: &mut Ui,
    comp: &Composition,
    playing: bool,
    fps: f32,
    ms: f32,
    ae: &mut AeUiState,
    actions: &mut Vec<UiAction>,
) {
    let mut row = line(ui, 27., PANEL_BG);
    row.add_space(((row.available_width() - 159.) * 0.5).max(0.));
    for (icon, tip, action) in [
        (AeIcon::FirstFrame, "First frame", UiAction::JumpStart),
        (AeIcon::StepBack, "Previous frame", UiAction::StepFrame(-1)),
        (
            if playing { AeIcon::Pause } else { AeIcon::Play },
            "Play / Pause (Space)",
            UiAction::TogglePlay,
        ),
        (AeIcon::StepForward, "Next frame", UiAction::StepFrame(1)),
        (AeIcon::LastFrame, "Last frame", UiAction::JumpEnd),
    ] {
        if icon_button(&mut row, 22., icon, icon == AeIcon::Pause, FOCUS_BLUE, tip).clicked() {
            actions.push(action);
        }
    }
    let looping = loop_enabled(ui.ctx());
    if icon_button(
        &mut row,
        22.,
        AeIcon::Loop,
        looping,
        FOCUS_BLUE,
        "Loop playback",
    )
    .clicked()
    {
        ui.data_mut(|d| d.insert_temp(Id::new("ae-preview-loop"), !looping));
    }
    let mut row = line(ui, 20., ROW_EVEN);
    row.weak("Range");
    row.label("Work Area");
    row.add_space(6.);
    row.weak("Frame Rate");
    row.label(mono(format!("{:.2}", comp.fps.to_f64())));
    let mut row = line(ui, 22., ROW_ODD);
    row.weak("Resolution");
    let auto = ae.overlays.fast_preview_adaptive;
    egui::ComboBox::from_id_salt("preview-res")
        .width(77.)
        .selected_text(if auto {
            "Auto"
        } else {
            ae.preview_resolution.label()
        })
        .show_ui(&mut row, |ui| {
            if ui.selectable_label(auto, "Auto").clicked() {
                ae.overlays.fast_preview_adaptive = true;
            }
            for res in RESOLUTIONS {
                if ui
                    .selectable_label(!auto && ae.preview_resolution == res, res.label())
                    .clicked()
                {
                    ae.overlays.fast_preview_adaptive = false;
                    actions.push(UiAction::SetPreviewRes(res));
                }
            }
        });
    row.add_space(6.);
    row.weak("Skip");
    row.label(mono(0));
    line(ui, 20., PANEL_BG).label(
        mono(format!("{fps:.2} FPS   /   {ms:.1} ms")).color(if ms <= 16.6 {
            RAM_GREEN
        } else {
            TEXT_DIM
        }),
    );
}

fn category(kind: EffectKind) -> &'static str {
    match kind {
        EffectKind::GaussianBlur | EffectKind::DirectionalBlur => "Blur & Sharpen",
        EffectKind::ColorCurves | EffectKind::LutCube => "Color Correction",
        EffectKind::Displacement => "Distort",
        EffectKind::ChromaKey => "Keying",
        EffectKind::Glow => "Stylize",
        EffectKind::OfxPlugin => "OpenFX Plugins",
    }
}

#[derive(Clone, Copy)]
enum Preset<'a> {
    Builtin(&'static str),
    Plugin(&'a OfxPluginInfo),
    Smart(&'a Template),
}
impl<'a> Preset<'a> {
    fn name(self) -> &'a str {
        match self {
            Self::Builtin(n) => n,
            Self::Plugin(p) => &p.label,
            Self::Smart(t) => &t.name,
        }
    }
    fn payload(self) -> DragPayload {
        match self {
            Self::Builtin(name) => DragPayload::BuiltinEffect(name.into()),
            Self::Plugin(p) => DragPayload::OfxEffect(p.plugin_id.clone()),
            Self::Smart(t) => DragPayload::SmartTemplate(t.template_id.clone()),
        }
    }
    fn matches(self, query: &str) -> bool {
        self.name().to_lowercase().contains(query)
            || match self {
                Self::Builtin(_) => false,
                Self::Plugin(p) => p.plugin_id.to_lowercase().contains(query),
                Self::Smart(t) => {
                    t.template_id.to_lowercase().contains(query)
                        || engine_label(t.engine).to_lowercase().contains(query)
                }
            }
    }
    fn apply(self, layer: Option<&Layer>, plugins: &[OfxPluginInfo]) -> UiAction {
        if let Self::Smart(t) = self {
            return UiAction::AddLayer {
                kind: LayerKind::SmartPrecomp,
                template: Some(t.clone()),
            };
        }
        if let Some(l) = layer.filter(|l| !l.locked)
            && let Some(effect) = resolve_effect(&self.payload(), plugins)
        {
            UiAction::AddEffectToLayer {
                layer_id: l.id.clone(),
                effect,
            }
        } else {
            UiAction::Status("Select an unlocked layer to apply an effect".into())
        }
    }
}

fn presets(
    ui: &mut Ui,
    layer: Option<&Layer>,
    plugins: &[OfxPluginInfo],
    templates: &[Template],
    ae: &mut AeUiState,
    query: &mut String,
    actions: &mut Vec<UiAction>,
) {
    search(ui, query);
    let filter = query.trim().to_lowercase();
    let spacious = ui.available_height() >= 360.;
    egui::ScrollArea::vertical()
        .id_salt("fx-tree")
        .show(ui, |ui| {
            let mut index = 0;
            let mut found = false;
            for name in [
                "Blur & Sharpen",
                "Color Correction",
                "Distort",
                "Keying",
                "Stylize",
                "OpenFX Plugins",
                "Smart Pre-comps (Remotion / HyperFrames)",
            ] {
                let mut items: Vec<Preset<'_>> = match name {
                    "OpenFX Plugins" => plugins.iter().map(Preset::Plugin).collect(),
                    "Smart Pre-comps (Remotion / HyperFrames)" => {
                        templates.iter().map(Preset::Smart).collect()
                    }
                    _ => BUILTINS
                        .into_iter()
                        .filter(|(kind, _)| category(*kind) == name)
                        .map(|(_, label)| Preset::Builtin(label))
                        .collect(),
                };
                if !filter.is_empty() && !name.to_lowercase().contains(&filter) {
                    items.retain(|item| item.matches(&filter));
                    if items.is_empty() {
                        continue;
                    }
                }
                found = true;
                if !folder(
                    ui,
                    name,
                    spacious
                        || matches!(
                            name,
                            "Blur & Sharpen" | "OpenFX Plugins" | "Color Correction"
                        ),
                    &filter,
                ) {
                    continue;
                }
                if items.is_empty() {
                    let mut row = line(ui, 20., ROW_EVEN);
                    row.add_space(19.);
                    row.weak("None loaded");
                }
                for item in items {
                    let (r, resp) = ui.allocate_exact_size(
                        vec2(ui.available_width(), 20.),
                        Sense::click_and_drag(),
                    );
                    let p = ui.painter_at(r);
                    p.rect_filled(
                        r,
                        0,
                        if resp.hovered() {
                            ROW_HOVER
                        } else {
                            stripe(index)
                        },
                    );
                    index += 1;
                    let icon = if matches!(item, Preset::Smart(_)) {
                        AeIcon::SmartPrecomp
                    } else {
                        AeIcon::FxBadge
                    };
                    paint_icon(
                        &p,
                        Rect::from_center_size(r.left_center() + vec2(28., 0.), vec2(14., 14.)),
                        icon,
                        TEXT_DIM,
                    );
                    p.text(
                        r.left_center() + vec2(41., 0.),
                        Align2::LEFT_CENTER,
                        item.name(),
                        FontId::proportional(FONT_SIZE),
                        TEXT_MAIN,
                    );
                    drag_item(ui, &resp, ae, item.name(), || item.payload());
                    if resp.double_clicked() {
                        actions.push(item.apply(layer, plugins));
                    }
                    resp.on_hover_text(format!(
                        "{} — double-click to apply or drag to a layer",
                        item.name()
                    ));
                }
            }
            if !found {
                ui.weak("No matching effects or presets");
            }
        });
}

fn essential(
    ui: &mut Ui,
    scene: &SceneIr,
    comp: &Composition,
    layer: Option<&Layer>,
    actions: &mut Vec<UiAction>,
) {
    let Some(l) = layer else {
        ui.weak("Select a layer");
        return;
    };
    let mut row = line(ui, 22., PANEL_ALT);
    if let Some(spec) = &l.smart_precomp {
        row.label(
            RichText::new(engine_label(spec.engine))
                .color(HOT_TEXT)
                .background_color(ROW_SELECTED),
        );
    }
    row.add(egui::Label::new(RichText::new(&l.name).strong()).truncate());
    let controls: Vec<_> = scene
        .essential_controls
        .iter()
        .filter(|c| c.target_layer_id == l.id)
        .collect();
    if l.locked {
        ui.disable();
    }
    for (index, c) in controls.iter().enumerate() {
        let mut v = c.value.clone();
        field(ui, index, &c.id, &c.label, &mut v, None, Some(c));
        if v != c.value {
            actions.push(UiAction::ApplyOps(vec![
                CommandOp::SetEssentialControlValue {
                    control_id: c.id.clone(),
                    value: v,
                },
            ]));
        }
    }
    if let Some(spec) = &l.smart_precomp {
        line(ui, 20., PANEL_BG).label(mono(format!(
            "handleFrames   {} / {}",
            spec.handle_before, spec.handle_after
        )));
        let hash = if spec.content_hash.is_empty() {
            "Pending bake".into()
        } else {
            spec.content_hash.chars().take(14).collect::<String>()
        };
        line(ui, 20., PANEL_BG)
            .label(mono(format!("Content hash   {hash}")))
            .on_hover_text(&spec.content_hash);
        ui.push_id("props", |ui| {
            for (i, (key, old)) in spec.props.iter().enumerate() {
                if controls
                    .iter()
                    .any(|c| c.target_path.ends_with(&format!("props.{key}")))
                {
                    continue;
                }
                let mut v = old.clone();
                field(ui, i, key, key, &mut v, None, None);
                if v != *old {
                    actions.push(UiAction::ApplyOps(vec![CommandOp::SetSmartPrecompProps {
                        comp_id: comp.id.clone(),
                        layer_id: l.id.clone(),
                        props_patch: [(key.clone(), v)].into(),
                    }]));
                }
            }
        });
    } else if let Some(spec) = &l.text_spec {
        ui.push_id("text", |ui| {
            let mut text = spec.text.clone();
            let mut size = json!(spec.font_size);
            let mut color = json!(spec.color_rgba);
            ui.add(
                egui::TextEdit::multiline(&mut text)
                    .desired_rows(2)
                    .desired_width(f32::INFINITY)
                    .margin(4),
            );
            field(ui, 0, "fontSize", "Font Size", &mut size, None, None);
            field(ui, 1, "color", "Fill", &mut color, None, None);
            let font_size = size.as_f64().unwrap_or(spec.font_size as f64) as f32;
            let rgba = serde_json::from_value(color).unwrap_or(spec.color_rgba);
            if text != spec.text || font_size != spec.font_size || rgba != spec.color_rgba {
                actions.push(UiAction::ApplyOps(vec![CommandOp::SetTextContent {
                    comp_id: comp.id.clone(),
                    layer_id: l.id.clone(),
                    text,
                    font_size: Some(font_size),
                    color_rgba: Some(rgba),
                }]));
            }
        });
    } else if l.kind == LayerKind::Solid {
        let mut color = l.solid_color_rgba.unwrap_or([0., 0., 0., 1.]);
        let mut row = line(ui, 23., ROW_EVEN);
        row.label("Solid Color");
        if row
            .color_edit_button_rgba_unmultiplied(&mut color)
            .changed()
        {
            actions.push(UiAction::EditLayer {
                layer_id: l.id.clone(),
                edit: Box::new(move |layer| {
                    layer.solid_color_rgba = Some(color);
                    layer
                        .property_locks
                        .insert("solid_color_rgba".into(), ourvideo_core::LockOwner::Human);
                }),
            });
        }
    } else if let Some(shape) = &l.shape_spec {
        let mut next = shape.clone();
        for (name, color) in [
            ("Fill Color", &mut next.fill_rgba),
            ("Stroke Color", &mut next.stroke_rgba),
        ] {
            let mut row = line(ui, 23., ROW_EVEN);
            row.label(name);
            row.color_edit_button_rgba_unmultiplied(color);
        }
        for (name, value) in [
            ("Stroke Width", &mut next.stroke_width),
            ("Corner Radius", &mut next.corner_radius),
        ] {
            let mut row = line(ui, 23., ROW_ODD);
            row.label(name);
            row.add(
                egui::DragValue::new(value)
                    .range(0.0..=f32::MAX)
                    .speed(0.25)
                    .suffix(" px"),
            );
        }
        let mut row = line(ui, 23., ROW_EVEN);
        row.label("Size");
        for (axis, value) in ["W ", "H "].into_iter().zip(&mut next.size) {
            row.add(
                egui::DragValue::new(value)
                    .range(1.0..=f32::MAX)
                    .prefix(axis),
            );
        }
        if next != *shape {
            actions.push(UiAction::EditLayer {
                layer_id: l.id.clone(),
                edit: Box::new(move |layer| {
                    layer.shape_spec = Some(next);
                    layer
                        .property_locks
                        .insert("shape_spec".into(), ourvideo_core::LockOwner::Human);
                }),
            });
        }
    } else if controls.is_empty() {
        ui.weak("Select a text or Smart Pre-comp layer");
    }
}

#[allow(clippy::too_many_arguments)]
pub fn draw_right_drawer_stack(
    ui: &mut egui::Ui,
    scene: &SceneIr,
    comp: &Composition,
    layer: Option<&Layer>,
    frame: i64,
    playing: bool,
    fps_measured: f32,
    ms_measured: f32,
    plugins: &[OfxPluginInfo],
    templates: &[Template],
    ae: &mut AeUiState,
    effects_search: &mut String,
    actions: &mut Vec<UiAction>,
) {
    ui.spacing_mut().item_spacing.y = 0.;
    let height = (ui.available_height() - 22. * DRAWERS.len() as f32).max(0.);
    use RightDrawerId::*;
    let current = ae.open_drawers.clone();
    let flex = current
        .iter()
        .filter(|d| matches!(d, EffectsPresets | EssentialGraphics))
        .count() as f32;
    let fixed: f32 = if current.contains(&Info) { 82. } else { 0. }
        + if current.contains(&Preview) { 96. } else { 0. };
    let scale = ((height - 64. * flex).max(height * 0.5) / fixed.max(1_f32)).min(1.);
    let remaining = (height - fixed * scale) / flex.max(1.);
    for (drawer, focus, name) in DRAWERS {
        let active = current.contains(&drawer);
        let height = match drawer {
            Info => 82. * scale,
            Preview => 96. * scale,
            _ => remaining,
        };
        let (r, response) = ui.allocate_exact_size(vec2(ui.available_width(), 22.), Sense::click());
        let p = ui.painter_at(r);
        p.rect_filled(
            r,
            0,
            if response.hovered() {
                ROW_HOVER
            } else {
                PANEL_HEADER
            },
        );
        p.hline(r.x_range(), r.bottom() - 0.5, (1., SPLITTER));
        paint_icon(
            &p,
            Rect::from_center_size(r.left_center() + vec2(11., 0.), vec2(12., 12.)),
            if active {
                AeIcon::TwirlDown
            } else {
                AeIcon::TwirlRight
            },
            TEXT_DIM,
        );
        let title = p.text(
            r.left_center() + vec2(22., 0.),
            Align2::LEFT_CENTER,
            name,
            FontId::proportional(FONT_SIZE),
            if active { TEXT_MAIN } else { TEXT_DIM },
        );
        if active && ae.focused_panel == focus {
            p.hline(title.x_range(), r.bottom() - 2., (2., FOCUS_BLUE));
        }
        if response.clicked() {
            ae.toggle_drawer(drawer);
            actions.push(UiAction::SetFocus(focus));
            ui.ctx().request_repaint();
        }
        if !active || height <= 0. {
            continue;
        }
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
        if ui.rect_contains_pointer(rect) && ui.input(|i| i.pointer.any_pressed()) {
            actions.push(UiAction::SetFocus(focus));
        }
        let mut body = ui.new_child(
            UiBuilder::new()
                .id_salt(drawer)
                .max_rect(rect)
                .layout(Layout::top_down(Align::Min)),
        );
        body.shrink_clip_rect(rect);
        body.painter().rect_filled(rect, 0, PANEL_BG);
        if drawer == RightDrawerId::EffectsPresets {
            presets(
                &mut body,
                layer,
                plugins,
                templates,
                ae,
                effects_search,
                actions,
            );
        } else {
            egui::ScrollArea::vertical()
                .id_salt(drawer)
                .show(&mut body, |ui| match drawer {
                    RightDrawerId::Info => info(ui, ae, layer, frame, ms_measured),
                    RightDrawerId::Preview => {
                        preview(ui, comp, playing, fps_measured, ms_measured, ae, actions)
                    }
                    RightDrawerId::EssentialGraphics => {
                        ui.push_id(layer.map(|l| &l.id), |ui| {
                            essential(ui, scene, comp, layer, actions)
                        });
                    }
                    RightDrawerId::EffectsPresets => unreachable!(),
                });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        effect_controls_panel::draw_effect_controls_panel, project_panel::draw_project_panel,
        runtime::local_templates,
    };
    use egui::{Event, PointerButton, RawInput, pos2};

    #[test]
    fn presets_use_stable_ids_and_refuse_locked_layers() {
        let mut layer = Layer::new_solid("target", "Target", [0.; 4], 30, 1280, 720);
        let p = OfxPluginInfo {
            plugin_id: "org.fx.grain".into(),
            label: "Film Grain".into(),
            major_version: 1,
            minor_version: 0,
            params: vec![],
        };
        let preset = Preset::Plugin(&p);
        assert!(preset.matches("grain"));
        let plugins = std::slice::from_ref(&p);
        assert!(
            matches!(preset.apply(Some(&layer),plugins),UiAction::AddEffectToLayer{layer_id,effect} if layer_id=="target" && effect.plugin_id.as_deref()==Some("org.fx.grain"))
        );
        layer.locked = true;
        assert!(matches!(
            preset.apply(Some(&layer), plugins),
            UiAction::Status(_)
        ));
        for (kind, name) in BUILTINS {
            assert_eq!(
                resolve_effect(&Preset::Builtin(name).payload(), &[])
                    .unwrap()
                    .kind,
                kind
            );
        }
        let templates = local_templates();
        assert!(matches!(
            Preset::Smart(&templates[0]).apply(None, &[]),
            UiAction::AddLayer {
                kind: LayerKind::SmartPrecomp,
                template: Some(_)
            }
        ));
    }

    fn input(events: Vec<Event>) -> RawInput {
        RawInput {
            events,
            screen_rect: Some(Rect::from_min_size(pos2(0., 0.), vec2(278., 430.))),
            ..Default::default()
        }
    }
    fn pointer(pos: egui::Pos2, pressed: bool) -> Event {
        Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        }
    }

    #[test]
    fn drawer_filter_and_drop_target() {
        let ctx = egui::Context::default();
        apply_spectrum_theme(&ctx);
        let scene = SceneIr::new_default("Test");
        let comp = scene.active_comp().unwrap();
        let layer = comp.layers.first();
        let mut ae = AeUiState::default();
        let mut actions = vec![];
        let preview = pos2(50., 115.);
        let mut filter = "directional".to_string();
        for events in [
            vec![],
            vec![
                Event::PointerMoved(preview),
                pointer(preview, true),
                pointer(preview, false),
            ],
        ] {
            let _ = ctx.run(input(events), |ctx| {
                egui::CentralPanel::default()
                    .frame(egui::Frame::NONE)
                    .show(ctx, |ui| {
                        draw_right_drawer_stack(
                            ui,
                            &scene,
                            comp,
                            layer,
                            0,
                            false,
                            60.,
                            16.,
                            &[],
                            &[],
                            &mut ae,
                            &mut filter,
                            &mut actions,
                        );
                        assert_eq!(ui.cursor().top(), 430.);
                    });
            });
        }
        assert!(!ae.open_drawers.contains(&RightDrawerId::Preview));
        assert!(ae.open_drawers.contains(&RightDrawerId::Info));
        assert!(ae.open_drawers.contains(&RightDrawerId::EffectsPresets));
        ae.open_drawers = [RightDrawerId::EffectsPresets].into();
        let output = ctx.run(input(vec![]), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                draw_right_drawer_stack(
                    ui,
                    &scene,
                    comp,
                    layer,
                    0,
                    false,
                    60.,
                    16.,
                    &[],
                    &[],
                    &mut ae,
                    &mut filter,
                    &mut actions,
                );
            });
        });
        let labels: Vec<_> = output
            .shapes
            .iter()
            .filter_map(|s| match &s.shape {
                egui::Shape::Text(t) => Some(t.galley.text()),
                _ => None,
            })
            .collect();
        assert!(labels.contains(&"Directional Blur"));
        assert!(!labels.contains(&"Gaussian Blur"));
        let drop = pos2(40., 130.);
        actions.clear();
        ae.drag_payload = Some(DragPayload::BuiltinEffect("Glow".into()));
        for pressed in [true, false] {
            let _ = ctx.run(
                input(vec![Event::PointerMoved(drop), pointer(drop, pressed)]),
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        draw_effect_controls_panel(
                            ui,
                            &scene,
                            comp,
                            layer,
                            &[],
                            &mut ae,
                            &mut actions,
                        );
                    });
                },
            );
        }
        assert!(ae.drag_payload.is_none());
        assert!(
            matches!(actions.as_slice(),[UiAction::AddEffectToLayer{effect,..}] if effect.kind==EffectKind::Glow)
        );
    }

    #[test]
    fn compact_panels_draw_without_editing_the_scene() {
        let ctx = egui::Context::default();
        apply_spectrum_theme(&ctx);
        let scene = SceneIr::new_default("Test");
        let comp = scene.active_comp().unwrap();
        let mut ae = AeUiState::default();
        let templates = local_templates();
        let mut actions = vec![];
        let mut layer = crate::edit::layer(comp, LayerKind::SmartPrecomp, Some(&templates[0]));
        layer.effects = BUILTINS
            .into_iter()
            .map(|(kind, _)| crate::effect_controls_panel::effect(kind, None))
            .collect();
        for view in 0..6 {
            let _ = ctx.run(input(vec![]), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| match view {
                    0 => draw_project_panel(
                        ui,
                        &scene,
                        &comp.id,
                        &mut ae,
                        &templates,
                        &mut String::new(),
                        &mut String::new(),
                        &mut actions,
                    ),
                    1 => draw_effect_controls_panel(
                        ui,
                        &scene,
                        comp,
                        Some(&layer),
                        &[],
                        &mut ae,
                        &mut actions,
                    ),
                    _ => {
                        ae.open_drawers = [DRAWERS[view - 2].0].into();
                        draw_right_drawer_stack(
                            ui,
                            &scene,
                            comp,
                            Some(&layer),
                            0,
                            false,
                            60.,
                            16.,
                            &[],
                            &templates,
                            &mut ae,
                            &mut String::new(),
                            &mut actions,
                        );
                    }
                });
            });
        }
        assert!(actions.is_empty());
    }
}
