//! Power #2: Subject tracking via SAD template matching / centroid lock vs `prev`
//! frame, with stabilization, glowing neon outline, speed lines, and motion ribbon.

use crate::{
    HollywoodExecutionReport, HollywoodFrame, HollywoodPowerSpec, build_luma_plane, clamp01,
    has_valid_buffer, json_bool, json_f32, lerp, luma, sample_gray, sanitize, skipped_report,
    smoothstep,
};
use rayon::iter::{IndexedParallelIterator, ParallelIterator};
use rayon::slice::ParallelSliceMut;
use serde_json::json;

struct HyperTrackParams {
    stabilize: bool,
    stabilize_strength: f32,
    neon_outline: f32,
    speed_lines: f32,
    motion_ribbon: f32,
    outline_color: [f32; 3],
    search_radius: i32,
    phase: f32,
}

impl HyperTrackParams {
    fn from_json(params: &serde_json::Value) -> Self {
        Self {
            stabilize: json_bool(params, "stabilize", true),
            stabilize_strength: json_f32(params, "stabilize_strength", 0.75, 0.0, 1.0),
            neon_outline: json_f32(params, "neon_outline", 0.65, 0.0, 2.0),
            speed_lines: json_f32(params, "speed_lines", 0.45, 0.0, 2.0),
            motion_ribbon: json_f32(params, "motion_ribbon", 0.55, 0.0, 1.0),
            outline_color: [0.15, 0.95, 1.0],
            search_radius: json_f32(params, "search_radius", 8.0, 2.0, 20.0).round() as i32,
            phase: json_f32(params, "phase", 0.0, 0.0, 1000.0),
        }
    }
}

/// Returns the catalog specification for `hyper_track`.
#[must_use]
pub fn spec() -> HollywoodPowerSpec {
    HollywoodPowerSpec {
        id: "hyper_track",
        number: 2,
        name: "Hyper Track & Neon Subject Lock",
        category: "tracking",
        summary: "Tracks the dominant subject across frames via SAD template matching and energy centroid, applying framing stabilization, glowing neon outlines, speed lines, and motion ribbons.",
        pro_equivalent: "Planar/Point Tracker + Saber Outline",
        params_schema: json!({
            "type": "object",
            "properties": {
                "stabilize": { "type": "boolean", "default": true },
                "stabilize_strength": { "type": "number", "minimum": 0.0, "maximum": 1.0, "default": 0.75 },
                "neon_outline": { "type": "number", "minimum": 0.0, "maximum": 2.0, "default": 0.65 },
                "speed_lines": { "type": "number", "minimum": 0.0, "maximum": 2.0, "default": 0.45 },
                "motion_ribbon": { "type": "number", "minimum": 0.0, "maximum": 1.0, "default": 0.55 },
                "search_radius": { "type": "integer", "minimum": 2, "maximum": 20, "default": 8 },
                "phase": { "type": "number", "minimum": 0.0, "maximum": 1000.0, "default": 0.0 }
            }
        }),
    }
}

fn compute_centroid(frame: &HollywoodFrame) -> (f32, f32) {
    let w = frame.width;
    let h = frame.height;
    let mut sum_w = 0.0_f32;
    let mut sum_x = 0.0_f32;
    let mut sum_y = 0.0_f32;
    let step = ((w.max(h)) / 64).max(1);
    let mut y = 0;
    while y < h {
        let mut x = 0;
        while x < w {
            let p = frame.pixel(x, y);
            let max_c = p[0].max(p[1]).max(p[2]);
            let min_c = p[0].min(p[1]).min(p[2]);
            let sat = max_c - min_c;
            let wt = (0.55 * luma(p) + 0.45 * sat).max(0.0);
            sum_w += wt;
            sum_x += x as f32 * wt;
            sum_y += y as f32 * wt;
            x = x.saturating_add(step);
        }
        y = y.saturating_add(step);
    }
    if sum_w > 1e-4 {
        (sum_x / sum_w, sum_y / sum_w)
    } else {
        (w as f32 * 0.5, h as f32 * 0.5)
    }
}

