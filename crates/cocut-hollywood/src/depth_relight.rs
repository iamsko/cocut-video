//! Power #1: Depth-aware bokeh, rack focus, 3D normal key/rim relighting,
//! and foreground/background matte occlusion.

use crate::{
    HollywoodContext, HollywoodExecutionReport, HollywoodFrame, HollywoodPowerSpec,
    build_luma_plane, clamp01, has_valid_buffer, joint_bilateral_depth, json_bool, json_f32, lerp,
    sample_gray, sanitize, skipped_report, smoothstep,
};
use rayon::iter::{IndexedParallelIterator, ParallelIterator};
use rayon::slice::ParallelSliceMut;
use serde_json::json;

/// Converts correlated color temperature in Kelvin (`1000..=40000`) to normalized RGB `[0, 1]`
/// using Tanner Helland's approximation.
#[must_use]
pub(crate) fn kelvin_to_rgb(kelvin: f32) -> [f32; 3] {
    let temp = sanitize(kelvin).clamp(1000.0, 40_000.0) / 100.0;
    let r = if temp <= 66.0 {
        255.0
    } else {
        329.698_73 * (temp - 60.0).max(0.001).powf(-0.133_204_76)
    };
    let g = if temp <= 66.0 {
        99.470_8 * temp.max(0.001).ln() - 161.119_57
    } else {
        288.122_16 * (temp - 60.0).max(0.001).powf(-0.075_514_84)
    };
    let b = if temp >= 66.0 {
        255.0
    } else if temp <= 19.0 {
        0.0
    } else {
        138.517_73 * (temp - 10.0).max(0.001).ln() - 305.044_8
    };
    [clamp01(r / 255.0), clamp01(g / 255.0), clamp01(b / 255.0)]
}

struct DepthRelightParams {
    focus_plane: f32,
    aperture: f32,
    key_azimuth_rad: f32,
    key_elevation_rad: f32,
    key_intensity: f32,
    rim_intensity: f32,
    key_kelvin: f32,
    rim_kelvin: f32,
    key_color: [f32; 3],
    rim_color: [f32; 3],
    output_matte: bool,
    matte_threshold: f32,
}

impl DepthRelightParams {
    fn from_json(params: &serde_json::Value) -> Self {
        let az_deg = json_f32(params, "key_azimuth_deg", 38.0, -180.0, 180.0);
        let el_deg = json_f32(params, "key_elevation_deg", 32.0, 0.0, 90.0);
        let key_kelvin = json_f32(params, "key_kelvin", 4600.0, 2000.0, 10_000.0);
        let rim_kelvin = json_f32(params, "rim_kelvin", 7800.0, 2000.0, 12_000.0);
        Self {
            focus_plane: json_f32(params, "focus_plane", 0.62, 0.0, 1.0),
            aperture: json_f32(params, "aperture", 0.55, 0.0, 1.0),
            key_azimuth_rad: az_deg.to_radians(),
            key_elevation_rad: el_deg.to_radians(),
            key_intensity: json_f32(params, "key_intensity", 0.45, 0.0, 2.0),
            rim_intensity: json_f32(params, "rim_intensity", 0.35, 0.0, 2.0),
            key_kelvin,
            rim_kelvin,
            key_color: kelvin_to_rgb(key_kelvin),
            rim_color: kelvin_to_rgb(rim_kelvin),
            output_matte: json_bool(params, "output_matte", false),
            matte_threshold: json_f32(params, "matte_threshold", 0.52, 0.0, 1.0),
        }
    }

    fn key_dir(&self) -> [f32; 3] {
        let cos_el = self.key_elevation_rad.cos();
        let x = self.key_azimuth_rad.sin() * cos_el;
        let y = -self.key_elevation_rad.sin();
        let z = self.key_azimuth_rad.cos() * cos_el;
        let len = (x * x + y * y + z * z).sqrt().max(1e-6);
        [x / len, y / len, z / len]
    }
}

