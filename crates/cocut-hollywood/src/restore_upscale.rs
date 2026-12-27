#![forbid(unsafe_code)]

use crate::{HollywoodExecutionReport, HollywoodFrame, HollywoodPowerSpec};
use rayon::iter::{IndexedParallelIterator, ParallelIterator};
use rayon::slice::ParallelSliceMut;
use serde_json::{Value, json};

const MAX_UPSCALE_DIM: u32 = 4096;

#[derive(Clone, Debug)]
struct RestoreConfig {
    denoise: f32,
    temporal_blend: f32,
    interp_t: f32,
    deflicker: f32,
    sharpen: f32,
    scale_factor: u32,
}

impl RestoreConfig {
    fn from_json(params: &Value) -> Self {
        let raw_scale = params
            .get("scale_factor")
            .and_then(Value::as_u64)
            .unwrap_or(1);
        let scale_factor = match raw_scale {
            4 => 4,
            2 => 2,
            _ => 1,
        };
        Self {
            denoise: get_f32(params, "denoise", 0.45).clamp(0.0, 1.0),
            temporal_blend: get_f32(params, "temporal_blend", 0.35).clamp(0.0, 1.0),
            interp_t: get_f32(params, "interp_t", 0.0).clamp(0.0, 1.0),
            deflicker: get_f32(params, "deflicker", 0.5).clamp(0.0, 1.0),
            sharpen: get_f32(params, "sharpen", 0.4).clamp(0.0, 2.0),
            scale_factor,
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

fn frame_valid(frame: &HollywoodFrame) -> bool {
    let Some(px) = (frame.width as usize).checked_mul(frame.height as usize) else {
        return false;
    };
    let Some(len) = px.checked_mul(4) else {
        return false;
    };
    frame.width > 0 && frame.height > 0 && frame.rgba.len() >= len
}

pub fn spec() -> HollywoodPowerSpec {
    HollywoodPowerSpec {
        id: "restore_upscale",
        number: 13,
        name: "Restore, De-Flicker & Super-Res Upscale",
        category: "restoration",
        summary: "Combines sinusoidal LED/fluorescent row-band de-flicker, edge-preserving bilateral + temporal denoising, 2x/4x Catmull-Rom bicubic super-resolution, and adaptive unsharp masking.",
        pro_equivalent: "Topaz Video AI / DaVinci Resolve Super Scale & Flicker Removal",
        params_schema: json!({
            "type": "object",
            "properties": {
                "denoise": { "type": "number", "minimum": 0.0, "maximum": 1.0, "default": 0.45 },
                "temporal_blend": { "type": "number", "minimum": 0.0, "maximum": 1.0, "default": 0.35 },
                "interp_t": { "type": "number", "minimum": 0.0, "maximum": 1.0, "default": 0.0 },
                "deflicker": { "type": "number", "minimum": 0.0, "maximum": 1.0, "default": 0.5 },
                "sharpen": { "type": "number", "minimum": 0.0, "maximum": 2.0, "default": 0.4 },
                "scale_factor": { "type": "integer", "enum": [1, 2, 4], "default": 1 }
            }
        }),
    }
}

fn luma_rgb(p: [f32; 4]) -> f32 {
    0.2126 * sanitize(p[0]) + 0.7152 * sanitize(p[1]) + 0.0722 * sanitize(p[2])
}

fn block_sad_luma(
    cur_l: &[f32],
    prev_l: &[f32],
    w: usize,
    h: usize,
    c: (isize, isize),
    d: (isize, isize),
) -> f32 {
    let mut sad = 0.0f32;
    let max_x = w.saturating_sub(1) as isize;
    let max_y = h.saturating_sub(1) as isize;
    for by in -2isize..=2 {
        let cy = (c.1 + by).clamp(0, max_y) as usize;
        let py = (c.1 + by + d.1).clamp(0, max_y) as usize;
        for bx in -2isize..=2 {
            let cx = (c.0 + bx).clamp(0, max_x) as usize;
            let px = (c.0 + bx + d.0).clamp(0, max_x) as usize;
            sad += (cur_l[cy * w + cx] - prev_l[py * w + px]).abs();
        }
    }
    sad
}

fn estimate_flow_grid(
    cur_l: &[f32],
    prev_l: &[f32],
    w: usize,
    h: usize,
    stride: usize,
) -> (Vec<[f32; 2]>, usize, usize) {
    let gw = w.div_ceil(stride).max(1);
    let gh = h.div_ceil(stride).max(1);
    let mut flow = vec![[0.0f32; 2]; gw * gh];
    let search = 6isize;
    flow.par_chunks_mut(gw).enumerate().for_each(|(gy, row)| {
        let cy = ((gy * stride) + stride / 2).min(h.saturating_sub(1)) as isize;
        for (gx, slot) in row.iter_mut().enumerate() {
            let cx = ((gx * stride) + stride / 2).min(w.saturating_sub(1)) as isize;
            let mut best_sad = block_sad_luma(cur_l, prev_l, w, h, (cx, cy), (0, 0));
            let mut best = [0.0f32, 0.0f32];
            for dy in -search..=search {
                for dx in -search..=search {
                    if dx == 0 && dy == 0 {
                        continue;
                    }
                    let sad = block_sad_luma(cur_l, prev_l, w, h, (cx, cy), (dx, dy));
                    if sad + 0.002 < best_sad {
                        best_sad = sad;
                        best = [dx as f32, dy as f32];
                    }
                }
            }
            *slot = best;
        }
    });
    (flow, gw, gh)
}

fn sample_flow(flow: &[[f32; 2]], gw: usize, gh: usize, stride: usize, x: usize, y: usize) -> [f32; 2] {
    let fx = (x as f32 / stride.max(1) as f32).clamp(0.0, gw.saturating_sub(1) as f32);
    let fy = (y as f32 / stride.max(1) as f32).clamp(0.0, gh.saturating_sub(1) as f32);
    let x0 = fx.floor() as usize;
    let y0 = fy.floor() as usize;
    let x1 = (x0 + 1).min(gw.saturating_sub(1));
    let y1 = (y0 + 1).min(gh.saturating_sub(1));
    let tx = fx - x0 as f32;
    let ty = fy - y0 as f32;
    let f00 = flow[y0 * gw + x0];
    let f10 = flow[y0 * gw + x1];
    let f01 = flow[y1 * gw + x0];
    let f11 = flow[y1 * gw + x1];
    let top_x = f00[0] * (1.0 - tx) + f10[0] * tx;
    let top_y = f00[1] * (1.0 - tx) + f10[1] * tx;
    let bot_x = f01[0] * (1.0 - tx) + f11[0] * tx;
    let bot_y = f01[1] * (1.0 - tx) + f11[1] * tx;
    [top_x * (1.0 - ty) + bot_x * ty, top_y * (1.0 - ty) + bot_y * ty]
}

fn interpolate_slowmo(cur: &HollywoodFrame, prev: &HollywoodFrame, t: f32) -> (HollywoodFrame, f32) {
    let w = cur.width as usize;
    let h = cur.height as usize;
    let mut cur_l = vec![0.0f32; w * h];
    let mut prev_l = vec![0.0f32; w * h];
    for y in 0..h {
        for x in 0..w {
            let i = y * w + x;
            cur_l[i] = luma_rgb(cur.pixel(x as u32, y as u32));
            prev_l[i] = luma_rgb(prev.pixel(x as u32, y as u32));
        }
    }
    let stride = if w.min(h) >= 24 { 4 } else { 2 };
    let (flow, gw, gh) = estimate_flow_grid(&cur_l, &prev_l, w, h, stride);
    let mut rgba = vec![0.0f32; w * h * 4];
    let mag_sum = rgba
        .par_chunks_mut(w * 4)
        .enumerate()
        .map(|(y, row)| {
            let mut ms = 0.0f64;
            for x in 0..w {
                let d = sample_flow(&flow, gw, gh, stride, x, y);
                ms += f64::from((d[0] * d[0] + d[1] * d[1]).sqrt());
                let c_s = cur.sample_bilinear(x as f32 - d[0] * t, y as f32 - d[1] * t);
                let p_s = prev.sample_bilinear(x as f32 + d[0] * (1.0 - t), y as f32 + d[1] * (1.0 - t));
                let b = x * 4;
                for c in 0..4 {
                    row[b + c] = sanitize(c_s[c] * (1.0 - t) + p_s[c] * t);
                }
            }
            ms
        })
        .sum::<f64>();
    let mean_flow = (mag_sum / (w * h).max(1) as f64) as f32;
    (
        HollywoodFrame {
            width: cur.width,
            height: cur.height,
            rgba,
        },
        mean_flow,
    )
}

fn detect_flicker_band(frame: &HollywoodFrame) -> (usize, f32, f32) {
    let w = frame.width as usize;
    let h = frame.height as usize;
    if h < 8 {
        return (0, 0.0, 0.0);
    }
    let mut row_means = vec![0.0f32; h];
    row_means.par_chunks_mut(1).enumerate().for_each(|(y, s)| {
        let mut acc = 0.0f32;
        for x in 0..w {
            let p = frame.pixel(x as u32, y as u32);
            acc += 0.2126 * sanitize(p[0]) + 0.7152 * sanitize(p[1]) + 0.0722 * sanitize(p[2]);
        }
        s[0] = acc / w as f32;
    });
    let global = row_means.iter().sum::<f32>() / h as f32;
    let max_k = (h / 3).min(24);
    let mut best_k = 0usize;
    let mut best_amp = 0.0f32;
    let mut best_phase = 0.0f32;
    for k in 1..=max_k {
        let mut re = 0.0f32;
        let mut im = 0.0f32;
        for (y, &m) in row_means.iter().enumerate() {
            let ang = std::f32::consts::TAU * (k as f32) * (y as f32) / (h as f32);
            let d = m - global;
            re += d * ang.cos();
            im -= d * ang.sin();
        }
        let amp = (2.0 / h as f32) * (re * re + im * im).sqrt();
        if amp > best_amp {
            best_amp = amp;
            best_k = k;
            best_phase = (-im).atan2(re);
        }
    }
    (best_k, best_amp, best_phase)
}

fn remove_flicker(frame: &mut HollywoodFrame, k: usize, amp: f32, phase: f32, amount: f32) {
    if k == 0 || amp < 0.008 || amount <= 0.0 {
        return;
    }
    let w = frame.width as usize;
    let h = frame.height;
    let corr_scale = amp * amount;
    frame
        .rgba
        .par_chunks_mut(w * 4)
        .enumerate()
        .for_each(|(y, row)| {
            let ang = std::f32::consts::TAU * (k as f32) * (y as f32) / (h as f32) + phase;
            let offset = corr_scale * ang.cos();
            for x in 0..w {
                let b = x * 4;
                row[b] = sanitize(row[b] - offset);
                row[b + 1] = sanitize(row[b + 1] - offset);
                row[b + 2] = sanitize(row[b + 2] - offset);
            }
        });
}

fn bilateral_denoise(src: &HollywoodFrame, prev: Option<&HollywoodFrame>, cfg: &RestoreConfig) -> (HollywoodFrame, f64, bool) {
    let w = src.width as usize;
    let h = src.height as usize;
    let use_temporal = cfg.temporal_blend > 0.0
        && prev.is_some_and(|p| p.width == src.width && p.height == src.height && frame_valid(p));
    let mut out = vec![0.0f32; w * h * 4];
    let sigma_s = 1.6f32;
    let sigma_r = 0.025 + cfg.denoise * 0.11;
    let inv_s2 = 1.0 / (2.0 * sigma_s * sigma_s);
    let inv_r2 = 1.0 / (2.0 * sigma_r * sigma_r);
    let delta = out
        .par_chunks_mut(w * 4)
        .enumerate()
        .map(|(y, row)| {
            let mut dsum = 0.0f64;
            for x in 0..w {
                let center = src.pixel(x as u32, y as u32);
                let c0 = [sanitize(center[0]), sanitize(center[1]), sanitize(center[2])];
                let cl = 0.2126 * c0[0] + 0.7152 * c0[1] + 0.0722 * c0[2];
                let mut acc = [0.0f32; 3];
                let mut wsum = 0.0f32;
                for dy in -2isize..=2 {
                    let ny = (y as isize + dy).clamp(0, h as isize - 1) as u32;
                    for dx in -2isize..=2 {
                        let nx = (x as isize + dx).clamp(0, w as isize - 1) as u32;
                        let nb = src.pixel(nx, ny);
                        let n0 = [sanitize(nb[0]), sanitize(nb[1]), sanitize(nb[2])];
                        let dr = n0[0] - c0[0];
                        let dg = n0[1] - c0[1];
                        let db = n0[2] - c0[2];
                        let dl = (0.2126 * n0[0] + 0.7152 * n0[1] + 0.0722 * n0[2]) - cl;
                        // Perceptual luma-weighted distance keeps structural edges sharper
                        let dist_r2 = 0.30 * dr * dr + 0.55 * dg * dg + 0.15 * db * db + 1.5 * dl * dl;
                        let dist_s2 = (dx * dx + dy * dy) as f32;
                        let wt = (-dist_s2 * inv_s2 - dist_r2 * inv_r2).exp();
                        acc[0] += n0[0] * wt;
                        acc[1] += n0[1] * wt;
                        acc[2] += n0[2] * wt;
                        wsum += wt;
                    }
                }
                let mut res = [
                    acc[0] / wsum.max(1e-6),
                    acc[1] / wsum.max(1e-6),
                    acc[2] / wsum.max(1e-6),
                ];
                if use_temporal && let Some(pf) = prev {
                    let p = pf.pixel(x as u32, y as u32);
                    let diff = (sanitize(p[0]) - c0[0]).abs()
                        + (sanitize(p[1]) - c0[1]).abs()
                        + (sanitize(p[2]) - c0[2]).abs();
                    let motion_gate = (1.0 - diff * 4.0).clamp(0.0, 1.0);
                    let tw = cfg.temporal_blend * motion_gate;
                    for c in 0..3 {
                        res[c] = res[c] * (1.0 - tw) + sanitize(p[c]) * tw;
                    }
                }
                let b = x * 4;
                for c in 0..3 {
                    let v = sanitize(c0[c] * (1.0 - cfg.denoise) + res[c] * cfg.denoise);
                    dsum += f64::from((v - c0[c]).abs());
                    row[b + c] = v;
                }
                row[b + 3] = sanitize(center[3]);
            }
            dsum
        })
        .sum::<f64>();
    (
        HollywoodFrame {
            width: src.width,
            height: src.height,
            rgba: out,
        },
        delta / ((w * h * 3).max(1) as f64),
        use_temporal,
    )
}

fn catmull_rom(t: f32) -> [f32; 4] {
    let t2 = t * t;
    let t3 = t2 * t;
    [
        -0.5 * t + t2 - 0.5 * t3,
        1.0 - 2.5 * t2 + 1.5 * t3,
        0.5 * t + 2.0 * t2 - 1.5 * t3,
        -0.5 * t2 + 0.5 * t3,
    ]
}

fn upscale_catmull_rom(src: &HollywoodFrame, scale: u32) -> HollywoodFrame {
    if scale <= 1 {
        return src.clone();
    }
    let out_w = src.width.saturating_mul(scale).min(MAX_UPSCALE_DIM);
    let out_h = src.height.saturating_mul(scale).min(MAX_UPSCALE_DIM);
    let sx_ratio = src.width as f32 / out_w.max(1) as f32;
    let sy_ratio = src.height as f32 / out_h.max(1) as f32;
    let max_x = src.width.saturating_sub(1) as i32;
    let max_y = src.height.saturating_sub(1) as i32;
    let mut rgba = vec![0.0f32; out_w as usize * out_h as usize * 4];
    rgba.par_chunks_mut(out_w as usize * 4)
        .enumerate()
        .for_each(|(oy, row)| {
            let fy = (oy as f32 + 0.5) * sy_ratio - 0.5;
            let iy = fy.floor() as i32;
            let wy = catmull_rom((fy - iy as f32).clamp(0.0, 1.0));
            for ox in 0..out_w as usize {
                let fx = (ox as f32 + 0.5) * sx_ratio - 0.5;
                let ix = fx.floor() as i32;
                let wx = catmull_rom((fx - ix as f32).clamp(0.0, 1.0));
                let mut px = [0.0f32; 4];
                for j in 0..4 {
                    let sy = (iy + j as i32 - 1).clamp(0, max_y) as u32;
                    let yw = wy[j];
                    for i in 0..4 {
                        let sx = (ix + i as i32 - 1).clamp(0, max_x) as u32;
                        let wt = wx[i] * yw;
                        let sp = src.pixel(sx, sy);
                        px[0] += sp[0] * wt;
                        px[1] += sp[1] * wt;
                        px[2] += sp[2] * wt;
                        px[3] += sp[3] * wt;
                    }
                }
                let b = ox * 4;
                row[b] = sanitize(px[0]);
                row[b + 1] = sanitize(px[1]);
                row[b + 2] = sanitize(px[2]);
                row[b + 3] = sanitize(px[3]);
            }
        });
    HollywoodFrame {
        width: out_w,
        height: out_h,
        rgba,
    }
}

fn adaptive_unsharp(frame: &mut HollywoodFrame, amount: f32) {
    if amount <= 0.0 {
        return;
    }
    let w = frame.width as usize;
    let h = frame.height as usize;
    let src = frame.clone();
    frame
        .rgba
        .par_chunks_mut(w * 4)
        .enumerate()
        .for_each(|(y, row)| {
            let ym = y.saturating_sub(1) as u32;
            let yp = (y + 1).min(h - 1) as u32;
            for x in 0..w {
                let xm = x.saturating_sub(1) as u32;
                let xp = (x + 1).min(w - 1) as u32;
                let c = src.pixel(x as u32, y as u32);
                let l = src.pixel(xm, y as u32);
                let r = src.pixel(xp, y as u32);
                let u = src.pixel(x as u32, ym);
                let d = src.pixel(x as u32, yp);
                let b = x * 4;
                for ch in 0..3 {
                    let blur = 0.25 * (l[ch] + r[ch] + u[ch] + d[ch]);
                    let detail = c[ch] - blur;
                    // Gate small flat-area noise below 0.015
                    let edge_gate = ((detail.abs() - 0.015) / 0.04).clamp(0.0, 1.0);
                    row[b + ch] = sanitize(c[ch] + detail * amount * edge_gate);
                }
            }
        });
}

pub fn apply_json(
    params: &Value,
    frame: &mut HollywoodFrame,
    prev: Option<&HollywoodFrame>,
) -> Result<HollywoodExecutionReport, String> {
    if !frame_valid(frame) {
        return Ok(HollywoodExecutionReport {
            power_id: "restore_upscale".to_string(),
            applied: false,
            width: frame.width,
            height: frame.height,
            metrics: json!({ "reason": "empty_or_invalid_frame" }),
            summary: "Skipped restore_upscale on empty frame.".to_string(),
        });
    }
    let cfg = RestoreConfig::from_json(params);
    let in_w = frame.width;
    let in_h = frame.height;
    let (interp_applied, mean_flow_px) = if cfg.interp_t > 1e-4
        && let Some(pf) = prev
        && pf.width == frame.width
        && pf.height == frame.height
        && frame_valid(pf)
    {
        let (warped, flow_mag) = interpolate_slowmo(frame, pf, cfg.interp_t);
        *frame = warped;
        (true, flow_mag)
    } else {
        (false, 0.0)
    };
    let (flicker_k, flicker_amp, flicker_phase) = detect_flicker_band(frame);
    remove_flicker(frame, flicker_k, flicker_amp, flicker_phase, cfg.deflicker);

    let (denoised, denoise_delta, temporal_used) = if cfg.denoise > 0.0 {
        bilateral_denoise(frame, prev, &cfg)
    } else {
        (frame.clone(), 0.0, false)
    };
    let mut upscaled = upscale_catmull_rom(&denoised, cfg.scale_factor);
    adaptive_unsharp(&mut upscaled, cfg.sharpen);
    *frame = upscaled;

    Ok(HollywoodExecutionReport {
        power_id: "restore_upscale".to_string(),
        applied: true,
        width: frame.width,
        height: frame.height,
        metrics: json!({
            "scale_factor": cfg.scale_factor,
            "input_width": in_w,
            "input_height": in_h,
            "output_width": frame.width,
            "output_height": frame.height,
            "interp_applied": interp_applied,
            "interp_t": cfg.interp_t,
            "mean_flow_px": mean_flow_px,
            "flicker_freq_cycles": flicker_k,
            "flicker_band_amp": flicker_amp,
            "denoise_delta": denoise_delta,
            "temporal_used": temporal_used
        }),
        summary: format!(
            "Restored {in_w}x{in_h} -> {}x{} (interp_t={:.2}, flow={mean_flow_px:.2}px, deflicker amp={flicker_amp:.3}, temporal={temporal_used}).",
            frame.width, frame.height, cfg.interp_t
        ),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn restore_upscale_deflickers_and_doubles_dimensions() {
        let mut frame = HollywoodFrame::new_filled(16, 24, [0.5, 0.5, 0.5, 1.0]);
        for y in 0..24u32 {
            let ripple = 0.15 * (std::f32::consts::TAU * 3.0 * y as f32 / 24.0).cos();
            for x in 0..16u32 {
                frame.set_pixel(x, y, [0.5 + ripple, 0.5 + ripple, 0.5 + ripple, 1.0]);
            }
        }
        let report = apply_json(
            &json!({ "deflicker": 0.9, "denoise": 0.2, "scale_factor": 2, "sharpen": 0.3 }),
            &mut frame,
            None,
        )
        .expect("restore ok");
        assert!(report.applied);
        assert_eq!(frame.width, 32);
        assert_eq!(frame.height, 48);
        assert!(report.metrics["flicker_band_amp"].as_f64().unwrap_or(0.0) > 0.1);
        assert!(frame.rgba.iter().all(|v| v.is_finite()));
    }

    #[test]
    fn restore_upscale_interpolates_slowmo_with_interp_t() {
        let mut cur = HollywoodFrame::new_filled(32, 24, [0.1, 0.1, 0.1, 1.0]);
        let mut prev = HollywoodFrame::new_filled(32, 24, [0.1, 0.1, 0.1, 1.0]);
        for y in 10..14u32 {
            for x in 10..14u32 {
                cur.set_pixel(x, y, [0.95, 0.95, 0.95, 1.0]);
                prev.set_pixel(x + 4, y, [0.95, 0.95, 0.95, 1.0]);
            }
        }
        let report = apply_json(
            &json!({ "interp_t": 0.5, "denoise": 0.0, "deflicker": 0.0, "sharpen": 0.0, "scale_factor": 1 }),
            &mut cur,
            Some(&prev),
        )
        .expect("slowmo ok");
        assert!(report.applied);
        assert_eq!(report.metrics["interp_applied"], json!(true));
        let mid = cur.pixel(14, 12);
        assert!(mid[0] > 0.5, "interpolated peak should land near x=14: {mid:?}");
        assert!(cur.rgba.iter().all(|v| v.is_finite()));
    }
}
