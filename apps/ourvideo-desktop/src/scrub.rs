//! Numeric hot text. Interaction state lives in egui under a caller-supplied stable ID.
use crate::theme::{BG_DEEP, FOCUS_BLUE, FONT_SIZE, HOT_TEXT, RADIUS, TEXT_MAIN};
use egui::{
    Align, Align2, CursorIcon, FontId, Id, Key, Layout, PointerButton, Pos2, Sense, Stroke,
    StrokeKind, TextEdit, Ui, UiBuilder,
    text::{CCursor, CCursorRange},
    vec2,
};

struct Parser<'a> {
    rest: &'a str,
}

impl Parser<'_> {
    fn take(&mut self, token: char) -> bool {
        self.rest = self.rest.trim_start();
        if let Some(rest) = self.rest.strip_prefix(token) {
            self.rest = rest;
            true
        } else {
            false
        }
    }

    fn sum(&mut self, depth: u8) -> Option<f64> {
        let mut n = self.product(depth)?;
        loop {
            if self.take('+') {
                n += self.product(depth)?;
            } else if self.take('-') {
                n -= self.product(depth)?;
            } else {
                return Some(n);
            }
            if !n.is_finite() {
                return None;
            }
        }
    }

    fn product(&mut self, depth: u8) -> Option<f64> {
        let mut n = self.atom(depth)?;
        loop {
            if self.take('*') {
                n *= self.atom(depth)?;
            } else if self.take('/') {
                n /= self.atom(depth)?;
            } else {
                return Some(n);
            }
            if !n.is_finite() {
                return None;
            }
        }
    }

    fn atom(&mut self, depth: u8) -> Option<f64> {
        let mut sign = 1.0;
        loop {
            if self.take('-') {
                sign = -sign;
            } else if !self.take('+') {
                break;
            }
        }
        if self.take('(') {
            let val = self.sum(depth.checked_sub(1)?)?;
            return self.take(')').then_some(sign * val);
        }
        let end = self
            .rest
            .bytes()
            .take_while(|b| b.is_ascii_digit() || *b == b'.')
            .count();
        let n = self.rest[..end].parse::<f64>().ok()?;
        self.rest = &self.rest[end..];
        n.is_finite().then_some(sign * n)
    }
}

fn strip_unit(expr: &str) -> &str {
    let text = expr.trim();
    ["%", "px", "°", "deg"]
        .into_iter()
        .find_map(|s| text.strip_suffix(s))
        .unwrap_or(text)
        .trim_end()
}

/// Units are display suffixes. A percent is already in the 0..100 domain.
pub fn eval_math_expr(expr: &str, current: f64) -> Option<f64> {
    let expr = strip_unit(expr);
    let (relative, rest) = match expr.as_bytes() {
        [op @ (b'+' | b'-' | b'*' | b'/'), b'=', ..] => (Some(*op), &expr[2..]),
        _ => (None, expr),
    };
    let mut parser = Parser { rest };
    // Bound stack use for pasted expressions. Unary signs are iterative.
    let rhs = parser.sum(64)?;
    if !parser.rest.trim().is_empty() {
        return None;
    }
    let value = match relative {
        Some(b'+') => current + rhs,
        Some(b'-') => current - rhs,
        Some(b'*') => current * rhs,
        Some(b'/') => current / rhs,
        _ => rhs,
    };
    value.is_finite().then_some(value)
}

pub fn format_rotation(deg: f64) -> String {
    // Round before splitting so a displayed remainder can never reach 360.
    let rounded = if deg.abs() < f64::MAX / 10.0 {
        (deg * 10.0).round() / 10.0
    } else {
        deg
    };
    let turns = (rounded / 360.0).trunc() + 0.0;
    let part = rounded % 360.0 + 0.0;
    format!("{turns:.0}x{part:+.1}°")
}

