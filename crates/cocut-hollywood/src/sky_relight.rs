#![forbid(unsafe_code)]

use crate::{HollywoodExecutionReport, HollywoodFrame, HollywoodPowerSpec};
use rayon::iter::{IndexedParallelIterator, ParallelIterator};
use rayon::slice::ParallelSliceMut;
use serde_json::{Value, json};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SkyStyle {
    Sunset,
    Storm,
    Gradient,
    Cosmos,
}

impl SkyStyle {
    fn from_str(s: &str) -> Self {
        match s.to_ascii_lowercase().as_str() {
            "storm" => Self::Storm,
            "gradient" => Self::Gradient,
            "cosmos" | "night" | "space" => Self::Cosmos,
            _ => Self::Sunset,
        }
    }

    fn as_str(self) -> &'static str {
        match self {
            Self::Sunset => "sunset",
            Self::Storm => "storm",
            Self::Gradient => "gradient",
            Self::Cosmos => "cosmos",
        }
    }

    fn ambient_tint(self) -> [f32; 3] {
        match self {
            Self::Sunset => [1.14, 0.94, 0.82],
            Self::Storm => [0.84, 0.92, 1.08],
            Self::Gradient => [0.95, 1.02, 1.08],
            Self::Cosmos => [0.76, 0.84, 1.18],
        }
    }
}

#[derive(Clone, Debug)]
struct SkyRelightConfig {
    style: SkyStyle,
    horizon_y: f32,
    luma_threshold: f32,
    light_wrap: f32,
    temp_match: f32,
    strength: f32,
}

