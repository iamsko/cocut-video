//! Power #4: Optical film emulation — anamorphic horizontal highlight flares,
//! ACES filmic highlight roll-off, skin-tone hue protection, red-layer halation,
//! gate weave, and radial chromatic edge fringing.

use crate::{
    HollywoodExecutionReport, HollywoodFrame, HollywoodPowerSpec, clamp01, has_valid_buffer,
    horizontal_box_blur_rgba, json_f32, lerp, luma, sanitize, separable_box_blur_rgba,
    skipped_report, smoothstep,
};
use rayon::iter::{IndexedParallelIterator, ParallelIterator};
use rayon::slice::ParallelSliceMut;
use serde_json::json;

struct OpticalFilmParams {
    flare_threshold: f32,
    flare_strength: f32,
    flare_warmth: f32,
    halation: f32,
    chromatic_aberration: f32,
    gate_weave: f32,
    aces_strength: f32,
    skin_protect: f32,
    time_s: f32,
}

impl OpticalFilmParams {
    fn from_json(params: &serde_json::Value) -> Self {
        Self {
            flare_threshold: json_f32(params, "flare_threshold", 0.72, 0.1, 1.0),
            flare_strength: json_f32(params, "flare_strength", 0.55, 0.0, 2.0),
            flare_warmth: json_f32(params, "flare_warmth", 0.25, 0.0, 1.0),
            halation: json_f32(params, "halation", 0.38, 0.0, 1.5),
            chromatic_aberration: json_f32(params, "chromatic_aberration", 0.35, 0.0, 2.0),
            gate_weave: json_f32(params, "gate_weave", 0.25, 0.0, 2.0),
            aces_strength: json_f32(params, "aces_strength", 0.85, 0.0, 1.0),
            skin_protect: json_f32(params, "skin_protect", 0.75, 0.0, 1.0),
            time_s: json_f32(params, "time_s", 0.0, 0.0, 10_000.0),
        }
    }
}

/// Returns the catalog specification for `optical_film`.
#[must_use]
pub fn spec() -> HollywoodPowerSpec {
    HollywoodPowerSpec {
        id: "optical_film",
        number: 4,
        name: "Optical Film & Anamorphic Flare",
        category: "optical",
        summary: "Horizontal blue/gold anamorphic highlight streaks reacting to bright pixels, ACES filmic roll-off, skin-tone hue protection, red-layer halation, gate weave, and radial chromatic fringing.",
        pro_equivalent: "Optical Flares + Dehancer Halation + ACES",
        params_schema: json!({
            "type": "object",
            "properties": {
                "flare_threshold": { "type": "number", "minimum": 0.1, "maximum": 1.0, "default": 0.72 },
                "flare_strength": { "type": "number", "minimum": 0.0, "maximum": 2.0, "default": 0.55 },
                "flare_warmth": { "type": "number", "minimum": 0.0, "maximum": 1.0, "default": 0.25 },
                "halation": { "type": "number", "minimum": 0.0, "maximum": 1.5, "default": 0.38 },
                "chromatic_aberration": { "type": "number", "minimum": 0.0, "maximum": 2.0, "default": 0.35 },
                "gate_weave": { "type": "number", "minimum": 0.0, "maximum": 2.0, "default": 0.25 },
                "aces_strength": { "type": "number", "minimum": 0.0, "maximum": 1.0, "default": 0.85 },
                "skin_protect": { "type": "number", "minimum": 0.0, "maximum": 1.0, "default": 0.75 },
                "time_s": { "type": "number", "minimum": 0.0, "maximum": 10000.0, "default": 0.0 }
            }
        }),
    }
}

fn aces_tonemap(x: f32) -> f32 {
    let v = sanitize(x).max(0.0);
    let num = v * (2.51 * v + 0.03);
    let den = v * (2.43 * v + 0.59) + 0.14;
    clamp01(num / den.max(1e-6))
}

fn skin_mask(px: [f32; 4]) -> f32 {
    let r = px[0];
    let g = px[1];
    let b = px[2];
    if r <= g || g <= b {
        return 0.0;
    }
    let rg = r - g;
    let gb = g - b;
    let y = luma(px);
    smoothstep(0.18, 0.35, y)
        * (1.0 - smoothstep(0.75, 0.95, y))
        * smoothstep(0.03, 0.12, rg)
        * smoothstep(0.01, 0.09, gb)
}

