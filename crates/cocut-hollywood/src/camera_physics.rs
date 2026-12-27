//! Power #3: Organic handheld cinema breathing, Vertigo dolly-zoom (radial FOV),
//! crash zoom, and directional whip-pan motion blur accumulator.

use crate::{
    HollywoodExecutionReport, HollywoodFrame, HollywoodPowerSpec, clamp01, fbm2, has_valid_buffer,
    json_f32, json_u32, sanitize, skipped_report,
};
use rayon::iter::{IndexedParallelIterator, ParallelIterator};
use rayon::slice::ParallelSliceMut;
use serde_json::json;

struct CameraPhysicsParams {
    time_s: f32,
    handheld: f32,
    roll_deg: f32,
    dolly_zoom: f32,
    crash_zoom: f32,
    whip_pan_x: f32,
    whip_pan_y: f32,
    blur_samples: u32,
}

impl CameraPhysicsParams {
    fn from_json(params: &serde_json::Value) -> Self {
        Self {
            time_s: json_f32(params, "time_s", 0.0, 0.0, 10_000.0),
            handheld: json_f32(params, "handheld", 0.35, 0.0, 2.0),
            roll_deg: json_f32(params, "roll_deg", 0.0, -45.0, 45.0),
            dolly_zoom: json_f32(params, "dolly_zoom", 0.0, -1.0, 1.0),
            crash_zoom: json_f32(params, "crash_zoom", 0.0, 0.0, 1.5),
            whip_pan_x: json_f32(params, "whip_pan_x", 0.0, -120.0, 120.0),
            whip_pan_y: json_f32(params, "whip_pan_y", 0.0, -120.0, 120.0),
            blur_samples: json_u32(params, "blur_samples", 12, 1, 32),
        }
    }
}

/// Returns the catalog specification for `camera_physics`.
#[must_use]
pub fn spec() -> HollywoodPowerSpec {
    HollywoodPowerSpec {
        id: "camera_physics",
        number: 3,
        name: "Camera Physics & Whip-Pan",
        category: "camera",
        summary: "Organic FBM/sinusoidal handheld cinema breathing, Vertigo dolly-zoom radial FOV warp, crash zoom, and directional whip-pan motion blur.",
        pro_equivalent: "Camera Shake + Directional/Zoom Blur",
        params_schema: json!({
            "type": "object",
            "properties": {
                "time_s": { "type": "number", "minimum": 0.0, "maximum": 10000.0, "default": 0.0 },
                "handheld": { "type": "number", "minimum": 0.0, "maximum": 2.0, "default": 0.35 },
                "roll_deg": { "type": "number", "minimum": -45.0, "maximum": 45.0, "default": 0.0 },
                "dolly_zoom": { "type": "number", "minimum": -1.0, "maximum": 1.0, "default": 0.0 },
                "crash_zoom": { "type": "number", "minimum": 0.0, "maximum": 1.5, "default": 0.0 },
                "whip_pan_x": { "type": "number", "minimum": -120.0, "maximum": 120.0, "default": 0.0 },
                "whip_pan_y": { "type": "number", "minimum": -120.0, "maximum": 120.0, "default": 0.0 },
                "blur_samples": { "type": "integer", "minimum": 1, "maximum": 32, "default": 12 }
            }
        }),
    }
}

fn handheld_offsets(time_s: f32, strength: f32, w: f32, h: f32) -> (f32, f32, f32) {
    let t = time_s * 1.15;
    let nx = fbm2(t, 1.3, 17, 3) * 2.0 - 1.0;
    let ny = fbm2(t * 0.92, 5.7, 31, 3) * 2.0 - 1.0;
    let breath_x = 0.65 * nx + 0.35 * (time_s * 1.9).sin();
    let breath_y = 0.65 * ny + 0.35 * (time_s * 1.3 + 0.8).cos();
    let roll = (0.6 * (fbm2(t * 0.7, 9.1, 53, 2) * 2.0 - 1.0) + 0.4 * (time_s * 0.85).sin())
        * 0.028
        * strength;
    let amp_x = w * 0.018 * strength;
    let amp_y = h * 0.018 * strength;
    (breath_x * amp_x, breath_y * amp_y, roll)
}

struct CameraTransform {
    cx: f32,
    cy: f32,
    cos_r: f32,
    sin_r: f32,
    dolly_zoom: f32,
    crash_zoom: f32,
    offset_x: f32,
    offset_y: f32,
}

fn map_camera_coord(xf: f32, yf: f32, tf: &CameraTransform) -> (f32, f32) {
    let dx = xf - tf.cx;
    let dy = yf - tf.cy;
    let norm = tf.cx.max(tf.cy).max(1.0);
    let r = (dx * dx + dy * dy).sqrt() / norm;
    let radial_fov = 1.0 + tf.dolly_zoom * 0.32 * r * r;
    let zoom = (1.0 + tf.crash_zoom * 0.45) * radial_fov.max(0.25);
    let sx = dx / zoom;
    let sy = dy / zoom;
    let rx = sx * tf.cos_r - sy * tf.sin_r;
    let ry = sx * tf.sin_r + sy * tf.cos_r;
    (tf.cx + rx + tf.offset_x, tf.cy + ry + tf.offset_y)
}

