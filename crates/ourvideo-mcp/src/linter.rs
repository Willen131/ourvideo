use ourvideo_core::*;
use serde::Serialize;

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Violation {
    pub rule: &'static str,
    pub comp_id: String,
    pub layer_id: String,
    pub property_path: String,
    pub frame: i64,
    pub advice: String,
}
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LintReport {
    pub score: u8,
    pub violations: Vec<Violation>,
    pub auto_fix_batch: CommandBatch,
}
pub fn lint(scene: &SceneIr, comp: &Composition, allow_jitter: bool) -> LintReport {
    let mut violations = vec![];
    let mut ops = vec![];
    let mut starts = vec![];
    for l in comp.layers.iter().filter(|l| l.enabled) {
        let t = &l.transform;
        let mut flag = |rule, path: &str, frame, advice: &str| {
            violations.push(Violation {
                rule,
                comp_id: comp.id.clone(),
                layer_id: l.id.clone(),
                property_path: path.into(),
                frame,
                advice: advice.into(),
            })
        };
        let mut check = |path: &str, frame, kind| {
            if kind == InterpolationKind::Linear {
                flag(
                    "linear_motion",
                    path,
                    frame,
                    "Ease with cubic (0.22, 0, 0.25, 1)",
                );
                if !l.locked
                    && !l.is_property_human_locked(path)
                    && l.property_locks.get("transform") != Some(&LockOwner::Human)
                {
                    ops.push(CommandOp::ApplyEasyEase {
                        comp_id: comp.id.clone(),
                        layer_id: l.id.clone(),
                        property_path: path.into(),
                        frame,
                    });
                }
            }
        };
        for (name, track) in [
            ("transform.position", &t.position),
            ("transform.scale", &t.scale),
        ] {
            for k in &track.keyframes {
                check(name, k.frame, k.interpolation);
            }
        }
        for k in &t.rotation.keyframes {
            check("transform.rotation", k.frame, k.interpolation);
        }
        if !allow_jitter
            && scene.metadata.get("allowJitter") != Some(&serde_json::Value::Bool(true))
        {
            for (path, expr) in [
                ("transform.anchor", &t.anchor.expression),
                ("transform.position", &t.position.expression),
                ("transform.scale", &t.scale.expression),
                ("transform.rotation", &t.rotation.expression),
                ("transform.opacity", &t.opacity.expression),
            ] {
                if let Some(expr) = expr {
                    let e = expr.to_ascii_lowercase().replace(char::is_whitespace, "");
                    if ["wiggle(", "random(", "rand(", "jitter("]
                        .iter()
                        .any(|s| e.contains(s))
                    {
                        flag(
                            "random_jitter",
                            path,
                            l.in_frame,
                            "Remove random motion unless explicitly requested",
                        );
                    }
                }
            }
        }
        let animated = !t.position.keyframes.is_empty()
            || !t.scale.keyframes.is_empty()
            || !t.rotation.keyframes.is_empty();
        if !matches!(l.kind, LayerKind::Null | LayerKind::Adjustment)
            && (l.kind != LayerKind::Solid
                || animated
                || l.name.to_ascii_lowercase().contains("hero"))
        {
            starts.push((l.in_frame.max(l.start_frame), l));
        }
    }
    starts.sort_by_key(|s| s.0);
    let min = (comp.fps.to_f64() * 0.04).ceil() as i64;
    let max = (comp.fps.to_f64() * 0.15).floor() as i64;
    let mut zeros = 0;
    for (i, &(frame, l)) in starts.iter().enumerate() {
        if frame == 0 {
            zeros += 1;
        }
        let rule = if frame == 0 && zeros > 2 {
            "simultaneous_start"
        } else if i > 0 && !(min..=max).contains(&frame.saturating_sub(starts[i - 1].0)) {
            "stagger"
        } else {
            continue;
        };
        violations.push(Violation {
            rule,
            comp_id: comp.id.clone(),
            layer_id: l.id.clone(),
            property_path: "inFrame".into(),
            frame,
            advice: format!(
                "For related entrances use 40–150 ms ({min}–{max} frames at {}/{})",
                comp.fps.num, comp.fps.den
            ),
        });
    }
    LintReport {
        score: 100usize.saturating_sub(violations.len() * 5) as u8,
        violations,
        auto_fix_batch: CommandBatch {
            batch_id: uuid::Uuid::new_v4().to_string(),
            label: "Ease unlocked spatial keys".into(),
            atomic: true,
            ops,
        },
    }
}