fn build_optical_buffers(
    src: &HollywoodFrame,
    cfg: &OpticalFilmParams,
) -> (Vec<f32>, Vec<f32>) {
    let w = src.width;
    let h = src.height;
    let total = (w as usize).saturating_mul(h as usize).saturating_mul(4);
    let need_streak = cfg.flare_strength > 0.001;
    let need_halation = cfg.halation > 0.001;

    if !need_streak && !need_halation {
        return (Vec::new(), Vec::new());
    }

    let row_floats = (w as usize).saturating_mul(4);
    let mut raw = vec![0.0_f32; total];
    raw.par_chunks_exact_mut(row_floats)
        .enumerate()
        .for_each(|(y_us, row)| {
            for x_us in 0..(w as usize) {
                let p = src.pixel(x_us as u32, y_us as u32);
                let lum = luma(p);
                let streak_l = if need_streak {
                    smoothstep(cfg.flare_threshold, 1.0, lum)
                } else {
                    0.0
                };
                let hal_r = if need_halation {
                    smoothstep(cfg.flare_threshold - 0.08, 1.0, lum) * p[0]
                } else {
                    0.0
                };
                let bloom_l = if need_halation {
                    smoothstep(cfg.flare_threshold, 1.0, lum) * lum
                } else {
                    0.0
                };
                let base = x_us.saturating_mul(4);
                if let Some(dst) = row.get_mut(base..base.saturating_add(4)) {
                    dst.copy_from_slice(&[hal_r, bloom_l, streak_l, 1.0]);
                }
            }
        });

    let streak_buf = if need_streak {
        let r_short = (w as usize / 18).clamp(2, 24);
        let r_long = (w as usize / 5).clamp(4, 96);
        let pass1 = horizontal_box_blur_rgba(&raw, w, h, r_short);
        let pass2 = horizontal_box_blur_rgba(&raw, w, h, r_long);
        let pass3 = horizontal_box_blur_rgba(&pass2, w, h, r_long);
        pass1
            .into_iter()
            .zip(pass3)
            .map(|(a, b)| sanitize(0.45 * a + 0.55 * b))
            .collect()
    } else {
        Vec::new()
    };

    let hal_buf = if need_halation {
        let r_sm = ((w.min(h) as usize) / 48).clamp(1, 6);
        let r_lg = ((w.min(h) as usize) / 14).clamp(3, 20);
        let blur_sm = separable_box_blur_rgba(&raw, w, h, r_sm);
        let blur_lg = separable_box_blur_rgba(&blur_sm, w, h, r_lg);
        blur_sm
            .into_iter()
            .zip(blur_lg)
            .map(|(a, b)| sanitize(0.55 * a + 0.45 * b))
            .collect()
    } else {
        Vec::new()
    };

    (streak_buf, hal_buf)
}

#[inline]
fn sample_channel(buf: &[f32], w: u32, h: u32, x: u32, y: u32, ch: usize) -> f32 {
    if buf.is_empty() || w == 0 || h == 0 {
        return 0.0;
    }
    let cx = x.min(w.saturating_sub(1)) as usize;
    let cy = y.min(h.saturating_sub(1)) as usize;
    let idx = cy
        .saturating_mul(w as usize)
        .saturating_add(cx)
        .saturating_mul(4)
        .saturating_add(ch);
    sanitize(buf.get(idx).copied().unwrap_or(0.0))
}

