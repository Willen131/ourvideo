//! Shared desktop palette, typography and panel chrome.
use egui::{
    Align2, Color32, Context, CornerRadius, FontId, Id, Painter, Rect, Sense, Stroke, StrokeKind,
    TextStyle, Ui, Visuals, pos2, vec2,
};
use ourvideo_core::LayerKind;

pub const SPLITTER: Color32 = Color32::from_rgb(0x11, 0x11, 0x11);
pub const BG_DEEP: Color32 = Color32::from_rgb(0x16, 0x16, 0x16);
pub const PANEL_BG: Color32 = Color32::from_rgb(0x1d, 0x1d, 0x1d);
pub const PANEL_ALT: Color32 = Color32::from_rgb(0x23, 0x23, 0x23);
pub const PANEL_HEADER: Color32 = Color32::from_rgb(0x1f, 0x1f, 0x1f);
pub const ROW_EVEN: Color32 = Color32::from_rgb(0x20, 0x20, 0x20);
pub const ROW_ODD: Color32 = Color32::from_rgb(0x24, 0x24, 0x24);
pub const ROW_SELECTED: Color32 = Color32::from_rgb(0x2d, 0x3d, 0x52);
pub const ROW_HOVER: Color32 = Color32::from_rgb(0x2a, 0x2a, 0x2a);
pub const BORDER_SUBTLE: Color32 = Color32::from_rgb(0x2e, 0x2e, 0x2e);
pub const BORDER_STRONG: Color32 = Color32::from_rgb(0x3d, 0x3d, 0x3d);
pub const FOCUS_BLUE: Color32 = Color32::from_rgb(0x2d, 0x8c, 0xeb);
pub const HOT_TEXT: Color32 = Color32::from_rgb(0x4b, 0x9c, 0xf5);
pub const RAM_GREEN: Color32 = Color32::from_rgb(0x2e, 0xcc, 0x71);
pub const WORK_AREA_BLUE: Color32 = Color32::from_rgb(0x3b, 0x82, 0xf6);
pub const TEXT_MAIN: Color32 = Color32::from_rgb(0xdc, 0xdc, 0xdc);
pub const TEXT_DIM: Color32 = Color32::from_rgb(0x98, 0x98, 0x98);
pub const TEXT_MUTED: Color32 = Color32::from_rgb(0x6e, 0x6e, 0x6e);
pub const SWITCH_IDLE: Color32 = Color32::from_gray(0x7a);
pub const SWITCH_HOVER: Color32 = Color32::from_gray(0x9a);
pub const HUMAN_LOCK: Color32 = Color32::from_rgb(0xe0, 0x9f, 0x3e);
pub const KEY_YELLOW: Color32 = Color32::from_rgb(0xe5, 0xb8, 0x4b);

pub const MENU_H: f32 = 24.0;
pub const TOOLBAR_H: f32 = 28.0;
pub const TAB_H: f32 = 24.0;
pub const ROW_H: f32 = 21.0;
pub const FONT_SIZE: f32 = 11.5;
pub const FONT_SMALL: f32 = 10.5;
pub const RADIUS: f32 = 2.0;

/// Index zero clears a label. Indices 1..=16 follow the label menu order.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum LabelColor {
    #[default]
    None,
    Red,
    Yellow,
    Aqua,
    Pink,
    Lavender,
    Peach,
    SeaFoam,
    Blue,
    Green,
    Purple,
    Orange,
    Brown,
    Fuchsia,
    Cyan,
    Sandstone,
    DarkGreen,
}

pub const ALL_LABELS: [LabelColor; 17] = [
    LabelColor::None,
    LabelColor::Red,
    LabelColor::Yellow,
    LabelColor::Aqua,
    LabelColor::Pink,
    LabelColor::Lavender,
    LabelColor::Peach,
    LabelColor::SeaFoam,
    LabelColor::Blue,
    LabelColor::Green,
    LabelColor::Purple,
    LabelColor::Orange,
    LabelColor::Brown,
    LabelColor::Fuchsia,
    LabelColor::Cyan,
    LabelColor::Sandstone,
    LabelColor::DarkGreen,
];