/// Returns the catalog specification for `depth_relight`.
#[must_use]
pub fn spec() -> HollywoodPowerSpec {
    HollywoodPowerSpec {
        id: "depth_relight",
        number: 1,
        name: "Depth Relight & Rack Focus",
        category: "depth",
        summary: "Estimates scene depth via Sobel gradients, multi-scale contrast, and vertical perspective for bokeh blur, rack focus, 3D surface-normal key/rim relighting, and foreground occlusion matte.",
        pro_equivalent: "Z-Depth Defocus + 3D Normal Relighter",
        params_schema: json!({
            "type": "object",
            "properties": {
                "focus_plane": { "type": "number", "minimum": 0.0, "maximum": 1.0, "default": 0.62 },
                "aperture": { "type": "number", "minimum": 0.0, "maximum": 1.0, "default": 0.55 },
                "key_azimuth_deg": { "type": "number", "minimum": -180.0, "maximum": 180.0, "default": 38.0 },
                "key_elevation_deg": { "type": "number", "minimum": 0.0, "maximum": 90.0, "default": 32.0 },
                "key_intensity": { "type": "number", "minimum": 0.0, "maximum": 2.0, "default": 0.45 },
                "rim_intensity": { "type": "number", "minimum": 0.0, "maximum": 2.0, "default": 0.35 },
                "key_kelvin": { "type": "number", "minimum": 2000.0, "maximum": 10000.0, "default": 4600.0 },
                "rim_kelvin": { "type": "number", "minimum": 2000.0, "maximum": 12000.0, "default": 7800.0 },
                "matte_threshold": { "type": "number", "minimum": 0.0, "maximum": 1.0, "default": 0.52 },
                "output_matte": { "type": "boolean", "default": false }
            }
        }),
    }
}

/// Estimates normalized depth in `[0.0, 1.0]` where higher values are closer.
pub(crate) fn estimate_depth(frame: &HollywoodFrame) -> Vec<f32> {
    let w = frame.width;
    let h = frame.height;
    let total = (w as usize).saturating_mul(h as usize);
    if total == 0 {
        return Vec::new();
    }
    let gray = build_luma_plane(frame);
    let mut raw = vec![0.0_f32; total];
    let row_len = w as usize;

    raw.par_chunks_exact_mut(row_len)
        .enumerate()
        .for_each(|(y_usize, row)| {
            let y = y_usize as i32;
            let persp = if h > 1 {
                y_usize as f32 / (h.saturating_sub(1)) as f32
            } else {
                0.5
            };
            for (x_usize, slot) in row.iter_mut().enumerate() {
                let x = x_usize as i32;
                let grad = sobel_magnitude(&gray, w, h, x, y);
                let contrast_sm = local_contrast(&gray, w, h, x, y, 2);
                let contrast_lg = local_contrast(&gray, w, h, x, y, 5);
                let center_bias = center_proximity(x_usize as f32, y_usize as f32, w, h);
                let d = 0.40 * persp
                    + 0.28 * (grad * 1.8).min(1.0)
                    + 0.14 * (contrast_sm * 2.5).min(1.0)
                    + 0.10 * (contrast_lg * 2.0).min(1.0)
                    + 0.08 * center_bias;
                *slot = clamp01(d);
            }
        });

    joint_bilateral_depth(&raw, &gray, w, h, 2, 0.14)
}

fn sobel_magnitude(gray: &[f32], w: u32, h: u32, x: i32, y: i32) -> f32 {
    let tl = sample_gray(gray, w, h, x - 1, y - 1);
    let tc = sample_gray(gray, w, h, x, y - 1);
    let tr = sample_gray(gray, w, h, x + 1, y - 1);
    let ml = sample_gray(gray, w, h, x - 1, y);
    let mr = sample_gray(gray, w, h, x + 1, y);
    let bl = sample_gray(gray, w, h, x - 1, y + 1);
    let bc = sample_gray(gray, w, h, x, y + 1);
    let br = sample_gray(gray, w, h, x + 1, y + 1);
    let gx = -tl + tr - 2.0 * ml + 2.0 * mr - bl + br;
    let gy = -tl - 2.0 * tc - tr + bl + 2.0 * bc + br;
    sanitize((gx * gx + gy * gy).sqrt())
}

fn local_contrast(gray: &[f32], w: u32, h: u32, x: i32, y: i32, radius: i32) -> f32 {
    let c = sample_gray(gray, w, h, x, y);
    let n = sample_gray(gray, w, h, x, y - radius);
    let s = sample_gray(gray, w, h, x, y + radius);
    let e = sample_gray(gray, w, h, x + radius, y);
    let wt = sample_gray(gray, w, h, x - radius, y);
    let mean = 0.25 * (n + s + e + wt);
    sanitize((c - mean).abs())
}

fn center_proximity(x: f32, y: f32, w: u32, h: u32) -> f32 {
    let cx = 0.5 * w.saturating_sub(1) as f32;
    let cy = 0.5 * h.saturating_sub(1) as f32;
    let nx = if cx > 0.5 { (x - cx) / cx } else { 0.0 };
    let ny = if cy > 0.5 { (y - cy) / cy } else { 0.0 };
    clamp01(1.0 - (nx * nx + ny * ny).sqrt() * 0.75)
}

