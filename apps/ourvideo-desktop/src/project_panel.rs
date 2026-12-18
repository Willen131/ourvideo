//! Project browser and shared compact panel rows.
use crate::{
    actions::UiAction,
    ae_state::{AeUiState, DragPayload},
    icons::{AeIcon, icon_button, paint_icon},
    runtime::Template,
    theme::*,
};
use egui::{Align, Align2, Color32, FontId, Layout, Rect, RichText, Sense, Ui, UiBuilder, vec2};
use ourvideo_core::{CommandOp, Composition, LayerKind, MediaAsset, SceneIr, SmartPrecompEngine};

pub(crate) fn line(ui: &mut Ui, h: f32, fill: Color32) -> Ui {
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), h), Sense::hover());
    ui.painter().rect_filled(r, 0, fill);
    let mut row = ui.new_child(
        UiBuilder::new()
            .max_rect(r.shrink2(vec2(4., 0.)))
            .layout(Layout::left_to_right(Align::Center)),
    );
    row.shrink_clip_rect(r);
    row.spacing_mut().item_spacing = vec2(4., 0.);
    row
}

pub(crate) fn stripe(index: usize) -> Color32 {
    if index % 2 == 0 { ROW_EVEN } else { ROW_ODD }
}

pub(crate) fn search(ui: &mut Ui, query: &mut String) {
    let mut row = line(ui, 22., BG_DEEP);
    let (r, _) = row.allocate_exact_size(vec2(14., 14.), Sense::hover());
    paint_icon(row.painter(), r, AeIcon::Search, TEXT_DIM);
    let w = (row.available_width() - 20.).max(1.);
    let response = row.add(
        egui::TextEdit::singleline(query)
            .frame(false)
            .desired_width(w)
            .margin(1)
            .hint_text("Search"),
    );
    if !query.is_empty()
        && icon_button(
            &mut row,
            15.,
            AeIcon::Close,
            false,
            TEXT_MAIN,
            "Clear search",
        )
        .clicked()
    {
        query.clear();
        response.request_focus();
    }
    if response.has_focus() {
        row.painter().hline(
            ui.max_rect().x_range(),
            r.center().y + 10.,
            (1., FOCUS_BLUE),
        );
    }
}

pub(crate) fn folder(ui: &mut Ui, name: &str, default_open: bool, filter: &str) -> bool {
    let id = ui.make_persistent_id(("folder", name, filter));
    let mut open = ui
        .data(|d| d.get_temp::<bool>(id))
        .unwrap_or(default_open || !filter.is_empty());
    let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 20.), Sense::click());
    if resp.clicked() {
        open = !open;
        ui.data_mut(|d| d.insert_temp(id, open));
    }
    let p = ui.painter_at(r);
    p.rect_filled(r, 0, if resp.hovered() { ROW_HOVER } else { PANEL_ALT });
    paint_icon(
        &p,
        Rect::from_center_size(r.left_center() + vec2(10., 0.), vec2(12., 12.)),
        if open {
            AeIcon::TwirlDown
        } else {
            AeIcon::TwirlRight
        },
        TEXT_DIM,
    );
    let label = p.text(
        r.left_center() + vec2(21., 0.),
        Align2::LEFT_CENTER,
        name,
        FontId::proportional(FONT_SIZE),
        TEXT_MAIN,
    );
    if label.right() > r.right() {
        resp.on_hover_text(name);
    }
    open
}

pub(crate) fn drag_item(
    ui: &Ui,
    response: &egui::Response,
    ae: &mut AeUiState,
    name: &str,
    payload: impl FnOnce() -> DragPayload,
) {
    if response.drag_started() {
        let data = payload();
        egui::DragAndDrop::set_payload(ui.ctx(), data.clone());
        ae.drag_payload = Some(data);
    }
    if response.dragged()
        && ae.drag_payload.is_some()
        && let Some(pos) = ui.ctx().pointer_hover_pos()
    {
        let p = ui
            .ctx()
            .layer_painter(egui::LayerId::new(egui::Order::Tooltip, response.id));
        let text = p.layout_no_wrap(name.to_owned(), FontId::proportional(FONT_SIZE), TEXT_MAIN);
        let rect = ui.ctx().screen_rect();
        let size = text.size() + vec2(14., 7.);
        let origin = (pos + vec2(12., 14.)).min(rect.max - size).max(rect.min);
        let r = Rect::from_min_size(origin, size);
        p.rect(
            r,
            RADIUS,
            ROW_SELECTED,
            (1., FOCUS_BLUE),
            egui::StrokeKind::Inside,
        );
        p.galley(origin + vec2(7., 3.), text, TEXT_MAIN);
    }
}

