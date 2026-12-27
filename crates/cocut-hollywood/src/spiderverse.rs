//! Power #6: Spider-Verse stylized motion ghost/time-echo trails, freeze cutout
//! rim glow (luma-edge separation), and stepped temporal posterize / mixed FPS metadata.

use crate::{
    HollywoodExecutionReport, HollywoodFrame, HollywoodPowerSpec, build_luma_plane, clamp01,
    has_valid_buffer, json_f32, json_u32, lerp, sample_gray, sanitize, skipped_report, smoothstep,
};
use rayon::iter::{IndexedParallelIterator, ParallelIterator};
use rayon::slice::ParallelSliceMut;
use serde_json::json;

struct SpiderverseParams {
    echo_mix: f32,
    echo_offset_x: f32,
    echo_offset_y: f32,
    rim_glow: f32,
    posterize_levels: u32,
    halftone: f32,
    chroma_split: f32,
    subject_fps: u32,
    bg_fps: u32,
    frame_index: u32,
}

impl SpiderverseParams {
    fn from_json(params: &serde_json::Value) -> Self {
        Self {
            echo_mix: json_f32(params, "echo_mix", 0.45, 0.0, 0.95),
            echo_offset_x: json_f32(params, "echo_offset_x", 6.0, -40.0, 40.0),
            echo_offset_y: json_f32(params, "echo_offset_y", -2.0, -40.0, 40.0),
            rim_glow: json_f32(params, "rim_glow", 0.72, 0.0, 2.0),
            posterize_levels: json_u32(params, "posterize_levels", 6, 2, 32),
            halftone: json_f32(params, "halftone", 0.25, 0.0, 1.0),
            chroma_split: json_f32(params, "chroma_split", 0.35, 0.0, 2.0),
            subject_fps: json_u32(params, "subject_fps", 12, 4, 60),
            bg_fps: json_u32(params, "bg_fps", 24, 4, 60),
            frame_index: json_u32(params, "frame_index", 0, 0, 1_000_000),
        }
    }
}

/// Returns the catalog specification for `spiderverse`.
#[must_use]
pub fn spec() -> HollywoodPowerSpec {
    HollywoodPowerSpec {
        id: "spiderverse",
        number: 6,
        name: "Spider-Verse Echo & Mixed-FPS Cutout",
        category: "stylize",
        summary: "Motion ghost/time-echo trail compositing with previous frame, luma-edge freeze cutout rim glow, chromatic ink split, halftone dot shading, and mixed-FPS temporal stepping metadata.",
        pro_equivalent: "Echo + Posterize Time + Stylized Rim",
        params_schema: json!({
            "type": "object",
            "properties": {
                "echo_mix": { "type": "number", "minimum": 0.0, "maximum": 0.95, "default": 0.45 },
                "echo_offset_x": { "type": "number", "minimum": -40.0, "maximum": 40.0, "default": 6.0 },
                "echo_offset_y": { "type": "number", "minimum": -40.0, "maximum": 40.0, "default": -2.0 },
                "rim_glow": { "type": "number", "minimum": 0.0, "maximum": 2.0, "default": 0.72 },
                "posterize_levels": { "type": "integer", "minimum": 2, "maximum": 32, "default": 6 },
                "halftone": { "type": "number", "minimum": 0.0, "maximum": 1.0, "default": 0.25 },
                "chroma_split": { "type": "number", "minimum": 0.0, "maximum": 2.0, "default": 0.35 },
                "subject_fps": { "type": "integer", "minimum": 4, "maximum": 60, "default": 12 },
                "bg_fps": { "type": "integer", "minimum": 4, "maximum": 60, "default": 24 },
                "frame_index": { "type": "integer", "minimum": 0, "maximum": 1000000, "default": 0 }
            }
        }),
    }
}

fn edge_strength(gray: &[f32], w: u32, h: u32, x: i32, y: i32) -> f32 {
    let gx = -sample_gray(gray, w, h, x - 1, y) + sample_gray(gray, w, h, x + 1, y);
    let gy = -sample_gray(gray, w, h, x, y - 1) + sample_gray(gray, w, h, x, y + 1);
    sanitize((gx * gx + gy * gy).sqrt())
}

fn quantize_channel(v: f32, levels: u32) -> f32 {
    let n = levels.max(2) as f32;
    (clamp01(v) * n).round() / n
}

fn halftone_dot(x: f32, y: f32, lum: f32) -> f32 {
    let period = 6.0_f32;
    let rx = (x * 0.866 - y * 0.5).rem_euclid(period) / period - 0.5;
    let ry = (x * 0.5 + y * 0.866).rem_euclid(period) / period - 0.5;
    let d = (rx * rx + ry * ry).sqrt();
    let radius = (1.0 - clamp01(lum)) * 0.42;
    if d < radius { 0.80 } else { 1.0 }
}

