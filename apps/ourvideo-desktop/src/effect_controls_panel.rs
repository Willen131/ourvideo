//! Layer effect stack. Shared value editors are also used by Essential Graphics.
use crate::{
    actions::UiAction,
    ae_state::{AeUiState, DragPayload},
    icons::{AeIcon, icon_button, paint_icon},
    project_panel::{line, stripe},
    scrub::{ScrubConfig, scrub_value},
    theme::*,
};
use egui::{Color32, Id, RichText, Sense, Ui, vec2};
use ourvideo_core::{
    CommandOp, Composition, EffectInstance, EffectKind, EssentialControl, Layer, LockOwner, SceneIr,
};
use ourvideo_engine::{OfxParamInfo, OfxPluginInfo};
use serde_json::{Value, json};

use EffectKind::*;

pub const BUILTINS: [(EffectKind, &str); 7] = [
    (Glow, "Glow"),
    (GaussianBlur, "Gaussian Blur"),
    (DirectionalBlur, "Directional Blur"),
    (ColorCurves, "Color Curves"),
    (LutCube, "LUT Cube"),
    (Displacement, "Displacement"),
    (ChromaKey, "Chroma Key"),
];
pub fn effect(kind: EffectKind, plugin: Option<&OfxPluginInfo>) -> EffectInstance {
    let values = match kind {
        Glow => json!({"radius":12.,"threshold":0.6,"intensity":1.}),
        GaussianBlur => json!({"radius":6.}),
        DirectionalBlur => json!({"radius":10.,"angle":45.}),
        ColorCurves => json!({"gamma":1.,"contrast":1.,"brightness":0.}),
        LutCube => json!({"path":""}),
        Displacement => json!({"amountX":12.,"amountY":12.}),
        ChromaKey => json!({"color":[0.,1.,0.],"tolerance":0.2,"softness":0.1}),
        OfxPlugin => json!({}),
    };
    let mut fx = EffectInstance {
        id: crate::uid(),
        kind,
        plugin_id: plugin.map(|p| p.plugin_id.clone()),
        enabled: kind != LutCube,
        locked_by: None,
        params: serde_json::from_value(values).unwrap(),
    };
    if let Some(p) = plugin {
        for d in &p.params {
            fx.params.insert(
                d.name.clone(),
                match d.param_type {
                    3 => json!(d.default_val),
                    2 => json!(d.default_val[0] != 0.),
                    _ => json!(d.default_val[0]),
                },
            );
        }
    }
    fx
}

pub(crate) fn effect_menu(
    ui: &mut Ui,
    layer_id: &str,
    plugins: &[OfxPluginInfo],
    actions: &mut Vec<UiAction>,
) {
    let mut picked = None;
    ui.menu_button("Built-in GPU", |ui| {
        for (kind, label) in BUILTINS {
            if ui.button(label).clicked() {
                picked = Some(effect(kind, None));
                ui.close_menu();
            }
        }
    });
    ui.menu_button("OpenFX Plugins", |ui| {
        if plugins.is_empty() {
            ui.weak("No plugins loaded");
        }
        egui::ScrollArea::vertical()
            .max_height(360.)
            .show(ui, |ui| {
                for p in plugins {
                    if ui.button(&p.label).clicked() {
                        picked = Some(effect(EffectKind::OfxPlugin, Some(p)));
                        ui.close_menu();
                    }
                }
            });
    });
    if let Some(effect) = picked {
        actions.push(UiAction::AddEffectToLayer {
            layer_id: layer_id.into(),
            effect,
        });
    }
}

pub(crate) fn resolve_effect(
    payload: &DragPayload,
    plugins: &[OfxPluginInfo],
) -> Option<EffectInstance> {
    match payload {
        DragPayload::BuiltinEffect(name) => BUILTINS
            .into_iter()
            .find(|(k, n)| name == n || *name == format!("{k:?}"))
            .map(|(kind, _)| effect(kind, None)),
        DragPayload::OfxEffect(id) => plugins
            .iter()
            .find(|p| p.plugin_id == *id)
            .map(|p| effect(EffectKind::OfxPlugin, Some(p))),
        _ => None,
    }
}

