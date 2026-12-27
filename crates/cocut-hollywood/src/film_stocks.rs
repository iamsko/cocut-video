#![forbid(unsafe_code)]

use crate::{HollywoodExecutionReport, HollywoodFrame, HollywoodPowerSpec};
use rayon::iter::{IndexedParallelIterator, ParallelIterator};
use rayon::slice::ParallelSliceMut;
use serde_json::{Value, json};

#[derive(Clone, Copy, Debug)]
struct StockProfile {
    id: &'static str,
    dye_matrix: [[f32; 3]; 3],
    shadow_tint: [f32; 3],
    highlight_tint: [f32; 3],
    halation_tint: [f32; 3],
    halation_thresh: f32,
    halation_radius: usize,
    contrast: f32,
    toe_lift: f32,
    saturation: f32,
    halation_default: f32,
    grain_default: f32,
    breath_amp: f32,
}

const KODAK_2383: StockProfile = StockProfile {
    id: "kodak_2383",
    dye_matrix: [
        [1.08, -0.05, -0.03],
        [-0.03, 1.02, 0.01],
        [-0.06, 0.04, 1.02],
    ],
    shadow_tint: [-0.018, 0.012, 0.025],
    highlight_tint: [0.028, 0.012, -0.016],
    halation_tint: [0.52, 0.14, 0.03],
    halation_thresh: 0.72,
    halation_radius: 4,
    contrast: 1.18,
    toe_lift: 0.02,
    saturation: 1.08,
    halation_default: 0.25,
    grain_default: 0.035,
    breath_amp: 0.012,
};

const VISION3_500T: StockProfile = StockProfile {
    id: "vision3_500t",
    dye_matrix: [
        [1.03, -0.02, -0.01],
        [-0.02, 1.01, 0.01],
        [0.01, 0.02, 1.04],
    ],
    shadow_tint: [-0.012, 0.004, 0.032],
    highlight_tint: [0.018, 0.006, -0.010],
    halation_tint: [0.56, 0.15, 0.03],
    halation_thresh: 0.69,
    halation_radius: 5,
    contrast: 1.08,
    toe_lift: 0.032,
    saturation: 0.96,
    halation_default: 0.35,
    grain_default: 0.055,
    breath_amp: 0.014,
};

const CINESTILL_800T: StockProfile = StockProfile {
    id: "cinestill_800t",
    dye_matrix: [
        [1.06, -0.02, -0.04],
        [-0.03, 1.02, 0.01],
        [-0.02, 0.04, 1.08],
    ],
    shadow_tint: [-0.024, 0.012, 0.042],
    highlight_tint: [0.034, 0.008, -0.022],
    halation_tint: [0.88, 0.19, 0.02],
    halation_thresh: 0.58,
    halation_radius: 7,
    contrast: 1.14,
    toe_lift: 0.028,
    saturation: 1.06,
    halation_default: 0.72,
    grain_default: 0.048,
    breath_amp: 0.015,
};

const FUJI_3513: StockProfile = StockProfile {
    id: "fuji_3513",
    dye_matrix: [
        [1.01, 0.02, -0.03],
        [-0.02, 1.05, -0.03],
        [-0.01, 0.04, 1.01],
    ],
    shadow_tint: [-0.015, 0.022, 0.012],
    highlight_tint: [0.014, 0.016, -0.008],
    halation_tint: [0.46, 0.12, 0.03],
    halation_thresh: 0.74,
    halation_radius: 3,
    contrast: 1.12,
    toe_lift: 0.026,
    saturation: 0.94,
    halation_default: 0.20,
    grain_default: 0.03,
    breath_amp: 0.01,
};

const SUPER8: StockProfile = StockProfile {
    id: "super8",
    dye_matrix: [
        [1.10, 0.04, -0.10],
        [-0.01, 1.02, -0.02],
        [-0.08, 0.02, 0.96],
    ],
    shadow_tint: [0.012, 0.008, -0.015],
    highlight_tint: [0.045, 0.024, -0.032],
    halation_tint: [0.64, 0.20, 0.04],
    halation_thresh: 0.64,
    halation_radius: 6,
    contrast: 1.06,
    toe_lift: 0.055,
    saturation: 1.12,
    halation_default: 0.45,
    grain_default: 0.085,
    breath_amp: 0.032,
};

