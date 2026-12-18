//! Compact application menu and tool strip.
use crate::{
    actions::{EaseMode, UiAction},
    ae_state::*,
    effect_controls_panel::effect_menu,
    icons::tool_icon_button,
    runtime::Template,
    theme::*,
};
use egui::{Align, Color32, Id, Layout, Rect, Sense, Ui, UiBuilder, pos2, vec2};
use ourvideo_core::{Composition, Layer, LayerKind};
use ourvideo_engine::OfxPluginInfo;

const WORKSPACES: [(WorkspacePreset, &str); 4] = [
    (WorkspacePreset::Default, "Default"),
    (WorkspacePreset::Animation, "Animation"),
    (WorkspacePreset::Effects, "Effects"),
    (WorkspacePreset::Minimal, "Minimal"),
];

pub(crate) const DRAWERS: [(RightDrawerId, FocusedPanel, &str); 4] = [
    (RightDrawerId::Info, FocusedPanel::Info, "Info"),
    (RightDrawerId::Preview, FocusedPanel::Preview, "Preview"),
    (
        RightDrawerId::EffectsPresets,
        FocusedPanel::EffectsPresets,
        "Effects & Presets",
    ),
    (
        RightDrawerId::EssentialGraphics,
        FocusedPanel::EssentialGraphics,
        "Essential Graphics",
    ),
];

pub(crate) const RESOLUTIONS: [PreviewResolution; 4] = [
    PreviewResolution::Full,
    PreviewResolution::Half,
    PreviewResolution::Third,
    PreviewResolution::Quarter,
];

fn strip(ui: &mut Ui, height: f32, fill: Color32, draw: impl FnOnce(&mut Ui)) {
    let spacing = ui.spacing().item_spacing.y;
    ui.spacing_mut().item_spacing.y = 0.;
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
    ui.spacing_mut().item_spacing.y = spacing;
    ui.painter().rect_filled(r, 0, fill);
    ui.painter()
        .hline(r.x_range(), r.bottom() - 0.5, (1., SPLITTER));
    let mut bar = ui.new_child(
        UiBuilder::new()
            .max_rect(r.shrink2(vec2(5., 0.)))
            .layout(Layout::left_to_right(Align::Center)),
    );
    bar.shrink_clip_rect(r);
    bar.spacing_mut().item_spacing = vec2(2., 1.);
    draw(&mut bar);
}

fn command(ui: &mut Ui, name: &str, shortcut: &str, action: UiAction, actions: &mut Vec<UiAction>) {
    if ui
        .add(egui::Button::new(name).shortcut_text(shortcut))
        .clicked()
    {
        actions.push(action);
        ui.close_menu();
    }
}

fn workspaces(ui: &mut Ui, ae: &AeUiState, actions: &mut Vec<UiAction>) {
    for (preset, label) in WORKSPACES {
        if ui.selectable_label(ae.workspace == preset, label).clicked() {
            actions.push(UiAction::SetWorkspace(preset));
            ui.close_menu();
        }
    }
}