fn drop_target(
    ui: &Ui,
    rect: egui::Rect,
    layer: &Layer,
    plugins: &[OfxPluginInfo],
    ae: &mut AeUiState,
    actions: &mut Vec<UiAction>,
) {
    if layer.locked || !ui.rect_contains_pointer(rect) {
        return;
    }
    let Some(payload @ (DragPayload::BuiltinEffect(_) | DragPayload::OfxEffect(_))) =
        &ae.drag_payload
    else {
        return;
    };
    ui.painter()
        .rect_stroke(rect, 0, (2., FOCUS_BLUE), egui::StrokeKind::Inside);
    if ui.input(|i| i.pointer.primary_released()) {
        if let Some(effect) = resolve_effect(payload, plugins) {
            actions.push(UiAction::AddEffectToLayer {
                layer_id: layer.id.clone(),
                effect,
            });
        } else {
            actions.push(UiAction::Status("Effect is no longer available".into()));
        }
        ae.drag_payload = None;
        egui::DragAndDrop::clear_payload(ui.ctx());
    }
}

fn number_config(
    key: &str,
    desc: Option<&OfxParamInfo>,
    control: Option<&EssentialControl>,
) -> ScrubConfig<'static> {
    let (min, max, speed) = match key {
        "radius" | "length" => (0., 128., 0.25),
        "angle" => (-180., 180., 0.5),
        "brightness" => (-1., 1., 0.01),
        "gamma" | "contrast" | "intensity" => (0., 4., 0.01),
        "threshold" | "tolerance" | "softness" => (0., 1., 0.005),
        "amountX" | "amountY" => (-200., 200., 0.5),
        "fontSize" => (1., 2500., 0.5),
        _ => (f64::NEG_INFINITY, f64::INFINITY, 0.1),
    };
    let min = desc
        .map(|d| d.min_val[0])
        .or_else(|| control.and_then(|c| c.min))
        .unwrap_or(min);
    let max = desc
        .map(|d| d.max_val[0])
        .or_else(|| control.and_then(|c| c.max))
        .unwrap_or(max);
    let integer = desc.is_some_and(|d| d.param_type == 1);
    let (min, max) = if min <= max {
        (min, max)
    } else {
        (f64::NEG_INFINITY, f64::INFINITY)
    };
    ScrubConfig {
        min,
        max,
        speed: if integer { 1. } else { speed },
        decimals: if integer {
            0
        } else if speed < 0.01 {
            3
        } else {
            2
        },
        ..Default::default()
    }
}

fn number(ui: &mut Ui, id: Id, v: &mut Value, mut cfg: ScrubConfig<'_>, width: f32) {
    if let Some(mut x) = v.as_f64() {
        cfg.width = width.max(1.);
        if scrub_value(ui, id, &mut x, cfg).changed {
            *v = if cfg.decimals == 0 {
                json!(x.round() as i64)
            } else {
                json!(x)
            };
        }
    }
}

fn color_value(ui: &mut Ui, v: &mut Value) -> bool {
    if let Some(s) = v.as_str()
        && s.starts_with('#')
        && let Ok(c) = Color32::from_hex(s)
    {
        let mut rgba = c.to_srgba_unmultiplied();
        if matches!(s.len(), 5 | 9) {
            if ui.color_edit_button_srgba_unmultiplied(&mut rgba).changed() {
                *v = json!(format!(
                    "#{:02X}{:02X}{:02X}{:02X}",
                    rgba[0], rgba[1], rgba[2], rgba[3]
                ));
            }
        } else {
            let mut rgb = [c.r(), c.g(), c.b()];
            if ui.color_edit_button_srgb(&mut rgb).changed() {
                *v = json!(format!("#{:02X}{:02X}{:02X}", rgb[0], rgb[1], rgb[2]));
            }
        }
        return true;
    }
    if let Some(a) = v.as_array()
        && matches!(a.len(), 3 | 4)
        && a.iter().all(Value::is_number)
    {
        let mut rgba = [1.; 4];
        for (component, num) in rgba.iter_mut().zip(a) {
            *component = num.as_f64().unwrap_or_default() as f32;
        }
        if ui.color_edit_button_rgba_unmultiplied(&mut rgba).changed() {
            *v = json!(&rgba[..a.len()]);
        }
        return true;
    }
    false
}