/// Applies O(1) multi-scale anamorphic flare streaks, ACES roll-off, red-layer halation,
/// optical bloom, gate weave, and radial chromatic edge fringing.
pub fn apply_json(
    params: &serde_json::Value,
    frame: &mut HollywoodFrame,
    _prev: Option<&HollywoodFrame>,
) -> Result<HollywoodExecutionReport, String> {
    if !has_valid_buffer(frame) {
        return Ok(skipped_report("optical_film", frame));
    }
    let cfg = OpticalFilmParams::from_json(params);
    let w = frame.width;
    let h = frame.height;
    let cx = 0.5 * w.saturating_sub(1) as f32;
    let cy = 0.5 * h.saturating_sub(1) as f32;
    let norm = cx.max(cy).max(1.0);
    let weave_x = (cfg.time_s * 11.7).sin() * 0.75 * cfg.gate_weave;
    let weave_y = (cfg.time_s * 9.3 + 1.1).cos() * 0.55 * cfg.gate_weave;
    let flare_color = [
        lerp(0.28, 1.0, cfg.flare_warmth),
        lerp(0.58, 0.80, cfg.flare_warmth),
        lerp(1.0, 0.34, cfg.flare_warmth),
    ];

    let src = frame.clone();
    let (streak_buf, hal_buf) = build_optical_buffers(&src, &cfg);
    let row_floats = (w as usize).saturating_mul(4);

    frame
        .rgba
        .par_chunks_exact_mut(row_floats)
        .enumerate()
        .for_each(|(y_usize, row)| {
            let yf = y_usize as f32 + weave_y;
            let sy_i = (y_usize as f32 + weave_y).round().clamp(0.0, h.saturating_sub(1) as f32) as u32;
            for x_usize in 0..(w as usize) {
                let xf = x_usize as f32 + weave_x;
                let sx_i = (x_usize as f32 + weave_x).round().clamp(0.0, w.saturating_sub(1) as f32) as u32;
                let dx = (xf - cx) / norm;
                let dy = (yf - cy) / norm;
                let radial = dx * dx + dy * dy;
                let shift = radial * cfg.chromatic_aberration * 2.2;

                let pr = src.sample_bilinear(xf + dx * shift, yf + dy * shift);
                let pg = src.sample_bilinear(xf, yf);
                let pb = src.sample_bilinear(xf - dx * shift, yf - dy * shift);
                let mut px = [pr[0], pg[1], pb[2], pg[3]];

                let streak = sample_channel(&streak_buf, w, h, sx_i, sy_i, 2) * cfg.flare_strength;
                let hal = sample_channel(&hal_buf, w, h, sx_i, sy_i, 0) * cfg.halation;
                let bloom = sample_channel(&hal_buf, w, h, sx_i, sy_i, 1) * cfg.halation * 0.25;
                px[0] += streak * flare_color[0] + hal * 0.90 + bloom;
                px[1] += streak * flare_color[1] + hal * 0.18 + bloom * 0.96;
                px[2] += streak * flare_color[2] + hal * 0.04 + bloom * 0.92;

                let protect = skin_mask(pg) * cfg.skin_protect;
                let out_r = lerp(aces_tonemap(px[0]), pg[0], protect * 0.55);
                let out_g = lerp(aces_tonemap(px[1]), pg[1], protect * 0.55);
                let out_b = lerp(aces_tonemap(px[2]), pg[2], protect * 0.55);

                let final_px = [
                    clamp01(lerp(px[0], out_r, cfg.aces_strength)),
                    clamp01(lerp(px[1], out_g, cfg.aces_strength)),
                    clamp01(lerp(px[2], out_b, cfg.aces_strength)),
                    clamp01(px[3]),
                ];
                let base = x_usize.saturating_mul(4);
                if let Some(dst) = row.get_mut(base..base.saturating_add(4)) {
                    dst.copy_from_slice(&final_px);
                }
            }
        });

    Ok(HollywoodExecutionReport {
        power_id: "optical_film".to_owned(),
        applied: true,
        width: w,
        height: h,
        metrics: json!({
            "flare_threshold": cfg.flare_threshold,
            "flare_strength": cfg.flare_strength,
            "halation": cfg.halation,
            "chromatic_aberration": cfg.chromatic_aberration,
            "weave_x": weave_x,
            "weave_y": weave_y,
            "blur_engine": "separable_sliding_window_o1"
        }),
        summary: format!(
            "Applied O(1) multi-scale anamorphic flare ({:.2}), halation/bloom ({:.2}), chromatic fringe ({:.2}), ACES roll-off ({:.2}).",
            cfg.flare_strength, cfg.halation, cfg.chromatic_aberration, cfg.aces_strength
        ),
    })
}

#[cfg(test)]
mod tests {
    use super::{apply_json, spec};
    use crate::HollywoodFrame;
    use serde_json::json;

    #[test]
    fn optical_film_creates_horizontal_flare_and_halation() {
        let mut frame = HollywoodFrame::new_filled(40, 24, [0.06, 0.08, 0.12, 1.0]);
        for y in 10..14 {
            for x in 18..22 {
                frame.set_pixel(x, y, [1.0, 0.98, 0.92, 1.0]);
            }
        }
        let neighbor_before = frame.pixel(8, 12);
        let report = apply_json(
            &json!({ "flare_strength": 1.1, "halation": 0.6, "chromatic_aberration": 0.8 }),
            &mut frame,
            None,
        )
        .expect("optical_film should succeed");
        assert!(report.applied);
        assert_eq!(spec().number, 4);
        assert!(frame.pixel(8, 12)[2] > neighbor_before[2]);
        assert!(frame.rgba.iter().all(|v| v.is_finite()));
    }
}