pub fn draw_menu_bar(
    ui: &mut egui::Ui,
    ae: &mut AeUiState,
    comp: &Composition,
    layer: Option<&Layer>,
    plugins: &[OfxPluginInfo],
    templates: &[Template],
    gpu_name: &str,
    control_port: u16,
    brand_tex: egui::TextureId,
    actions: &mut Vec<UiAction>,
) {
    use UiAction::*;
    strip(ui, MENU_H, PANEL_HEADER, |ui| {
        let (r, _) = ui.allocate_exact_size(vec2(16., 16.), Sense::hover());
        ui.painter().image(
            brand_tex,
            r,
            Rect::from_min_max(pos2(0., 0.), pos2(1., 1.)),
            Color32::WHITE,
        );
        ui.add_space(4.);
        egui::menu::bar(ui, |ui| {
            ui.spacing_mut().button_padding = vec2(5., 2.);
            ui.menu_button("File", |ui| {
                command(ui, "New Composition…", "Ctrl+N", NewComp, actions);
                command(ui, "Open Project…", "Ctrl+O", OpenDialog("Open"), actions);
                command(ui, "Save", "Ctrl+S", Save, actions);
                ui.separator();
                command(ui, "Import Media…", "Ctrl+I", OpenDialog("Import"), actions);
                command(ui, "Export MP4/PNG…", "", OpenDialog("Export"), actions);
            });
            ui.menu_button("Edit", |ui| {
                command(ui, "Undo", "Ctrl+Z", Undo, actions);
                command(ui, "Redo", "Ctrl+Shift+Z", Redo, actions);
                ui.separator();
                command(ui, "Duplicate", "Ctrl+D", DuplicateSelectedLayer, actions);
                command(ui, "Delete", "Del", DeleteSelectedLayers, actions);
            });
            ui.menu_button("Composition", |ui| {
                ui.menu_button("Composition Settings", |ui| {
                    ui.label(format!(
                        "{} × {}   {:.2} fps   {}",
                        comp.width,
                        comp.height,
                        comp.fps.to_f64(),
                        crate::canvas::timecode(comp, comp.duration_frames)
                    ));
                });
                ui.menu_button("Preview Resolution", |ui| {
                    for res in RESOLUTIONS {
                        if ui
                            .selectable_label(ae.preview_resolution == res, res.label())
                            .clicked()
                        {
                            ae.overlays.fast_preview_adaptive = false;
                            actions.push(SetPreviewRes(res));
                            ui.close_menu();
                        }
                    }
                });
                if ui
                    .add_enabled(
                        comp.duration_frames > 0,
                        egui::Button::new("Reset Work Area"),
                    )
                    .clicked()
                {
                    actions.push(SetWorkArea {
                        start: 0,
                        end: comp.duration_frames,
                    });
                    ui.close_menu();
                }
            });
            ui.menu_button("Layer", |ui| {
                ui.menu_button("New", |ui| {
                    for (kind, name, key) in [
                        (LayerKind::Solid, "Solid", "Ctrl+Y"),
                        (LayerKind::Text, "Text", "Ctrl+Alt+Shift+T"),
                        (LayerKind::Shape, "Shape", ""),
                        (LayerKind::Null, "Null", "Ctrl+Alt+Shift+Y"),
                        (LayerKind::Adjustment, "Adjustment Layer", ""),
                    ] {
                        command(
                            ui,
                            name,
                            key,
                            AddLayer {
                                kind,
                                template: None,
                            },
                            actions,
                        );
                    }
                    ui.menu_button("Smart Pre-comp", |ui| {
                        if templates.is_empty() {
                            ui.weak("No templates available");
                        }
                        for t in templates {
                            let name = t.name.clone();
                            command(
                                ui,
                                &name,
                                "",
                                AddLayer {
                                    kind: LayerKind::SmartPrecomp,
                                    template: Some(t.clone()),
                                },
                                actions,
                            );
                        }
                    });
                });
                command(
                    ui,
                    "Pre-compose…",
                    "Ctrl+Shift+C",
                    OpenDialog("Pre-compose"),
                    actions,
                );
                command(
                    ui,
                    "Switches / Modes",
                    "F4",
                    OpenDialog("Switches/Modes"),
                    actions,
                );
            });
            ui.menu_button("Effect", |ui| {
                if let Some(layer) = layer.filter(|l| !l.locked) {
                    effect_menu(ui, &layer.id, plugins, actions);
                } else {
                    ui.weak("Select an unlocked layer");
                }
            });
            ui.menu_button("Animation", |ui| {
                command(ui, "Add Keyframe", "", OpenDialog("Add Keyframe"), actions);
                command(
                    ui,
                    "Easy Ease",
                    "F9",
                    ApplyEasyEaseSelected {
                        mode: EaseMode::EasyEase,
                    },
                    actions,
                );
                command(
                    ui,
                    "Reveal Animated",
                    "U",
                    ToggleRevealAnimated { additive: false },
                    actions,
                );
                command(ui, "Reveal Modified", "UU", RevealModified, actions);
                command(
                    ui,
                    "Toggle Graph Editor",
                    "Shift+F3",
                    OpenDialog("Graph Editor"),
                    actions,
                );
            });
            ui.menu_button("View", |ui| {
                command(ui, "Zoom Fit", "", SetZoomFit, actions);
                command(ui, "100%", "", SetZoomPercent(100.), actions);
                ui.separator();
                let o = &mut ae.overlays;
                ui.checkbox(&mut o.transparency_grid, "Transparency Grid");
                ui.checkbox(&mut o.safe_zones, "Safe Zones");
                ui.checkbox(&mut o.grid, "Grid");
                ui.checkbox(&mut o.guides, "Guides");
                ui.checkbox(&mut o.fast_preview_adaptive, "Fast Previews");
            });
            ui.menu_button("Window", |ui| {
                ui.menu_button("Workspace", |ui| workspaces(ui, ae, actions));
                for (tab, focus, name) in [
                    (LeftPanelTab::Project, FocusedPanel::Project, "Project"),
                    (
                        LeftPanelTab::EffectControls,
                        FocusedPanel::EffectControls,
                        "Effect Controls",
                    ),
                ] {
                    let active = ae.left_visible && ae.left_tab == tab;
                    if ui.selectable_label(active, name).clicked() {
                        ae.left_visible = !active;
                        ae.left_tab = tab;
                        actions.push(SetFocus(if active {
                            FocusedPanel::CompViewer
                        } else {
                            focus
                        }));
                        ui.close_menu();
                    }
                }
                ui.separator();
                for (drawer, focus, name) in DRAWERS {
                    let active = ae.open_drawers.contains(&drawer);
                    if ui.selectable_label(active, name).clicked() {
                        ae.toggle_drawer(drawer);
                        actions.push(SetFocus(if active {
                            FocusedPanel::CompViewer
                        } else {
                            focus
                        }));
                        ui.close_menu();
                    }
                }
            });
            ui.menu_button("Help", |ui| {
                if ui.button("Keyboard Shortcuts").clicked() {
                    ui.data_mut(|d| d.insert_temp(Id::new("show-shortcuts"), true));
                    ui.close_menu();
                }
            });
            let font = egui::FontId::proportional(FONT_SMALL);
            let tabs = WORKSPACES.map(|(preset, label)| {
                let color = if ae.workspace == preset {
                    TEXT_MAIN
                } else {
                    TEXT_DIM
                };
                (
                    preset,
                    ui.painter().layout_no_wrap(
                        label.into(),
                        egui::FontId::proportional(FONT_SIZE),
                        color,
                    ),
                )
            });
            let tab_width = tabs.iter().map(|(_, g)| g.size().x + 12.).sum::<f32>() + 30.;
            if ui.available_width() >= tab_width {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 10.;
                    let short = gpu_name
                        .strip_prefix("NVIDIA GeForce ")
                        .or_else(|| gpu_name.strip_prefix("AMD Radeon "))
                        .unwrap_or(gpu_name);
                    let gpu = ui
                        .painter()
                        .layout_no_wrap(short.into(), font.clone(), TEXT_DIM);
                    let port =
                        ui.painter()
                            .layout_no_wrap(format!("MCP {control_port}"), font, TEXT_DIM);
                    let free = ui.available_width() - tab_width - 10.;
                    let port_width = port.size().x + 14.;
                    if free >= port_width {
                        let show_gpu = free >= port_width + 10. + gpu.size().x;
                        let w = port_width + if show_gpu { gpu.size().x + 10. } else { 0. };
                        let (r, response) = ui.allocate_exact_size(vec2(w, 20.), Sense::hover());
                        let left = r.right() - port.size().x;
                        ui.painter()
                            .circle_filled(pos2(left - 8., r.center().y), 3., RAM_GREEN);
                        ui.painter().galley(
                            pos2(left, r.center().y - port.size().y * 0.5),
                            port,
                            TEXT_DIM,
                        );
                        if show_gpu {
                            ui.painter().galley(
                                r.left_center() - vec2(0., gpu.size().y * 0.5),
                                gpu,
                                TEXT_DIM,
                            );
                        }
                        response.on_hover_text(format!("{gpu_name}   MCP {control_port}"));
                    }
                    for (preset, label) in tabs.into_iter().rev() {
                        let active = ae.workspace == preset;
                        let (rect, r) =
                            ui.allocate_exact_size(vec2(label.size().x + 12., 20.), Sense::click());
                        if r.hovered() {
                            ui.painter().rect_filled(rect, 2., ROW_HOVER);
                        }
                        ui.painter()
                            .galley(rect.center() - label.size() * 0.5, label, TEXT_MAIN);
                        if active {
                            ui.painter().hline(
                                r.rect.x_range(),
                                ui.max_rect().bottom() - 2.,
                                (2., FOCUS_BLUE),
                            );
                        }
                        if r.clicked() {
                            actions.push(SetWorkspace(preset));
                        }
                    }
                });
            }
        });
    });
    let key = Id::new("show-shortcuts");
    let mut show = ui.data(|d| d.get_temp::<bool>(key)).unwrap_or(false);
    if show {
        egui::Window::new("Keyboard Shortcuts")
            .open(&mut show)
            .resizable(false)
            .show(ui.ctx(), |ui| {
                egui::Grid::new("shortcuts").show(ui, |ui| {
                    for tool in TOOLS {
                        ui.label(tool.as_str());
                        ui.monospace(tool.shortcut_hint());
                        ui.end_row();
                    }
                    for (name, key) in [
                        ("Save", "Ctrl+S"),
                        ("Undo / Redo", "Ctrl+Z / Ctrl+Shift+Z"),
                        ("New Solid", "Ctrl+Y"),
                        ("Duplicate", "Ctrl+D"),
                        ("Switches / Modes", "F4"),
                        ("Easy Ease", "F9"),
                        ("Animated / Modified", "U / UU"),
                    ] {
                        ui.label(name);
                        ui.monospace(key);
                        ui.end_row();
                    }
                });
            });
        ui.data_mut(|d| d.insert_temp(key, show));
    }
}