impl SkyRelightConfig {
    fn from_json(params: &Value) -> Self {
        Self {
            style: SkyStyle::from_str(
                params
                    .get("style")
                    .and_then(Value::as_str)
                    .unwrap_or("sunset"),
            ),
            horizon_y: get_f32(params, "horizon_y", 0.58).clamp(0.15, 0.92),
            luma_threshold: get_f32(params, "luma_threshold", 0.36).clamp(0.05, 0.95),
            light_wrap: get_f32(params, "light_wrap", 0.45).clamp(0.0, 1.0),
            temp_match: get_f32(params, "temp_match", 0.38).clamp(0.0, 1.0),
            strength: get_f32(params, "strength", 0.92).clamp(0.0, 1.0),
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
        id: "sky_relight",
        number: 18,
        name: "Sky Replacement & Auto Rim Relight",
        category: "lighting",
        summary: "Segments upper-frame sky by vertical gradient, luma, and chroma, replaces it with procedural sunset/storm/gradient/cosmos atmospheres, and applies foreground rim light-wrap and temperature matching.",
        pro_equivalent: "Luminar Sky AI / DaVinci Resolve Sky Replacement & Relight",
        params_schema: json!({
            "type": "object",
            "properties": {
                "style": { "type": "string", "enum": ["sunset", "storm", "gradient", "cosmos"], "default": "sunset" },
                "horizon_y": { "type": "number", "minimum": 0.15, "maximum": 0.92, "default": 0.58 },
                "luma_threshold": { "type": "number", "minimum": 0.05, "maximum": 0.95, "default": 0.36 },
                "light_wrap": { "type": "number", "minimum": 0.0, "maximum": 1.0, "default": 0.45 },
                "temp_match": { "type": "number", "minimum": 0.0, "maximum": 1.0, "default": 0.38 },
                "strength": { "type": "number", "minimum": 0.0, "maximum": 1.0, "default": 0.92 }
            }
        }),
    }
}

fn hash2(x: i32, y: i32) -> f32 {
    let mut h = (x as u32)
        .wrapping_mul(374_761_393)
        .wrapping_add((y as u32).wrapping_mul(668_265_263));
    h = (h ^ (h >> 13)).wrapping_mul(1_274_126_177);
    h ^= h >> 16;
    h as f32 / u32::MAX as f32
}

fn value_noise(x: f32, y: f32) -> f32 {
    let xi = x.floor() as i32;
    let yi = y.floor() as i32;
    let tx = x - xi as f32;
    let ty = y - yi as f32;
    let sx = tx * tx * (3.0 - 2.0 * tx);
    let sy = ty * ty * (3.0 - 2.0 * ty);
    let a = hash2(xi, yi);
    let b = hash2(xi + 1, yi);
    let c = hash2(xi, yi + 1);
    let d = hash2(xi + 1, yi + 1);
    (a * (1.0 - sx) + b * sx) * (1.0 - sy) + (c * (1.0 - sx) + d * sx) * sy
}

fn fbm(x: f32, y: f32) -> f32 {
    0.55 * value_noise(x, y) + 0.30 * value_noise(x * 2.1, y * 2.1) + 0.15 * value_noise(x * 4.3, y * 4.3)
}

fn eval_sky(style: SkyStyle, u: f32, v: f32, horizon_y: f32) -> [f32; 3] {
    let t = (v / horizon_y.max(0.05)).clamp(0.0, 1.0);
    let clouds = fbm(u * 5.0 + 1.2, v * 3.5 + 0.4);
    match style {
        SkyStyle::Sunset => {
            let sun_dx = u - 0.62;
            let sun_dy = (v - horizon_y * 0.85) * 1.4;
            let sun = (-(sun_dx * sun_dx + sun_dy * sun_dy) * 18.0).exp();
            let base_r = 0.14 + 0.78 * t.powf(1.4) + sun * 0.55 + clouds * 0.08;
            let base_g = 0.12 + 0.42 * t.powf(2.0) + sun * 0.38 + clouds * 0.04;
            let base_b = 0.32 + 0.14 * (1.0 - t) + sun * 0.10;
            [sanitize(base_r), sanitize(base_g), sanitize(base_b)]
        }
        SkyStyle::Storm => {
            let bank = (clouds * 0.8 + (1.0 - t) * 0.25).clamp(0.0, 1.0);
            let flash = ((clouds - 0.72) * 3.0).clamp(0.0, 1.0) * (1.0 - t);
            [
                sanitize(0.09 + 0.22 * bank + flash * 0.45),
                sanitize(0.12 + 0.26 * bank + flash * 0.50),
                sanitize(0.18 + 0.34 * bank + flash * 0.62),
            ]
        }
        SkyStyle::Gradient => {
            let r = 0.10 + 0.48 * t + clouds * 0.06;
            let g = 0.24 + 0.44 * t + clouds * 0.06;
            let b = 0.56 + 0.30 * t + clouds * 0.05;
            [sanitize(r), sanitize(g), sanitize(b)]
        }
        SkyStyle::Cosmos => {
            let star_h = hash2((u * 320.0) as i32, (v * 200.0) as i32);
            let star = if star_h > 0.992 { (star_h - 0.992) * 120.0 } else { 0.0 };
            let neb = ((clouds - 0.45) * 1.8).clamp(0.0, 1.0);
            [
                sanitize(0.03 + neb * 0.22 + star * 0.95),
                sanitize(0.04 + neb * 0.10 + star * 0.92),
                sanitize(0.11 + neb * 0.38 + star),
            ]
        }
    }
}

fn build_sky_mask(frame: &HollywoodFrame, cfg: &SkyRelightConfig) -> (Vec<f32>, usize) {
    let w = frame.width as usize;
    let h = frame.height as usize;
    let mut mask = vec![0.0f32; w * h];
    let inv_h = 1.0 / h.max(1) as f32;
    mask.par_chunks_mut(w).enumerate().for_each(|(y, row)| {
        let v = (y as f32 + 0.5) * inv_h;
        let vert_prior = ((cfg.horizon_y - v) / 0.18 + 0.5).clamp(0.0, 1.0);
        for (x, slot) in row.iter_mut().enumerate() {
            if vert_prior <= 0.01 {
                *slot = 0.0;
                continue;
            }
            let p = frame.pixel(x as u32, y as u32);
            let r = sanitize(p[0]);
            let g = sanitize(p[1]);
            let b = sanitize(p[2]);
            let luma = 0.2126 * r + 0.7152 * g + 0.0722 * b;
            let max_c = r.max(g).max(b);
            let min_c = r.min(g).min(b);
            let sat = if max_c > 1e-4 { (max_c - min_c) / max_c } else { 0.0 };
            let sky_luma = ((luma - cfg.luma_threshold) / 0.22 + 0.5).clamp(0.0, 1.0);
            let blue_bonus = ((b - r) * 1.4).clamp(0.0, 0.35);
            let low_sat_bonus = (1.0 - sat) * 0.22;
            *slot = (vert_prior * (sky_luma + blue_bonus + low_sat_bonus)).clamp(0.0, 1.0);
        }
    });
    let sky_px = mask.iter().filter(|&&m| m > 0.4).count();
    (mask, sky_px)
}

fn blur_mask(mask: &[f32], w: usize, h: usize) -> Vec<f32> {
    let mut out = vec![0.0f32; w * h];
    out.par_chunks_mut(w).enumerate().for_each(|(y, row)| {
        for (x, slot) in row.iter_mut().enumerate() {
            let mut acc = 0.0f32;
            let mut n = 0.0f32;
            for dy in -2isize..=2 {
                let ny = (y as isize + dy).clamp(0, h as isize - 1) as usize;
                for dx in -2isize..=2 {
                    let nx = (x as isize + dx).clamp(0, w as isize - 1) as usize;
                    acc += mask[ny * w + nx];
                    n += 1.0;
                }
            }
            *slot = acc / n;
        }
    });
    out
}

pub fn apply_json(
    params: &Value,
    frame: &mut HollywoodFrame,
    _prev: Option<&HollywoodFrame>,
) -> Result<HollywoodExecutionReport, String> {
    if !frame_valid(frame) {
        return Ok(HollywoodExecutionReport {
            power_id: "sky_relight".to_string(),
            applied: false,
            width: frame.width,
            height: frame.height,
            metrics: json!({ "reason": "empty_or_invalid_frame" }),
            summary: "Skipped sky_relight on empty frame.".to_string(),
        });
    }
    let cfg = SkyRelightConfig::from_json(params);
    let w = frame.width as usize;
    let h = frame.height as usize;
    let (mask, sky_pixels) = build_sky_mask(frame, &cfg);
    let wrap_mask = blur_mask(&mask, w, h);
    let tint = cfg.style.ambient_tint();
    let inv_w = 1.0 / w.max(1) as f32;
    let inv_h = 1.0 / h.max(1) as f32;

    let fg_pixels = frame
        .rgba
        .par_chunks_mut(w * 4)
        .enumerate()
        .map(|(y, row)| {
            let v = (y as f32 + 0.5) * inv_h;
            let mut fg = 0usize;
            for x in 0..w {
                let u = (x as f32 + 0.5) * inv_w;
                let idx = y * w + x;
                let m = (mask[idx] * cfg.strength).clamp(0.0, 1.0);
                let sky_col = eval_sky(cfg.style, u, v, cfg.horizon_y);
                let b = x * 4;
                let orig = [sanitize(row[b]), sanitize(row[b + 1]), sanitize(row[b + 2])];
                // Foreground temperature matching + rim light-wrap along blurred sky boundary
                let rim = ((wrap_mask[idx] - mask[idx]).max(0.0) * 2.4 * cfg.light_wrap).clamp(0.0, 0.85);
                let mut fg_col = [0.0f32; 3];
                for c in 0..3 {
                    let matched = orig[c] * (1.0 - cfg.temp_match + cfg.temp_match * tint[c]);
                    fg_col[c] = sanitize(matched * (1.0 - rim) + sky_col[c] * rim);
                }
                if m < 0.5 {
                    fg += 1;
                }
                row[b] = sanitize(fg_col[0] * (1.0 - m) + sky_col[0] * m);
                row[b + 1] = sanitize(fg_col[1] * (1.0 - m) + sky_col[1] * m);
                row[b + 2] = sanitize(fg_col[2] * (1.0 - m) + sky_col[2] * m);
            }
            fg
        })
        .sum::<usize>();

    Ok(HollywoodExecutionReport {
        power_id: "sky_relight".to_string(),
        applied: true,
        width: frame.width,
        height: frame.height,
        metrics: json!({
            "style": cfg.style.as_str(),
            "sky_pixels": sky_pixels,
            "foreground_pixels": fg_pixels,
            "sky_fraction": sky_pixels as f64 / (w * h) as f64,
            "ambient_tint": tint
        }),
        summary: format!(
            "Replaced {sky_pixels} sky pixels with '{}' sky and applied foreground rim light-wrap.",
            cfg.style.as_str()
        ),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sky_relight_replaces_upper_sky_and_preserves_dark_foreground() {
        let mut frame = HollywoodFrame::new_filled(40, 32, [0.75, 0.82, 0.92, 1.0]);
        for y in 18..32 {
            for x in 0..40 {
                frame.set_pixel(x, y, [0.18, 0.16, 0.14, 1.0]);
            }
        }
        let report = apply_json(&json!({ "style": "sunset", "horizon_y": 0.55 }), &mut frame, None)
            .expect("sky_relight ok");
        assert!(report.applied);
        assert!(report.metrics["sky_pixels"].as_u64().unwrap_or(0) > 200);
        let top = frame.pixel(20, 2);
        let bot = frame.pixel(20, 28);
        assert!(top[0] != 0.75 || top[2] != 0.92);
        assert!(bot[0] < 0.35);
        assert!(frame.rgba.iter().all(|v| v.is_finite()));
    }
}