pub(crate) fn field(
    ui: &mut Ui,
    index: usize,
    key: &str,
    label: &str,
    v: &mut Value,
    desc: Option<&OfxParamInfo>,
    control: Option<&EssentialControl>,
) {
    let id = ui.make_persistent_id(("field", key));
    let mut row = line(ui, 20., stripe(index));
    row.add_space(15.);
    let width = (row.available_width() * 0.45).max(1.);
    row.add_sized(
        [width, 18.],
        egui::Label::new(label).truncate().halign(egui::Align::Min),
    )
    .on_hover_text(label);
    let width = row.available_width().max(1.);
    if let Some(options) = control.and_then(|c| c.options.as_ref()) {
        egui::ComboBox::from_id_salt(id)
            .width(width)
            .selected_text(v.as_str().unwrap_or_default())
            .show_ui(&mut row, |ui| {
                for option in options {
                    ui.selectable_value(v, json!(option), option);
                }
            });
    } else if key == "path" || !color_value(&mut row, v) {
        let cfg = number_config(key, desc, control);
        match v {
            Value::String(s) => {
                row.add(
                    egui::TextEdit::singleline(s)
                        .id(id)
                        .margin(vec2(3., 1.))
                        .desired_width((width - 6.).max(1.))
                        .hint_text(if key == "path" { "LUT .cube path" } else { "" }),
                );
            }
            Value::Bool(b) => {
                row.checkbox(b, "");
            }
            Value::Number(_) => number(&mut row, id, v, cfg, width),
            Value::Array(a) if a.iter().all(Value::is_number) => {
                let w = (width + 4.) / a.len().max(1) as f32 - 4.;
                for (i, x) in a.iter_mut().enumerate() {
                    number(&mut row, id.with(i), x, cfg, w);
                }
            }
            _ => {
                row.add(egui::Label::new(v.to_string()).truncate());
            }
        }
    }
}

fn effect_header(
    ui: &mut Ui,
    comp: &Composition,
    l: &Layer,
    fx: &EffectInstance,
    name: &str,
    actions: &mut Vec<UiAction>,
) -> bool {
    let id = ui.make_persistent_id("expanded");
    let mut open = ui.data(|d| d.get_temp::<bool>(id)).unwrap_or(true);
    let mut row = line(ui, 21., Color32::from_gray(38));
    if icon_button(
        &mut row,
        16.,
        AeIcon::FxBadge,
        fx.enabled,
        FOCUS_BLUE,
        "Enable or disable effect",
    )
    .clicked()
        && !l.locked
    {
        actions.push(UiAction::ToggleEffectEnabled {
            layer_id: l.id.clone(),
            effect_id: fx.id.clone(),
        });
    }
    let arrow = if open {
        AeIcon::TwirlDown
    } else {
        AeIcon::TwirlRight
    };
    let twirl = icon_button(&mut row, 14., arrow, false, TEXT_MAIN, "Expand or collapse");
    let path = format!("effects.{}", fx.id);
    let locked = fx.locked_by == Some(LockOwner::Human)
        || l.property_locks.get(&path) == Some(&LockOwner::Human);
    let w = (row.available_width() - 64. - if locked { 18. } else { 0. }).max(1.);
    let title = row
        .add_sized(
            [w, 18.],
            egui::Label::new(RichText::new(name).strong())
                .halign(egui::Align::Min)
                .truncate()
                .sense(Sense::click()),
        )
        .on_hover_text(name);
    if twirl.clicked() || title.clicked() {
        open = !open;
        ui.data_mut(|d| d.insert_temp(id, open));
    }
    if locked {
        let (r, resp) = row.allocate_exact_size(vec2(14., 14.), Sense::click());
        paint_icon(row.painter(), r, AeIcon::HumanShield, HUMAN_LOCK);
        if resp
            .on_hover_text("Locked by Human — click to unlock")
            .clicked()
        {
            actions.push(UiAction::ApplyOps(vec![CommandOp::SetPropertyLock {
                comp_id: comp.id.clone(),
                layer_id: l.id.clone(),
                property_path: path,
                locked_by: None,
            }]));
        }
    }
    if l.locked {
        row.disable();
    }
    if row
        .add(egui::Button::new(RichText::new("Reset").color(HOT_TEXT)).frame(false))
        .clicked()
    {
        actions.push(UiAction::ResetEffect {
            layer_id: l.id.clone(),
            effect_id: fx.id.clone(),
        });
    }
    if icon_button(
        &mut row,
        14.,
        AeIcon::Close,
        false,
        TEXT_MAIN,
        "Remove effect",
    )
    .clicked()
    {
        actions.push(UiAction::RemoveEffect {
            layer_id: l.id.clone(),
            effect_id: fx.id.clone(),
        });
    }
    open
}

