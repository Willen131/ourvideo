use crate::scene::{
    AnimatedScalar, AnimatedVec2, BezierHandle, InterpolationKind, ScalarKeyframe, Vec2Keyframe,
};

/// Solve 1D cubic Bezier x(u) = t for u in [0, 1] via Newton-Raphson with bisection fallback.
/// Control points: P0=(0,0), P1=(x1,y1), P2=(x2,y2), P3=(1,1).
#[inline]
pub fn solve_cubic_bezier(t: f64, x1: f64, y1: f64, x2: f64, y2: f64) -> f64 {
    let t = t.clamp(0.0, 1.0);
    let x1 = x1.clamp(0.0, 1.0);
    let x2 = x2.clamp(0.0, 1.0);

    let sample_x = |u: f64| -> f64 {
        let inv = 1.0 - u;
        3.0 * inv * inv * u * x1 + 3.0 * inv * u * u * x2 + u * u * u
    };
    let sample_dx = |u: f64| -> f64 {
        let inv = 1.0 - u;
        3.0 * inv * inv * x1 + 6.0 * inv * u * (x2 - x1) + 3.0 * u * u * (1.0 - x2)
    };
    let sample_y = |u: f64| -> f64 {
        let inv = 1.0 - u;
        3.0 * inv * inv * u * y1 + 3.0 * inv * u * u * y2 + u * u * u
    };

    let mut u = t;
    for _ in 0..8 {
        let err = sample_x(u) - t;
        if err.abs() < 1e-7 {
            return sample_y(u);
        }
        let d = sample_dx(u);
        if d.abs() < 1e-7 {
            break;
        }
        u = (u - err / d).clamp(0.0, 1.0);
    }

    // Guaranteed-convergent bisection fallback
    let mut lo = 0.0;
    let mut hi = 1.0;
    u = t;
    for _ in 0..24 {
        let x = sample_x(u);
        if (x - t).abs() < 1e-7 {
            break;
        }
        if x < t {
            lo = u;
        } else {
            hi = u;
        }
        u = 0.5 * (lo + hi);
    }
    sample_y(u)
}

/// Evaluate an `AnimatedScalar` at fractional frame `frame` in O(log N) binary search.
pub fn eval_scalar(track: &AnimatedScalar, frame: f64) -> f64 {
    let kfs = &track.keyframes;
    if kfs.is_empty() {
        return track.default_value;
    }
    if kfs.len() == 1 || frame <= kfs[0].frame as f64 {
        return kfs[0].value;
    }
    let last = kfs.len() - 1;
    if frame >= kfs[last].frame as f64 {
        return kfs[last].value;
    }

    // O(log N) partition point: first index with kf.frame as f64 > frame
    let idx = kfs.partition_point(|k| (k.frame as f64) <= frame);
    let k0 = &kfs[idx - 1];
    let k1 = &kfs[idx];
    interpolate_scalar(k0, k1, frame)
}

/// Evaluate instantaneous speed (units per frame) at `frame` for the Graph Editor Speed Curve.
pub fn eval_scalar_speed(track: &AnimatedScalar, frame: f64) -> f64 {
    let eps = 0.05;
    (eval_scalar(track, frame + eps) - eval_scalar(track, frame - eps)) / (2.0 * eps)
}

fn interpolate_scalar(k0: &ScalarKeyframe, k1: &ScalarKeyframe, frame: f64) -> f64 {
    let span = (k1.frame - k0.frame) as f64;
    if span <= 0.0 {
        return k0.value;
    }
    let t = ((frame - k0.frame as f64) / span).clamp(0.0, 1.0);
    match k0.interpolation {
        InterpolationKind::Hold => k0.value,
        InterpolationKind::Linear => k0.value + (k1.value - k0.value) * t,
        InterpolationKind::Bezier => {
            let x1 = k0.out_tangent.dx.clamp(0.0, 1.0);
            let y1 = k0.out_tangent.dy;
            let x2 = (1.0 + k1.in_tangent.dx).clamp(0.0, 1.0);
            let y2 = 1.0 + k1.in_tangent.dy;
            let eased = solve_cubic_bezier(t, x1, y1, x2, y2);
            k0.value + (k1.value - k0.value) * eased
        }
    }
}