const EKTACHROME: StockProfile = StockProfile {
    id: "ektachrome",
    dye_matrix: [
        [1.06, -0.04, -0.02],
        [-0.03, 1.06, -0.03],
        [-0.02, -0.02, 1.12],
    ],
    shadow_tint: [-0.015, -0.005, 0.028],
    highlight_tint: [0.008, 0.004, 0.012],
    halation_tint: [0.42, 0.11, 0.04],
    halation_thresh: 0.76,
    halation_radius: 3,
    contrast: 1.28,
    toe_lift: 0.005,
    saturation: 1.24,
    halation_default: 0.18,
    grain_default: 0.025,
    breath_amp: 0.008,
};

fn stock_by_name(name: &str) -> StockProfile {
    match name.to_ascii_lowercase().as_str() {
        "vision3_500t" | "500t" => VISION3_500T,
        "cinestill_800t" | "cinestill" | "800t" => CINESTILL_800T,
        "fuji_3513" | "fuji" => FUJI_3513,
        "super8" | "super_8" => SUPER8,
        "ektachrome" | "slide" => EKTACHROME,
        _ => KODAK_2383,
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
        id: "film_stocks",
        number: 14,
        name: "Photochemical Film Stocks",
        category: "color",
        summary: "Applies subtractive CMY dye density crosstalk, H&D S-curve shoulder roll-off, red-layer halation bleed, deterministic film-breath micro-drift, and luma-zoned organic grain.",
        pro_equivalent: "Dehancer / FilmConvert / Kodak 2383 Print Emulation",
        params_schema: json!({
            "type": "object",
            "properties": {
                "stock": { "type": "string", "enum": ["kodak_2383", "vision3_500t", "cinestill_800t", "fuji_3513", "super8", "ektachrome"], "default": "kodak_2383" },
                "strength": { "type": "number", "minimum": 0.0, "maximum": 1.0, "default": 1.0 },
                "halation": { "type": "number", "minimum": 0.0, "maximum": 1.0, "default": 0.25 },
                "grain": { "type": "number", "minimum": 0.0, "maximum": 0.3, "default": 0.035 },
                "film_breath": { "type": "number", "minimum": 0.0, "maximum": 1.0, "default": 0.5 },
                "frame_index": { "type": "integer", "minimum": 0, "default": 0 }
            }
        }),
    }
}

fn hash_noise(x: u32, y: u32, seed: u32) -> f32 {
    let mut h = x
        .wrapping_mul(374_761_393)
        .wrapping_add(y.wrapping_mul(668_265_263))
        .wrapping_add(seed.wrapping_mul(1_442_695_041));
    h = (h ^ (h >> 13)).wrapping_mul(1_274_126_177);
    h ^= h >> 16;
    (h as f32 / u32::MAX as f32) * 2.0 - 1.0
}

fn s_curve(v: f32, contrast: f32, toe_lift: f32) -> f32 {
    let x = v.clamp(0.0, 1.0);
    let centered = (x - 0.5) * contrast;
    let shaped = 0.5 + 0.5 * (centered * 2.0).tanh() / contrast.max(0.5).tanh();
    (toe_lift + shaped * (1.0 - toe_lift * 1.15)).clamp(0.0, 1.0)
}

