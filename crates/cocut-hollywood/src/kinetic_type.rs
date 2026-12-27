//! Power #8: Bitmap-procedural high-contrast kinetic typography rasterizer driven
//! by `voice_energy`, `bass_pulse`, `depth_behind_subject` foreground occlusion,
//! cast shadow, scene light wrap, and shatter/pulse displacement.

use crate::{
    HollywoodContext, HollywoodExecutionReport, HollywoodFrame, HollywoodPowerSpec, clamp01,
    has_valid_buffer, hash2, json_bool, json_f32, json_str, lerp, luma, sample_gray,
    skipped_report, smoothstep,
};
use rayon::iter::{IndexedParallelIterator, ParallelIterator};
use rayon::slice::ParallelSliceMut;
use serde_json::json;

struct KineticTypeParams {
    text: String,
    voice_energy: f32,
    bass_pulse: f32,
    shatter: f32,
    depth_behind_subject: bool,
    depth_threshold: f32,
    light_wrap: f32,
    shadow_strength: f32,
    center_x: f32,
    center_y: f32,
    color: [f32; 3],
    time_s: f32,
}

impl KineticTypeParams {
    fn from_json(params: &serde_json::Value) -> Self {
        let color = parse_rgb(params.get("color"));
        Self {
            text: json_str(params, "text", "COCUT V3").to_ascii_uppercase(),
            voice_energy: json_f32(params, "voice_energy", 0.55, 0.0, 2.0),
            bass_pulse: json_f32(params, "bass_pulse", 0.4, 0.0, 2.0),
            shatter: json_f32(params, "shatter", 0.0, 0.0, 2.0),
            depth_behind_subject: json_bool(params, "depth_behind_subject", true),
            depth_threshold: json_f32(params, "depth_threshold", 0.60, 0.0, 1.0),
            light_wrap: json_f32(params, "light_wrap", 0.45, 0.0, 1.5),
            shadow_strength: json_f32(params, "shadow_strength", 0.65, 0.0, 1.0),
            center_x: json_f32(params, "center_x", 0.5, 0.0, 1.0),
            center_y: json_f32(params, "center_y", 0.42, 0.0, 1.0),
            color,
            time_s: json_f32(params, "time_s", 0.0, 0.0, 10_000.0),
        }
    }
}

fn parse_rgb(val: Option<&serde_json::Value>) -> [f32; 3] {
    let Some(arr) = val.and_then(serde_json::Value::as_array) else {
        return [1.0, 0.96, 0.88];
    };
    let r = arr.first().and_then(serde_json::Value::as_f64).unwrap_or(1.0) as f32;
    let g = arr.get(1).and_then(serde_json::Value::as_f64).unwrap_or(0.96) as f32;
    let b = arr.get(2).and_then(serde_json::Value::as_f64).unwrap_or(0.88) as f32;
    [clamp01(r), clamp01(g), clamp01(b)]
}

/// Returns the catalog specification for `kinetic_type`.
#[must_use]
pub fn spec() -> HollywoodPowerSpec {
    HollywoodPowerSpec {
        id: "kinetic_type",
        number: 8,
        name: "Kinetic Typography Behind Subject",
        category: "typography",
        summary: "Procedural high-contrast bitmap title rasterizer reactive to voice energy and bass pulse, with depth-based foreground occlusion, cast shadow, scene light wrap, and shatter displacement.",
        pro_equivalent: "3D Kinetic Titles + Roto Occlusion",
        params_schema: json!({
            "type": "object",
            "properties": {
                "text": { "type": "string", "default": "COCUT V3" },
                "voice_energy": { "type": "number", "minimum": 0.0, "maximum": 2.0, "default": 0.55 },
                "bass_pulse": { "type": "number", "minimum": 0.0, "maximum": 2.0, "default": 0.40 },
                "shatter": { "type": "number", "minimum": 0.0, "maximum": 2.0, "default": 0.0 },
                "depth_behind_subject": { "type": "boolean", "default": true },
                "depth_threshold": { "type": "number", "minimum": 0.0, "maximum": 1.0, "default": 0.60 },
                "light_wrap": { "type": "number", "minimum": 0.0, "maximum": 1.5, "default": 0.45 },
                "shadow_strength": { "type": "number", "minimum": 0.0, "maximum": 1.0, "default": 0.65 },
                "center_x": { "type": "number", "minimum": 0.0, "maximum": 1.0, "default": 0.5 },
                "center_y": { "type": "number", "minimum": 0.0, "maximum": 1.0, "default": 0.42 },
                "time_s": { "type": "number", "minimum": 0.0, "maximum": 10000.0, "default": 0.0 }
            }
        }),
    }
}