const TOOLS: [ActiveTool; 9] = [
    ActiveTool::Select,
    ActiveTool::Hand,
    ActiveTool::Zoom,
    ActiveTool::Rotate,
    ActiveTool::PanBehind,
    ActiveTool::Shape,
    ActiveTool::Pen,
    ActiveTool::Text,
    ActiveTool::Puppet,
];

pub fn draw_tool_bar(ui: &mut egui::Ui, ae: &mut AeUiState, actions: &mut Vec<UiAction>) {
    if ui.input(|i| {
        !i.pointer.primary_down() && !i.pointer.primary_released()
            || i.key_pressed(egui::Key::Escape)
    }) {
        ae.drag_payload = None;
    }
    strip(ui, TOOLBAR_H, PANEL_ALT, |ui| {
        for tool in TOOLS {
            if matches!(tool, ActiveTool::Rotate | ActiveTool::Shape) {
                let (r, _) = ui.allocate_exact_size(vec2(7., 17.), Sense::hover());
                ui.painter()
                    .vline(r.center().x, r.y_range(), (1., BORDER_STRONG));
            }
            let tip = format!("{} Tool ({})", tool.as_str(), tool.shortcut_hint());
            if tool_icon_button(ui, tool.icon(), ae.active_tool == tool, &tip).clicked() {
                actions.push(UiAction::SetTool(tool));
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bars_are_exactly_52_points_and_clicks_use_tool_actions() {
        let ctx = egui::Context::default();
        apply_spectrum_theme(&ctx);
        let mut ae = AeUiState::default();
        let mut actions = vec![];
        let hand = pos2(40., 38.);
        for events in [
            vec![],
            vec![egui::Event::PointerMoved(hand)],
            vec![true, false]
                .into_iter()
                .map(|pressed| egui::Event::PointerButton {
                    pos: hand,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: Default::default(),
                })
                .collect(),
        ] {
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(pos2(0., 0.), vec2(1280., 200.))),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default()
                        .frame(egui::Frame::NONE)
                        .show(ctx, |ui| {
                            draw_menu_bar(
                                ui,
                                &mut ae,
                                ourvideo_core::SceneIr::new_default("Menu")
                                    .active_comp()
                                    .unwrap(),
                                None,
                                &[],
                                &[],
                                "GPU",
                                47010,
                                egui::TextureId::default(),
                                &mut actions,
                            );
                            assert_eq!(ui.cursor().top(), 24.);
                            draw_tool_bar(ui, &mut ae, &mut actions);
                            assert_eq!(ui.cursor().top(), 52.);
                        });
                },
            );
        }
        assert!(matches!(
            actions.as_slice(),
            [UiAction::SetTool(ActiveTool::Hand)]
        ));
    }
}