fn bokeh_sample(src: &HollywoodFrame, x: f32, y: f32, coc: f32) -> [f32; 4] {
    if coc < 0.35 {
        return src.sample_bilinear(x, y);
    }
    let radius = coc.min(7.0);
    let mut acc = src.sample_bilinear(x, y);
    let mut w_sum = 1.0_f32;
    const GOLDEN: f32 = 2.399_963_2;
    let taps: u32 = 12;
    for i in 1..=taps {
        let frac = (i as f32 / taps as f32).sqrt();
        let angle = i as f32 * GOLDEN;
        let sx = x + angle.cos() * radius * frac;
        let sy = y + angle.sin() * radius * frac;
        let p = src.sample_bilinear(sx, sy);
        let boost = 1.0 + 0.45 * (0.2126 * p[0] + 0.7152 * p[1] + 0.0722 * p[2]);
        for c in 0..3 {
            acc[c] += p[c] * boost;
        }
        acc[3] += p[3] * boost;
        w_sum += boost;
    }
    [
        sanitize(acc[0] / w_sum),
        sanitize(acc[1] / w_sum),
        sanitize(acc[2] / w_sum),
        sanitize(acc[3] / w_sum),
    ]
}

fn depth_normal(depth: &[f32], w: u32, h: u32, x: i32, y: i32) -> [f32; 3] {
    let dl = sample_gray(depth, w, h, x - 1, y);
    let dr = sample_gray(depth, w, h, x + 1, y);
    let dt = sample_gray(depth, w, h, x, y - 1);
    let db = sample_gray(depth, w, h, x, y + 1);
    let nx = (dl - dr) * 6.0;
    let ny = (dt - db) * 6.0;
    let nz = 1.0_f32;
    let len = (nx * nx + ny * ny + nz * nz).sqrt().max(1e-6);
    [nx / len, ny / len, nz / len]
}

fn apply_relight(
    px: [f32; 4],
    normal: [f32; 3],
    d: f32,
    key_dir: [f32; 3],
    cfg: &DepthRelightParams,
) -> [f32; 4] {
    let ndotl = (normal[0] * key_dir[0] + normal[1] * key_dir[1] + normal[2] * key_dir[2]).max(0.0);
    let fresnel = (1.0 - normal[2].clamp(0.0, 1.0)).powf(2.2);
    let fg_weight = smoothstep(cfg.matte_threshold - 0.15, cfg.matte_threshold + 0.15, d);
    let key_gain = cfg.key_intensity * (ndotl - 0.35) * (0.45 + 0.55 * fg_weight);
    let rim_gain = cfg.rim_intensity * fresnel * (0.35 + 0.65 * fg_weight);

    let r = clamp01(px[0] + key_gain * cfg.key_color[0] + rim_gain * cfg.rim_color[0]);
    let g = clamp01(px[1] + key_gain * cfg.key_color[1] + rim_gain * cfg.rim_color[1]);
    let b = clamp01(px[2] + key_gain * cfg.key_color[2] + rim_gain * cfg.rim_color[2]);
    [lerp(px[0], r, 0.92), lerp(px[1], g, 0.92), lerp(px[2], b, 0.92), clamp01(px[3])]
}