pub(crate) fn engine_label(engine: SmartPrecompEngine) -> &'static str {
    match engine {
        SmartPrecompEngine::Remotion => "Remotion",
        SmartPrecompEngine::Hyperframes => "HyperFrames",
    }
}

#[derive(Clone, Copy)]
enum Item<'a> {
    Comp(&'a Composition),
    Asset(&'a MediaAsset),
    Template(&'a Template),
}
impl<'a> Item<'a> {
    fn id(self) -> &'a str {
        match self {
            Self::Comp(c) => &c.id,
            Self::Asset(a) => &a.id,
            Self::Template(t) => &t.template_id,
        }
    }
    fn name(self) -> &'a str {
        match self {
            Self::Comp(c) => &c.name,
            Self::Asset(a) => &a.name,
            Self::Template(t) => &t.name,
        }
    }
    fn icon(self) -> AeIcon {
        match self {
            Self::Comp(_) => AeIcon::NewComp,
            Self::Asset(_) => AeIcon::FrameBlend,
            Self::Template(_) => AeIcon::SmartPrecomp,
        }
    }
    fn columns(self) -> [String; 3] {
        match self {
            Self::Comp(c) => [
                "Comp".into(),
                crate::canvas::timecode(c, c.duration_frames),
                format!("{}×{}", c.width, c.height),
            ],
            Self::Asset(a) => {
                let rate = (a.fps.to_f64().round() as i64).max(1);
                let s = a.duration_frames / rate;
                let duration = if a.duration_frames > 0 {
                    format!(
                        "{:02}:{:02}:{:02}:{:02}",
                        s / 3600,
                        s / 60 % 60,
                        s % 60,
                        a.duration_frames % rate
                    )
                } else {
                    "—".into()
                };
                [
                    format!("{:?}", a.kind),
                    duration,
                    if a.width > 0 {
                        format!("{}×{}", a.width, a.height)
                    } else {
                        "—".into()
                    },
                ]
            }
            Self::Template(t) => [engine_label(t.engine).into(), "—".into(), "—".into()],
        }
    }
    fn metadata(self) -> [String; 2] {
        match self {
            Self::Comp(c) => [
                format!(
                    "{} × {}  |  {} fps",
                    c.width,
                    c.height,
                    format!("{:.2}", c.fps.to_f64())
                        .trim_end_matches('0')
                        .trim_end_matches('.')
                ),
                format!("{}  |  8-bpc sRGB", self.columns()[1]),
            ],
            Self::Asset(a) => [
                format!(
                    "{:?}   {}   {:.2} fps",
                    a.kind,
                    self.columns()[2],
                    a.fps.to_f64()
                ),
                format!("{}  |  {:?}", self.columns()[1], a.alpha_mode),
            ],
            Self::Template(t) => [
                format!(
                    "{}  |  {} props",
                    engine_label(t.engine),
                    t.default_props.len()
                ),
                t.template_id.clone(),
            ],
        }
    }
}