/// Applies handheld cinema motion, dolly-zoom, crash zoom, and whip-pan blur.
pub fn apply_json(
    params: &serde_json::Value,
    frame: &mut HollywoodFrame,
    _prev: Option<&HollywoodFrame>,
) -> Result<HollywoodExecutionReport, String> {
    if !has_valid_buffer(frame) {
        return Ok(skipped_report("camera_physics", frame));
    }
    let cfg = CameraPhysicsParams::from_json(params);
    let w = frame.width;
    let h = frame.height;
    let cx = 0.5 * w.saturating_sub(1) as f32;
    let cy = 0.5 * h.saturating_sub(1) as f32;

    let (hh_x, hh_y, hh_roll) = handheld_offsets(cfg.time_s, cfg.handheld, w as f32, h as f32);
    let total_roll = cfg.roll_deg.to_radians() + hh_roll;
    let cos_r = total_roll.cos();
    let sin_r = total_roll.sin();
    let samples = cfg.blur_samples.max(1);
    let src = frame.clone();
    let row_floats = (w as usize).saturating_mul(4);

    frame
        .rgba
        .par_chunks_exact_mut(row_floats)
        .enumerate()
        .for_each(|(y_usize, row)| {
            let yf = y_usize as f32;
            for x_usize in 0..(w as usize) {
                let xf = x_usize as f32;
                let mut acc = [0.0_f32; 4];
                for s in 0..samples {
                    let frac = if samples > 1 {
                        s as f32 / (samples - 1) as f32 - 0.5
                    } else {
                        0.0
                    };
                    let ox = hh_x + cfg.whip_pan_x * frac;
                    let oy = hh_y + cfg.whip_pan_y * frac;
                    let crash_step = cfg.crash_zoom * frac * 0.35;
                    let step_zoom = (cfg.crash_zoom + crash_step).max(0.0);
                    let tf = CameraTransform {
                        cx,
                        cy,
                        cos_r,
                        sin_r,
                        dolly_zoom: cfg.dolly_zoom,
                        crash_zoom: if step_zoom.is_nan() { 0.0 } else { step_zoom },
                        offset_x: ox,
                        offset_y: oy,
                    };
                    let (sx, sy) = map_camera_coord(xf, yf, &tf);
                    let p = src.sample_bilinear(sx, sy);
                    for c in 0..4 {
                        acc[c] += p[c];
                    }
                }
                let inv = 1.0 / samples as f32;
                let px = [
                    clamp01(sanitize(acc[0] * inv)),
                    clamp01(sanitize(acc[1] * inv)),
                    clamp01(sanitize(acc[2] * inv)),
                    clamp01(sanitize(acc[3] * inv)),
                ];
                let base = x_usize.saturating_mul(4);
                if let Some(dst) = row.get_mut(base..base.saturating_add(4)) {
                    dst.copy_from_slice(&px);
                }
            }
        });

    Ok(HollywoodExecutionReport {
        power_id: "camera_physics".to_owned(),
        applied: true,
        width: w,
        height: h,
        metrics: json!({
            "offset_x": hh_x,
            "offset_y": hh_y,
            "roll_rad": total_roll,
            "dolly_zoom": cfg.dolly_zoom,
            "crash_zoom": cfg.crash_zoom,
            "blur_samples": samples
        }),
        summary: format!(
            "Applied handheld ({:.2}), dolly-zoom ({:.2}), crash zoom ({:.2}), whip-pan ({:.1}, {:.1}) over {} samples.",
            cfg.handheld, cfg.dolly_zoom, cfg.crash_zoom, cfg.whip_pan_x, cfg.whip_pan_y, samples
        ),
    })
}

#[cfg(test)]
mod tests {
    use super::{apply_json, spec};
    use crate::HollywoodFrame;
    use serde_json::json;

    #[test]
    fn camera_physics_warps_and_blurs_safely() {
        let mut frame = HollywoodFrame::new_filled(32, 24, [0.05, 0.05, 0.08, 1.0]);
        for y in 6..18 {
            for x in 10..22 {
                frame.set_pixel(x, y, [0.9, 0.8, 0.3, 1.0]);
            }
        }
        let before = frame.rgba.clone();
        let report = apply_json(
            &json!({
                "time_s": 1.2,
                "handheld": 0.6,
                "dolly_zoom": 0.5,
                "crash_zoom": 0.3,
                "whip_pan_x": 14.0
            }),
            &mut frame,
            None,
        )
        .expect("camera_physics should succeed");
        assert!(report.applied);
        assert_eq!(spec().number, 3);
        assert_ne!(frame.rgba, before);
        assert!(frame.rgba.iter().all(|v| v.is_finite()));
    }
}