fn compute_halation_buffer(frame: &HollywoodFrame, stock: StockProfile) -> (Vec<f32>, usize) {
    let w = frame.width as usize;
    let h = frame.height as usize;
    let mut bright_rgba = vec![0.0f32; w * h * 4];
    let thresh = stock.halation_thresh;
    let span = (1.0 - thresh).max(0.05);
    let bright_count = bright_rgba
        .par_chunks_mut(w * 4)
        .enumerate()
        .map(|(y, row)| {
            let mut c = 0usize;
            for x in 0..w {
                let p = frame.pixel(x as u32, y as u32);
                let r = sanitize(p[0]);
                let g = sanitize(p[1]);
                let b = sanitize(p[2]);
                let l = 0.2126 * r + 0.7152 * g + 0.0722 * b;
                let excess = ((l.max(r * 0.92) - thresh) / span).clamp(0.0, 1.0);
                let base = x * 4;
                row[base] = excess;
                row[base + 1] = excess * (0.65 + 0.35 * r);
                row[base + 2] = excess * 0.5;
                row[base + 3] = 1.0;
                if excess > 0.05 {
                    c += 1;
                }
            }
            c
        })
        .sum::<usize>();

    let r_tight = stock.halation_radius.max(2);
    let r_wide = r_tight.saturating_mul(2).min(24);
    let tight = crate::separable_box_blur_rgba(&bright_rgba, frame.width, frame.height, r_tight);
    let wide = crate::separable_box_blur_rgba(&bright_rgba, frame.width, frame.height, r_wide);

    let mut out = vec![0.0f32; w * h];
    out.par_chunks_mut(w).enumerate().for_each(|(y, row)| {
        for (x, slot) in row.iter_mut().enumerate() {
            let base = (y * w + x) * 4;
            let t_v = tight.get(base).copied().unwrap_or(0.0);
            let w_v = wide.get(base).copied().unwrap_or(0.0);
            *slot = sanitize(t_v * 0.58 + w_v * 0.42);
        }
    });
    (out, bright_count)
}

fn mean_luma_safe(frame: &HollywoodFrame) -> f32 {
    let px = (frame.width as usize).saturating_mul(frame.height as usize);
    if px == 0 || frame.rgba.len() < px * 4 {
        return 0.0;
    }
    let mut total = 0.0f64;
    for i in 0..px {
        let b = i * 4;
        total += f64::from(
            0.2126 * sanitize(frame.rgba[b])
                + 0.7152 * sanitize(frame.rgba[b + 1])
                + 0.0722 * sanitize(frame.rgba[b + 2]),
        );
    }
    (total / px as f64) as f32
}

fn apply_pixel_stock(
    orig: [f32; 3],
    stock: StockProfile,
    breath_gain: f32,
    halo: f32,
    halo_amt: f32,
    grain_val: f32,
) -> [f32; 3] {
    let r0 = sanitize(orig[0] * breath_gain);
    let g0 = sanitize(orig[1] * breath_gain);
    let b0 = sanitize(orig[2] * breath_gain);
    // Subtractive CMY-density crosstalk in linear optical space
    let m = &stock.dye_matrix;
    let mut c = [
        (m[0][0] * r0 + m[0][1] * g0 + m[0][2] * b0).clamp(0.0, 1.2),
        (m[1][0] * r0 + m[1][1] * g0 + m[1][2] * b0).clamp(0.0, 1.2),
        (m[2][0] * r0 + m[2][1] * g0 + m[2][2] * b0).clamp(0.0, 1.2),
    ];
    for ch in &mut c {
        *ch = s_curve(*ch, stock.contrast, stock.toe_lift);
    }
    let l = 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2];
    let shadow_w = (1.0 - l).clamp(0.0, 1.0).powi(2);
    let hi_w = l.clamp(0.0, 1.0).powi(2);
    for ch in 0..3 {
        let sat = l + (c[ch] - l) * stock.saturation;
        c[ch] = sat + stock.shadow_tint[ch] * shadow_w + stock.highlight_tint[ch] * hi_w;
    }
    // Red-layer halation bleed tuned per stock (strongest in CineStill 800T remjet-free base)
    let h_str = halo * halo_amt;
    c[0] += h_str * stock.halation_tint[0];
    c[1] += h_str * stock.halation_tint[1];
    c[2] += h_str * stock.halation_tint[2];
    // Luma-zoned grain peaks in shadows/midtones, tapers in highlights
    let zone = (1.0 - l * 0.82).clamp(0.15, 1.0);
    let g = grain_val * zone;
    [sanitize(c[0] + g), sanitize(c[1] + g), sanitize(c[2] + g)]
}

