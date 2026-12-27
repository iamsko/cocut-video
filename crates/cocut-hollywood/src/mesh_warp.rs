#![forbid(unsafe_code)]

use crate::{HollywoodExecutionReport, HollywoodFrame, HollywoodPowerSpec};
use rayon::iter::{IndexedParallelIterator, ParallelIterator};
use rayon::slice::ParallelSliceMut;
use serde_json::{Value, json};

#[derive(Clone, Debug)]
struct MeshWarpConfig {
    cols: usize,
    rows: usize,
    bulge: f32,
    twist: f32,
    wave: f32,
    opacity: f32,
    shading_preserve: f32,
    pattern: String,
    overlay_emblem: bool,
    emblem_radius: f32,
    track_prev: bool,
}

impl MeshWarpConfig {
    fn from_json(params: &Value) -> Self {
        Self {
            cols: params
                .get("grid_cols")
                .and_then(Value::as_u64)
                .map(|v| v as usize)
                .unwrap_or(5)
                .clamp(2, 16),
            rows: params
                .get("grid_rows")
                .and_then(Value::as_u64)
                .map(|v| v as usize)
                .unwrap_or(5)
                .clamp(2, 16),
            bulge: get_f32(params, "bulge", 0.0).clamp(-0.6, 0.6),
            twist: get_f32(params, "twist", 0.0).clamp(-2.0, 2.0),
            wave: get_f32(params, "wave", 0.0).clamp(-0.25, 0.25),
            opacity: get_f32(params, "opacity", 0.72).clamp(0.0, 1.0),
            shading_preserve: get_f32(params, "shading_preserve", 0.85).clamp(0.0, 1.0),
            pattern: params
                .get("pattern")
                .and_then(Value::as_str)
                .unwrap_or("emblem")
                .to_ascii_lowercase(),
            overlay_emblem: params
                .get("overlay_emblem")
                .and_then(Value::as_bool)
                .unwrap_or(true),
            emblem_radius: get_f32(params, "emblem_radius", 0.28).clamp(0.05, 0.5),
            track_prev: params
                .get("track_prev")
                .and_then(Value::as_bool)
                .unwrap_or(true),
        }
    }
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

fn luma(px: [f32; 4]) -> f32 {
    0.2126 * sanitize(px[0]) + 0.7152 * sanitize(px[1]) + 0.0722 * sanitize(px[2])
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
        id: "mesh_warp",
        number: 16,
        name: "Deformable Mesh Warp & Surface Emblem",
        category: "vfx",
        summary: "Tracks local optical offsets on a control-point cage vs the previous frame and applies bilinear-spline warping with lighting-aware surface emblem/tattoo compositing.",
        pro_equivalent: "Mocha Pro PowerMesh / After Effects Mesh Warp",
        params_schema: json!({
            "type": "object",
            "properties": {
                "grid_cols": { "type": "integer", "minimum": 2, "maximum": 16, "default": 5 },
                "grid_rows": { "type": "integer", "minimum": 2, "maximum": 16, "default": 5 },
                "bulge": { "type": "number", "minimum": -0.6, "maximum": 0.6, "default": 0.0 },
                "twist": { "type": "number", "minimum": -2.0, "maximum": 2.0, "default": 0.0 },
                "wave": { "type": "number", "minimum": -0.25, "maximum": 0.25, "default": 0.0 },
                "pattern": { "type": "string", "enum": ["emblem", "hex_grid", "tattoo_wave", "target"], "default": "emblem" },
                "overlay_emblem": { "type": "boolean", "default": true },
                "emblem_radius": { "type": "number", "minimum": 0.05, "maximum": 0.5, "default": 0.28 },
                "opacity": { "type": "number", "minimum": 0.0, "maximum": 1.0, "default": 0.72 },
                "shading_preserve": { "type": "number", "minimum": 0.0, "maximum": 1.0, "default": 0.85 },
                "track_prev": { "type": "boolean", "default": true }
            }
        }),
    }
}

fn local_block_offset(
    cur: &HollywoodFrame,
    prev: &HollywoodFrame,
    cx: i32,
    cy: i32,
) -> (f32, f32) {
    let w = cur.width as i32;
    let h = cur.height as i32;
    let search = 6i32;
    let mut best_sad = f32::MAX;
    let mut best = (0.0f32, 0.0f32);
    for dy in -search..=search {
        for dx in -search..=search {
            let mut sad = 0.0f32;
            for by in -2..=2 {
                let sy = (cy + by).clamp(0, h - 1) as u32;
                let py = (cy + by + dy).clamp(0, h - 1) as u32;
                for bx in -2..=2 {
                    let sx = (cx + bx).clamp(0, w - 1) as u32;
                    let px = (cx + bx + dx).clamp(0, w - 1) as u32;
                    sad += (luma(cur.pixel(sx, sy)) - luma(prev.pixel(px, py))).abs();
                }
            }
            if sad < best_sad {
                best_sad = sad;
                best = (dx as f32, dy as f32);
            }
        }
    }
    best
}

