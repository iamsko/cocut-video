#![forbid(unsafe_code)]

use crate::{HollywoodExecutionReport, HollywoodFrame, HollywoodPowerSpec};
use serde_json::{Value, json};

#[derive(Clone, Debug)]
struct MocapConfig {
    draw_skeleton: bool,
    draw_eye_glow: bool,
    draw_hud: bool,
    glow_intensity: f32,
}

impl MocapConfig {
    fn from_json(params: &Value) -> Self {
        Self {
            draw_skeleton: params
                .get("draw_skeleton")
                .and_then(Value::as_bool)
                .unwrap_or(true),
            draw_eye_glow: params
                .get("draw_eye_glow")
                .and_then(Value::as_bool)
                .unwrap_or(true),
            draw_hud: params
                .get("draw_hud")
                .and_then(Value::as_bool)
                .unwrap_or(true),
            glow_intensity: get_f32(params, "glow_intensity", 0.85).clamp(0.0, 2.0),
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct Joint {
    name: &'static str,
    x: f32,
    y: f32,
    z: f32,
}

fn get_f32(params: &Value, key: &str, default: f32) -> f32 {
    params
        .get(key)
        .and_then(Value::as_f64)
        .map(|v| if v.is_finite() { v as f32 } else { default })
        .unwrap_or(default)
}

fn sanitize(v: f32) -> f32 {
    if v.is_finite() {
        v.clamp(0.0, 1.0)
    } else {
        0.0
    }
}

fn frame_valid(frame: &HollywoodFrame) -> bool {
    let Some(px) = (frame.width as usize).checked_mul(frame.height as usize) else {
        return false;
    };
    let Some(len) = px.checked_mul(4) else {
        return false;
    };
    frame.width >= 4 && frame.height >= 4 && frame.rgba.len() >= len
}

pub fn spec() -> HollywoodPowerSpec {
    HollywoodPowerSpec {
        id: "mocap_rig",
        number: 20,
        name: "Suitless Mocap Rig & Eye/HUD Glow",
        category: "vfx",
        summary: "Infers body skeleton joints, head/eye anchors, and expression energy from motion silhouettes and skin-tone centroids (zero suit), rendering glowing armor/HUD markers and eye glows.",
        pro_equivalent: "Wonder Dynamics / Move.ai Markerless Mocap",
        params_schema: json!({
            "type": "object",
            "properties": {
                "draw_skeleton": { "type": "boolean", "default": true },
                "draw_eye_glow": { "type": "boolean", "default": true },
                "draw_hud": { "type": "boolean", "default": true },
                "glow_intensity": { "type": "number", "minimum": 0.0, "maximum": 2.0, "default": 0.85 }
            }
        }),
    }
}

fn is_skin_tone(r: f32, g: f32, b: f32) -> bool {
    let cb = 0.5 - 0.168_736 * r - 0.331_264 * g + 0.5 * b;
    let cr = 0.5 + 0.5 * r - 0.418_688 * g - 0.081_312 * b;
    r > 0.25 && g > 0.12 && (0.30..=0.50).contains(&cb) && (0.52..=0.72).contains(&cr)
}

fn luma(px: [f32; 4]) -> f32 {
    0.2126 * sanitize(px[0]) + 0.7152 * sanitize(px[1]) + 0.0722 * sanitize(px[2])
}

struct CentroidStats {
    body_cx: f32,
    body_cy: f32,
    body_h: f32,
    body_w: f32,
    head_cx: f32,
    head_cy: f32,
    motion_energy: f32,
    expression_energy: f32,
    skin_pixels: usize,
}

fn analyze_subject(frame: &HollywoodFrame, prev: Option<&HollywoodFrame>) -> CentroidStats {
    let w = frame.width as usize;
    let h = frame.height as usize;
    let has_prev = prev.is_some_and(|p| p.width == frame.width && p.height == frame.height && frame_valid(p));
    let mut sum_x = 0.0f64;
    let mut sum_y = 0.0f64;
    let mut sum_w = 0.0f64;
    let mut skin_x = 0.0f64;
    let mut skin_y = 0.0f64;
    let mut skin_n = 0usize;
    let mut min_y = h as f32;
    let mut max_y = 0.0f32;
    let mut min_x = w as f32;
    let mut max_x = 0.0f32;
    let mut motion_acc = 0.0f64;
    let mut expr_acc = 0.0f64;

    for y in 0..h {
        for x in 0..w {
            let p = frame.pixel(x as u32, y as u32);
            let r = sanitize(p[0]);
            let g = sanitize(p[1]);
            let b = sanitize(p[2]);
            let l = luma(p);
            let motion = if has_prev && let Some(pf) = prev {
                (l - luma(pf.pixel(x as u32, y as u32))).abs()
            } else {
                0.0
            };
            motion_acc += f64::from(motion);
            let skin = is_skin_tone(r, g, b);
            if skin && (y as f32) < h as f32 * 0.58 {
                skin_x += x as f64;
                skin_y += y as f64;
                skin_n += 1;
                expr_acc += f64::from(motion);
            }
            let fg_weight = if skin {
                1.0
            } else if motion > 0.06 {
                0.9
            } else if (l - 0.12).abs() > 0.18 && l < 0.92 {
                0.15
            } else {
                0.0
            };
            if fg_weight > 0.0 {
                sum_x += x as f64 * fg_weight;
                sum_y += y as f64 * fg_weight;
                sum_w += fg_weight;
                if fg_weight >= 0.9 {
                    min_x = min_x.min(x as f32);
                    max_x = max_x.max(x as f32);
                    min_y = min_y.min(y as f32);
                    max_y = max_y.max(y as f32);
                }
            }
        }
    }

    let cx = if sum_w > 1.0 { (sum_x / sum_w) as f32 } else { w as f32 * 0.5 };
    let cy = if sum_w > 1.0 { (sum_y / sum_w) as f32 } else { h as f32 * 0.5 };
    let body_h = if max_y > min_y + 4.0 {
        (max_y - min_y).clamp(h as f32 * 0.3, h as f32 * 0.9)
    } else {
        h as f32 * 0.68
    };
    let body_w = if max_x > min_x + 4.0 {
        (max_x - min_x).clamp(w as f32 * 0.18, w as f32 * 0.65)
    } else {
        w as f32 * 0.34
    };
    let (head_cx, head_cy) = if skin_n >= 4 {
        ((skin_x / skin_n as f64) as f32, (skin_y / skin_n as f64) as f32)
    } else {
        (cx, (cy - body_h * 0.34).clamp(2.0, h as f32 * 0.45))
    };
    let motion_energy = (motion_acc / (w * h).max(1) as f64).clamp(0.0, 1.0) as f32;
    let expression_energy = if skin_n > 0 {
        (expr_acc / skin_n as f64 * 4.0).clamp(0.0, 1.0) as f32
    } else {
        motion_energy
    };

    CentroidStats {
        body_cx: cx,
        body_cy: cy,
        body_h,
        body_w,
        head_cx,
        head_cy,
        motion_energy,
        expression_energy,
        skin_pixels: skin_n,
    }
}

fn solve_skeleton(s: &CentroidStats) -> (Vec<Joint>, [f32; 2], [f32; 2]) {
    let sh_w = s.body_w * 0.46;
    let hip_w = s.body_w * 0.28;
    let neck_y = s.head_cy + s.body_h * 0.13;
    let pelvis_y = s.body_cy + s.body_h * 0.14;
    let arm_swing = s.motion_energy * s.body_h * 0.16;
    let eye_off = (s.body_w * 0.10).clamp(2.0, 24.0);
    let left_eye = [s.head_cx - eye_off, s.head_cy - s.body_h * 0.02];
    let right_eye = [s.head_cx + eye_off, s.head_cy - s.body_h * 0.02];

    let joints = vec![
        Joint { name: "head", x: s.head_cx, y: s.head_cy, z: 2.0 },
        Joint { name: "neck", x: s.head_cx, y: neck_y, z: 2.05 },
        Joint { name: "left_shoulder", x: s.body_cx - sh_w, y: neck_y + s.body_h * 0.03, z: 2.0 },
        Joint { name: "right_shoulder", x: s.body_cx + sh_w, y: neck_y + s.body_h * 0.03, z: 2.0 },
        Joint { name: "left_elbow", x: s.body_cx - sh_w * 1.18, y: s.body_cy - arm_swing, z: 1.92 },
        Joint { name: "right_elbow", x: s.body_cx + sh_w * 1.18, y: s.body_cy + arm_swing, z: 1.92 },
        Joint { name: "left_hand", x: s.body_cx - sh_w * 1.05, y: pelvis_y - arm_swing * 0.8, z: 1.82 },
        Joint { name: "right_hand", x: s.body_cx + sh_w * 1.05, y: pelvis_y + arm_swing * 0.8, z: 1.82 },
        Joint { name: "pelvis", x: s.body_cx, y: pelvis_y, z: 2.02 },
        Joint { name: "left_knee", x: s.body_cx - hip_w, y: pelvis_y + s.body_h * 0.22, z: 1.96 },
        Joint { name: "right_knee", x: s.body_cx + hip_w, y: pelvis_y + s.body_h * 0.22, z: 1.96 },
        Joint { name: "left_foot", x: s.body_cx - hip_w * 1.1, y: pelvis_y + s.body_h * 0.42, z: 1.94 },
        Joint { name: "right_foot", x: s.body_cx + hip_w * 1.1, y: pelvis_y + s.body_h * 0.42, z: 1.94 },
    ];
    (joints, left_eye, right_eye)
}

fn add_glow(frame: &mut HollywoodFrame, sx: f32, sy: f32, radius: f32, color: [f32; 3], intensity: f32) {
    let r = radius.ceil().clamp(1.0, 14.0) as i32;
    let cx = sx.round() as i32;
    let cy = sy.round() as i32;
    let inv_r2 = 1.0 / (radius * radius).max(0.5);
    for y in (cy - r).max(0)..=(cy + r).min(frame.height as i32 - 1) {
        let dy = y as f32 - sy;
        for x in (cx - r).max(0)..=(cx + r).min(frame.width as i32 - 1) {
            let dx = x as f32 - sx;
            let fall = (-(dx * dx + dy * dy) * inv_r2 * 2.5).exp() * intensity;
            if fall < 0.01 {
                continue;
            }
            let cur = frame.pixel(x as u32, y as u32);
            frame.set_pixel(
                x as u32,
                y as u32,
                [
                    sanitize(cur[0] + color[0] * fall),
                    sanitize(cur[1] + color[1] * fall),
                    sanitize(cur[2] + color[2] * fall),
                    cur[3],
                ],
            );
        }
    }
}

fn draw_bone(frame: &mut HollywoodFrame, a: &Joint, b: &Joint, color: [f32; 3], alpha: f32) {
    let dx = b.x - a.x;
    let dy = b.y - a.y;
    let steps = dx.abs().max(dy.abs()).ceil().clamp(1.0, 1200.0) as usize;
    for i in 0..=steps {
        let t = i as f32 / steps as f32;
        let px = (a.x + dx * t).round() as i32;
        let py = (a.y + dy * t).round() as i32;
        if px >= 0 && py >= 0 && px < frame.width as i32 && py < frame.height as i32 {
            let cur = frame.pixel(px as u32, py as u32);
            frame.set_pixel(
                px as u32,
                py as u32,
                [
                    sanitize(cur[0] + color[0] * alpha),
                    sanitize(cur[1] + color[1] * alpha),
                    sanitize(cur[2] + color[2] * alpha),
                    cur[3],
                ],
            );
        }
    }
}

fn draw_head_hud(frame: &mut HollywoodFrame, cx: f32, cy: f32, radius: f32, intensity: f32) {
    let col = [0.22, 0.92, 1.0];
    let r = radius.round().max(4.0) as i32;
    let icx = cx.round() as i32;
    let icy = cy.round() as i32;
    let corner = (r / 2).max(2);
    for d in 0..=corner {
        for &(px, py) in &[
            (icx - r + d, icy - r),
            (icx - r, icy - r + d),
            (icx + r - d, icy - r),
            (icx + r, icy - r + d),
            (icx - r + d, icy + r),
            (icx - r, icy + r - d),
            (icx + r - d, icy + r),
            (icx + r, icy + r - d),
        ] {
            if px >= 0 && py >= 0 && px < frame.width as i32 && py < frame.height as i32 {
                let cur = frame.pixel(px as u32, py as u32);
                frame.set_pixel(
                    px as u32,
                    py as u32,
                    [
                        sanitize(cur[0] + col[0] * intensity * 0.7),
                        sanitize(cur[1] + col[1] * intensity * 0.7),
                        sanitize(cur[2] + col[2] * intensity * 0.7),
                        cur[3],
                    ],
                );
            }
        }
    }
}

pub fn apply_json(
    params: &Value,
    frame: &mut HollywoodFrame,
    prev: Option<&HollywoodFrame>,
) -> Result<HollywoodExecutionReport, String> {
    if !frame_valid(frame) {
        return Ok(HollywoodExecutionReport {
            power_id: "mocap_rig".to_string(),
            applied: false,
            width: frame.width,
            height: frame.height,
            metrics: json!({ "reason": "frame_too_small_or_invalid" }),
            summary: "Skipped mocap_rig on invalid frame.".to_string(),
        });
    }
    let cfg = MocapConfig::from_json(params);
    let stats = analyze_subject(frame, prev);
    let (joints, left_eye, right_eye) = solve_skeleton(&stats);

    const BONES: [(usize, usize); 12] = [
        (0, 1),
        (1, 2),
        (1, 3),
        (2, 4),
        (4, 6),
        (3, 5),
        (5, 7),
        (1, 8),
        (8, 9),
        (9, 11),
        (8, 10),
        (10, 12),
    ];
    if cfg.draw_skeleton {
        for (a, b) in BONES {
            draw_bone(frame, &joints[a], &joints[b], [0.16, 0.86, 1.0], cfg.glow_intensity * 0.55);
        }
        for j in &joints {
            add_glow(frame, j.x, j.y, 2.8, [0.22, 0.95, 0.78], cfg.glow_intensity * 0.55);
        }
    }
    if cfg.draw_eye_glow {
        let eye_boost = 0.55 + stats.expression_energy * 0.8;
        add_glow(frame, left_eye[0], left_eye[1], 3.4, [0.25, 0.90, 1.0], cfg.glow_intensity * eye_boost);
        add_glow(frame, right_eye[0], right_eye[1], 3.4, [0.25, 0.90, 1.0], cfg.glow_intensity * eye_boost);
    }
    if cfg.draw_hud {
        draw_head_hud(frame, stats.head_cx, stats.head_cy, stats.body_w * 0.34, cfg.glow_intensity);
    }

    let joint_json: Vec<Value> = joints
        .iter()
        .map(|j| json!({ "name": j.name, "x": j.x, "y": j.y, "z": j.z }))
        .collect();

    Ok(HollywoodExecutionReport {
        power_id: "mocap_rig".to_string(),
        applied: true,
        width: frame.width,
        height: frame.height,
        metrics: json!({
            "joint_count": joints.len(),
            "joints": joint_json,
            "left_eye": left_eye,
            "right_eye": right_eye,
            "skin_pixels": stats.skin_pixels,
            "motion_energy": stats.motion_energy,
            "expression_energy": stats.expression_energy
        }),
        summary: format!(
            "Solved {} suitless mocap joints (skin_px={}, motion={:.3}, expr={:.3}).",
            joints.len(),
            stats.skin_pixels,
            stats.motion_energy,
            stats.expression_energy
        ),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mocap_rig_infers_joints_and_renders_glows() {
        let mut frame = HollywoodFrame::new_filled(64, 64, [0.1, 0.12, 0.15, 1.0]);
        for y in 12..24 {
            for x in 26..38 {
                frame.set_pixel(x, y, [0.82, 0.62, 0.48, 1.0]);
            }
        }
        let orig = frame.rgba.clone();
        let report = apply_json(&json!({}), &mut frame, None).expect("mocap ok");
        assert!(report.applied);
        assert_eq!(report.metrics["joint_count"], json!(13));
        assert!(report.metrics["skin_pixels"].as_u64().unwrap_or(0) > 20);
        assert_ne!(frame.rgba, orig);
        assert!(frame.rgba.iter().all(|v| v.is_finite()));
    }
}