fn inspector(ui: &mut Ui, item: Option<Item<'_>>) {
    let mut row = line(ui, 58., Color32::from_gray(27));
    row.painter().hline(
        ui.max_rect().x_range(),
        row.max_rect().bottom() - 0.5,
        (1., SPLITTER),
    );
    let Some(item) = item else {
        row.weak("No item selected");
        return;
    };
    let (r, _) = row.allocate_exact_size(vec2(52., 36.), Sense::hover());
    let tint = match item {
        Item::Comp(c) => Color32::from(egui::Rgba::from_rgba_unmultiplied(
            c.background_rgba[0],
            c.background_rgba[1],
            c.background_rgba[2],
            1.,
        )),
        _ => BG_DEEP,
    };
    row.painter()
        .rect(r, RADIUS, tint, (1., SPLITTER), egui::StrokeKind::Inside);
    paint_icon(
        row.painter(),
        Rect::from_center_size(r.center(), vec2(19., 19.)),
        item.icon(),
        if tint.r() as u16 + tint.g() as u16 + tint.b() as u16 > 420 {
            BG_DEEP
        } else {
            TEXT_MAIN
        },
    );
    row.add_space(3.);
    row.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = 1.;
        ui.add_space(5.);
        ui.add(egui::Label::new(RichText::new(item.name()).size(FONT_SIZE).strong()).truncate())
            .on_hover_text(item.name());
        for s in item.metadata() {
            ui.add(
                egui::Label::new(
                    RichText::new(&s)
                        .monospace()
                        .size(FONT_SMALL)
                        .color(TEXT_DIM),
                )
                .truncate(),
            )
            .on_hover_text(s);
        }
    });
}

fn columns(ui: &Ui, r: Rect, name: &str, fields: [String; 3], header: bool) {
    let x = r.right();
    let edges = [r.left(), x - 155., x - 81., x];
    let p = ui.painter_at(r);
    for (i, label) in std::iter::once(name)
        .chain(fields[..2].iter().map(String::as_str))
        .enumerate()
    {
        let cell = r.with_min_x(edges[i]).with_max_x(edges[i + 1]);
        if header && i != 0 {
            p.vline(cell.left(), cell.y_range(), (1., SPLITTER));
        }
        let indent = if i == 0 && !header { 24. } else { 4. };
        let font = if i >= 2 && !header {
            FontId::monospace(FONT_SMALL)
        } else {
            FontId::proportional(FONT_SIZE)
        };
        let color = if i == 0 { TEXT_MAIN } else { TEXT_DIM };
        let available = (cell.width() - indent - 2.).max(1.);
        let mut job = egui::text::LayoutJob::simple_singleline(label.to_owned(), font, color);
        job.wrap.max_width = available;
        job.wrap.max_rows = 1;
        job.wrap.break_anywhere = true;
        let mut galley = p.layout_job(job.clone());
        if galley.elided && !header && i < 2 {
            job.sections[0].format.font_id.size = FONT_SMALL;
            galley = p.layout_job(job);
        }
        p.with_clip_rect(cell).galley(
            cell.left_center() + vec2(indent, -galley.size().y * 0.5),
            galley,
            color,
        );
    }
}

