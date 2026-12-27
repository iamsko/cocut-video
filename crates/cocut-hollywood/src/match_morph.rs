//! Power #7: Motion vector direction & dominant-color bridge analyzer vs `prev`,
//! zoom-through dark-portal transition blender, and block-matching optical-flow warp morph.

use crate::{
    HollywoodExecutionReport, HollywoodFrame, HollywoodPowerSpec, build_luma_plane, clamp01,
    has_valid_buffer, json_f32, json_u32, lerp, sample_gray, skipped_report, smoothstep,
};
use rayon::iter::{IndexedParallelIterator, ParallelIterator};
use rayon::slice::ParallelSliceMut;
use serde_json::json;

struct MatchMorphParams {
    progress: f32,
    portal_strength: f32,
    portal_radius: f32,
    color_bridge: f32,
    block_size: u32,
    search_radius: i32,
}

impl MatchMorphParams {
    fn from_json(params: &serde_json::Value) -> Self {
        let t = if params.get("t").is_some() {
            json_f32(params, "t", 0.5, 0.0, 1.0)
        } else {
            json_f32(params, "progress", 0.5, 0.0, 1.0)
        };
        Self {
            progress: t,
            portal_strength: json_f32(params, "portal_strength", 0.65, 0.0, 1.0),
            portal_radius: json_f32(params, "portal_radius", 0.42, 0.05, 1.0),
            color_bridge: json_f32(params, "color_bridge", 0.45, 0.0, 1.0),
            block_size: json_u32(params, "block_size", 8, 4, 24),
            search_radius: json_f32(params, "search_radius", 4.0, 1.0, 12.0).round() as i32,
        }
    }
}

/// Returns the catalog specification for `match_morph`.
#[must_use]
pub fn spec() -> HollywoodPowerSpec {
    HollywoodPowerSpec {
        id: "match_morph",
        number: 7,
        name: "Match-Cut Morph & Portal Blend",
        category: "transition",
        summary: "2-level coarse-to-fine optical flow and dominant-color bridge against the previous frame, blending with fractional bidirectional frame interpolation and zoom-through dark portal transition.",
        pro_equivalent: "Morph Cut + Optical Flow Transition",
        params_schema: json!({
            "type": "object",
            "properties": {
                "t": { "type": "number", "minimum": 0.0, "maximum": 1.0, "default": 0.5 },
                "progress": { "type": "number", "minimum": 0.0, "maximum": 1.0, "default": 0.5 },
                "portal_strength": { "type": "number", "minimum": 0.0, "maximum": 1.0, "default": 0.65 },
                "portal_radius": { "type": "number", "minimum": 0.05, "maximum": 1.0, "default": 0.42 },
                "color_bridge": { "type": "number", "minimum": 0.0, "maximum": 1.0, "default": 0.45 },
                "block_size": { "type": "integer", "minimum": 4, "maximum": 24, "default": 8 },
                "search_radius": { "type": "integer", "minimum": 1, "maximum": 12, "default": 4 }
            }
        }),
    }
}

fn dominant_color(frame: &HollywoodFrame) -> [f32; 3] {
    let step = (frame.width.max(frame.height) / 32).max(1);
    let mut sum = [0.0_f32; 3];
    let mut count = 0_u32;
    let mut y = 0;
    while y < frame.height {
        let mut x = 0;
        while x < frame.width {
            let p = frame.pixel(x, y);
            sum[0] += p[0];
            sum[1] += p[1];
            sum[2] += p[2];
            count = count.saturating_add(1);
            x = x.saturating_add(step);
        }
        y = y.saturating_add(step);
    }
    if count > 0 {
        let inv = 1.0 / count as f32;
        [sum[0] * inv, sum[1] * inv, sum[2] * inv]
    } else {
        [0.0; 3]
    }
}

struct FlowContext<'a> {
    prv: &'a [f32],
    cur: &'a [f32],
    w: u32,
    h: u32,
    bs: i32,
    stride: i32,
}

fn block_flow_window(
    ctx: &FlowContext<'_>,
    bx: i32,
    by: i32,
    center_dx: i32,
    center_dy: i32,
    radius: i32,
) -> (i32, i32) {
    let mut best_dx = center_dx;
    let mut best_dy = center_dy;
    let mut best_err = f32::MAX;
    let r = radius.clamp(1, 10);
    let step = ctx.stride.max(1);
    for dy in (center_dy.saturating_sub(r))..=(center_dy.saturating_add(r)) {
        for dx in (center_dx.saturating_sub(r))..=(center_dx.saturating_add(r)) {
            let mut err = 0.0_f32;
            let mut oy = 0;
            while oy < ctx.bs {
                let mut ox = 0;
                while ox < ctx.bs {
                    let a = sample_gray(ctx.prv, ctx.w, ctx.h, bx + ox, by + oy);
                    let b = sample_gray(ctx.cur, ctx.w, ctx.h, bx + ox + dx, by + oy + dy);
                    err += (a - b).abs();
                    ox += step;
                }
                oy += step;
            }
            if err < best_err {
                best_err = err;
                best_dx = dx;
                best_dy = dy;
            }
        }
    }
    (best_dx, best_dy)
}