impl LabelColor {
    fn swatch(self) -> (&'static str, Color32) {
        match self {
            Self::None => ("None", Color32::from_rgb(0x99, 0x99, 0x99)),
            Self::Red => ("Red", Color32::from_rgb(0xb5, 0x38, 0x38)),
            Self::Yellow => ("Yellow", Color32::from_rgb(0xe4, 0xd8, 0x4c)),
            Self::Aqua => ("Aqua", Color32::from_rgb(0xa9, 0xcb, 0xc7)),
            Self::Pink => ("Pink", Color32::from_rgb(0xe5, 0xbc, 0xc9)),
            Self::Lavender => ("Lavender", Color32::from_rgb(0xa9, 0xa9, 0xca)),
            Self::Peach => ("Peach", Color32::from_rgb(0xe7, 0xc1, 0x9e)),
            Self::SeaFoam => ("Sea Foam", Color32::from_rgb(0xb3, 0xc7, 0xb3)),
            Self::Blue => ("Blue", Color32::from_rgb(0x67, 0x7d, 0xe0)),
            Self::Green => ("Green", Color32::from_rgb(0x4a, 0xa4, 0x4c)),
            Self::Purple => ("Purple", Color32::from_rgb(0x8e, 0x2c, 0x9a)),
            Self::Orange => ("Orange", Color32::from_rgb(0xe8, 0x92, 0x0d)),
            Self::Brown => ("Brown", Color32::from_rgb(0x7f, 0x45, 0x2a)),
            Self::Fuchsia => ("Fuchsia", Color32::from_rgb(0xf4, 0x6d, 0xd6)),
            Self::Cyan => ("Cyan", Color32::from_rgb(0x3d, 0xa2, 0xa5)),
            Self::Sandstone => ("Sandstone", Color32::from_rgb(0xa8, 0x96, 0x77)),
            Self::DarkGreen => ("Dark Green", Color32::from_rgb(0x1e, 0x40, 0x1e)),
        }
    }

    pub fn color(self) -> Color32 {
        self.swatch().1
    }
    pub fn name(self) -> &'static str {
        self.swatch().0
    }
    pub fn bar_fill(self) -> Color32 {
        self.color().lerp_to_gamma(PANEL_BG, 0.22)
    }
    pub fn bar_border(self) -> Color32 {
        self.color().lerp_to_gamma(Color32::WHITE, 0.24)
    }

    pub fn default_for_kind(kind: LayerKind) -> Self {
        match kind {
            LayerKind::Solid | LayerKind::Text | LayerKind::Null => Self::Red,
            LayerKind::Media => Self::Lavender,
            LayerKind::Shape | LayerKind::Lottie => Self::Blue,
            LayerKind::Precomp => Self::Sandstone,
            LayerKind::SmartPrecomp => Self::Purple,
            LayerKind::Adjustment => Self::Lavender,
        }
    }
}

pub fn apply_spectrum_theme(ctx: &Context) {
    ctx.set_theme(egui::Theme::Dark);
    let mut v = Visuals::dark();
    v.panel_fill = PANEL_BG;
    v.window_fill = PANEL_BG;
    v.faint_bg_color = PANEL_ALT;
    v.extreme_bg_color = BG_DEEP;
    v.code_bg_color = BG_DEEP;
    v.window_stroke = Stroke::new(1.0_f32, BORDER_STRONG);
    v.hyperlink_color = HOT_TEXT;
    v.selection.bg_fill = ROW_SELECTED;
    v.selection.stroke = Stroke::new(1.0_f32, FOCUS_BLUE);
    let radius = CornerRadius::same(RADIUS as u8);
    v.window_corner_radius = radius;
    v.menu_corner_radius = radius;
    let w = &mut v.widgets;
    for (widget, bg, fg, edge) in [
        (&mut w.noninteractive, PANEL_BG, TEXT_MAIN, BORDER_SUBTLE),
        (&mut w.inactive, PANEL_ALT, TEXT_MAIN, BORDER_SUBTLE),
        (&mut w.hovered, ROW_HOVER, Color32::WHITE, BORDER_STRONG),
        (&mut w.active, ROW_SELECTED, TEXT_MAIN, FOCUS_BLUE),
        (&mut w.open, ROW_SELECTED, TEXT_MAIN, BORDER_STRONG),
    ] {
        widget.corner_radius = radius;
        widget.bg_fill = bg;
        widget.weak_bg_fill = bg;
        widget.fg_stroke = Stroke::new(1.0_f32, fg);
        widget.bg_stroke = Stroke::new(1.0_f32, edge);
        widget.expansion = 0.0;
    }
    ctx.set_visuals(v);
    ctx.style_mut(|style| {
        style.text_styles.extend([
            (TextStyle::Body, FontId::proportional(FONT_SIZE)),
            (TextStyle::Button, FontId::proportional(FONT_SIZE)),
            (TextStyle::Small, FontId::proportional(FONT_SMALL)),
            (TextStyle::Monospace, FontId::monospace(FONT_SIZE)),
        ]);
        style.spacing.item_spacing = vec2(4.0, 2.0);
        style.spacing.button_padding = vec2(5.0, 2.0);
        style.spacing.interact_size.y = 18.0;
    });
}