/// Evaluate an `AnimatedVec2` at fractional frame `frame` in O(log N) binary search.
pub fn eval_vec2(track: &AnimatedVec2, frame: f64) -> [f64; 2] {
    let kfs = &track.keyframes;
    if kfs.is_empty() {
        return track.default_value;
    }
    if kfs.len() == 1 || frame <= kfs[0].frame as f64 {
        return kfs[0].value;
    }
    let last = kfs.len() - 1;
    if frame >= kfs[last].frame as f64 {
        return kfs[last].value;
    }

    let idx = kfs.partition_point(|k| (k.frame as f64) <= frame);
    let k0 = &kfs[idx - 1];
    let k1 = &kfs[idx];
    interpolate_vec2(k0, k1, frame)
}

/// Evaluate instantaneous 2D speed magnitude (pixels per frame) for Graph Editor Speed Graph.
pub fn eval_vec2_speed(track: &AnimatedVec2, frame: f64) -> f64 {
    let eps = 0.05;
    let a = eval_vec2(track, frame - eps);
    let b = eval_vec2(track, frame + eps);
    let dx = (b[0] - a[0]) / (2.0 * eps);
    let dy = (b[1] - a[1]) / (2.0 * eps);
    (dx * dx + dy * dy).sqrt()
}

fn interpolate_vec2(k0: &Vec2Keyframe, k1: &Vec2Keyframe, frame: f64) -> [f64; 2] {
    let span = (k1.frame - k0.frame) as f64;
    if span <= 0.0 {
        return k0.value;
    }
    let t = ((frame - k0.frame as f64) / span).clamp(0.0, 1.0);
    let s = match k0.interpolation {
        InterpolationKind::Hold => 0.0,
        InterpolationKind::Linear => t,
        InterpolationKind::Bezier => {
            let x1 = k0.out_tangent.dx.clamp(0.0, 1.0);
            let y1 = k0.out_tangent.dy;
            let x2 = (1.0 + k1.in_tangent.dx).clamp(0.0, 1.0);
            let y2 = 1.0 + k1.in_tangent.dy;
            solve_cubic_bezier(t, x1, y1, x2, y2)
        }
    };
    [
        k0.value[0] + (k1.value[0] - k0.value[0]) * s,
        k0.value[1] + (k1.value[1] - k0.value[1]) * s,
    ]
}

/// Apply AE `F9` Easy Ease (refined House Settle cubic Bezier `.22, 0, .25, 1`) to a keyframe pair.
pub fn apply_easy_ease_scalar(kf: &mut ScalarKeyframe) {
    kf.interpolation = InterpolationKind::Bezier;
    kf.out_tangent = BezierHandle { dx: 0.22, dy: 0.0 };
    kf.in_tangent = BezierHandle { dx: -0.75, dy: 0.0 };
}

pub fn apply_easy_ease_vec2(kf: &mut Vec2Keyframe) {
    kf.interpolation = InterpolationKind::Bezier;
    kf.out_tangent = BezierHandle { dx: 0.22, dy: 0.0 };
    kf.in_tangent = BezierHandle { dx: -0.75, dy: 0.0 };
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scene::OwnershipDomain;

    #[test]
    fn binary_search_eval_matches_expected_bezier() {
        let mut track = AnimatedScalar {
            domain: OwnershipDomain::Compositor,
            locked_by: None,
            default_value: 0.0,
            expression: None,
            keyframes: vec![
                ScalarKeyframe {
                    frame: 0,
                    value: 0.0,
                    interpolation: InterpolationKind::Bezier,
                    in_tangent: BezierHandle { dx: -0.75, dy: 0.0 },
                    out_tangent: BezierHandle { dx: 0.22, dy: 0.0 },
                },
                ScalarKeyframe {
                    frame: 60,
                    value: 100.0,
                    interpolation: InterpolationKind::Bezier,
                    in_tangent: BezierHandle { dx: -0.75, dy: 0.0 },
                    out_tangent: BezierHandle { dx: 0.22, dy: 0.0 },
                },
            ],
        };
        track.sort_keyframes();
        assert!((eval_scalar(&track, 0.0) - 0.0).abs() < 1e-6);
        assert!((eval_scalar(&track, 60.0) - 100.0).abs() < 1e-6);
        let mid = eval_scalar(&track, 30.0);
        // House settle (.22, 0, .25, 1) rises fast and settles smoothly, so at t=0.5 it is > 70
        assert!(mid > 70.0 && mid < 95.0, "mid={mid}");
    }
}