/// 5x7 bit-packed glyphs (5 bits per row, MSB = left column).
fn glyph_rows(ch: char) -> [u8; 7] {
    match ch {
        'A' => [0b01110, 0b10001, 0b10001, 0b11111, 0b10001, 0b10001, 0b10001],
        'B' => [0b11110, 0b10001, 0b10001, 0b11110, 0b10001, 0b10001, 0b11110],
        'C' => [0b01111, 0b10000, 0b10000, 0b10000, 0b10000, 0b10000, 0b01111],
        'D' => [0b11110, 0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b11110],
        'E' => [0b11111, 0b10000, 0b10000, 0b11110, 0b10000, 0b10000, 0b11111],
        'F' => [0b11111, 0b10000, 0b10000, 0b11110, 0b10000, 0b10000, 0b10000],
        'G' => [0b01111, 0b10000, 0b10000, 0b10111, 0b10001, 0b10001, 0b01111],
        'H' => [0b10001, 0b10001, 0b10001, 0b11111, 0b10001, 0b10001, 0b10001],
        'I' => [0b11111, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0b11111],
        'J' => [0b00111, 0b00010, 0b00010, 0b00010, 0b10010, 0b10010, 0b01100],
        'K' => [0b10001, 0b10010, 0b10100, 0b11000, 0b10100, 0b10010, 0b10001],
        'L' => [0b10000, 0b10000, 0b10000, 0b10000, 0b10000, 0b10000, 0b11111],
        'M' => [0b10001, 0b11011, 0b10101, 0b10101, 0b10001, 0b10001, 0b10001],
        'N' => [0b10001, 0b11001, 0b10101, 0b10011, 0b10001, 0b10001, 0b10001],
        'O' => [0b01110, 0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b01110],
        'P' => [0b11110, 0b10001, 0b10001, 0b11110, 0b10000, 0b10000, 0b10000],
        'Q' => [0b01110, 0b10001, 0b10001, 0b10001, 0b10101, 0b10010, 0b01101],
        'R' => [0b11110, 0b10001, 0b10001, 0b11110, 0b10100, 0b10010, 0b10001],
        'S' => [0b01111, 0b10000, 0b10000, 0b01110, 0b00001, 0b00001, 0b11110],
        'T' => [0b11111, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100],
        'U' => [0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b01110],
        'V' => [0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b01010, 0b00100],
        'W' => [0b10001, 0b10001, 0b10001, 0b10101, 0b10101, 0b11011, 0b10001],
        'X' => [0b10001, 0b10001, 0b01010, 0b00100, 0b01010, 0b10001, 0b10001],
        'Y' => [0b10001, 0b10001, 0b01010, 0b00100, 0b00100, 0b00100, 0b00100],
        'Z' => [0b11111, 0b00001, 0b00010, 0b00100, 0b01000, 0b10000, 0b11111],
        _ => glyph_rows_extra(ch),
    }
}

fn glyph_rows_extra(ch: char) -> [u8; 7] {
    match ch {
        '0' => [0b01110, 0b10001, 0b10011, 0b10101, 0b11001, 0b10001, 0b01110],
        '1' => [0b00100, 0b01100, 0b00100, 0b00100, 0b00100, 0b00100, 0b01110],
        '2' => [0b01110, 0b10001, 0b00001, 0b00110, 0b01000, 0b10000, 0b11111],
        '3' => [0b11110, 0b00001, 0b00001, 0b01110, 0b00001, 0b00001, 0b11110],
        '4' => [0b00010, 0b00110, 0b01010, 0b10010, 0b11111, 0b00010, 0b00010],
        '5' => [0b11111, 0b10000, 0b11110, 0b00001, 0b00001, 0b10001, 0b01110],
        '6' => [0b01110, 0b10000, 0b11110, 0b10001, 0b10001, 0b10001, 0b01110],
        '7' => [0b11111, 0b00001, 0b00010, 0b00100, 0b01000, 0b01000, 0b01000],
        '8' => [0b01110, 0b10001, 0b10001, 0b01110, 0b10001, 0b10001, 0b01110],
        '9' => [0b01110, 0b10001, 0b10001, 0b01111, 0b00001, 0b00001, 0b01110],
        '!' => [0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0b00000, 0b00100],
        '.' => [0b00000, 0b00000, 0b00000, 0b00000, 0b00000, 0b01100, 0b01100],
        '-' => [0b00000, 0b00000, 0b00000, 0b11111, 0b00000, 0b00000, 0b00000],
        ':' => [0b00000, 0b01100, 0b01100, 0b00000, 0b01100, 0b01100, 0b00000],
        '+' => [0b00000, 0b00100, 0b00100, 0b11111, 0b00100, 0b00100, 0b00000],
        '/' => [0b00001, 0b00010, 0b00010, 0b00100, 0b01000, 0b01000, 0b10000],
        _ => [0; 7],
    }
}