pub fn apply_json(
    params: &Value,
    frame: &mut HollywoodFrame,
    _prev: Option<&HollywoodFrame>,
) -> Result<HollywoodExecutionReport, String> {
    if !frame_valid(frame) {
        return Ok(HollywoodExecutionReport {
            power_id: "film_stocks".to_string(),
            applied: false,
            width: frame.width,
            height: frame.height,
            metrics: json!({ "reason": "empty_or_invalid_frame" }),
            summary: "Skipped film_stocks on empty frame.".to_string(),
        });
    }
    let stock_name = params
        .get("stock")
        .and_then(Value::as_str)
        .unwrap_or("kodak_2383");
    let stock = stock_by_name(stock_name);
    let strength = get_f32(params, "strength", 1.0).clamp(0.0, 1.0);
    let halo_amt = get_f32(params, "halation", stock.halation_default).clamp(0.0, 1.0);
    let grain_amt = get_f32(params, "grain", stock.grain_default).clamp(0.0, 0.3);
    let breath_scale = get_f32(params, "film_breath", 0.5).clamp(0.0, 1.0);
    let frame_idx = params
        .get("frame_index")
        .and_then(Value::as_u64)
        .unwrap_or(0) as u32;

    let mean_before = mean_luma_safe(frame);
    let (halation, halation_pixels) = compute_halation_buffer(frame, stock);
    let breath_ev = stock.breath_amp
        * breath_scale
        * ((frame_idx as f32 * 0.37).sin() * 0.7 + (frame_idx as f32 * 0.13).cos() * 0.3);
    let breath_gain = 2.0f32.powf(breath_ev);
    let w = frame.width as usize;

    frame
        .rgba
        .par_chunks_mut(w * 4)
        .enumerate()
        .for_each(|(y, row)| {
            for x in 0..w {
                let b = x * 4;
                let orig = [sanitize(row[b]), sanitize(row[b + 1]), sanitize(row[b + 2])];
                let n = hash_noise(x as u32, y as u32, frame_idx.wrapping_add(17)) * grain_amt;
                let halo = halation[y * w + x];
                let graded = apply_pixel_stock(orig, stock, breath_gain, halo, halo_amt, n);
                row[b] = sanitize(orig[0] * (1.0 - strength) + graded[0] * strength);
                row[b + 1] = sanitize(orig[1] * (1.0 - strength) + graded[1] * strength);
                row[b + 2] = sanitize(orig[2] * (1.0 - strength) + graded[2] * strength);
            }
        });
    let mean_after = mean_luma_safe(frame);

    Ok(HollywoodExecutionReport {
        power_id: "film_stocks".to_string(),
        applied: true,
        width: frame.width,
        height: frame.height,
        metrics: json!({
            "stock": stock.id,
            "halation_pixels": halation_pixels,
            "breath_exposure_ev": breath_ev,
            "grain_amount": grain_amt,
            "mean_luma_before": mean_before,
            "mean_luma_after": mean_after
        }),
        summary: format!(
            "Applied {} photochemical stock (halation_px={halation_pixels}, breath_ev={breath_ev:.4}).",
            stock.id
        ),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn film_stocks_transform_all_named_stocks_finitely() {
        for stock in [
            "kodak_2383",
            "vision3_500t",
            "cinestill_800t",
            "fuji_3513",
            "super8",
            "ektachrome",
        ] {
            let mut frame = HollywoodFrame::new_filled(24, 24, [0.4, 0.45, 0.5, 1.0]);
            frame.set_pixel(12, 12, [1.0, 0.98, 0.95, 1.0]);
            let orig = frame.rgba.clone();
            let report = apply_json(&json!({ "stock": stock, "frame_index": 5 }), &mut frame, None)
                .expect("stock ok");
            assert!(report.applied);
            assert_eq!(report.metrics["stock"], json!(stock));
            assert_ne!(frame.rgba, orig);
            assert!(frame.rgba.iter().all(|v| v.is_finite()));
        }
    }

    #[test]
    fn cinestill_800t_creates_red_tungsten_halation() {
        let mut frame = HollywoodFrame::new_filled(32, 32, [0.12, 0.14, 0.18, 1.0]);
        for y in 14..18u32 {
            for x in 14..18u32 {
                frame.set_pixel(x, y, [1.0, 0.98, 0.95, 1.0]);
            }
        }
        let report = apply_json(&json!({ "stock": "cinestill_800t", "grain": 0.0 }), &mut frame, None)
            .expect("cinestill ok");
        assert!(report.applied);
        let halo_px = frame.pixel(19, 16);
        let far_px = frame.pixel(2, 2);
        assert!(halo_px[0] > far_px[0] + 0.02, "expected red halation halo: {halo_px:?} vs {far_px:?}");
    }
}