/// Applies depth-aware bokeh, rack focus, Kelvin normal relighting, and optional matte output,
/// reusing and populating the cached edge-refined depth map inside `ctx`.
pub fn apply_json_with_ctx(
    params: &serde_json::Value,
    frame: &mut HollywoodFrame,
    _prev: Option<&HollywoodFrame>,
    ctx: &mut HollywoodContext,
) -> Result<HollywoodExecutionReport, String> {
    if !has_valid_buffer(frame) {
        return Ok(skipped_report("depth_relight", frame));
    }
    let cfg = DepthRelightParams::from_json(params);
    let key_dir = cfg.key_dir();
    let src = frame.clone();
    let w = frame.width;
    let h = frame.height;
    let needed = (w as usize).saturating_mul(h as usize);
    let depth_cache_reused = ctx
        .cached_depth
        .as_ref()
        .is_some_and(|(cw, ch, buf)| *cw == w && *ch == h && buf.len() == needed);
    let depth = ctx.depth_for(&src);
    let row_floats = (w as usize).saturating_mul(4);

    frame
        .rgba
        .par_chunks_exact_mut(row_floats)
        .enumerate()
        .for_each(|(y_usize, row)| {
            let y = y_usize as i32;
            for x_usize in 0..(w as usize) {
                let d = sample_gray(depth, w, h, x_usize as i32, y);
                let out_px = if cfg.output_matte {
                    let m = smoothstep(cfg.matte_threshold - 0.12, cfg.matte_threshold + 0.12, d);
                    [m, m, m, 1.0]
                } else {
                    let coc = (d - cfg.focus_plane).abs() * cfg.aperture * 9.0;
                    let blurred = bokeh_sample(&src, x_usize as f32, y_usize as f32, coc);
                    let normal = depth_normal(depth, w, h, x_usize as i32, y);
                    apply_relight(blurred, normal, d, key_dir, &cfg)
                };
                let base = x_usize.saturating_mul(4);
                if let Some(dst) = row.get_mut(base..base.saturating_add(4)) {
                    dst.copy_from_slice(&out_px);
                }
            }
        });

    let mean_depth = if depth.is_empty() {
        0.0
    } else {
        depth.iter().copied().sum::<f32>() / depth.len() as f32
    };
    let fg_pixels = depth
        .iter()
        .filter(|&&d| d >= cfg.matte_threshold)
        .count();
    let fg_ratio = if depth.is_empty() {
        0.0
    } else {
        fg_pixels as f32 / depth.len() as f32
    };

    Ok(HollywoodExecutionReport {
        power_id: "depth_relight".to_owned(),
        applied: true,
        width: w,
        height: h,
        metrics: json!({
            "mean_depth": mean_depth,
            "foreground_ratio": fg_ratio,
            "focus_plane": cfg.focus_plane,
            "aperture": cfg.aperture,
            "key_kelvin": cfg.key_kelvin,
            "rim_kelvin": cfg.rim_kelvin,
            "depth_cache_reused": depth_cache_reused,
            "output_matte": cfg.output_matte
        }),
        summary: format!(
            "Applied depth bokeh (focus={:.2}, aperture={:.2}) and Kelvin key/rim relighting ({:.0}K/{:.0}K, {:.1}% foreground).",
            cfg.focus_plane,
            cfg.aperture,
            cfg.key_kelvin,
            cfg.rim_kelvin,
            fg_ratio * 100.0
        ),
    })
}

/// Applies depth-aware bokeh, rack focus, normal relighting, and optional matte output.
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
    use super::{apply_json, apply_json_with_ctx, kelvin_to_rgb, spec};
    use crate::{HollywoodContext, HollywoodFrame};
    use serde_json::json;

    #[test]
    fn depth_relight_changes_pixels_and_stays_finite() {
        let mut frame = HollywoodFrame::new_filled(32, 24, [0.2, 0.25, 0.3, 1.0]);
        for y in 8..20 {
            for x in 10..22 {
                frame.set_pixel(x, y, [0.85, 0.65, 0.45, 1.0]);
            }
        }
        let before = frame.rgba.clone();
        let report = apply_json(&json!({ "aperture": 0.8, "key_intensity": 0.7 }), &mut frame, None)
            .expect("depth_relight should succeed");
        assert!(report.applied);
        assert_eq!(spec().number, 1);
        assert_ne!(frame.rgba, before);
        assert!(frame.rgba.iter().all(|v| v.is_finite()));
    }

    #[test]
    fn depth_relight_kelvin_and_context_reuse() {
        let warm = kelvin_to_rgb(2600.0);
        let cool = kelvin_to_rgb(9500.0);
        assert!(warm[0] > warm[2], "2600K must be warmer than blue: {warm:?}");
        assert!(cool[2] > cool[0], "9500K must be cooler than red: {cool:?}");

        let mut frame_a = HollywoodFrame::new_filled(24, 18, [0.3, 0.3, 0.3, 1.0]);
        let mut ctx = HollywoodContext::new();
        let r1 = apply_json_with_ctx(
            &json!({ "key_kelvin": 2800.0, "rim_kelvin": 9000.0, "key_intensity": 0.8 }),
            &mut frame_a,
            None,
            &mut ctx,
        )
        .expect("first ctx pass ok");
        assert_eq!(r1.metrics["depth_cache_reused"], false);

        let mut frame_b = HollywoodFrame::new_filled(24, 18, [0.3, 0.3, 0.3, 1.0]);
        let r2 = apply_json_with_ctx(
            &json!({ "key_kelvin": 8500.0, "rim_kelvin": 3200.0, "key_intensity": 0.8 }),
            &mut frame_b,
            None,
            &mut ctx,
        )
        .expect("second ctx pass ok");
        assert_eq!(r2.metrics["depth_cache_reused"], true);
        assert_ne!(frame_a.rgba, frame_b.rgba);
    }

    #[test]
    fn depth_relight_handles_empty_frame() {
        let mut empty = HollywoodFrame::new_filled(0, 0, [0.0; 4]);
        let report = apply_json(&json!({}), &mut empty, None).expect("empty ok");
        assert!(!report.applied);
    }
}