fn sample_text_mask(
    chars: &[char],
    xf: f32,
    yf: f32,
    origin_x: f32,
    origin_y: f32,
    scale: f32,
    cfg: &KineticTypeParams,
) -> f32 {
    if chars.is_empty() || scale < 0.25 {
        return 0.0;
    }
    let cell_x = (xf - origin_x) / scale;
    let cell_y = (yf - origin_y) / scale;
    let sx = if cfg.shatter > 0.001 {
        let shard = (cell_y * 0.5).floor() as i32;
        cell_x + (hash2(shard, 13, 509) - 0.5) * 4.0 * cfg.shatter
    } else {
        cell_x
    };
    let sy = if cfg.shatter > 0.001 {
        let shard = (cell_x * 0.35).floor() as i32;
        cell_y + (hash2(shard, 29, 773) - 0.5) * 3.0 * cfg.shatter
    } else {
        cell_y
    };
    if sy < 0.0 || sy >= 7.0 || sx < 0.0 {
        return 0.0;
    }
    let stride = 6.0_f32;
    let char_idx = (sx / stride).floor() as usize;
    let local_x = (sx - char_idx as f32 * stride).floor() as i32;
    let local_y = sy.floor() as usize;
    if !(0..5).contains(&local_x) {
        return 0.0;
    }
    let Some(&ch) = chars.get(char_idx) else {
        return 0.0;
    };
    let bounce = (cfg.time_s * 7.5 + char_idx as f32 * 0.7).sin() * 0.45 * cfg.voice_energy;
    let by = (sy + bounce).floor() as i32;
    if !(0..7).contains(&by) {
        return 0.0;
    }
    let rows = glyph_rows(ch);
    let bits = rows.get(by as usize).or_else(|| rows.get(local_y)).copied().unwrap_or(0);
    let bit_idx = 4 - local_x;
    if ((bits >> bit_idx) & 1) == 1 {
        1.0
    } else {
        0.0
    }
}

