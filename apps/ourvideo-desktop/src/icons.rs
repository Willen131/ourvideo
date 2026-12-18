//! Vector glyphs on a 16-unit grid. Strokes snap to device pixel centers.
use crate::theme::{FOCUS_BLUE, RADIUS, ROW_HOVER, ROW_SELECTED, TEXT_DIM, TEXT_MAIN};
use egui::{
    Color32, Painter, Rect, Response, Sense, Shape, Stroke, StrokeKind, Ui, emath::GuiRounding,
    pos2, vec2,
};
use std::f32::consts::TAU;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum AeIcon {
    Eye,
    AudioSpeaker,
    SoloDot,
    Lock,
    TwirlRight,
    TwirlDown,
    Stopwatch,
    ShyGuy,
    CollapseSun,
    QualitySlash,
    FxBadge,
    FrameBlend,
    MotionBlur,
    AdjustmentHalf,
    Cube3D,
    PickWhipSpiral,
    GraphEditor,
    HumanShield,
    SwitchesModes,
    KeyDiamond,
    KeyHourglass,
    KeyHoldSquare,
    KeyPrev,
    KeyNext,
    TangentAutoBezier,
    TangentLinear,
    TangentHold,
    TangentEasyEase,
    TangentEaseIn,
    TangentEaseOut,
    SeparateDimensions,
    GraphSpeed,
    GraphValue,
    FitGraph,
    ToolSelect,
    ToolHand,
    ToolZoom,
    ToolRotate,
    ToolPanBehind,
    ToolShape,
    ToolPen,
    ToolText,
    ToolPuppet,
    TransparencyGrid,
    SafeGuides,
    FastPreviewBolt,
    NewComp,
    NewFolder,
    Trash,
    Search,
    Play,
    Pause,
    StepBack,
    StepForward,
    FirstFrame,
    LastFrame,
    Loop,
    Plus,
    Close,
    Reset,
    SmartPrecomp,
}