#[allow(clippy::too_many_arguments)]
pub fn draw_project_panel(
    ui: &mut egui::Ui,
    scene: &SceneIr,
    active_comp_id: &str,
    ae: &mut AeUiState,
    templates: &[Template],
    selected_project_item: &mut String,
    search_query: &mut String,
    actions: &mut Vec<UiAction>,
) {
    ui.spacing_mut().item_spacing.y = 0.;
    let groups = [
        (
            "Compositions",
            scene
                .compositions
                .values()
                .map(Item::Comp)
                .collect::<Vec<_>>(),
        ),
        (
            "Footage & Media",
            scene.assets.values().map(Item::Asset).collect(),
        ),
        (
            "Smart Pre-comps",
            templates.iter().map(Item::Template).collect(),
        ),
    ];
    let selected = groups
        .iter()
        .flat_map(|(_, items)| items)
        .copied()
        .find(|i| i.id() == selected_project_item.as_str())
        .or_else(|| scene.compositions.get(active_comp_id).map(Item::Comp));
    if let Some(item) = selected
        && !selected_project_item.starts_with("ourvideo.folder.")
        && item.id() != selected_project_item.as_str()
    {
        *selected_project_item = item.id().to_owned();
    }
    inspector(ui, selected);
    search(ui, search_query);
    let filter = search_query.trim().to_lowercase();
    let height = (ui.available_height() - 22.).max(0.);
    egui::ScrollArea::vertical()
        .id_salt("project-tree")
        .auto_shrink([false, false])
        .max_height(height)
        .min_scrolled_height(0.)
        .show(ui, |ui| {
            let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 20.), Sense::hover());
            ui.painter().rect_filled(r, 0, PANEL_HEADER);
            columns(
                ui,
                r,
                "Name",
                ["Type".into(), "Duration".into(), "Size".into()],
                true,
            );
            for (id, value) in scene
                .metadata
                .iter()
                .filter(|(id, _)| id.starts_with("ourvideo.folder."))
            {
                if let Some(name) = value.as_str()
                    && name.to_lowercase().contains(&filter)
                    && ui
                        .selectable_label(selected_project_item == id, format!("▸  {name}"))
                        .clicked()
                {
                    *selected_project_item = id.clone();
                }
            }
            let mut index = 0;
            for (name, mut items) in groups {
                if !filter.is_empty() && !name.to_lowercase().contains(&filter) {
                    items.retain(|item| {
                        item.name().to_lowercase().contains(&filter)
                            || item.columns()[0].to_lowercase().contains(&filter)
                    });
                    if items.is_empty() {
                        continue;
                    }
                }
                if !folder(ui, name, true, &filter) {
                    continue;
                }
                for item in items {
                    let (r, response) = ui.allocate_exact_size(
                        vec2(ui.available_width(), 20.),
                        Sense::click_and_drag(),
                    );
                    let active = selected.is_some_and(|s| s.id() == item.id());
                    ui.painter().rect_filled(
                        r,
                        0,
                        if active {
                            ROW_SELECTED
                        } else if response.hovered() {
                            ROW_HOVER
                        } else {
                            stripe(index)
                        },
                    );
                    index += 1;
                    paint_icon(
                        ui.painter(),
                        Rect::from_center_size(r.left_center() + vec2(13., 0.), vec2(14., 14.)),
                        item.icon(),
                        if active { HOT_TEXT } else { TEXT_DIM },
                    );
                    columns(ui, r, item.name(), item.columns(), false);
                    if response.clicked() {
                        *selected_project_item = item.id().into();
                        match item {
                            Item::Comp(c) => actions.push(UiAction::SelectComp(c.id.clone())),
                            Item::Template(t) if response.double_clicked() => {
                                actions.push(UiAction::AddLayer {
                                    kind: LayerKind::SmartPrecomp,
                                    template: Some(t.clone()),
                                })
                            }
                            Item::Asset(a)
                                if response.double_clicked()
                                    && let Some(comp) = scene.compositions.get(active_comp_id) =>
                            {
                                let mut layer = crate::edit::layer(comp, LayerKind::Media, None);
                                layer.name = a.name.clone();
                                layer.asset_id = Some(a.id.clone());
                                actions.push(UiAction::ApplyOps(vec![CommandOp::AddLayer {
                                    comp_id: comp.id.clone(),
                                    layer: Box::new(layer),
                                    index: Some(0),
                                }]));
                            }
                            _ => {}
                        }
                    }
                    match item {
                        Item::Asset(a) => drag_item(ui, &response, ae, &a.name, || {
                            DragPayload::Asset(a.id.clone())
                        }),
                        Item::Template(t) => drag_item(ui, &response, ae, &t.name, || {
                            DragPayload::SmartTemplate(t.template_id.clone())
                        }),
                        Item::Comp(_) => {}
                    }
                    response.on_hover_text(match item {
                        Item::Asset(a) => &a.path,
                        _ => item.name(),
                    });
                }
            }
        });
    let mut footer = line(ui, 22., PANEL_HEADER);
    footer.painter().hline(
        ui.max_rect().x_range(),
        footer.max_rect().top() + 0.5,
        (1., SPLITTER),
    );
    footer.spacing_mut().item_spacing.x = 9.;
    for (icon, tip, action) in [
        (AeIcon::NewComp, "New composition", UiAction::NewComp),
        (
            AeIcon::NewFolder,
            "New folder",
            UiAction::OpenDialog("New Folder"),
        ),
        (
            AeIcon::Reset,
            "Refresh templates",
            UiAction::RefreshTemplates,
        ),
        (
            AeIcon::Trash,
            "Delete project item",
            UiAction::OpenDialog("Delete Project Item"),
        ),
    ] {
        if icon_button(&mut footer, 14., icon, false, TEXT_MAIN, tip).clicked() {
            actions.push(action);
        }
    }
    footer.with_layout(Layout::right_to_left(Align::Center), |ui| {
        ui.label(RichText::new("8 bpc").size(FONT_SMALL).color(TEXT_DIM));
    });
}
