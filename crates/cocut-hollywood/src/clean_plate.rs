#![forbid(unsafe_code)]

use crate::{HollywoodExecutionReport, HollywoodFrame, HollywoodPowerSpec};
use rayon::iter::{IndexedParallelIterator, ParallelIterator};
use rayon::slice::ParallelSliceMut;
use serde_json::{Value, json};

#[derive(Clone, Debug)]
struct CleanPlateConfig {
    shape: MaskShape,
    rx0: f32,
    ry0: f32,
    rx1: f32,
    ry1: f32,
    iterations: usize,
    temporal_weight: f32,
    feather: f32,
    strength: f32,
    isophote_k: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum MaskShape {
    Rect,
    Ellipse,
}

impl CleanPlateConfig {
    fn from_json(params: &Value) -> Self {
        let shape = match params
            .get("mask_shape")
            .and_then(Value::as_str)
            .unwrap_or("ellipse")
        {
            "rect" | "box" => MaskShape::Rect,
            _ => MaskShape::Ellipse,
        };
        let cx = get_f32(params, "mask_x", 0.5).clamp(0.0, 1.0);
        let cy = get_f32(params, "mask_y", 0.5).clamp(0.0, 1.0);
        let mw = get_f32(params, "mask_w", 0.24).clamp(0.01, 1.0);
        let mh = get_f32(params, "mask_h", 0.24).clamp(0.01, 1.0);
        let rx0 = (cx - mw * 0.5).clamp(0.0, 1.0);
        let ry0 = (cy - mh * 0.5).clamp(0.0, 1.0);
        let rx1 = (cx + mw * 0.5).clamp(0.0, 1.0);
        let ry1 = (cy + mh * 0.5).clamp(0.0, 1.0);
        let iterations = params
            .get("iterations")
            .and_then(Value::as_u64)
            .map(|v| v as usize)
            .unwrap_or(36)
            .clamp(1, 120);
        let use_prev = params
            .get("use_prev_patch")
            .and_then(Value::as_bool)
            .unwrap_or(true);
        let temporal_weight = if use_prev {
            get_f32(params, "temporal_weight", 0.65).clamp(0.0, 1.0)
        } else {
            0.0
        };
        Self {
            shape,
            rx0,
            ry0,
            rx1,
            ry1,
            iterations,
            temporal_weight,
            feather: get_f32(params, "feather", 0.18).clamp(0.0, 0.8),
            strength: get_f32(params, "strength", 1.0).clamp(0.0, 1.0),
            isophote_k: get_f32(params, "edge_preserve", 12.0).clamp(0.0, 80.0),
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

fn frame_len_valid(frame: &HollywoodFrame) -> bool {
    let Some(px) = (frame.width as usize).checked_mul(frame.height as usize) else {
        return false;
    };
    let Some(len) = px.checked_mul(4) else {
        return false;
    };
    frame.width > 0 && frame.height > 0 && frame.rgba.len() >= len
}

fn sanitize(v: f32) -> f32 {
    if v.is_finite() {
        v.clamp(0.0, 1.0)
    } else {
        0.0
    }
}

fn luma(px: [f32; 4]) -> f32 {
    0.2126 * px[0] + 0.7152 * px[1] + 0.0722 * px[2]
}

pub fn spec() -> HollywoodPowerSpec {
    HollywoodPowerSpec {
        id: "clean_plate",
        number: 11,
        name: "Clean Plate & Object Removal",
        category: "cleanup",
        summary: "Removes masked objects via anisotropic harmonic/isophote diffusion inpainting seeded with illumination-matched temporal patch cloning from the previous frame.",
        pro_equivalent: "After Effects Content-Aware Fill / Nuke Inpaint",
        params_schema: json!({
            "type": "object",
            "properties": {
                "mask_shape": { "type": "string", "enum": ["ellipse", "rect"], "default": "ellipse" },
                "mask_x": { "type": "number", "minimum": 0.0, "maximum": 1.0, "default": 0.5 },
                "mask_y": { "type": "number", "minimum": 0.0, "maximum": 1.0, "default": 0.5 },
                "mask_w": { "type": "number", "minimum": 0.01, "maximum": 1.0, "default": 0.24 },
                "mask_h": { "type": "number", "minimum": 0.01, "maximum": 1.0, "default": 0.24 },
                "iterations": { "type": "integer", "minimum": 1, "maximum": 120, "default": 36 },
                "use_prev_patch": { "type": "boolean", "default": true },
                "temporal_weight": { "type": "number", "minimum": 0.0, "maximum": 1.0, "default": 0.65 },
                "feather": { "type": "number", "minimum": 0.0, "maximum": 0.8, "default": 0.18 },
                "edge_preserve": { "type": "number", "minimum": 0.0, "maximum": 80.0, "default": 12.0 },
                "strength": { "type": "number", "minimum": 0.0, "maximum": 1.0, "default": 1.0 }
            }
        }),
    }
}

fn mask_value(u: f32, v: f32, cfg: &CleanPlateConfig) -> f32 {
    let cx = (cfg.rx0 + cfg.rx1) * 0.5;
    let cy = (cfg.ry0 + cfg.ry1) * 0.5;
    let hw = ((cfg.rx1 - cfg.rx0) * 0.5).max(1e-4);
    let hh = ((cfg.ry1 - cfg.ry0) * 0.5).max(1e-4);
    let dist = match cfg.shape {
        MaskShape::Ellipse => {
            let dx = (u - cx) / hw;
            let dy = (v - cy) / hh;
            (dx * dx + dy * dy).sqrt()
        }
        MaskShape::Rect => {
            let dx = ((u - cx) / hw).abs();
            let dy = ((v - cy) / hh).abs();
            dx.max(dy)
        }
    };
    if dist >= 1.0 {
        return 0.0;
    }
    let inner = (1.0 - cfg.feather).max(0.0);
    if dist <= inner || cfg.feather <= 1e-4 {
        1.0
    } else {
        let t = ((1.0 - dist) / (1.0 - inner)).clamp(0.0, 1.0);
        t * t * (3.0 - 2.0 * t)
    }
}

fn build_mask(w: u32, h: u32, cfg: &CleanPlateConfig) -> (Vec<f32>, usize) {
    let mut mask = vec![0.0f32; (w as usize) * (h as usize)];
    let inv_w = 1.0 / (w.max(1) as f32);
    let inv_h = 1.0 / (h.max(1) as f32);
    mask.par_chunks_mut(w as usize)
        .enumerate()
        .for_each(|(y, row)| {
            let v = (y as f32 + 0.5) * inv_h;
            for (x, slot) in row.iter_mut().enumerate() {
                let u = (x as f32 + 0.5) * inv_w;
                *slot = mask_value(u, v, cfg);
            }
        });
    let count = mask.iter().filter(|&&m| m > 0.05).count();
    (mask, count)
}

fn estimate_border_gain(cur: &HollywoodFrame, prev: &HollywoodFrame, mask: &[f32]) -> [f32; 3] {
    let w = cur.width as usize;
    let h = cur.height as usize;
    let mut sum_c = [0.0f64; 3];
    let mut sum_p = [0.0f64; 3];
    let mut count = 0u64;
    for y in 0..h {
        for x in 0..w {
            let idx = y * w + x;
            let m = mask.get(idx).copied().unwrap_or(0.0);
            if m > 0.02 {
                continue;
            }
            let base = idx * 4;
            if base + 2 < cur.rgba.len() && base + 2 < prev.rgba.len() {
                for c in 0..3 {
                    sum_c[c] += f64::from(sanitize(cur.rgba[base + c]));
                    sum_p[c] += f64::from(sanitize(prev.rgba[base + c]));
                }
                count += 1;
            }
        }
    }
    if count == 0 {
        return [1.0, 1.0, 1.0];
    }
    let mut gain = [1.0f32; 3];
    for c in 0..3 {
        let mc = sum_c[c] / count as f64;
        let mp = sum_p[c] / count as f64;
        gain[c] = if mp > 1e-3 {
            (mc / mp).clamp(0.5, 2.0) as f32
        } else {
            1.0
        };
    }
    gain
}

fn seed_boundary_average(buf: &mut [f32], w: usize, h: usize, mask: &[f32]) {
    let mut sum = [0.0f64; 3];
    let mut n = 0u64;
    for y in 0..h {
        for x in 0..w {
            let i = y * w + x;
            if mask[i] <= 0.05 {
                let b = i * 4;
                sum[0] += f64::from(buf[b]);
                sum[1] += f64::from(buf[b + 1]);
                sum[2] += f64::from(buf[b + 2]);
                n += 1;
            }
        }
    }
    if n == 0 {
        return;
    }
    let avg = [
        (sum[0] / n as f64) as f32,
        (sum[1] / n as f64) as f32,
        (sum[2] / n as f64) as f32,
    ];
    for (i, &m) in mask.iter().enumerate() {
        if m > 0.05 {
            let b = i * 4;
            buf[b] = avg[0];
            buf[b + 1] = avg[1];
            buf[b + 2] = avg[2];
        }
    }
}

fn apply_temporal_seed(
    buf: &mut [f32],
    prev: &HollywoodFrame,
    mask: &[f32],
    gain: [f32; 3],
    weight: f32,
) {
    let w = prev.width as usize;
    let h = prev.height as usize;
    buf.par_chunks_mut(w * 4)
        .enumerate()
        .for_each(|(y, row)| {
            if y >= h {
                return;
            }
            for x in 0..w {
                let i = y * w + x;
                let m = mask[i];
                if m <= 0.05 {
                    continue;
                }
                let p = prev.pixel(x as u32, y as u32);
                let b = x * 4;
                for c in 0..3 {
                    let pv = sanitize(p[c] * gain[c]);
                    row[b + c] = row[b + c] * (1.0 - weight) + pv * weight;
                }
            }
        });
}

fn sample_buf(buf: &[f32], w: usize, h: usize, x: isize, y: isize) -> [f32; 4] {
    let cx = x.clamp(0, (w as isize) - 1) as usize;
    let cy = y.clamp(0, (h as isize) - 1) as usize;
    let b = (cy * w + cx) * 4;
    [buf[b], buf[b + 1], buf[b + 2], buf[b + 3]]
}

fn diffusion_step(src: &[f32], dst: &mut [f32], w: usize, h: usize, mask: &[f32], iso_k: f32) {
    const OFFSETS: [(isize, isize, f32); 8] = [
        (-1, 0, 1.0),
        (1, 0, 1.0),
        (0, -1, 1.0),
        (0, 1, 1.0),
        (-1, -1, 0.5),
        (1, -1, 0.5),
        (-1, 1, 0.5),
        (1, 1, 0.5),
    ];
    dst.par_chunks_mut(w * 4)
        .enumerate()
        .for_each(|(y, row)| {
            let yi = y as isize;
            for x in 0..w {
                let i = y * w + x;
                let b = x * 4;
                if mask[i] <= 0.05 {
                    let sb = i * 4;
                    row[b] = src[sb];
                    row[b + 1] = src[sb + 1];
                    row[b + 2] = src[sb + 2];
                    row[b + 3] = src[sb + 3];
                    continue;
                }
                let center = sample_buf(src, w, h, x as isize, yi);
                let cl = luma(center);
                let mut acc = [0.0f32; 3];
                let mut wsum = 0.0f32;
                for (dx, dy, base_w) in OFFSETS {
                    let nb = sample_buf(src, w, h, x as isize + dx, yi + dy);
                    let dl = luma(nb) - cl;
                    let wi = base_w / (1.0 + iso_k * dl * dl);
                    let ni = (yi + dy).clamp(0, h as isize - 1) as usize * w
                        + (x as isize + dx).clamp(0, w as isize - 1) as usize;
                    let known_boost = if mask[ni] <= 0.05 { 1.8 } else { 1.0 };
                    let wt = wi * known_boost;
                    acc[0] += nb[0] * wt;
                    acc[1] += nb[1] * wt;
                    acc[2] += nb[2] * wt;
                    wsum += wt;
                }
                if wsum > 1e-6 {
                    row[b] = sanitize(acc[0] / wsum);
                    row[b + 1] = sanitize(acc[1] / wsum);
                    row[b + 2] = sanitize(acc[2] / wsum);
                } else {
                    row[b] = center[0];
                    row[b + 1] = center[1];
                    row[b + 2] = center[2];
                }
                row[b + 3] = center[3];
            }
        });
}

fn downsample_cell(
    src: &[f32],
    mask: &[f32],
    w: usize,
    h: usize,
    cx: usize,
    cy: usize,
) -> ([f32; 4], f32) {
    let y0 = cy * 2;
    let y1 = (y0 + 2).min(h);
    let x0 = cx * 2;
    let x1 = (x0 + 2).min(w);
    let mut m_sum = 0.0f32;
    let mut m_n = 0.0f32;
    let mut known_acc = [0.0f32; 4];
    let mut known_n = 0.0f32;
    let mut all_acc = [0.0f32; 4];
    for y in y0..y1 {
        for x in x0..x1 {
            let i = y * w + x;
            let m = mask[i];
            let b = i * 4;
            m_sum += m;
            m_n += 1.0;
            for c in 0..4 {
                all_acc[c] += src[b + c];
            }
            if m <= 0.05 {
                for c in 0..4 {
                    known_acc[c] += src[b + c];
                }
                known_n += 1.0;
            }
        }
    }
    let avg_m = if m_n > 0.0 { m_sum / m_n } else { 0.0 };
    let px = if known_n > 0.0 {
        [
            sanitize(known_acc[0] / known_n),
            sanitize(known_acc[1] / known_n),
            sanitize(known_acc[2] / known_n),
            sanitize(known_acc[3] / known_n),
        ]
    } else if m_n > 0.0 {
        [
            sanitize(all_acc[0] / m_n),
            sanitize(all_acc[1] / m_n),
            sanitize(all_acc[2] / m_n),
            sanitize(all_acc[3] / m_n),
        ]
    } else {
        [0.0; 4]
    };
    (px, avg_m)
}

fn downsample_inpaint_level(
    src: &[f32],
    mask: &[f32],
    w: usize,
    h: usize,
) -> (Vec<f32>, Vec<f32>, usize, usize) {
    let cw = (w / 2).max(1);
    let ch = (h / 2).max(1);
    let mut cmask = vec![0.0f32; cw * ch];
    let mut cbuf = vec![0.0f32; cw * ch * 4];
    for cy in 0..ch {
        for cx in 0..cw {
            let (px, avg_m) = downsample_cell(src, mask, w, h, cx, cy);
            let ci = cy * cw + cx;
            cmask[ci] = avg_m;
            cbuf[ci * 4..ci * 4 + 4].copy_from_slice(&px);
        }
    }
    (cbuf, cmask, cw, ch)
}

fn upsample_coarse_seed(
    coarse: &[f32],
    cw: usize,
    ch: usize,
    dst: &mut [f32],
    w: usize,
    h: usize,
    mask: &[f32],
) {
    let sx = cw as f32 / w.max(1) as f32;
    let sy = ch as f32 / h.max(1) as f32;
    let max_cx = cw.saturating_sub(1);
    let max_cy = ch.saturating_sub(1);
    dst.par_chunks_mut(w * 4)
        .enumerate()
        .for_each(|(y, row)| {
            let fy = ((y as f32 + 0.5) * sy - 0.5).clamp(0.0, max_cy as f32);
            let y0 = fy.floor() as usize;
            let y1 = (y0 + 1).min(max_cy);
            let ty = fy - y0 as f32;
            for x in 0..w {
                let i = y * w + x;
                if mask[i] <= 0.05 {
                    continue;
                }
                let fx = ((x as f32 + 0.5) * sx - 0.5).clamp(0.0, max_cx as f32);
                let x0 = fx.floor() as usize;
                let x1 = (x0 + 1).min(max_cx);
                let tx = fx - x0 as f32;
                let b00 = (y0 * cw + x0) * 4;
                let b10 = (y0 * cw + x1) * 4;
                let b01 = (y1 * cw + x0) * 4;
                let b11 = (y1 * cw + x1) * 4;
                let b = x * 4;
                for c in 0..3 {
                    let top = coarse[b00 + c] * (1.0 - tx) + coarse[b10 + c] * tx;
                    let bot = coarse[b01 + c] * (1.0 - tx) + coarse[b11 + c] * tx;
                    row[b + c] = sanitize(top * (1.0 - ty) + bot * ty);
                }
            }
        });
}

fn run_diffusion_iters(
    buf_a: &mut Vec<f32>,
    w: usize,
    h: usize,
    mask: &[f32],
    iso_k: f32,
    iters: usize,
) {
    if iters == 0 {
        return;
    }
    let mut buf_b = buf_a.clone();
    for iter in 0..iters {
        if iter % 2 == 0 {
            diffusion_step(buf_a, &mut buf_b, w, h, mask, iso_k);
        } else {
            diffusion_step(&buf_b, buf_a, w, h, mask, iso_k);
        }
    }
    if iters % 2 == 1 {
        std::mem::swap(buf_a, &mut buf_b);
    }
}

fn composite_result(frame: &mut HollywoodFrame, filled: &[f32], mask: &[f32], strength: f32) -> f64 {
    let w = frame.width as usize;
    let total_delta = frame
        .rgba
        .par_chunks_mut(w * 4)
        .enumerate()
        .map(|(y, row)| {
            let mut dsum = 0.0f64;
            for x in 0..w {
                let i = y * w + x;
                let alpha = (mask[i] * strength).clamp(0.0, 1.0);
                if alpha <= 0.0 {
                    continue;
                }
                let b = x * 4;
                let fb = i * 4;
                for c in 0..3 {
                    let orig = sanitize(row[b + c]);
                    let next = sanitize(orig * (1.0 - alpha) + filled[fb + c] * alpha);
                    dsum += f64::from((next - orig).abs());
                    row[b + c] = next;
                }
            }
            dsum
        })
        .sum::<f64>();
    total_delta
}

pub fn apply_json(
    params: &Value,
    frame: &mut HollywoodFrame,
    prev: Option<&HollywoodFrame>,
) -> Result<HollywoodExecutionReport, String> {
    if !frame_len_valid(frame) {
        return Ok(HollywoodExecutionReport {
            power_id: "clean_plate".to_string(),
            applied: false,
            width: frame.width,
            height: frame.height,
            metrics: json!({ "reason": "empty_or_invalid_frame" }),
            summary: "Skipped clean_plate on empty frame.".to_string(),
        });
    }
    let cfg = CleanPlateConfig::from_json(params);
    let w = frame.width as usize;
    let h = frame.height as usize;
    let px_count = w * h;
    let (mask, masked_pixels) = build_mask(frame.width, frame.height, &cfg);
    if masked_pixels == 0 {
        return Ok(HollywoodExecutionReport {
            power_id: "clean_plate".to_string(),
            applied: false,
            width: frame.width,
            height: frame.height,
            metrics: json!({ "masked_pixels": 0 }),
            summary: "Clean plate mask covered zero pixels.".to_string(),
        });
    }

    let mut work_a = frame.rgba[..px_count * 4].to_vec();
    for v in &mut work_a {
        *v = sanitize(*v);
    }
    seed_boundary_average(&mut work_a, w, h, &mask);

    let mut used_prev_patch = false;
    let mut temporal_gain = [1.0f32; 3];
    if cfg.temporal_weight > 0.0
        && let Some(pf) = prev
        && pf.width == frame.width
        && pf.height == frame.height
        && frame_len_valid(pf)
    {
        temporal_gain = estimate_border_gain(frame, pf, &mask);
        apply_temporal_seed(&mut work_a, pf, &mask, temporal_gain, cfg.temporal_weight);
        used_prev_patch = true;
    }

    let (pyramid_levels, coarse_iters, fine_iters) = if w >= 8 && h >= 8 {
        let (mut cbuf, cmask, cw, ch) = downsample_inpaint_level(&work_a, &mask, w, h);
        let c_iters = cfg.iterations.clamp(8, 60);
        run_diffusion_iters(&mut cbuf, cw, ch, &cmask, cfg.isophote_k, c_iters);
        upsample_coarse_seed(&cbuf, cw, ch, &mut work_a, w, h, &mask);
        let f_iters = (cfg.iterations / 2).max(8);
        run_diffusion_iters(&mut work_a, w, h, &mask, cfg.isophote_k, f_iters);
        (2usize, c_iters, f_iters)
    } else {
        run_diffusion_iters(&mut work_a, w, h, &mask, cfg.isophote_k, cfg.iterations);
        (1usize, 0usize, cfg.iterations)
    };
    let delta_sum = composite_result(frame, &work_a, &mask, cfg.strength);
    let mean_delta = delta_sum / (masked_pixels.max(1) as f64 * 3.0);

    Ok(HollywoodExecutionReport {
        power_id: "clean_plate".to_string(),
        applied: true,
        width: frame.width,
        height: frame.height,
        metrics: json!({
            "masked_pixels": masked_pixels,
            "masked_fraction": masked_pixels as f64 / px_count as f64,
            "iterations": cfg.iterations,
            "pyramid_levels": pyramid_levels,
            "coarse_iterations": coarse_iters,
            "fine_iterations": fine_iters,
            "used_prev_patch": used_prev_patch,
            "temporal_gain": temporal_gain,
            "mean_delta_rgb": mean_delta
        }),
        summary: format!(
            "Removed {masked_pixels} masked pixels via {pyramid_levels}-level pyramid diffusion (coarse={coarse_iters}, fine={fine_iters}, prev_patch={used_prev_patch})."
        ),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clean_plate_removes_bright_spot_smoothly() {
        let mut frame = HollywoodFrame::new_filled(40, 32, [0.2, 0.4, 0.6, 1.0]);
        for y in 12..20 {
            for x in 16..24 {
                frame.set_pixel(x, y, [1.0, 0.0, 0.0, 1.0]);
            }
        }
        let params = json!({
            "mask_x": 0.5, "mask_y": 0.5, "mask_w": 0.3, "mask_h": 0.35,
            "mask_shape": "rect", "iterations": 48, "use_prev_patch": false
        });
        let report = apply_json(&params, &mut frame, None).expect("clean_plate ok");
        assert!(report.applied);
        assert_eq!(report.metrics["pyramid_levels"], json!(2));
        let center = frame.pixel(20, 16);
        assert!(center[0] < 0.35, "red artifact should be filled: {center:?}");
        assert!(center[2] > 0.45, "blue background should bleed in: {center:?}");
        assert!(frame.rgba.iter().all(|v| v.is_finite()));
    }

    #[test]
    fn clean_plate_uses_prev_frame_patch_clone() {
        let prev = HollywoodFrame::new_filled(32, 32, [0.1, 0.7, 0.3, 1.0]);
        let mut cur = prev.clone();
        for y in 12..20 {
            for x in 12..20 {
                cur.set_pixel(x, y, [0.95, 0.95, 0.95, 1.0]);
            }
        }
        let params = json!({
            "mask_w": 0.35, "mask_h": 0.35, "temporal_weight": 0.9, "iterations": 12
        });
        let report = apply_json(&params, &mut cur, Some(&prev)).expect("clean_plate prev ok");
        assert!(report.applied);
        assert_eq!(report.metrics["used_prev_patch"], json!(true));
        let p = cur.pixel(16, 16);
        assert!((p[1] - 0.7).abs() < 0.12, "should match prev green: {p:?}");
    }
}