fn build_control_cage(
    cur: &HollywoodFrame,
    prev: Option<&HollywoodFrame>,
    cfg: &MeshWarpConfig,
) -> (Vec<[f32; 2]>, f32, bool) {
    let mut cage = vec![[0.0f32; 2]; cfg.cols * cfg.rows];
    let w = cur.width as f32;
    let h = cur.height as f32;
    let has_prev = cfg.track_prev
        && prev.is_some_and(|p| p.width == cur.width && p.height == cur.height && frame_valid(p));
    let mut max_disp = 0.0f32;

    for gy in 0..cfg.rows {
        let v = gy as f32 / (cfg.rows - 1).max(1) as f32;
        for gx in 0..cfg.cols {
            let u = gx as f32 / (cfg.cols - 1).max(1) as f32;
            let dx_c = u - 0.5;
            let dy_c = v - 0.5;
            let r = (dx_c * dx_c + dy_c * dy_c).sqrt();
            // Analytic bulge + twist + wave deformation
            let bulge_f = cfg.bulge * (1.0 - (r * 2.0).clamp(0.0, 1.0));
            let ang = cfg.twist * (1.0 - (r * 1.8).clamp(0.0, 1.0));
            let cos_a = ang.cos();
            let sin_a = ang.sin();
            let rx = dx_c * cos_a - dy_c * sin_a;
            let ry = dx_c * sin_a + dy_c * cos_a;
            let mut off_x = (rx - dx_c + dx_c * bulge_f) * w + (v * std::f32::consts::TAU).sin() * cfg.wave * w;
            let mut off_y = (ry - dy_c + dy_c * bulge_f) * h + (u * std::f32::consts::TAU).cos() * cfg.wave * h;

            if has_prev && let Some(pf) = prev {
                let (px, py) = local_block_offset(cur, pf, (u * (w - 1.0)) as i32, (v * (h - 1.0)) as i32);
                off_x += px * 0.5;
                off_y += py * 0.5;
            }
            let mag = (off_x * off_x + off_y * off_y).sqrt();
            if mag > max_disp {
                max_disp = mag;
            }
            cage[gy * cfg.cols + gx] = [off_x, off_y];
        }
    }
    (cage, max_disp, has_prev)
}

fn sample_cage(cage: &[[f32; 2]], cols: usize, rows: usize, u: f32, v: f32) -> [f32; 2] {
    let fx = u.clamp(0.0, 1.0) * (cols - 1) as f32;
    let fy = v.clamp(0.0, 1.0) * (rows - 1) as f32;
    let x0 = fx.floor() as usize;
    let y0 = fy.floor() as usize;
    let x1 = (x0 + 1).min(cols - 1);
    let y1 = (y0 + 1).min(rows - 1);
    let tx = fx - x0 as f32;
    let ty = fy - y0 as f32;
    let p00 = cage[y0 * cols + x0];
    let p10 = cage[y0 * cols + x1];
    let p01 = cage[y1 * cols + x0];
    let p11 = cage[y1 * cols + x1];
    let top_x = p00[0] * (1.0 - tx) + p10[0] * tx;
    let top_y = p00[1] * (1.0 - tx) + p10[1] * tx;
    let bot_x = p01[0] * (1.0 - tx) + p11[0] * tx;
    let bot_y = p01[1] * (1.0 - tx) + p11[1] * tx;
    [
        top_x * (1.0 - ty) + bot_x * ty,
        top_y * (1.0 - ty) + bot_y * ty,
    ]
}