pub fn parse_rotation(expr: &str, current: f64) -> Option<f64> {
    let text = strip_unit(expr);
    let Some((turns, tail)) = text.split_once(['x', 'X']) else {
        return eval_math_expr(expr, current);
    };
    let turns = turns.trim().parse::<i64>().ok()? as f64;
    let tail = tail.trim();
    let offset = if tail.is_empty() {
        0.0
    } else if tail.starts_with(['+', '-']) && !tail.contains('=') {
        eval_math_expr(tail, 0.0)?
    } else {
        return None;
    };
    let value = turns * 360.0 + offset;
    value.is_finite().then_some(value)
}

#[derive(Clone, Copy, Debug)]
pub struct ScrubConfig<'a> {
    pub speed: f64,
    pub min: f64,
    pub max: f64,
    pub decimals: usize,
    pub suffix: &'a str,
    pub width: f32,
    pub rotation_mode: bool,
}

impl Default for ScrubConfig<'_> {
    fn default() -> Self {
        Self {
            speed: 1.0,
            min: f64::NEG_INFINITY,
            max: f64::INFINITY,
            decimals: 1,
            suffix: "",
            width: 64.0,
            rotation_mode: false,
        }
    }
}

#[derive(Default, Clone, Copy, Debug, PartialEq, Eq)]
pub struct ScrubResult {
    pub changed: bool,
    pub committed: bool,
    pub dragging: bool,
    pub editing: bool,
}

#[derive(Clone)]
enum Gesture {
    Press {
        origin: Pos2,
        last_x: f32,
        accumulated: f64,
        dragging: bool,
    },
    Edit {
        text: String,
        original: String,
        base: f64,
    },
}

// Non-drop SMPTE uses the nominal frame rate (e.g. 30 for 29.97).
fn timecode(frame: i64, rate: i64) -> String {
    let secs = frame / rate;
    format!(
        "{:02}:{:02}:{:02}:{:02}",
        secs / 3600,
        secs / 60 % 60,
        secs % 60,
        frame % rate
    )
}

fn parse_timecode(text: &str, rate: i64) -> Option<i64> {
    let text = text.trim();
    if !text.contains(':') {
        return text.parse().ok();
    }
    let mut fields = text.rsplit(':');
    let mut next = || fields.next()?.parse::<u64>().ok();
    let frames = next()?;
    let seconds = next()?;
    let minutes = next()?;
    let hours = fields.next().map(str::parse::<u64>).transpose().ok()?;
    if fields.next().is_some()
        || frames >= rate as u64
        || seconds >= 60
        || hours.is_some() && minutes >= 60
    {
        return None;
    }
    let total = hours
        .unwrap_or(0)
        .checked_mul(60)?
        .checked_add(minutes)?
        .checked_mul(60)?
        .checked_add(seconds)?;
    total
        .checked_mul(rate as u64)?
        .checked_add(frames)?
        .try_into()
        .ok()
}

pub fn scrub_timecode(ui: &mut Ui, id: Id, frame: &mut i64, fps: f64, max_frame: i64) -> bool {
    let rate = if fps.is_finite() {
        (fps.round() as i64).max(1)
    } else {
        1
    };
    let max = max_frame.max(0);
    let mut value = (*frame).clamp(0, max) as f64;
    let cfg = ScrubConfig {
        min: 0.0,
        max: max as f64,
        decimals: 0,
        width: 94.0,
        ..Default::default()
    };
    scrub(ui, id, &mut value, cfg, Some(rate));
    let next = (value.round() as i64).clamp(0, max);
    let changed = next != *frame;
    *frame = next;
    changed
}

pub fn scrub_value(ui: &mut Ui, id: Id, value: &mut f64, cfg: ScrubConfig<'_>) -> ScrubResult {
    scrub(ui, id, value, cfg, None)
}