pub fn paint_icon(painter: &Painter, rect: Rect, icon: AeIcon, color: Color32) {
    use AeIcon::*;
    let scale = rect.width().min(rect.height()) / 16.0;
    if scale <= 0.0 || !painter.is_visible() {
        return;
    }
    let origin = rect.center() - vec2(8.0, 8.0) * scale;
    let ppp = painter.pixels_per_point();
    let pixels = ppp.round().max(1.0);
    let stroke = Stroke::new(pixels / ppp, color);
    let offset = (pixels % 2.0) * 0.5;
    let snap = |v: f32| ((v * ppp - offset).round() + offset) / ppp;
    let pt = |x: i8, y: i8| {
        pos2(
            snap(origin.x + scale * x as f32),
            snap(origin.y + scale * y as f32),
        )
    };
    let raw = |x: i8, y: i8| (origin + vec2(x as f32, y as f32) * scale).round_to_pixels(ppp);
    let path = |points: &[(i8, i8)]| {
        painter.add(Shape::line(
            points.iter().map(|&(x, y)| pt(x, y)).collect(),
            stroke,
        ));
    };
    let fill = |points: &[(i8, i8)]| {
        painter.add(Shape::convex_polygon(
            points.iter().map(|&(x, y)| raw(x, y)).collect(),
            color,
            Stroke::NONE,
        ));
    };
    let line = |x, y, u, v| {
        painter.line_segment([pt(x, y), pt(u, v)], stroke);
    };
    let block = |x, y, u, v| {
        painter.rect_filled(Rect::from_two_pos(raw(x, y), raw(u, v)), 0, color);
    };
    let frame = |x, y, u, v| {
        painter.rect_stroke(
            Rect::from_two_pos(pt(x, y), pt(u, v)),
            0,
            stroke,
            StrokeKind::Middle,
        );
    };
    let dot = |x, y, r: f32| {
        painter.circle_filled(pt(x, y), (scale * r).max(0.55 / ppp), color);
    };
    let ring = |x, y, r: f32| {
        painter.circle_stroke(pt(x, y), scale * r, stroke);
    };
    let arc = |x, y, r: f32, a: f32, b: f32| {
        painter.add(Shape::line(
            (0..=20)
                .map(|i| {
                    let angle = (a + (b - a) * i as f32 / 20.0).to_radians();
                    pt(x, y) + vec2(angle.cos(), angle.sin()) * r * scale
                })
                .collect(),
            stroke,
        ));
    };
    let diamond = || fill(&[(8, 2), (14, 8), (8, 14), (2, 8)]);
    let play = || fill(&[(4, 2), (14, 8), (4, 14)]);
    let back = || fill(&[(12, 2), (2, 8), (12, 14)]);
    match icon {
        Eye => {
            path(&[
                (1, 8),
                (4, 5),
                (6, 4),
                (10, 4),
                (12, 5),
                (15, 8),
                (12, 11),
                (10, 12),
                (6, 12),
                (4, 11),
                (1, 8),
            ]);
            dot(8, 8, 2.45);
        }
        AudioSpeaker => {
            block(1, 6, 5, 10);
            fill(&[(4, 6), (8, 2), (8, 14), (4, 10)]);
            arc(8, 8, 3.6, -48.0, 48.0);
            arc(8, 8, 6.4, -48.0, 48.0);
        }
        SoloDot => dot(8, 8, 4.5),
        Lock => {
            arc(8, 6, 3.0, 180.0, 360.0);
            line(5, 6, 5, 8);
            line(11, 6, 11, 8);
            frame(3, 7, 13, 14);
            dot(8, 10, 1.0);
            line(8, 10, 8, 12);
        }
        TwirlRight => fill(&[(5, 3), (11, 8), (5, 13)]),
        TwirlDown => fill(&[(3, 5), (13, 5), (8, 11)]),
        Stopwatch => {
            ring(8, 9, 5.3);
            line(6, 1, 10, 1);
            line(8, 1, 8, 4);
            line(12, 5, 14, 3);
            path(&[(8, 5), (8, 9), (11, 10)]);
        }
        ShyGuy => {
            arc(8, 9, 5.0, 180.0, 360.0);
            dot(6, 7, 0.9);
            dot(10, 7, 0.9);
            line(1, 10, 15, 10);
            line(2, 13, 14, 13);
            block(4, 9, 6, 12);
            block(10, 9, 12, 12);
        }
        CollapseSun => {
            ring(8, 8, 3.0);
            for i in 0..8 {
                let dir = egui::Vec2::angled(TAU * i as f32 / 8.0) * scale;
                painter.line_segment([pt(8, 8) + dir * 4.4, pt(8, 8) + dir * 6.8], stroke);
            }
        }
        QualitySlash => line(2, 14, 14, 2),
        FxBadge => {
            // Draw the curved f stem and crossed strokes independently of fonts.
            path(&[(2, 14), (4, 13), (6, 4), (7, 2), (10, 2)]);
            line(2, 6, 9, 6);
            line(8, 8, 14, 14);
            line(14, 8, 8, 14);
        }
        FrameBlend => {
            frame(2, 2, 10, 10);
            frame(6, 6, 14, 14);
        }
        MotionBlur => {
            ring(10, 8, 4.6);
            arc(7, 8, 4.6, 110.0, 250.0);
            arc(5, 8, 4.0, 130.0, 230.0);
        }
        AdjustmentHalf => {
            ring(8, 8, 6.0);
            painter.add(Shape::convex_polygon(
                (0..=16)
                    .map(|i| {
                        pt(8, 8) + egui::Vec2::angled(TAU * (0.25 + i as f32 / 32.0)) * 6.0 * scale
                    })
                    .collect(),
                color,
                Stroke::NONE,
            ));
        }
        Cube3D => {
            path(&[(8, 1), (14, 4), (14, 11), (8, 15), (2, 11), (2, 4), (8, 1)]);
            path(&[(2, 4), (8, 8), (14, 4)]);
            line(8, 8, 8, 15);
        }
        PickWhipSpiral => {
            painter.add(Shape::line(
                (0..=64)
                    .map(|i| {
                        let t = i as f32 / 64.0;
                        pt(8, 8)
                            + egui::Vec2::angled(TAU * (2.1 * t - 0.1)) * scale * (0.35 + 6.35 * t)
                    })
                    .collect(),
                stroke,
            ));
        }
        GraphEditor | GraphSpeed | GraphValue => {
            path(&[(2, 2), (2, 14), (15, 14)]);
            match icon {
                GraphSpeed => path(&[
                    (3, 12),
                    (5, 11),
                    (7, 5),
                    (8, 3),
                    (9, 3),
                    (10, 5),
                    (12, 11),
                    (14, 12),
                ]),
                GraphValue => path(&[(3, 12), (6, 11), (8, 8), (10, 5), (14, 4)]),
                _ => {
                    path(&[(3, 11), (7, 5), (11, 9), (14, 3)]);
                    dot(7, 5, 1.3);
                    dot(11, 9, 1.3);
                }
            }
        }
        HumanShield => {
            path(&[
                (8, 1),
                (14, 3),
                (13, 10),
                (11, 13),
                (8, 15),
                (5, 13),
                (3, 10),
                (2, 3),
                (8, 1),
            ]);
            dot(8, 6, 1.6);
            arc(8, 11, 2.6, 180.0, 360.0);
        }
        SwitchesModes => {
            path(&[(2, 5), (14, 5), (11, 2)]);
            path(&[(14, 11), (2, 11), (5, 14)]);
        }
        KeyDiamond => diamond(),
        KeyHourglass | TangentEasyEase => {
            fill(&[(2, 3), (14, 3), (8, 8)]);
            fill(&[(2, 13), (14, 13), (8, 8)]);
        }
        KeyHoldSquare => block(3, 3, 13, 13),
        KeyPrev => fill(&[(11, 3), (5, 8), (11, 13)]),
        KeyNext => fill(&[(5, 3), (11, 8), (5, 13)]),
        TangentAutoBezier => {
            line(2, 12, 14, 4);
            dot(2, 12, 1.3);
            dot(14, 4, 1.3);
            dot(8, 8, 2.7);
        }
        TangentLinear => {
            line(2, 13, 14, 3);
            block(1, 11, 5, 15);
            block(11, 1, 15, 5);
        }
        TangentHold => {
            path(&[(2, 12), (9, 12), (9, 4), (14, 4)]);
            block(1, 10, 5, 14);
            block(11, 2, 15, 6);
        }
        TangentEaseIn | TangentEaseOut => {
            let (flat, tip) = if icon == TangentEaseIn {
                (2, 14)
            } else {
                (14, 2)
            };
            fill(&[(flat, 3), (8, 3), (8, 8)]);
            fill(&[(flat, 13), (8, 13), (8, 8)]);
            fill(&[(8, 3), (tip, 8), (8, 13)]);
        }
        SeparateDimensions => {
            path(&[(2, 13), (2, 3), (5, 6)]);
            path(&[(2, 13), (14, 13), (11, 10)]);
            dot(8, 7, 1.4);
        }
        FitGraph => {
            path(&[(2, 6), (2, 2), (6, 2)]);
            path(&[(10, 2), (14, 2), (14, 6)]);
            path(&[(2, 10), (2, 14), (6, 14)]);
            path(&[(10, 14), (14, 14), (14, 10)]);
            path(&[(4, 10), (7, 9), (9, 6), (12, 5)]);
        }
        ToolSelect => {
            fill(&[(3, 1), (14, 9), (8, 9), (3, 14)]);
            fill(&[(6, 8), (9, 7), (12, 14), (10, 15)]);
        }
        ToolHand => {
            path(&[
                (6, 14),
                (2, 9),
                (2, 7),
                (3, 7),
                (5, 9),
                (4, 4),
                (5, 3),
                (6, 4),
                (7, 7),
                (7, 2),
                (8, 1),
                (9, 2),
                (9, 7),
                (10, 3),
                (11, 2),
                (12, 3),
                (11, 8),
                (13, 5),
                (14, 6),
                (13, 11),
                (11, 14),
                (6, 14),
            ]);
        }
        Search | ToolZoom => {
            ring(7, 7, 4.8);
            line(10, 10, 14, 14);
            if icon == ToolZoom {
                line(5, 7, 9, 7);
                line(7, 5, 7, 9);
            }
        }
        ToolRotate | Reset => {
            arc(8, 8, 5.5, -145.0, 145.0);
            path(&[(3, 1), (3, 5), (7, 5)]);
            if icon == ToolRotate {
                dot(8, 8, 1.7);
            }
        }
        ToolPanBehind => {
            ring(8, 8, 3.5);
            line(8, 1, 8, 15);
            line(1, 8, 15, 8);
            path(&[(2, 5), (2, 2), (5, 2)]);
            path(&[(11, 14), (14, 14), (14, 11)]);
        }
        ToolShape => frame(2, 3, 14, 13),
        ToolPen => {
            path(&[(2, 2), (11, 4), (13, 8), (8, 13), (4, 11), (2, 2), (7, 7)]);
            dot(7, 7, 1.5);
            line(10, 14, 14, 10);
        }
        ToolText => {
            path(&[(2, 5), (2, 2), (14, 2), (14, 5)]);
            block(7, 2, 9, 14);
            line(5, 14, 11, 14);
        }
        ToolPuppet => {
            fill(&[(7, 3), (13, 9), (8, 11), (5, 8)]);
            line(8, 1, 15, 8);
            line(3, 7, 9, 13);
            line(6, 10, 1, 15);
        }
        TransparencyGrid => {
            for i in 0..4 {
                for j in 0..4 {
                    if (i + j) % 2 == 0 {
                        block(2 + i * 3, 2 + j * 3, 5 + i * 3, 5 + j * 3);
                    }
                }
            }
            frame(2, 2, 14, 14);
        }
        SafeGuides => {
            frame(1, 3, 15, 13);
            frame(4, 5, 12, 11);
            line(6, 8, 10, 8);
            line(8, 6, 8, 10);
        }
        FastPreviewBolt => {
            fill(&[(10, 1), (2, 9), (8, 9)]);
            fill(&[(8, 7), (14, 7), (6, 15)]);
        }
        NewComp => {
            frame(1, 2, 15, 14);
            line(1, 5, 15, 5);
            line(5, 2, 5, 5);
            line(10, 2, 10, 5);
            line(8, 7, 8, 12);
            line(5, 9, 11, 9);
        }
        NewFolder => {
            path(&[(1, 13), (1, 3), (6, 3), (8, 5), (15, 5), (15, 13), (1, 13)]);
            line(1, 6, 15, 6);
        }
        Trash => {
            path(&[(3, 4), (4, 14), (12, 14), (13, 4)]);
            line(2, 4, 14, 4);
            line(6, 2, 10, 2);
            line(7, 7, 7, 11);
            line(9, 7, 9, 11);
        }
        Play => play(),
        Pause => {
            block(3, 2, 6, 14);
            block(10, 2, 13, 14);
        }
        StepBack => {
            back();
            line(14, 2, 14, 14);
        }
        StepForward => {
            play();
            line(2, 2, 2, 14);
        }
        FirstFrame => {
            line(2, 2, 2, 14);
            fill(&[(14, 2), (4, 8), (14, 14)]);
        }
        LastFrame => {
            line(14, 2, 14, 14);
            fill(&[(2, 2), (12, 8), (2, 14)]);
        }
        Loop => {
            path(&[(2, 8), (2, 6), (4, 4), (13, 4), (10, 1)]);
            path(&[(14, 8), (14, 10), (12, 12), (3, 12), (6, 15)]);
        }
        Plus => {
            line(2, 8, 14, 8);
            line(8, 2, 8, 14);
        }
        Close => {
            line(3, 3, 13, 13);
            line(3, 13, 13, 3);
        }
        SmartPrecomp => {
            path(&[(10, 3), (1, 3), (1, 14), (14, 14), (14, 8)]);
            fill(&[(4, 6), (4, 12), (9, 9)]);
            fill(&[(12, 1), (13, 4), (12, 7), (11, 4)]);
            fill(&[(9, 4), (12, 3), (15, 4), (12, 5)]);
        }
    }
}

