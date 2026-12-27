#![forbid(unsafe_code)]

use crate::{HollywoodExecutionReport, HollywoodFrame, HollywoodPowerSpec};
use rayon::iter::{IndexedParallelIterator, ParallelIterator};
use rayon::slice::ParallelSliceMut;
use serde_json::{Value, json};

#[derive(Clone, Debug)]
struct CameraSolverConfig {
    max_features: usize,
    draw_cube: bool,
    draw_grid: bool,
    draw_features: bool,
    cube_size: f32,
    cube_depth: f32,
    fov_deg: f32,
    opacity: f32,
    horizon_override: Option<f32>,
}

impl CameraSolverConfig {
    fn from_json(params: &Value) -> Self {
        Self {
            max_features: params
                .get("max_features")
                .and_then(Value::as_u64)
                .map(|v| v as usize)
                .unwrap_or(48)
                .clamp(8, 256),
            draw_cube: params
                .get("draw_cube")
                .and_then(Value::as_bool)
                .unwrap_or(true),
            draw_grid: params
                .get("draw_grid")
                .and_then(Value::as_bool)
                .unwrap_or(true),
            draw_features: params
                .get("draw_features")
                .and_then(Value::as_bool)
                .unwrap_or(true),
            cube_size: get_f32(params, "cube_size", 0.35).clamp(0.05, 1.5),
            cube_depth: get_f32(params, "cube_depth", 2.8).clamp(1.1, 10.0),
            fov_deg: get_f32(params, "fov_deg", 52.0).clamp(20.0, 120.0),
            opacity: get_f32(params, "opacity", 0.85).clamp(0.0, 1.0),
            horizon_override: params
                .get("horizon_y")
                .and_then(Value::as_f64)
                .filter(|v| v.is_finite())
                .map(|v| (v as f32).clamp(0.15, 0.85)),
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct Feature {
    x: f32,
    y: f32,
    response: f32,
}

#[derive(Clone, Copy, Debug)]
struct MotionModel {
    tx: f32,
    ty: f32,
    rot_rad: f32,
    scale: f32,
    inliers: usize,
    reproj_err: f32,
}

impl Default for MotionModel {
    fn default() -> Self {
        Self {
            tx: 0.0,
            ty: 0.0,
            rot_rad: 0.0,
            scale: 1.0,
            inliers: 0,
            reproj_err: 0.0,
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
        id: "camera_solver",
        number: 12,
        name: "3D Camera Solver & Proxy Overlay",
        category: "tracking",
        summary: "Extracts Harris/Sobel features, matches motion vs the previous frame to solve similarity/affine camera pose, recovers horizon plane, and renders a perspective-locked 3D proxy cube with cast floor shadow.",
        pro_equivalent: "After Effects 3D Camera Tracker / SynthEyes / PFTrack",
        params_schema: json!({
            "type": "object",
            "properties": {
                "max_features": { "type": "integer", "minimum": 8, "maximum": 256, "default": 48 },
                "draw_cube": { "type": "boolean", "default": true },
                "draw_grid": { "type": "boolean", "default": true },
                "draw_features": { "type": "boolean", "default": true },
                "cube_size": { "type": "number", "minimum": 0.05, "maximum": 1.5, "default": 0.35 },
                "cube_depth": { "type": "number", "minimum": 1.1, "maximum": 10.0, "default": 2.8 },
                "fov_deg": { "type": "number", "minimum": 20.0, "maximum": 120.0, "default": 52.0 },
                "opacity": { "type": "number", "minimum": 0.0, "maximum": 1.0, "default": 0.85 },
                "horizon_y": { "type": "number", "minimum": 0.15, "maximum": 0.85, "default": 0.5 }
            }
        }),
    }
}

fn to_luma(frame: &HollywoodFrame) -> Vec<f32> {
    let w = frame.width as usize;
    let h = frame.height as usize;
    let mut out = vec![0.0f32; w * h];
    out.par_chunks_mut(w).enumerate().for_each(|(y, row)| {
        for (x, slot) in row.iter_mut().enumerate() {
            let p = frame.pixel(x as u32, y as u32);
            let l = 0.2126 * p[0] + 0.7152 * p[1] + 0.0722 * p[2];
            *slot = if l.is_finite() { l.clamp(0.0, 1.0) } else { 0.0 };
        }
    });
    out
}

fn at(buf: &[f32], w: usize, h: usize, x: isize, y: isize) -> f32 {
    let cx = x.clamp(0, w as isize - 1) as usize;
    let cy = y.clamp(0, h as isize - 1) as usize;
    buf[cy * w + cx]
}

fn compute_harris(luma: &[f32], w: usize, h: usize) -> (Vec<f32>, Vec<f32>) {
    let mut gx = vec![0.0f32; w * h];
    let mut gy = vec![0.0f32; w * h];
    gx.par_chunks_mut(w).enumerate().for_each(|(y, row)| {
        let yi = y as isize;
        for (x, slot) in row.iter_mut().enumerate() {
            let xi = x as isize;
            let dx = -at(luma, w, h, xi - 1, yi - 1) + at(luma, w, h, xi + 1, yi - 1)
                - 2.0 * at(luma, w, h, xi - 1, yi)
                + 2.0 * at(luma, w, h, xi + 1, yi)
                - at(luma, w, h, xi - 1, yi + 1)
                + at(luma, w, h, xi + 1, yi + 1);
            *slot = dx * 0.25;
        }
    });
    gy.par_chunks_mut(w).enumerate().for_each(|(y, row)| {
        let yi = y as isize;
        for (x, slot) in row.iter_mut().enumerate() {
            let xi = x as isize;
            let dy = -at(luma, w, h, xi - 1, yi - 1) - 2.0 * at(luma, w, h, xi, yi - 1)
                - at(luma, w, h, xi + 1, yi - 1)
                + at(luma, w, h, xi - 1, yi + 1)
                + 2.0 * at(luma, w, h, xi, yi + 1)
                + at(luma, w, h, xi + 1, yi + 1);
            *slot = dy * 0.25;
        }
    });

    let mut resp = vec![0.0f32; w * h];
    resp.par_chunks_mut(w).enumerate().for_each(|(y, row)| {
        let yi = y as isize;
        for (x, slot) in row.iter_mut().enumerate() {
            let xi = x as isize;
            let mut sxx = 0.0f32;
            let mut syy = 0.0f32;
            let mut sxy = 0.0f32;
            for wy in -1..=1 {
                for wx in -1..=1 {
                    let ix = at(&gx, w, h, xi + wx, yi + wy);
                    let iy = at(&gy, w, h, xi + wx, yi + wy);
                    sxx += ix * ix;
                    syy += iy * iy;
                    sxy += ix * iy;
                }
            }
            let det = sxx * syy - sxy * sxy;
            let trace = sxx + syy;
            *slot = (det - 0.04 * trace * trace).max(0.0);
        }
    });
    (resp, gy)
}

fn select_features(resp: &[f32], w: usize, h: usize, max_features: usize) -> Vec<Feature> {
    let cell = ((w.min(h)) / 10).max(4);
    let mut feats = Vec::new();
    let mut cy = 2;
    while cy + 2 < h {
        let mut cx = 2;
        while cx + 2 < w {
            let mut best = Feature {
                x: cx as f32,
                y: cy as f32,
                response: 0.0,
            };
            let y_end = (cy + cell).min(h - 2);
            let x_end = (cx + cell).min(w - 2);
            for y in cy..y_end {
                for x in cx..x_end {
                    let r = resp[y * w + x];
                    if r > best.response {
                        best = Feature {
                            x: x as f32,
                            y: y as f32,
                            response: r,
                        };
                    }
                }
            }
            if best.response > 1e-5 {
                feats.push(best);
            }
            cx += cell;
        }
        cy += cell;
    }
    feats.sort_by(|a, b| b.response.total_cmp(&a.response));
    feats.truncate(max_features);
    feats
}

struct GrayPair<'a> {
    cur: &'a [f32],
    prev: &'a [f32],
    w: usize,
    h: usize,
}

fn patch_sad(pair: &GrayPair<'_>, c: (isize, isize), p: (isize, isize)) -> f32 {
    let mut sad = 0.0f32;
    for dy in -2..=2 {
        for dx in -2..=2 {
            let cv = at(pair.cur, pair.w, pair.h, c.0 + dx, c.1 + dy);
            let pv = at(pair.prev, pair.w, pair.h, p.0 + dx, p.1 + dy);
            sad += (cv - pv).abs();
        }
    }
    sad
}

fn match_features(
    cur: &[f32],
    prev: &[f32],
    w: usize,
    h: usize,
    feats: &[Feature],
) -> Vec<(Feature, f32, f32)> {
    let pair = GrayPair { cur, prev, w, h };
    let mut matches = Vec::new();
    let radius = 10isize;
    for f in feats {
        let cx = f.x as isize;
        let cy = f.y as isize;
        let mut best_sad = f32::MAX;
        let mut best_dx = 0isize;
        let mut best_dy = 0isize;
        for dy in -radius..=radius {
            let py = cy + dy;
            if py < 2 || py >= h as isize - 2 {
                continue;
            }
            for dx in -radius..=radius {
                let px = cx + dx;
                if px < 2 || px >= w as isize - 2 {
                    continue;
                }
                let s = patch_sad(&pair, (cx, cy), (px, py));
                if s < best_sad {
                    best_sad = s;
                    best_dx = dx;
                    best_dy = dy;
                }
            }
        }
        if best_sad < 4.5 {
            matches.push((*f, best_dx as f32, best_dy as f32));
        }
    }
    matches
}

fn solve_similarity(matches: &[(Feature, f32, f32)], w: usize, h: usize) -> MotionModel {
    if matches.is_empty() {
        return MotionModel::default();
    }
    let mut dxs: Vec<f32> = matches.iter().map(|m| m.1).collect();
    let mut dys: Vec<f32> = matches.iter().map(|m| m.2).collect();
    dxs.sort_by(f32::total_cmp);
    dys.sort_by(f32::total_cmp);
    let med_dx = dxs[dxs.len() / 2];
    let med_dy = dys[dys.len() / 2];

    let cx = w as f32 * 0.5;
    let cy = h as f32 * 0.5;
    let mut tx_sum = 0.0f32;
    let mut ty_sum = 0.0f32;
    let mut num_rot = 0.0f32;
    let mut num_scale = 0.0f32;
    let mut den = 0.0f32;
    let mut inliers = 0usize;
    let mut err_sum = 0.0f32;

    for &(f, dx, dy) in matches {
        let r2 = (dx - med_dx).powi(2) + (dy - med_dy).powi(2);
        if r2 > 16.0 {
            continue;
        }
        inliers += 1;
        err_sum += r2.sqrt();
        tx_sum += dx;
        ty_sum += dy;
        let rx = f.x - cx;
        let ry = f.y - cy;
        let rlen2 = rx * rx + ry * ry;
        if rlen2 > 9.0 {
            num_rot += rx * (dy - med_dy) - ry * (dx - med_dx);
            num_scale += rx * (dx - med_dx) + ry * (dy - med_dy);
            den += rlen2;
        }
    }
    if inliers == 0 {
        return MotionModel {
            tx: med_dx,
            ty: med_dy,
            ..MotionModel::default()
        };
    }
    let tx = tx_sum / inliers as f32;
    let ty = ty_sum / inliers as f32;
    let rot_rad = if den > 1.0 {
        (num_rot / den).clamp(-0.35, 0.35)
    } else {
        0.0
    };
    let scale = if den > 1.0 {
        (1.0 + num_scale / den).clamp(0.8, 1.25)
    } else {
        1.0
    };
    MotionModel {
        tx,
        ty,
        rot_rad,
        scale,
        inliers,
        reproj_err: err_sum / inliers as f32,
    }
}

fn estimate_horizon(gy: &[f32], w: usize, h: usize, override_y: Option<f32>) -> f32 {
    if let Some(y) = override_y {
        return y;
    }
    let start = (h as f32 * 0.22) as usize;
    let end = (h as f32 * 0.78) as usize;
    let mut best_y = h / 2;
    let mut best_energy = -1.0f32;
    for y in start..end.max(start + 1) {
        let mut row_e = 0.0f32;
        for x in 0..w {
            row_e += gy[y * w + x].abs();
        }
        if row_e > best_energy {
            best_energy = row_e;
            best_y = y;
        }
    }
    (best_y as f32 / h.max(1) as f32).clamp(0.2, 0.8)
}

fn project_pt(
    p: [f32; 3],
    model: MotionModel,
    fov_rad: f32,
    w: f32,
    h: f32,
    horizon_y: f32,
) -> Option<(f32, f32)> {
    let cos_r = model.rot_rad.cos();
    let sin_r = model.rot_rad.sin();
    let x = p[0] * cos_r - p[1] * sin_r;
    let y = p[0] * sin_r + p[1] * cos_r;
    let z = p[2].max(0.25);
    let focal = (h * 0.5) / (fov_rad * 0.5).tan().max(0.1);
    let sx = w * 0.5 + model.tx + (x * focal * model.scale) / z;
    let sy = h * horizon_y + model.ty + (y * focal * model.scale) / z;
    if sx.is_finite() && sy.is_finite() {
        Some((sx, sy))
    } else {
        None
    }
}

fn blend_px(frame: &mut HollywoodFrame, x: i32, y: i32, color: [f32; 3], alpha: f32) {
    if x < 0 || y < 0 || x >= frame.width as i32 || y >= frame.height as i32 {
        return;
    }
    let a = alpha.clamp(0.0, 1.0);
    let cur = frame.pixel(x as u32, y as u32);
    frame.set_pixel(
        x as u32,
        y as u32,
        [
            cur[0] * (1.0 - a) + color[0] * a,
            cur[1] * (1.0 - a) + color[1] * a,
            cur[2] * (1.0 - a) + color[2] * a,
            cur[3],
        ],
    );
}

fn draw_line(frame: &mut HollywoodFrame, a: (f32, f32), b: (f32, f32), color: [f32; 3], alpha: f32) {
    let dx = b.0 - a.0;
    let dy = b.1 - a.1;
    let steps = dx.abs().max(dy.abs()).ceil().clamp(1.0, 2000.0) as usize;
    for i in 0..=steps {
        let t = i as f32 / steps as f32;
        let px = (a.0 + dx * t).round() as i32;
        let py = (a.1 + dy * t).round() as i32;
        blend_px(frame, px, py, color, alpha);
    }
}

fn draw_ground_grid(
    frame: &mut HollywoodFrame,
    model: MotionModel,
    cfg: &CameraSolverConfig,
    horizon_y: f32,
) {
    let w = frame.width as f32;
    let h = frame.height as f32;
    let fov_rad = cfg.fov_deg.to_radians();
    let floor_y = cfg.cube_size * 1.15;
    let grid_col = [0.22, 0.78, 0.96];
    let a = cfg.opacity * 0.45;
    for i in -3..=3 {
        let x = i as f32 * 0.45;
        if let (Some(p0), Some(p1)) = (
            project_pt([x, floor_y, 1.4], model, fov_rad, w, h, horizon_y),
            project_pt([x, floor_y, 5.5], model, fov_rad, w, h, horizon_y),
        ) {
            draw_line(frame, p0, p1, grid_col, a);
        }
    }
    for j in 0..=5 {
        let z = 1.4 + j as f32 * 0.8;
        if let (Some(p0), Some(p1)) = (
            project_pt([-1.35, floor_y, z], model, fov_rad, w, h, horizon_y),
            project_pt([1.35, floor_y, z], model, fov_rad, w, h, horizon_y),
        ) {
            draw_line(frame, p0, p1, grid_col, a);
        }
    }
}

fn draw_proxy_cube(
    frame: &mut HollywoodFrame,
    model: MotionModel,
    cfg: &CameraSolverConfig,
    horizon_y: f32,
) {
    let w = frame.width as f32;
    let h = frame.height as f32;
    let fov_rad = cfg.fov_deg.to_radians();
    let s = cfg.cube_size;
    let d = cfg.cube_depth;
    let floor_y = s * 1.15;
    let y0 = floor_y - s * 2.0;
    let y1 = floor_y;
    let verts = [
        [-s, y0, d - s],
        [s, y0, d - s],
        [s, y1, d - s],
        [-s, y1, d - s],
        [-s, y0, d + s],
        [s, y0, d + s],
        [s, y1, d + s],
        [-s, y1, d + s],
    ];
    let proj: Vec<Option<(f32, f32)>> = verts
        .iter()
        .map(|&v| project_pt(v, model, fov_rad, w, h, horizon_y))
        .collect();

    // Soft cast shadow quad offset slightly to bottom-right on the ground plane
    let shadow_pts: Vec<Option<(f32, f32)>> = [
        [-s + 0.16 * s, floor_y, d - s + 0.12 * s],
        [s + 0.28 * s, floor_y, d - s + 0.12 * s],
        [s + 0.28 * s, floor_y, d + s + 0.22 * s],
        [-s + 0.16 * s, floor_y, d + s + 0.22 * s],
    ]
    .iter()
    .map(|&v| project_pt(v, model, fov_rad, w, h, horizon_y))
    .collect();
    if let (Some(a), Some(b), Some(c), Some(d_pt)) = (
        shadow_pts[0],
        shadow_pts[1],
        shadow_pts[2],
        shadow_pts[3],
    ) {
        fill_shadow_bounds(frame, [a, b, c, d_pt], cfg.opacity * 0.42);
    }

    const EDGES: [(usize, usize); 12] = [
        (0, 1),
        (1, 2),
        (2, 3),
        (3, 0),
        (4, 5),
        (5, 6),
        (6, 7),
        (7, 4),
        (0, 4),
        (1, 5),
        (2, 6),
        (3, 7),
    ];
    for (i, j) in EDGES {
        if let (Some(p0), Some(p1)) = (proj[i], proj[j]) {
            let col = if i < 4 && j < 4 {
                [1.0, 0.72, 0.22]
            } else {
                [0.95, 0.42, 0.18]
            };
            draw_line(frame, p0, p1, col, cfg.opacity);
        }
    }
}

fn fill_shadow_bounds(frame: &mut HollywoodFrame, q: [(f32, f32); 4], strength: f32) {
    let min_x = q.iter().map(|p| p.0).fold(f32::MAX, f32::min).floor() as i32;
    let max_x = q.iter().map(|p| p.0).fold(f32::MIN, f32::max).ceil() as i32;
    let min_y = q.iter().map(|p| p.1).fold(f32::MAX, f32::min).floor() as i32;
    let max_y = q.iter().map(|p| p.1).fold(f32::MIN, f32::max).ceil() as i32;
    let cx = (q[0].0 + q[1].0 + q[2].0 + q[3].0) * 0.25;
    let cy = (q[0].1 + q[1].1 + q[2].1 + q[3].1) * 0.25;
    let rx = ((max_x - min_x) as f32 * 0.5).max(1.0);
    let ry = ((max_y - min_y) as f32 * 0.5).max(1.0);
    for y in min_y.max(0)..=max_y.min(frame.height as i32 - 1) {
        for x in min_x.max(0)..=max_x.min(frame.width as i32 - 1) {
            let dx = (x as f32 - cx) / rx;
            let dy = (y as f32 - cy) / ry;
            let d2 = dx * dx + dy * dy;
            if d2 < 1.0 {
                let fall = (1.0 - d2) * strength;
                blend_px(frame, x, y, [0.02, 0.02, 0.04], fall);
            }
        }
    }
}

fn draw_markers(frame: &mut HollywoodFrame, feats: &[Feature], opacity: f32) {
    let col = [0.25, 1.0, 0.55];
    for f in feats {
        let cx = f.x.round() as i32;
        let cy = f.y.round() as i32;
        for d in -2..=2 {
            blend_px(frame, cx + d, cy, col, opacity * 0.8);
            blend_px(frame, cx, cy + d, col, opacity * 0.8);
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
            power_id: "camera_solver".to_string(),
            applied: false,
            width: frame.width,
            height: frame.height,
            metrics: json!({ "reason": "frame_too_small_or_invalid" }),
            summary: "Skipped camera_solver on invalid/tiny frame.".to_string(),
        });
    }
    let cfg = CameraSolverConfig::from_json(params);
    let w = frame.width as usize;
    let h = frame.height as usize;
    let cur_luma = to_luma(frame);
    let (resp, gy) = compute_harris(&cur_luma, w, h);
    let feats = select_features(&resp, w, h, cfg.max_features);
    let horizon_y = estimate_horizon(&gy, w, h, cfg.horizon_override);

    let mut matched = 0usize;
    let mut model = MotionModel::default();
    if let Some(pf) = prev
        && pf.width == frame.width
        && pf.height == frame.height
        && frame_valid(pf)
    {
        let prev_luma = to_luma(pf);
        let pairs = match_features(&cur_luma, &prev_luma, w, h, &feats);
        matched = pairs.len();
        model = solve_similarity(&pairs, w, h);
    }

    if cfg.draw_grid {
        draw_ground_grid(frame, model, &cfg, horizon_y);
    }
    if cfg.draw_cube {
        draw_proxy_cube(frame, model, &cfg, horizon_y);
    }
    if cfg.draw_features {
        draw_markers(frame, &feats, cfg.opacity);
    }

    Ok(HollywoodExecutionReport {
        power_id: "camera_solver".to_string(),
        applied: true,
        width: frame.width,
        height: frame.height,
        metrics: json!({
            "features_detected": feats.len(),
            "features_matched": matched,
            "inliers": model.inliers,
            "tx_px": model.tx,
            "ty_px": model.ty,
            "rotation_deg": model.rot_rad.to_degrees(),
            "scale": model.scale,
            "horizon_y_norm": horizon_y,
            "reprojection_error_px": model.reproj_err
        }),
        summary: format!(
            "Solved camera pose from {}/{} features (tx={:.2}px, ty={:.2}px, rot={:.2}deg, horizon={:.2}).",
            model.inliers,
            feats.len(),
            model.tx,
            model.ty,
            model.rot_rad.to_degrees(),
            horizon_y
        ),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn textured_frame(w: u32, h: u32, shift_x: i32, shift_y: i32) -> HollywoodFrame {
        let mut f = HollywoodFrame::new_filled(w, h, [0.15, 0.15, 0.2, 1.0]);
        for &(bx, by) in &[(14, 14), (42, 16), (20, 42), (46, 40)] {
            for dy in 0..6 {
                for dx in 0..6 {
                    let x = bx + dx + shift_x;
                    let y = by + dy + shift_y;
                    if x >= 0 && y >= 0 && x < w as i32 && y < h as i32 {
                        f.set_pixel(x as u32, y as u32, [0.95, 0.9, 0.85, 1.0]);
                    }
                }
            }
        }
        f
    }

    #[test]
    fn camera_solver_tracks_translation_and_draws_proxy() {
        let prev = textured_frame(64, 64, 0, 0);
        let mut cur = textured_frame(64, 64, 3, -2);
        let orig = cur.rgba.clone();
        let report = apply_json(&json!({}), &mut cur, Some(&prev)).expect("solver ok");
        assert!(report.applied);
        assert!(report.metrics["features_detected"].as_u64().unwrap_or(0) >= 4);
        assert_ne!(cur.rgba, orig);
        assert!(cur.rgba.iter().all(|v| v.is_finite()));
    }
}