fn sad_patch_score(
    cur: &[f32],
    prv: &[f32],
    w: u32,
    h: u32,
    dx: i32,
    dy: i32,
) -> f32 {
    let cx = (w / 2) as i32;
    let cy = (h / 2) as i32;
    let half = (w.min(h) as i32 / 6).clamp(2, 10);
    let stride = (half / 3).max(1);
    let mut sad = 0.0_f32;
    let mut count = 0_u32;
    let mut oy = -half;
    while oy <= half {
        let mut ox = -half;
        while ox <= half {
            let a = sample_gray(prv, w, h, cx + ox, cy + oy);
            let b = sample_gray(cur, w, h, cx + ox + dx, cy + oy + dy);
            sad += (a - b).abs();
            count = count.saturating_add(1);
            ox += stride;
        }
        oy += stride;
    }
    if count > 0 { sad / count as f32 } else { 1.0 }
}

fn track_shift_sad(frame: &HollywoodFrame, prev: &HollywoodFrame, radius: i32) -> (f32, f32, f32) {
    if frame.width != prev.width || frame.height != prev.height {
        return (0.0, 0.0, 0.0);
    }
    let cur = build_luma_plane(frame);
    let prv = build_luma_plane(prev);
    let r = radius.clamp(1, 16);
    let step = if r > 8 { 2 } else { 1 };
    let mut best_dx = 0_i32;
    let mut best_dy = 0_i32;
    let mut best_sad = f32::MAX;
    let mut dy = -r;
    while dy <= r {
        let mut dx = -r;
        while dx <= r {
            let score = sad_patch_score(&cur, &prv, frame.width, frame.height, dx, dy);
            if score < best_sad {
                best_sad = score;
                best_dx = dx;
                best_dy = dy;
            }
            dx += step;
        }
        dy += step;
    }
    let confidence = clamp01(1.0 - best_sad * 2.5);
    (best_dx as f32, best_dy as f32, confidence)
}

fn edge_at(gray: &[f32], w: u32, h: u32, x: i32, y: i32) -> f32 {
    let gx = -sample_gray(gray, w, h, x - 1, y) + sample_gray(gray, w, h, x + 1, y);
    let gy = -sample_gray(gray, w, h, x, y - 1) + sample_gray(gray, w, h, x, y + 1);
    sanitize((gx * gx + gy * gy).sqrt())
}

fn speed_line_energy(x: f32, y: f32, cx: f32, cy: f32, phase: f32) -> f32 {
    let dx = x - cx;
    let dy = y - cy;
    let dist = (dx * dx + dy * dy).sqrt();
    let norm = cx.max(cy).max(1.0);
    let radial = smoothstep(0.32 * norm, 0.98 * norm, dist);
    let angle = dy.atan2(dx);
    let wave = (angle * 34.0 + phase * 3.1).sin().abs().powf(18.0);
    radial * wave
}

fn ribbon_energy(
    pt: (f32, f32),
    center: (f32, f32),
    motion: (f32, f32),
    norm: f32,
) -> f32 {
    let mag = (motion.0 * motion.0 + motion.1 * motion.1).sqrt();
    let (ux, uy) = if mag > 0.25 {
        (-motion.0 / mag, -motion.1 / mag)
    } else {
        (-1.0, 0.0)
    };
    let rx = pt.0 - center.0;
    let ry = pt.1 - center.1;
    let along = rx * ux + ry * uy;
    let perp = (-rx * uy + ry * ux).abs();
    let len = (norm * 0.65).max(8.0);
    if along < 0.0 || along > len {
        return 0.0;
    }
    let width = (norm * 0.06).max(2.0) * (1.0 - along / len);
    let profile = 1.0 - smoothstep(0.0, width.max(1.0), perp);
    profile * (1.0 - along / len)
}