pub fn icon_button(
    ui: &mut Ui,
    size: f32,
    icon: AeIcon,
    active: bool,
    active_color: Color32,
    tooltip: &str,
) -> Response {
    let (rect, response) = ui.allocate_exact_size(vec2(size, size), Sense::click());
    if ui.is_rect_visible(rect) {
        if response.is_pointer_button_down_on() || response.hovered() {
            ui.painter().rect_filled(
                rect,
                RADIUS,
                if response.is_pointer_button_down_on() {
                    ROW_SELECTED
                } else {
                    ROW_HOVER
                },
            );
        }
        let fg = if active {
            active_color
        } else if response.hovered() {
            TEXT_MAIN
        } else {
            TEXT_DIM
        };
        paint_icon(
            ui.painter(),
            rect.shrink(((size - 16.0) * 0.5).max(0.0)),
            icon,
            fg,
        );
    }
    if tooltip.is_empty() {
        response
    } else {
        response.on_hover_text(tooltip)
    }
}

pub fn tool_icon_button(ui: &mut Ui, icon: AeIcon, active: bool, tooltip: &str) -> Response {
    icon_button(ui, 22.0, icon, active, FOCUS_BLUE, tooltip)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn glyphs_fit_small_buttons() {
        use AeIcon::*;
        let icons = [
            Eye,
            AudioSpeaker,
            SoloDot,
            Lock,
            TwirlRight,
            TwirlDown,
            Stopwatch,
            ShyGuy,
            CollapseSun,
            QualitySlash,
            FxBadge,
            FrameBlend,
            MotionBlur,
            AdjustmentHalf,
            Cube3D,
            PickWhipSpiral,
            GraphEditor,
            HumanShield,
            SwitchesModes,
            KeyDiamond,
            KeyHourglass,
            KeyHoldSquare,
            KeyPrev,
            KeyNext,
            TangentAutoBezier,
            TangentLinear,
            TangentHold,
            TangentEasyEase,
            TangentEaseIn,
            TangentEaseOut,
            SeparateDimensions,
            GraphSpeed,
            GraphValue,
            FitGraph,
            ToolSelect,
            ToolHand,
            ToolZoom,
            ToolRotate,
            ToolPanBehind,
            ToolShape,
            ToolPen,
            ToolText,
            ToolPuppet,
            TransparencyGrid,
            SafeGuides,
            FastPreviewBolt,
            NewComp,
            NewFolder,
            Trash,
            Search,
            Play,
            Pause,
            StepBack,
            StepForward,
            FirstFrame,
            LastFrame,
            Loop,
            Plus,
            Close,
            Reset,
            SmartPrecomp,
        ];
        let ctx = egui::Context::default();
        for size in [12.0, 14.0, 16.0] {
            let out = ctx.run(Default::default(), |ctx| {
                let painter = ctx.debug_painter();
                for (i, icon) in icons.into_iter().enumerate() {
                    let rect = Rect::from_min_size(
                        pos2(8.0 + (i % 10) as f32 * 24.0, 8.0 + (i / 10) as f32 * 24.0),
                        vec2(size, size),
                    );
                    paint_icon(&painter, rect, icon, TEXT_MAIN);
                }
            });
            for (i, icon) in icons.into_iter().enumerate() {
                let rect = Rect::from_min_size(
                    pos2(8.0 + (i % 10) as f32 * 24.0, 8.0 + (i / 10) as f32 * 24.0),
                    vec2(size, size),
                );
                let bounds = out
                    .shapes
                    .iter()
                    .map(|s| s.shape.visual_bounding_rect())
                    .filter(|b| rect.contains(b.center()))
                    .fold(Rect::NOTHING, Rect::union);
                assert!(
                    bounds.is_positive() && rect.expand(1.0).contains_rect(bounds),
                    "{icon:?} at {size}: {bounds:?}"
                );
            }
        }
    }
}