/// Applies stylized time-echo ghosting, freeze-cutout rim glow, halftone, and posterization.
pub fn apply_json(
    params: &serde_json::Value,
    frame: &mut HollywoodFrame,
    prev: Option<&HollywoodFrame>,
) -> Result<HollywoodExecutionReport, String> {
    if !has_valid_buffer(frame) {
        return Ok(skipped_report("spiderverse", frame));
    }
    let cfg = SpiderverseParams::from_json(params);
    let w = frame.width;
    let h = frame.height;
    let src = frame.clone();
    let gray = build_luma_plane(&src);
    let stride = (cfg.bg_fps / cfg.subject_fps.max(1)).max(1);
    let stepped_hold = cfg.frame_index % stride != 0;
    let row_floats = (w as usize).saturating_mul(4);
    let rim_a = [1.0_f32, 0.14, 0.48];
    let rim_b = [0.08_f32, 0.92, 1.0];

    frame
        .rgba
        .par_chunks_exact_mut(row_floats)
        .enumerate()
        .for_each(|(y_usize, row)| {
            let yf = y_usize as f32;
            for x_usize in 0..(w as usize) {
                let xf = x_usize as f32;
                let shift = cfg.chroma_split * 2.0;
                let pr = src.sample_bilinear(xf - shift, yf);
                let pg = src.sample_bilinear(xf, yf);
                let pb = src.sample_bilinear(xf + shift, yf);

                let base = if stepped_hold {
                    match prev {
                        Some(p) if p.width == w && p.height == h => p.sample_bilinear(xf, yf),
                        _ => [pr[0], pg[1], pb[2], pg[3]],
                    }
                } else {
                    [pr[0], pg[1], pb[2], pg[3]]
                };

                let echo = match prev {
                    Some(p) if p.width == w && p.height == h => {
                        p.sample_bilinear(xf - cfg.echo_offset_x, yf - cfg.echo_offset_y)
                    }
                    _ => src.sample_bilinear(xf - cfg.echo_offset_x, yf - cfg.echo_offset_y),
                };

                let tint_echo = [echo[0] * 1.1, echo[1] * 0.45, echo[2] * 1.15];
                let edge = edge_strength(&gray, w, h, x_usize as i32, y_usize as i32);
                let rim = smoothstep(0.14, 0.45, edge) * cfg.rim_glow;
                let side = if x_usize < (w / 2) as usize { 0.0 } else { 1.0 };

                let lum = 0.2126 * base[0] + 0.7152 * base[1] + 0.0722 * base[2];
                let dot = lerp(1.0, halftone_dot(xf, yf, lum), cfg.halftone);

                let out_px = [
                    clamp01(lerp(quantize_channel(base[0], cfg.posterize_levels) * dot, tint_echo[0], cfg.echo_mix * 0.65) + rim * lerp(rim_a[0], rim_b[0], side)),
                    clamp01(lerp(quantize_channel(base[1], cfg.posterize_levels) * dot, tint_echo[1], cfg.echo_mix * 0.65) + rim * lerp(rim_a[1], rim_b[1], side)),
                    clamp01(lerp(quantize_channel(base[2], cfg.posterize_levels) * dot, tint_echo[2], cfg.echo_mix * 0.65) + rim * lerp(rim_a[2], rim_b[2], side)),
                    clamp01(base[3]),
                ];
                let offset = x_usize.saturating_mul(4);
                if let Some(dst) = row.get_mut(offset..offset.saturating_add(4)) {
                    dst.copy_from_slice(&out_px);
                }
            }
        });

    Ok(HollywoodExecutionReport {
        power_id: "spiderverse".to_owned(),
        applied: true,
        width: w,
        height: h,
        metrics: json!({
            "subject_fps": cfg.subject_fps,
            "bg_fps": cfg.bg_fps,
            "step_stride": stride,
            "stepped_hold": stepped_hold,
            "posterize_levels": cfg.posterize_levels,
            "echo_mix": cfg.echo_mix
        }),
        summary: format!(
            "Applied Spider-Verse echo ({:.2}), rim glow ({:.2}), {} posterize levels, mixed FPS {}/{}.",
            cfg.echo_mix, cfg.rim_glow, cfg.posterize_levels, cfg.subject_fps, cfg.bg_fps
        ),
    })
}

#[cfg(test)]
mod tests {
    use super::{apply_json, spec};
    use crate::HollywoodFrame;
    use serde_json::json;

    #[test]
    fn spiderverse_composites_echo_and_rim_glow() {
        let mut prev = HollywoodFrame::new_filled(32, 24, [0.1, 0.1, 0.15, 1.0]);
        let mut cur = HollywoodFrame::new_filled(32, 24, [0.1, 0.1, 0.15, 1.0]);
        for y in 6..18 {
            for x in 8..18 {
                prev.set_pixel(x, y, [0.9, 0.3, 0.2, 1.0]);
                cur.set_pixel(x + 4, y, [0.95, 0.85, 0.25, 1.0]);
            }
        }
        let before = cur.rgba.clone();
        let report = apply_json(
            &json!({ "echo_mix": 0.55, "rim_glow": 0.9, "halftone": 0.4, "frame_index": 2 }),
            &mut cur,
            Some(&prev),
        )
        .expect("spiderverse should succeed");
        assert!(report.applied);
        assert_eq!(spec().number, 6);
        assert_ne!(cur.rgba, before);
        assert!(cur.rgba.iter().all(|v| v.is_finite()));
    }
}