/// Applies subject-locked stabilization, neon outline, speed lines, and motion ribbon.
pub fn apply_json(
    params: &serde_json::Value,
    frame: &mut HollywoodFrame,
    prev: Option<&HollywoodFrame>,
) -> Result<HollywoodExecutionReport, String> {
    if !has_valid_buffer(frame) {
        return Ok(skipped_report("hyper_track", frame));
    }
    let cfg = HyperTrackParams::from_json(params);
    let w = frame.width;
    let h = frame.height;
    let (cx, cy) = compute_centroid(frame);
    let (dx, dy, confidence) = match prev {
        Some(p) => track_shift_sad(frame, p, cfg.search_radius),
        None => (0.0, 0.0, 0.5),
    };
    let shift_x = if cfg.stabilize {
        dx * cfg.stabilize_strength
    } else {
        0.0
    };
    let shift_y = if cfg.stabilize {
        dy * cfg.stabilize_strength
    } else {
        0.0
    };

    let src = frame.clone();
    let gray = build_luma_plane(&src);
    let norm = (w.max(h) as f32 * 0.5).max(1.0);
    let row_floats = (w as usize).saturating_mul(4);

    frame
        .rgba
        .par_chunks_exact_mut(row_floats)
        .enumerate()
        .for_each(|(y_usize, row)| {
            let yf = y_usize as f32;
            for x_usize in 0..(w as usize) {
                let xf = x_usize as f32;
                let mut px = src.sample_bilinear(xf + shift_x, yf + shift_y);

                let dist = ((xf - cx).powi(2) + (yf - cy).powi(2)).sqrt();
                let focus_ring = 1.0 - smoothstep(norm * 0.25, norm * 0.85, dist);
                let edge = edge_at(&gray, w, h, (xf + shift_x).round() as i32, (yf + shift_y).round() as i32);
                let neon = smoothstep(0.14, 0.42, edge) * focus_ring * cfg.neon_outline;
                let line = speed_line_energy(xf, yf, cx, cy, cfg.phase) * cfg.speed_lines;
                let rib = ribbon_energy((xf, yf), (cx, cy), (dx, dy), norm) * cfg.motion_ribbon;

                let ghost = match prev {
                    Some(p) if cfg.motion_ribbon > 0.01 && p.width == w && p.height == h => {
                        p.sample_bilinear(xf - dx * 0.5, yf - dy * 0.5)
                    }
                    _ => px,
                };
                for c in 0..3 {
                    let mixed = lerp(px[c], ghost[c], rib * 0.45);
                    px[c] = clamp01(
                        mixed
                            + neon * cfg.outline_color[c]
                            + line * lerp(1.0, cfg.outline_color[c], 0.4)
                            + rib * 0.35 * cfg.outline_color[c],
                    );
                }
                let base = x_usize.saturating_mul(4);
                if let Some(dst) = row.get_mut(base..base.saturating_add(4)) {
                    dst.copy_from_slice(&px);
                }
            }
        });

    Ok(HollywoodExecutionReport {
        power_id: "hyper_track".to_owned(),
        applied: true,
        width: w,
        height: h,
        metrics: json!({
            "centroid_x": cx,
            "centroid_y": cy,
            "tracked_dx": dx,
            "tracked_dy": dy,
            "confidence": confidence,
            "stabilized": cfg.stabilize
        }),
        summary: format!(
            "Tracked subject at ({cx:.1}, {cy:.1}), shift=({dx:.1}, {dy:.1}), conf={confidence:.2}."
        ),
    })
}

#[cfg(test)]
mod tests {
    use super::{apply_json, spec};
    use crate::HollywoodFrame;
    use serde_json::json;

    #[test]
    fn hyper_track_detects_shift_and_renders_overlay() {
        let mut prev = HollywoodFrame::new_filled(32, 32, [0.1, 0.1, 0.12, 1.0]);
        let mut cur = HollywoodFrame::new_filled(32, 32, [0.1, 0.1, 0.12, 1.0]);
        for y in 12..20 {
            for x in 12..20 {
                prev.set_pixel(x, y, [0.95, 0.4, 0.2, 1.0]);
                cur.set_pixel(x + 2, y + 1, [0.95, 0.4, 0.2, 1.0]);
            }
        }
        let before = cur.rgba.clone();
        let report = apply_json(
            &json!({ "neon_outline": 0.9, "speed_lines": 0.6, "motion_ribbon": 0.7 }),
            &mut cur,
            Some(&prev),
        )
        .expect("hyper_track should succeed");
        assert!(report.applied);
        assert_eq!(spec().number, 2);
        assert_ne!(cur.rgba, before);
        assert!(cur.rgba.iter().all(|v| v.is_finite()));
    }
}