pub fn draw_panel_focus_ring(painter: &Painter, rect: Rect, focused: bool) {
    let color = if focused { FOCUS_BLUE } else { SPLITTER };
    painter.rect_stroke(rect, 0, Stroke::new(1.0_f32, color), StrokeKind::Inside);
    if focused {
        painter.rect_filled(
            rect.with_max_y((rect.top() + 2.0).min(rect.bottom())),
            0,
            color,
        );
    }
}

/// The tuple's boolean identifies the selected tab. The caller owns selection.
pub fn panel_tab_strip(ui: &mut Ui, tabs: &[(Id, &str, bool)], focused: bool) -> Option<usize> {
    let (strip, _) = ui.allocate_exact_size(vec2(ui.available_width(), TAB_H), Sense::hover());
    let painter = ui.painter_at(strip);
    painter.rect_filled(strip, 0, PANEL_HEADER);
    painter.hline(
        strip.x_range(),
        strip.bottom() - 0.5,
        Stroke::new(1.0_f32, SPLITTER),
    );
    let mut left = strip.left();
    let mut clicked = None;
    let font = FontId::proportional(FONT_SIZE);
    let widths: Vec<_> = tabs
        .iter()
        .map(|&(_, label, _)| {
            painter
                .layout_no_wrap(label.into(), font.clone(), TEXT_MAIN)
                .size()
                .x
                .ceil()
                + 20.0
        })
        .collect();
    let scale = (strip.width() / widths.iter().sum::<f32>().max(1.0)).min(1.0);
    for (i, (&(id, label, selected), width)) in tabs.iter().zip(widths).enumerate() {
        let tab = Rect::from_min_size(pos2(left, strip.top()), vec2(width * scale, TAB_H));
        left = tab.right();
        let response = ui.interact(tab, id, Sense::click());
        if response.clicked() {
            clicked = Some(i);
        }
        if selected || response.hovered() {
            painter.rect_filled(tab, 0, if selected { PANEL_ALT } else { ROW_HOVER });
        }
        let fg = if selected || response.hovered() {
            TEXT_MAIN
        } else {
            TEXT_DIM
        };
        painter.with_clip_rect(tab.shrink2(vec2(2.0, 0.0))).text(
            tab.center(),
            Align2::CENTER_CENTER,
            label,
            font.clone(),
            fg,
        );
        if selected {
            painter.rect_filled(
                tab.with_min_y(tab.bottom() - 2.0),
                0,
                if focused { FOCUS_BLUE } else { TEXT_DIM },
            );
        }
        if scale < 1.0 {
            response.on_hover_text(label);
        }
    }
    clicked
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn density_and_label_order() {
        let ctx = Context::default();
        ctx.set_theme(egui::Theme::Light);
        apply_spectrum_theme(&ctx);
        let style = ctx.style();
        assert_eq!(style.visuals.panel_fill, PANEL_BG);
        assert_eq!(
            style.visuals.widgets.active.corner_radius,
            CornerRadius::same(2)
        );
        assert_eq!(style.spacing.interact_size.y, 18.0);
        assert_eq!(style.spacing.item_spacing, vec2(4.0, 2.0));
        assert_eq!(
            style.text_styles[&TextStyle::Monospace],
            FontId::monospace(11.5)
        );
        for (i, label) in ALL_LABELS.into_iter().enumerate() {
            assert_eq!(label as usize, i);
            assert_ne!(label.bar_fill(), label.bar_border());
        }
    }

    #[test]
    fn tab_strip_returns_clicked_index() {
        let ctx = Context::default();
        apply_spectrum_theme(&ctx);
        let tabs = [
            (Id::new("project"), "Project", true),
            (Id::new("effects"), "Effects", false),
        ];
        let draw = |events| {
            let mut result = None;
            let _ = ctx.run(
                egui::RawInput {
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        result = panel_tab_strip(ui, &tabs, true);
                    });
                },
            );
            result
        };
        let click = |pressed| egui::Event::PointerButton {
            pos: pos2(85.0, 18.0),
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        assert_eq!(draw(vec![]), None);
        assert_eq!(draw(vec![click(true)]), None);
        assert_eq!(draw(vec![click(false)]), Some(1));
    }
}