fn scrub(
    ui: &mut Ui,
    id: Id,
    value: &mut f64,
    cfg: ScrubConfig<'_>,
    rate: Option<i64>,
) -> ScrubResult {
    let (_, rect) = ui.allocate_space(vec2(cfg.width, 18.0));
    let mut result = ScrubResult::default();
    let mut gesture = ui.data(|d| d.get_temp::<Gesture>(id));
    let editor = id.with("inline");
    let font = FontId::monospace(FONT_SIZE);
    let painter = ui.painter_at(rect);
    let display = |v: f64| {
        if let Some(rate) = rate {
            timecode(v as i64, rate)
        } else if cfg.rotation_mode {
            format_rotation(v)
        } else {
            format!("{:.*}{}", cfg.decimals.min(15), v, cfg.suffix)
        }
    };
    let mut start_edit = false;
    let mut hovered = false;
    if !matches!(gesture, Some(Gesture::Edit { .. })) {
        let response = ui.interact(rect, id, Sense::click_and_drag());
        hovered = response.hovered();
        let (press, down, pos, origin, mods) = ui.input(|i| {
            let p = &i.pointer;
            (
                p.button_pressed(PointerButton::Primary),
                p.primary_down(),
                p.interact_pos(),
                p.press_origin(),
                i.modifiers,
            )
        });
        if press && response.is_pointer_button_down_on() {
            if let Some(origin) = origin {
                gesture = Some(Gesture::Press {
                    origin,
                    last_x: origin.x,
                    accumulated: *value,
                    dragging: false,
                });
            }
        }
        if let Some(Gesture::Press {
            origin,
            last_x,
            accumulated,
            dragging,
        }) = &mut gesture
        {
            if let Some(pos) = pos {
                *dragging |= pos.distance(*origin) >= 3.0;
                if *dragging {
                    let factor = match (mods.shift, mods.ctrl) {
                        (true, false) => 10.0,
                        (false, true) => 0.1,
                        _ => 1.0,
                    };
                    // Keep sub-frame motion and integrate each delta with its own modifier.
                    let next = *accumulated + f64::from(pos.x - *last_x) * cfg.speed * factor;
                    *last_x = pos.x;
                    if next.is_finite() {
                        *accumulated = next.clamp(cfg.min, cfg.max);
                        let v = if rate.is_some() {
                            accumulated.round()
                        } else {
                            *accumulated
                        };
                        result.changed = v != *value;
                        *value = v;
                    }
                }
            }
            result.dragging = *dragging && down;
            if !down {
                result.committed = *dragging;
                start_edit = !*dragging && pos.is_some();
                gesture = None;
            }
        } else if response.clicked_by(PointerButton::Primary) {
            start_edit = true;
        }
        if start_edit {
            let original = if rate.is_some() || cfg.rotation_mode {
                display(*value)
            } else {
                value.to_string()
            };
            gesture = Some(Gesture::Edit {
                text: original.clone(),
                original,
                base: *value,
            });
            ui.memory_mut(|m| m.request_focus(editor));
            ui.ctx().request_repaint();
        }
    }

    if let Some(Gesture::Edit {
        text,
        original,
        base,
    }) = &mut gesture
    {
        painter.rect_filled(rect, RADIUS, BG_DEEP);
        painter.rect_stroke(
            rect,
            RADIUS,
            Stroke::new(1.0_f32, FOCUS_BLUE),
            StrokeKind::Inside,
        );
        let inner = rect.shrink2(vec2(2.0, 1.0));
        let mut child = ui.new_child(
            UiBuilder::new()
                .max_rect(inner)
                .layout(Layout::left_to_right(Align::Center)),
        );
        child.set_clip_rect(ui.clip_rect().intersect(inner));
        let mut output = TextEdit::singleline(text)
            .id(editor)
            .frame(false)
            .margin(0)
            .font(font.clone())
            .text_color(TEXT_MAIN)
            .desired_width(inner.width())
            .show(&mut child);
        if start_edit {
            output.state.cursor.set_char_range(Some(CCursorRange::two(
                CCursor::new(0),
                CCursor::new(text.chars().count()),
            )));
            output.state.store(ui.ctx(), editor);
        }
        let (cancel, enter) = ui.input(|i| (i.key_pressed(Key::Escape), i.key_pressed(Key::Enter)));
        if cancel || enter || !output.response.has_focus() {
            ui.memory_mut(|m| m.surrender_focus(editor));
            if !cancel {
                let parsed = if text == original {
                    Some(*base)
                } else if let Some(rate) = rate {
                    parse_timecode(text, rate).map(|f| f as f64)
                } else if cfg.rotation_mode {
                    parse_rotation(text, *base)
                } else {
                    eval_math_expr(text, *base)
                };
                if let Some(v) = parsed.filter(|v| v.is_finite()) {
                    let next = v.clamp(cfg.min, cfg.max);
                    result.changed = next != *value;
                    result.committed = true;
                    *value = next;
                }
            }
            gesture = None;
            // Register the next frame's hit target even if the very next event is another press.
            ui.interact(rect, id, Sense::click_and_drag());
            ui.ctx().request_repaint();
        } else {
            result.editing = true;
        }
    } else {
        let text_rect = painter.text(
            rect.left_center(),
            Align2::LEFT_CENTER,
            display(*value),
            font,
            HOT_TEXT,
        );
        if hovered || result.dragging {
            ui.ctx().set_cursor_icon(CursorIcon::ResizeHorizontal);
            painter.hline(
                text_rect.x_range(),
                rect.bottom() - 1.5,
                Stroke::new(1.0_f32, HOT_TEXT.gamma_multiply(0.65)),
            );
        }
    }
    ui.data_mut(|d| {
        if let Some(gesture) = gesture {
            d.insert_temp(id, gesture)
        } else {
            d.remove::<Gesture>(id)
        }
    });
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Event, Modifiers, RawInput, pos2};

    #[test]
    fn precedence_and_units() {
        for (expr, expected) in [
            ("960+120", 1080.0),
            ("100/3", 100.0 / 3.0),
            ("(200+40)*0.5", 120.0),
            (" -(-(+(.5 + 2.))) * 4 px ", 10.0),
            ("1-2*3+8/4", -3.0),
            ("12/3/2", 2.0),
            ("3--4", 7.0),
            ("100%", 100.0),
            ("45°", 45.0),
            ("20 deg", 20.0),
            ("+=25", 35.0),
            ("-=1+2", 7.0),
            ("*=(2+3)", 50.0),
            ("/= -2", -5.0),
        ] {
            assert_eq!(eval_math_expr(expr, 10.0), Some(expected), "{expr}");
        }
    }

    #[test]
    fn rejects_incomplete_nonfinite_and_excessive_input() {
        for expr in [
            "", " ", "()", ")(", "(1", "1)", "1 2", "2(3)", "2+", "1..2", ".", "*", "1/0", "/=0",
            "0/0", "1/(4-4)", "NaN", "inf", "20px%", "++=", "二",
        ] {
            assert_eq!(eval_math_expr(expr, 1.0), None, "{expr}");
        }
        assert_eq!(eval_math_expr(&"9".repeat(400), 0.0), None);
        assert_eq!(eval_math_expr("*=2", f64::MAX), None);
        assert_eq!(
            eval_math_expr(&format!("{}1{}", "(".repeat(1000), ")".repeat(1000)), 0.0),
            None
        );
    }

    #[test]
    fn signed_revolutions_and_carry() {
        for (deg, display) in [
            (0.0, "0x+0.0°"),
            (405.0, "1x+45.0°"),
            (-390.0, "-1x-30.0°"),
            (-15.0, "0x-15.0°"),
            (-360.0, "-1x+0.0°"),
        ] {
            assert_eq!(format_rotation(deg), display);
            assert_eq!(parse_rotation(display, 42.0), Some(deg));
        }
        assert_eq!(format_rotation(359.99), "1x+0.0°");
        assert_eq!(parse_rotation("-1x+45", 0.0), Some(-315.0));
        assert_eq!(parse_rotation("2x+30", 0.0), Some(750.0));
        assert_eq!(parse_rotation("90+45", 0.0), Some(135.0));
        assert_eq!(parse_rotation("+=90deg", 10.0), Some(100.0));
        for bad in ["x", "2x+", "1x2", "2x+1x", "1x+3/0"] {
            assert_eq!(parse_rotation(bad, 0.0), None);
        }
    }

    #[test]
    fn nominal_timecode_fields() {
        assert_eq!(timecode(90001, 25), "01:00:00:01");
        for text in ["90001", "60:00:01", "01:00:00:01"] {
            assert_eq!(parse_timecode(text, 25), Some(90001));
        }
        for bad in [
            "00:60:00",
            "00:00:25",
            "00:01",
            "01::03",
            "1:2:3:4:5",
            "18446744073709551615:00:00",
        ] {
            assert_eq!(parse_timecode(bad, 25), None);
        }
    }

    fn mouse(x: f32, pressed: bool) -> Event {
        Event::PointerButton {
            pos: pos2(x, 16.0),
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        }
    }

    fn key(key: Key) -> Event {
        Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        }
    }

    fn draw(
        ctx: &egui::Context,
        value: &mut f64,
        events: Vec<Event>,
        modifiers: Modifiers,
    ) -> ScrubResult {
        let mut result = ScrubResult::default();
        let _ = ctx.run(
            RawInput {
                events,
                modifiers,
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    result = scrub_value(
                        ui,
                        Id::new("test"),
                        value,
                        ScrubConfig {
                            max: 100.0,
                            ..Default::default()
                        },
                    );
                });
            },
        );
        result
    }

    #[test]
    fn timecode_accepts_nominal_rate_and_raw_frames() {
        let ctx = egui::Context::default();
        let mut frame = 0;
        let mut tick = |events| {
            let mut changed = false;
            let _ = ctx.run(
                RawInput {
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        changed = scrub_timecode(ui, Id::new("cti"), &mut frame, 29.97, 2000);
                    });
                },
            );
            (changed, frame)
        };
        tick(vec![]);
        for (text, expected) in [("01:00:01", 1801), ("75", 75), ("9999", 2000)] {
            tick(vec![mouse(18.0, true)]);
            tick(vec![mouse(18.0, false)]);
            tick(vec![Event::Text(text.into())]);
            assert_eq!(tick(vec![key(Key::Enter)]), (true, expected));
        }
    }

    #[test]
    fn drag_threshold_live_modifiers_and_release() {
        let ctx = egui::Context::default();
        let mut v = 10.0;
        let mut tick = |events, m| {
            let r = draw(&ctx, &mut v, events, m);
            (r, v)
        };
        tick(vec![], Modifiers::NONE);
        tick(vec![mouse(15.0, true)], Modifiers::NONE);
        assert_eq!(
            tick(vec![Event::PointerMoved(pos2(17.0, 16.0))], Modifiers::NONE).1,
            10.0
        );
        let (r, n) = tick(
            vec![Event::PointerMoved(pos2(19.0, 16.0))],
            Modifiers::SHIFT,
        );
        assert!(r.dragging && r.changed && !r.committed);
        assert_eq!(n, 50.0);
        assert_eq!(
            tick(vec![Event::PointerMoved(pos2(29.0, 16.0))], Modifiers::CTRL).1,
            51.0
        );
        let (r, n) = tick(vec![mouse(29.0, false)], Modifiers::NONE);
        assert!(r.committed && !r.dragging && !r.editing);
        assert_eq!(n, 51.0);
    }

    #[test]
    fn click_selects_all_enter_commits_escape_cancels_and_blur_clamps() {
        let ctx = egui::Context::default();
        let mut v = 10.0;
        let mut tick = |events| {
            let r = draw(&ctx, &mut v, events, Modifiers::NONE);
            (r, v)
        };
        tick(vec![]);
        for (end, expected, commit) in [
            (key(Key::Enter), 35.0, true),
            (key(Key::Escape), 35.0, false),
            (mouse(180.0, true), 100.0, true),
        ] {
            let pressed = tick(vec![mouse(15.0, true)]);
            let released = tick(vec![mouse(16.0, false)]);
            assert!(released.0.editing, "{end:?} {pressed:?} {released:?}");
            let input = if expected == 100.0 { "500" } else { "+=25" };
            assert!(tick(vec![Event::Text(input.into())]).0.editing);
            let (r, n) = tick(vec![end]);
            assert_eq!(r.committed, commit);
            assert!(!r.editing);
            assert_eq!(n, expected);
        }
    }
}