fn eval_pattern(pattern: &str, u: f32, v: f32, radius: f32) -> ([f32; 3], f32) {
    let dx = u - 0.5;
    let dy = v - 0.5;
    let r = (dx * dx + dy * dy).sqrt();
    if r > radius {
        return ([0.0, 0.0, 0.0], 0.0);
    }
    let nr = r / radius.max(1e-4);
    let ang = dy.atan2(dx);
    match pattern {
        "hex_grid" => {
            let g1 = ((dx * 28.0).sin()).abs();
            let g2 = (((dx * 0.5 + dy * 0.866) * 28.0).sin()).abs();
            let g3 = (((dx * 0.5 - dy * 0.866) * 28.0).sin()).abs();
            let edge = 1.0 - (g1.min(g2).min(g3) * 3.0).clamp(0.0, 1.0);
            let fade = (1.0 - nr * nr).clamp(0.0, 1.0);
            ([0.16, 0.92, 0.88], edge * fade)
        }
        "tattoo_wave" => {
            let spiral = (nr * 16.0 - ang * 3.0).sin() * 0.5 + 0.5;
            let ink = ((spiral - 0.55) * 4.5).clamp(0.0, 1.0);
            let fade = (1.0 - nr).clamp(0.0, 1.0);
            ([0.08, 0.14, 0.24], ink * fade)
        }
        "target" => {
            let rings = ((nr * 6.0 * std::f32::consts::PI).cos()).abs();
            let cross = ((dx.abs() < 0.015) || (dy.abs() < 0.015)) as u8 as f32;
            let mask = (if rings > 0.72 { 0.85 } else { 0.0 } + cross * 0.7).clamp(0.0, 1.0);
            ([1.0, 0.32, 0.16], mask)
        }
        _ => {
            let outer_ring = (1.0 - ((nr - 0.86).abs() * 14.0)).clamp(0.0, 1.0);
            let star = ((ang * 5.0).cos() * 0.18 + 0.45 - nr) * 10.0;
            let star_a = star.clamp(0.0, 1.0);
            let a = outer_ring.max(star_a);
            ([0.96, 0.78, 0.28], a)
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
            power_id: "mesh_warp".to_string(),
            applied: false,
            width: frame.width,
            height: frame.height,
            metrics: json!({ "reason": "frame_too_small_or_invalid" }),
            summary: "Skipped mesh_warp on invalid frame.".to_string(),
        });
    }
    let cfg = MeshWarpConfig::from_json(params);
    let src = frame.clone();
    let (cage, max_disp, tracked_prev) = build_control_cage(&src, prev, &cfg);
    let w = frame.width as usize;
    let h = frame.height as usize;
    let inv_w = 1.0 / (w.saturating_sub(1).max(1) as f32);
    let inv_h = 1.0 / (h.saturating_sub(1).max(1) as f32);
    let emblem_pixels = frame
        .rgba
        .par_chunks_mut(w * 4)
        .enumerate()
        .map(|(y, row)| {
            let v = y as f32 * inv_h;
            let mut ep = 0usize;
            for x in 0..w {
                let u = x as f32 * inv_w;
                let off = sample_cage(&cage, cfg.cols, cfg.rows, u, v);
                let sx = x as f32 - off[0];
                let sy = y as f32 - off[1];
                let base = src.sample_bilinear(sx, sy);
                let mut rgb = [sanitize(base[0]), sanitize(base[1]), sanitize(base[2])];
                if cfg.overlay_emblem && cfg.opacity > 0.0 {
                    let eu = (sx * inv_w).clamp(0.0, 1.0);
                    let ev = (sy * inv_h).clamp(0.0, 1.0);
                    let (ecol, ea) = eval_pattern(&cfg.pattern, eu, ev, cfg.emblem_radius);
                    if ea > 0.01 {
                        let surf_luma = luma(base);
                        let shade = (1.0 - cfg.shading_preserve) + cfg.shading_preserve * (surf_luma * 1.35 + 0.15).clamp(0.15, 1.25);
                        let a = (ea * cfg.opacity).clamp(0.0, 1.0);
                        for c in 0..3 {
                            rgb[c] = sanitize(rgb[c] * (1.0 - a) + ecol[c] * shade * a);
                        }
                        ep += 1;
                    }
                }
                let b = x * 4;
                row[b] = rgb[0];
                row[b + 1] = rgb[1];
                row[b + 2] = rgb[2];
                row[b + 3] = sanitize(base[3]);
            }
            ep
        })
        .sum::<usize>();

    Ok(HollywoodExecutionReport {
        power_id: "mesh_warp".to_string(),
        applied: true,
        width: frame.width,
        height: frame.height,
        metrics: json!({
            "grid_cols": cfg.cols,
            "grid_rows": cfg.rows,
            "max_displacement_px": max_disp,
            "tracked_prev": tracked_prev,
            "pattern": cfg.pattern,
            "emblem_pixels": emblem_pixels
        }),
        summary: format!(
            "Applied {}x{} deformable mesh warp (max_disp={max_disp:.2}px, pattern={}, emblem_px={emblem_pixels}).",
            cfg.cols, cfg.rows, cfg.pattern
        ),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mesh_warp_warps_and_composites_emblem_finitely() {
        let mut prev = HollywoodFrame::new_filled(48, 48, [0.3, 0.35, 0.4, 1.0]);
        prev.set_pixel(24, 24, [0.9, 0.9, 0.9, 1.0]);
        let mut cur = prev.clone();
        cur.set_pixel(26, 25, [0.9, 0.9, 0.9, 1.0]);
        let orig = cur.rgba.clone();
        let report = apply_json(
            &json!({ "bulge": 0.25, "twist": 0.4, "pattern": "hex_grid", "opacity": 0.8 }),
            &mut cur,
            Some(&prev),
        )
        .expect("mesh_warp ok");
        assert!(report.applied);
        assert!(report.metrics["emblem_pixels"].as_u64().unwrap_or(0) > 10);
        assert_ne!(cur.rgba, orig);
        assert!(cur.rgba.iter().all(|v| v.is_finite()));
    }
}