fn downsample_half(plane: &[f32], w: u32, h: u32) -> (Vec<f32>, u32, u32) {
    let cw = w.div_ceil(2).max(1);
    let ch = h.div_ceil(2).max(1);
    let mut out = vec![0.0_f32; (cw as usize).saturating_mul(ch as usize)];
    for cy in 0..ch {
        let sy = (cy.saturating_mul(2)) as i32;
        let row_off = (cy as usize).saturating_mul(cw as usize);
        for cx in 0..cw {
            let sx = (cx.saturating_mul(2)) as i32;
            let avg = 0.25
                * (sample_gray(plane, w, h, sx, sy)
                    + sample_gray(plane, w, h, sx + 1, sy)
                    + sample_gray(plane, w, h, sx, sy + 1)
                    + sample_gray(plane, w, h, sx + 1, sy + 1));
            if let Some(slot) = out.get_mut(row_off.saturating_add(cx as usize)) {
                *slot = avg;
            }
        }
    }
    (out, cw, ch)
}

/// 2-level coarse-to-fine block-matching optical flow:
/// half-resolution coarse search seeded into full-resolution `±2` refinement.
fn compute_flow_grid(
    prev: &HollywoodFrame,
    cur: &HollywoodFrame,
    block_size: u32,
    radius: i32,
) -> (Vec<(f32, f32)>, u32, u32, (f32, f32)) {
    let w = cur.width;
    let h = cur.height;
    let bs_u32 = block_size.max(4);
    let gw = w.div_ceil(bs_u32);
    let gh = h.div_ceil(bs_u32);
    let prv_g = build_luma_plane(prev);
    let cur_g = build_luma_plane(cur);

    let (prv_half, cw, ch) = downsample_half(&prv_g, w, h);
    let (cur_half, _, _) = downsample_half(&cur_g, w, h);
    let coarse_bs = (bs_u32 / 2).max(2) as i32;
    let coarse_r = ((radius.clamp(1, 12) + 1) / 2).clamp(1, 6);

    let coarse_ctx = FlowContext {
        prv: &prv_half,
        cur: &cur_half,
        w: cw,
        h: ch,
        bs: coarse_bs,
        stride: (coarse_bs / 2).max(1),
    };
    let fine_ctx = FlowContext {
        prv: &prv_g,
        cur: &cur_g,
        w,
        h,
        bs: bs_u32 as i32,
        stride: (bs_u32 as i32 / 3).max(1),
    };

    let mut grid = Vec::with_capacity((gw as usize).saturating_mul(gh as usize));
    let mut sum_x = 0.0_f32;
    let mut sum_y = 0.0_f32;
    for gy in 0..gh {
        for gx in 0..gw {
            let bx = (gx.saturating_mul(bs_u32)) as i32;
            let by = (gy.saturating_mul(bs_u32)) as i32;
            let (cdx, cdy) = block_flow_window(&coarse_ctx, bx / 2, by / 2, 0, 0, coarse_r);
            let (fdx, fdy) =
                block_flow_window(&fine_ctx, bx, by, cdx.saturating_mul(2), cdy.saturating_mul(2), 2);
            let mv = (fdx as f32, fdy as f32);
            sum_x += mv.0;
            sum_y += mv.1;
            grid.push(mv);
        }
    }
    let avg = if grid.is_empty() {
        (0.0, 0.0)
    } else {
        let inv = 1.0 / grid.len() as f32;
        (sum_x * inv, sum_y * inv)
    };
    (grid, gw, gh, avg)
}