/// Renders audio-reactive, depth-occluded kinetic typography onto the frame,
/// reusing the cached edge-refined depth map from `ctx` for crisp behind-subject occlusion.
pub fn apply_json_with_ctx(
    params: &serde_json::Value,
    frame: &mut HollywoodFrame,
    _prev: Option<&HollywoodFrame>,
    ctx: &mut HollywoodContext,
) -> Result<HollywoodExecutionReport, String> {
    if !has_valid_buffer(frame) {
        return Ok(skipped_report("kinetic_type", frame));
    }
    let cfg = KineticTypeParams::from_json(params);
    let chars: Vec<char> = cfg.text.chars().take(48).collect();
    let w = frame.width;
    let h = frame.height;
    let src = frame.clone();
    let needed = (w as usize).saturating_mul(h as usize);
    let depth_cache_reused = cfg.depth_behind_subject
        && ctx
            .cached_depth
            .as_ref()
            .is_some_and(|(cw, ch, buf)| *cw == w && *ch == h && buf.len() == needed);
    let depth: &[f32] = if cfg.depth_behind_subject {
        ctx.depth_for(&src)
    } else {
        &[]
    };

    let text_cols = (chars.len().saturating_mul(6)).saturating_sub(1).max(1) as f32;
    let base_scale = ((w as f32 * 0.82) / text_cols).min(h as f32 * 0.24 / 7.0).max(0.75);
    let scale = base_scale * (1.0 + 0.16 * cfg.bass_pulse);
    let total_w = text_cols * scale;
    let total_h = 7.0 * scale;
    let origin_x = cfg.center_x * w as f32 - total_w * 0.5;
    let origin_y = cfg.center_y * h as f32 - total_h * 0.5;
    let shadow_ox = (scale * 0.35).max(1.0);
    let shadow_oy = (scale * 0.42).max(1.0);
    let row_floats = (w as usize).saturating_mul(4);

    frame
        .rgba
        .par_chunks_exact_mut(row_floats)
        .enumerate()
        .for_each(|(y_usize, row)| {
            let yf = y_usize as f32;
            for x_usize in 0..(w as usize) {
                let xf = x_usize as f32;
                let bg = src.pixel(x_usize as u32, y_usize as u32);
                let occ = if cfg.depth_behind_subject {
                    let d = sample_gray(depth, w, h, x_usize as i32, y_usize as i32);
                    1.0 - smoothstep(cfg.depth_threshold - 0.08, cfg.depth_threshold + 0.08, d)
                } else {
                    1.0
                };

                let mask = sample_text_mask(&chars, xf, yf, origin_x, origin_y, scale, &cfg) * occ;
                let sh_mask = sample_text_mask(
                    &chars,
                    xf - shadow_ox,
                    yf - shadow_oy,
                    origin_x,
                    origin_y,
                    scale,
                    &cfg,
                ) * occ
                    * (1.0 - mask)
                    * cfg.shadow_strength;

                let wrap_boost = luma(bg) * cfg.light_wrap * 0.55;
                let glow = (1.0 + 0.35 * cfg.voice_energy) * (1.0 + wrap_boost);
                let lit_r = clamp01(cfg.color[0] * glow + bg[0] * cfg.light_wrap * 0.25);
                let lit_g = clamp01(cfg.color[1] * glow + bg[1] * cfg.light_wrap * 0.25);
                let lit_b = clamp01(cfg.color[2] * glow + bg[2] * cfg.light_wrap * 0.25);

                let darkened = [
                    bg[0] * (1.0 - sh_mask * 0.72),
                    bg[1] * (1.0 - sh_mask * 0.72),
                    bg[2] * (1.0 - sh_mask * 0.72),
                ];
                let out_px = [
                    clamp01(lerp(darkened[0], lit_r, mask)),
                    clamp01(lerp(darkened[1], lit_g, mask)),
                    clamp01(lerp(darkened[2], lit_b, mask)),
                    clamp01(bg[3]),
                ];
                let offset = x_usize.saturating_mul(4);
                if let Some(dst) = row.get_mut(offset..offset.saturating_add(4)) {
                    dst.copy_from_slice(&out_px);
                }
            }
        });

    Ok(HollywoodExecutionReport {
        power_id: "kinetic_type".to_owned(),
        applied: true,
        width: w,
        height: h,
        metrics: json!({
            "text": cfg.text,
            "glyph_count": chars.len(),
            "scale": scale,
            "depth_behind_subject": cfg.depth_behind_subject,
            "depth_cache_reused": depth_cache_reused,
            "voice_energy": cfg.voice_energy,
            "bass_pulse": cfg.bass_pulse,
            "shatter": cfg.shatter
        }),
        summary: format!(
            "Rendered kinetic title \"{}\" (scale={:.2}, voice={:.2}, bass={:.2}, depth_occl={}).",
            cfg.text, scale, cfg.voice_energy, cfg.bass_pulse, cfg.depth_behind_subject
        ),
    })
}

/// Renders audio-reactive, depth-occluded kinetic typography onto the frame.
pub fn apply_json(
    params: &serde_json::Value,
    frame: &mut HollywoodFrame,
    prev: Option<&HollywoodFrame>,
) -> Result<HollywoodExecutionReport, String> {
    let mut ctx = HollywoodContext::new();
    apply_json_with_ctx(params, frame, prev, &mut ctx)
}

#[cfg(test)]
mod tests {
    use super::{apply_json, apply_json_with_ctx, spec};
    use crate::{HollywoodContext, HollywoodFrame};
    use serde_json::json;

    #[test]
    fn kinetic_type_rasterizes_glyphs_with_depth_and_finiteness() {
        let mut frame = HollywoodFrame::new_filled(64, 32, [0.1, 0.12, 0.18, 1.0]);
        let before = frame.rgba.clone();
        let report = apply_json(
            &json!({
                "text": "V3!",
                "voice_energy": 0.9,
                "bass_pulse": 0.6,
                "depth_behind_subject": false,
                "shatter": 0.2
            }),
            &mut frame,
            None,
        )
        .expect("kinetic_type should succeed");
        assert!(report.applied);
        assert_eq!(spec().number, 8);
        assert_ne!(frame.rgba, before);
        assert!(frame.rgba.iter().all(|v| v.is_finite()));
    }

    #[test]
    fn kinetic_type_reuses_depth_context() {
        let mut frame = HollywoodFrame::new_filled(48, 28, [0.12, 0.14, 0.2, 1.0]);
        let mut ctx = HollywoodContext::new();
        let _ = ctx.depth_for(&frame);
        let report = apply_json_with_ctx(
            &json!({ "text": "HI", "depth_behind_subject": true }),
            &mut frame,
            None,
            &mut ctx,
        )
        .expect("kinetic_type with ctx ok");
        assert_eq!(report.metrics["depth_cache_reused"], true);
    }
}