pub fn draw_effect_controls_panel(
    ui: &mut egui::Ui,
    scene: &SceneIr,
    comp: &Composition,
    layer: Option<&Layer>,
    plugins: &[OfxPluginInfo],
    ae: &mut AeUiState,
    actions: &mut Vec<UiAction>,
) {
    let rect = ui.available_rect_before_wrap();
    ui.spacing_mut().item_spacing.y = 0.;
    let mut header = line(ui, 22., PANEL_HEADER);
    let Some(layer) = layer else {
        header.weak("Select a layer");
        return;
    };
    let (r, _) = header.allocate_exact_size(vec2(10., 10.), Sense::hover());
    header
        .painter()
        .rect_filled(r, 1., ae.layer_flags_mut(layer).label.color());
    let w = (header.available_width() - 65.).max(1.);
    header
        .add_sized(
            [w, 18.],
            egui::Label::new(RichText::new(&layer.name).strong())
                .halign(egui::Align::Min)
                .truncate(),
        )
        .on_hover_text(&layer.name);
    if layer.locked {
        header.disable();
    }
    header.menu_button("+ Effect", |ui| {
        effect_menu(ui, &layer.id, plugins, actions)
    });
    egui::ScrollArea::vertical()
        .id_salt(("effects", &scene.project_id, &comp.id, &layer.id))
        .show(ui, |ui| {
            if layer.effects.is_empty() {
                ui.add_space(10.);
                ui.add(
                    egui::Label::new(
                        RichText::new(
                            "No effects applied — drag from Effects & Presets or use Effect menu",
                        )
                        .color(TEXT_DIM),
                    )
                    .wrap(),
                );
            }
            for old in &layer.effects {
                let plugin = plugins
                    .iter()
                    .find(|p| Some(&p.plugin_id) == old.plugin_id.as_ref());
                let name = plugin
                    .map(|p| p.label.as_str())
                    .or_else(|| {
                        BUILTINS
                            .into_iter()
                            .find(|(kind, _)| *kind == old.kind)
                            .map(|(_, n)| n)
                    })
                    .or(old.plugin_id.as_deref())
                    .unwrap_or("Missing OpenFX");
                ui.push_id((&scene.project_id, &comp.id, &layer.id, &old.id), |ui| {
                    if !effect_header(ui, comp, layer, old, name, actions) {
                        return;
                    }
                    if layer.locked {
                        ui.disable();
                    }
                    let mut fx = old.clone();
                    for (index, (key, value)) in fx.params.iter_mut().enumerate() {
                        let desc = plugin.and_then(|p| p.params.iter().find(|d| d.name == *key));
                        let label = desc.map(|d| d.label.clone()).unwrap_or_else(|| {
                            let mut chars = key.chars();
                            chars
                                .next()
                                .map(|first| format!("{}{}", first.to_uppercase(), chars.as_str()))
                                .unwrap_or_default()
                        });
                        field(ui, index, key, &label, value, desc, None);
                    }
                    if fx != *old {
                        actions.push(UiAction::ApplyOps(vec![CommandOp::UpsertEffect {
                            comp_id: comp.id.clone(),
                            layer_id: layer.id.clone(),
                            effect: fx,
                        }]));
                    }
                });
            }
        });
    drop_target(ui, rect, layer, plugins, ae, actions);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dragging_a_parameter_upserts_the_existing_instance() {
        let ctx = egui::Context::default();
        apply_spectrum_theme(&ctx);
        let scene = SceneIr::new_default("Controls");
        let comp = scene.active_comp().unwrap();
        let mut layer = comp.layers[0].clone();
        layer.effects = vec![effect(EffectKind::GaussianBlur, None)];
        let mut ae = AeUiState::default();
        let mut actions = vec![];
        let start = egui::pos2(215., 53.);
        let down = egui::Event::PointerButton {
            pos: start,
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: Default::default(),
        };
        for events in [
            vec![],
            vec![egui::Event::PointerMoved(start), down],
            vec![egui::Event::PointerMoved(start + vec2(12., 0.))],
        ] {
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        vec2(300., 400.),
                    )),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default()
                        .frame(egui::Frame::NONE)
                        .show(ctx, |ui| {
                            draw_effect_controls_panel(
                                ui,
                                &scene,
                                comp,
                                Some(&layer),
                                &[],
                                &mut ae,
                                &mut actions,
                            );
                        });
                },
            );
        }
        let [UiAction::ApplyOps(ops)] = actions.as_slice() else {
            panic!("expected an effect edit")
        };
        let [
            CommandOp::UpsertEffect {
                comp_id,
                layer_id,
                effect,
            },
        ] = ops.as_slice()
        else {
            panic!("expected an upsert")
        };
        assert_eq!(comp_id, &comp.id);
        assert_eq!(layer_id, &layer.id);
        assert_eq!(effect.id, layer.effects[0].id);
        assert_eq!(effect.params["radius"], json!(9.0));
    }
}