/// Applies optical-flow morph, dominant-color bridge, and zoom-through dark portal transition.
pub fn apply_json(
    params: &serde_json::Value,
    frame: &mut HollywoodFrame,
    prev: Option<&HollywoodFrame>,
) -> Result<HollywoodExecutionReport, String> {
    if !has_valid_buffer(frame) {
        return Ok(skipped_report("match_morph", frame));
    }
    let cfg = MatchMorphParams::from_json(params);
    let w = frame.width;
    let h = frame.height;
    let cur_src = frame.clone();
    let prev_owned;
    let prev_ref = match prev {
        Some(p) if p.width == w && p.height == h => p,
        _ => {
            prev_owned = cur_src.clone();
            &prev_owned
        }
    };

    let (flow_grid, gw, gh, avg_mv) =
        compute_flow_grid(prev_ref, &cur_src, cfg.block_size, cfg.search_radius);
    let dom_a = dominant_color(prev_ref);
    let dom_b = dominant_color(&cur_src);
    let bridge = [
        lerp(dom_a[0], dom_b[0], cfg.progress),
        lerp(dom_a[1], dom_b[1], cfg.progress),
        lerp(dom_a[2], dom_b[2], cfg.progress),
    ];

    let cx = 0.5 * w.saturating_sub(1) as f32;
    let cy = 0.5 * h.saturating_sub(1) as f32;
    let norm = cx.max(cy).max(1.0);
    let mid_env = (cfg.progress * std::f32::consts::PI).sin();
    let zoom_a = 1.0 + cfg.progress * 0.55 * cfg.portal_strength;
    let zoom_b = 1.0 + (1.0 - cfg.progress) * 0.55 * cfg.portal_strength;
    let bs = cfg.block_size.max(4);
    let row_floats = (w as usize).saturating_mul(4);

    frame
        .rgba
        .par_chunks_exact_mut(row_floats)
        .enumerate()
        .for_each(|(y_usize, row)| {
            let yf = y_usize as f32;
            let gy = (y_usize as u32 / bs).min(gh.saturating_sub(1));
            for x_usize in 0..(w as usize) {
                let xf = x_usize as f32;
                let gx = (x_usize as u32 / bs).min(gw.saturating_sub(1));
                let mv = flow_grid
                    .get((gy as usize).saturating_mul(gw as usize).saturating_add(gx as usize))
                    .copied()
                    .unwrap_or((0.0, 0.0));

                let dx = xf - cx;
                let dy = yf - cy;
                let dist_norm = (dx * dx + dy * dy).sqrt() / norm;
                let portal = (1.0 - smoothstep(cfg.portal_radius * 0.4, cfg.portal_radius, dist_norm))
                    * mid_env
                    * cfg.portal_strength;

                let ax = cx + dx / zoom_a - mv.0 * cfg.progress;
                let ay = cy + dy / zoom_a - mv.1 * cfg.progress;
                let bx = cx + dx / zoom_b + mv.0 * (1.0 - cfg.progress);
                let by = cy + dy / zoom_b + mv.1 * (1.0 - cfg.progress);

                let pa = prev_ref.sample_bilinear(ax, ay);
                let pb = cur_src.sample_bilinear(bx, by);
                let mut px = [
                    lerp(pa[0], pb[0], cfg.progress),
                    lerp(pa[1], pb[1], cfg.progress),
                    lerp(pa[2], pb[2], cfg.progress),
                    lerp(pa[3], pb[3], cfg.progress),
                ];

                let bridge_amt = mid_env * cfg.color_bridge * 0.4;
                for c in 0..3 {
                    px[c] = clamp01(lerp(px[c], bridge[c], bridge_amt) * (1.0 - portal * 0.72));
                }
                let offset = x_usize.saturating_mul(4);
                if let Some(dst) = row.get_mut(offset..offset.saturating_add(4)) {
                    dst.copy_from_slice(&px);
                }
            }
        });

    let dir_deg = avg_mv.1.atan2(avg_mv.0).to_degrees();
    Ok(HollywoodExecutionReport {
        power_id: "match_morph".to_owned(),
        applied: true,
        width: w,
        height: h,
        metrics: json!({
            "t": cfg.progress,
            "progress": cfg.progress,
            "flow_levels": 2,
            "refine_radius": 2,
            "avg_motion_x": avg_mv.0,
            "avg_motion_y": avg_mv.1,
            "motion_direction_deg": dir_deg,
            "dominant_color_prev": dom_a,
            "dominant_color_cur": dom_b
        }),
        summary: format!(
            "Morphed 2-level coarse-to-fine transition at t={:.2} (avg flow {:.2}, {:.2} @ {:.1} deg, portal={:.2}).",
            cfg.progress,
            avg_mv.0,
            avg_mv.1,
            dir_deg,
            cfg.portal_strength
        ),
    })
}

#[cfg(test)]
mod tests {
    use super::{apply_json, spec};
    use crate::HollywoodFrame;
    use serde_json::json;

    #[test]
    fn match_morph_computes_flow_and_blends_frames() {
        let mut prev = HollywoodFrame::new_filled(32, 24, [0.15, 0.25, 0.65, 1.0]);
        let mut cur = HollywoodFrame::new_filled(32, 24, [0.75, 0.30, 0.15, 1.0]);
        for y in 8..16 {
            for x in 8..16 {
                prev.set_pixel(x, y, [0.95, 0.95, 0.95, 1.0]);
                cur.set_pixel(x + 2, y, [0.95, 0.95, 0.95, 1.0]);
            }
        }
        let before = cur.rgba.clone();
        let report = apply_json(
            &json!({ "t": 0.4, "portal_strength": 0.7, "color_bridge": 0.5 }),
            &mut cur,
            Some(&prev),
        )
        .expect("match_morph should succeed");
        assert!(report.applied);
        assert_eq!(spec().number, 7);
        assert_eq!(report.metrics["flow_levels"], 2);
        assert!((report.metrics["t"].as_f64().unwrap_or(-1.0) - 0.4).abs() < 1e-4);
        assert_ne!(cur.rgba, before);
        assert!(cur.rgba.iter().all(|v| v.is_finite()));
    }
}
