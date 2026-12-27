//! Power #5: Depth-aware volumetric god rays, drifting embers/dust motes,
//! FBM smoke wisps, refracting lens rain droplets, and heat haze displacement.

use crate::{
    HollywoodContext, HollywoodExecutionReport, HollywoodFrame, HollywoodPowerSpec, clamp01, fbm2,
    has_valid_buffer, hash2, json_f32, lerp, luma, sample_gray, separable_box_blur_rgba,
    skipped_report, smoothstep,
};
use rayon::iter::{IndexedParallelIterator, ParallelIterator};
use rayon::slice::ParallelSliceMut;
use serde_json::json;

struct AtmosphereParams {
    time_s: f32,
    god_rays: f32,
    smoke: f32,
    embers: f32,
    rain: f32,
    heat_haze: f32,
    light_x: f32,
    light_y: f32,
    depth_occlusion: f32,
}

impl AtmosphereParams {
    fn from_json(params: &serde_json::Value) -> Self {
        Self {
            time_s: json_f32(params, "time_s", 0.0, 0.0, 10_000.0),
            god_rays: json_f32(params, "god_rays", 0.45, 0.0, 2.0),
            smoke: json_f32(params, "smoke", 0.35, 0.0, 1.5),
            embers: json_f32(params, "embers", 0.30, 0.0, 2.0),
            rain: json_f32(params, "rain", 0.25, 0.0, 1.5),
            heat_haze: json_f32(params, "heat_haze", 0.25, 0.0, 2.0),
            light_x: json_f32(params, "light_x", 0.25, 0.0, 1.0),
            light_y: json_f32(params, "light_y", 0.15, 0.0, 1.0),
            depth_occlusion: json_f32(params, "depth_occlusion", 0.72, 0.0, 1.0),
        }
    }
}

/// Returns the catalog specification for `atmosphere`.
#[must_use]
pub fn spec() -> HollywoodPowerSpec {
    HollywoodPowerSpec {
        id: "atmosphere",
        number: 5,
        name: "Volumetric Atmosphere & Weather",
        category: "atmosphere",
        summary: "Depth-aware volumetric god rays, FBM smoke wisps, drifting embers/dust motes, refracting lens rain droplets, and heat haze passing behind foreground subjects.",
        pro_equivalent: "Trapcode/Volumetric Light + WeatherFX",
        params_schema: json!({
            "type": "object",
            "properties": {
                "time_s": { "type": "number", "minimum": 0.0, "maximum": 10000.0, "default": 0.0 },
                "god_rays": { "type": "number", "minimum": 0.0, "maximum": 2.0, "default": 0.45 },
                "smoke": { "type": "number", "minimum": 0.0, "maximum": 1.5, "default": 0.35 },
                "embers": { "type": "number", "minimum": 0.0, "maximum": 2.0, "default": 0.30 },
                "rain": { "type": "number", "minimum": 0.0, "maximum": 1.5, "default": 0.25 },
                "heat_haze": { "type": "number", "minimum": 0.0, "maximum": 2.0, "default": 0.25 },
                "light_x": { "type": "number", "minimum": 0.0, "maximum": 1.0, "default": 0.25 },
                "light_y": { "type": "number", "minimum": 0.0, "maximum": 1.0, "default": 0.15 },
                "depth_occlusion": { "type": "number", "minimum": 0.0, "maximum": 1.0, "default": 0.72 }
            }
        }),
    }
}

fn god_ray_intensity(
    src: &HollywoodFrame,
    depth: &[f32],
    xf: f32,
    yf: f32,
    cfg: &AtmosphereParams,
) -> f32 {
    if cfg.god_rays <= 0.001 {
        return 0.0;
    }
    let lx = cfg.light_x * src.width.saturating_sub(1) as f32;
    let ly = cfg.light_y * src.height.saturating_sub(1) as f32;
    let steps = 10_u32;
    let mut acc = 0.0_f32;
    let mut decay = 1.0_f32;
    let mut w_sum = 0.0_f32;
    for s in 1..=steps {
        let t = s as f32 / steps as f32;
        let sx = lerp(xf, lx, t * 0.85);
        let sy = lerp(yf, ly, t * 0.85);
        let sample = src.sample_bilinear(sx, sy);
        let occl = sample_gray(depth, src.width, src.height, sx.round() as i32, sy.round() as i32);
        let clear = 1.0 - smoothstep(0.62, 0.92, occl) * cfg.depth_occlusion;
        acc += (0.25 + luma(sample)) * clear * decay;
        w_sum += decay;
        decay *= 0.88;
    }
    let dist_norm = (((xf - lx) / src.width.max(1) as f32).powi(2)
        + ((yf - ly) / src.height.max(1) as f32).powi(2))
    .sqrt();
    let radial = 1.0 - smoothstep(0.05, 1.35, dist_norm);
    if w_sum > 0.0 {
        (acc / w_sum) * radial * cfg.god_rays
    } else {
        0.0
    }
}

fn ember_contribution(x: u32, y: u32, time_s: f32, strength: f32) -> [f32; 3] {
    if strength <= 0.001 {
        return [0.0; 3];
    }
    let cell = 14.0_f32;
    let drift_y = time_s * 18.0;
    let drift_x = (time_s * 1.4).sin() * 6.0;
    let gx = (x as f32 + drift_x) / cell;
    let gy = (y as f32 + drift_y) / cell;
    let ix = gx.floor() as i32;
    let iy = gy.floor() as i32;
    let spawn = hash2(ix, iy, 907);
    if spawn < 0.78 {
        return [0.0; 3];
    }
    let fx = gx - ix as f32;
    let fy = gy - iy as f32;
    let px = 0.2 + 0.6 * hash2(ix, iy, 1217);
    let py = 0.2 + 0.6 * hash2(ix, iy, 1553);
    let dist = ((fx - px).powi(2) + (fy - py).powi(2)).sqrt();
    let radius = 0.06 + 0.14 * hash2(ix, iy, 2029);
    let core = 1.0 - smoothstep(0.0, radius, dist);
    let flicker = 0.65 + 0.35 * (time_s * 9.0 + spawn * 20.0).sin();
    let e = core * flicker * strength;
    [e * 1.0, e * 0.56, e * 0.18]
}

fn rain_refraction(x: f32, y: f32, time_s: f32, strength: f32) -> (f32, f32, f32) {
    if strength <= 0.001 {
        return (0.0, 0.0, 0.0);
    }
    let cell_x = 18.0_f32;
    let cell_y = 26.0_f32;
    let gx = x / cell_x;
    let gy = (y - time_s * 42.0) / cell_y;
    let ix = gx.floor() as i32;
    let iy = gy.floor() as i32;
    if hash2(ix, iy, 3119) < 0.62 {
        return (0.0, 0.0, 0.0);
    }
    let dx = (gx - ix as f32) - (0.25 + 0.5 * hash2(ix, iy, 3557));
    let dy = (gy - iy as f32) - (0.25 + 0.5 * hash2(ix, iy, 4001));
    let dist = (dx * dx + (dy * 0.72).powi(2)).sqrt();
    let radius = 0.18 + 0.12 * hash2(ix, iy, 4513);
    if dist >= radius {
        return (0.0, 0.0, 0.0);
    }
    let lens = 1.0 - dist / radius;
    let spec = (1.0 - smoothstep(0.0, radius * 0.45, ((dx + 0.05).powi(2) + (dy + 0.07).powi(2)).sqrt()))
        * 0.25
        * strength;
    (dx * lens * 14.0 * strength, dy * lens * 10.0 * strength, spec)
}

/// Applies depth-aware volumetric god rays, smoke glow, embers, rain droplets, and heat haze,
/// reusing the cached edge-refined depth map from `ctx` and softening volumetrics with O(1) blur.
pub fn apply_json_with_ctx(
    params: &serde_json::Value,
    frame: &mut HollywoodFrame,
    _prev: Option<&HollywoodFrame>,
    ctx: &mut HollywoodContext,
) -> Result<HollywoodExecutionReport, String> {
    if !has_valid_buffer(frame) {
        return Ok(skipped_report("atmosphere", frame));
    }
    let cfg = AtmosphereParams::from_json(params);
    let w = frame.width;
    let h = frame.height;
    let src = frame.clone();
    let needed = (w as usize).saturating_mul(h as usize);
    let depth_cache_reused = ctx
        .cached_depth
        .as_ref()
        .is_some_and(|(cw, ch, buf)| *cw == w && *ch == h && buf.len() == needed);
    let depth = ctx.depth_for(&src);
    let row_floats = (w as usize).saturating_mul(4);
    let total = needed.saturating_mul(4);

    let vol_glow = if cfg.god_rays > 0.001 || cfg.smoke > 0.001 {
        let mut raw_vol = vec![0.0_f32; total];
        raw_vol
            .par_chunks_exact_mut(row_floats)
            .enumerate()
            .for_each(|(y_usize, row)| {
                let yf = y_usize as f32;
                for x_usize in 0..(w as usize) {
                    let xf = x_usize as f32;
                    let d = sample_gray(depth, w, h, x_usize as i32, y_usize as i32);
                    let behind_fg = 1.0 - smoothstep(0.55, 0.88, d) * cfg.depth_occlusion;
                    let rays = god_ray_intensity(&src, depth, xf, yf, &cfg) * behind_fg;
                    let smoke_val = fbm2(
                        xf * 0.025 + cfg.time_s * 0.25,
                        yf * 0.028 - cfg.time_s * 0.12,
                        211,
                        4,
                    ) * cfg.smoke
                        * behind_fg;
                    let base = x_usize.saturating_mul(4);
                    if let Some(dst) = row.get_mut(base..base.saturating_add(4)) {
                        dst.copy_from_slice(&[rays, smoke_val, behind_fg, 1.0]);
                    }
                }
            });
        let glow_radius = ((w.min(h) as usize) / 28).clamp(2, 12);
        separable_box_blur_rgba(&raw_vol, w, h, glow_radius)
    } else {
        Vec::new()
    };

    frame
        .rgba
        .par_chunks_exact_mut(row_floats)
        .enumerate()
        .for_each(|(y_usize, row)| {
            let yf = y_usize as f32;
            let row_off = y_usize.saturating_mul(row_floats);
            for x_usize in 0..(w as usize) {
                let xf = x_usize as f32;
                let d = sample_gray(depth, w, h, x_usize as i32, y_usize as i32);
                let behind_fg = 1.0 - smoothstep(0.55, 0.88, d) * cfg.depth_occlusion;

                let haze_x = (fbm2(xf * 0.07, yf * 0.07 - cfg.time_s * 1.4, 71, 2) - 0.5)
                    * 4.5
                    * cfg.heat_haze
                    * behind_fg;
                let haze_y = (fbm2(xf * 0.07 + 3.1, yf * 0.05 - cfg.time_s * 2.1, 97, 2) - 0.5)
                    * 3.5
                    * cfg.heat_haze
                    * behind_fg;
                let (rx, ry, r_spec) = rain_refraction(xf, yf, cfg.time_s, cfg.rain);

                let base_px = src.sample_bilinear(xf + haze_x + rx, yf + haze_y + ry);
                let v_idx = row_off.saturating_add(x_usize.saturating_mul(4));
                let rays = vol_glow.get(v_idx).copied().unwrap_or(0.0) * behind_fg;
                let smoke_val = vol_glow.get(v_idx.saturating_add(1)).copied().unwrap_or(0.0) * behind_fg;
                let ember = ember_contribution(x_usize as u32, y_usize as u32, cfg.time_s, cfg.embers);

                let smoke_rgb = [0.68, 0.72, 0.78];
                let ray_rgb = [1.0, 0.88, 0.65];
                let out_px = [
                    clamp01(lerp(base_px[0], smoke_rgb[0], (smoke_val * 0.45).min(0.65)) + rays * ray_rgb[0] * 0.52 + ember[0] * behind_fg + r_spec),
                    clamp01(lerp(base_px[1], smoke_rgb[1], (smoke_val * 0.45).min(0.65)) + rays * ray_rgb[1] * 0.52 + ember[1] * behind_fg + r_spec),
                    clamp01(lerp(base_px[2], smoke_rgb[2], (smoke_val * 0.45).min(0.65)) + rays * ray_rgb[2] * 0.52 + ember[2] * behind_fg + r_spec * 1.15),
                    clamp01(base_px[3]),
                ];
                let base = x_usize.saturating_mul(4);
                if let Some(dst) = row.get_mut(base..base.saturating_add(4)) {
                    dst.copy_from_slice(&out_px);
                }
            }
        });

    Ok(HollywoodExecutionReport {
        power_id: "atmosphere".to_owned(),
        applied: true,
        width: w,
        height: h,
        metrics: json!({
            "god_rays": cfg.god_rays,
            "smoke": cfg.smoke,
            "embers": cfg.embers,
            "rain": cfg.rain,
            "heat_haze": cfg.heat_haze,
            "depth_occlusion": cfg.depth_occlusion,
            "depth_cache_reused": depth_cache_reused
        }),
        summary: format!(
            "Rendered depth-aware atmosphere (god_rays={:.2}, smoke={:.2}, embers={:.2}, rain={:.2}, haze={:.2}).",
            cfg.god_rays, cfg.smoke, cfg.embers, cfg.rain, cfg.heat_haze
        ),
    })
}

/// Applies depth-aware volumetric god rays, smoke, embers, rain droplets, and heat haze.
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
    fn atmosphere_modifies_frame_and_preserves_finiteness() {
        let mut frame = HollywoodFrame::new_filled(40, 28, [0.12, 0.16, 0.22, 1.0]);
        for y in 4..10 {
            for x in 4..12 {
                frame.set_pixel(x, y, [1.0, 0.95, 0.8, 1.0]);
            }
        }
        let before = frame.rgba.clone();
        let report = apply_json(
            &json!({ "god_rays": 0.9, "smoke": 0.6, "embers": 0.9, "rain": 0.6, "heat_haze": 0.5, "time_s": 0.8 }),
            &mut frame,
            None,
        )
        .expect("atmosphere should succeed");
        assert!(report.applied);
        assert_eq!(spec().number, 5);
        assert_ne!(frame.rgba, before);
        assert!(frame.rgba.iter().all(|v| v.is_finite()));
    }

    #[test]
    fn atmosphere_reuses_depth_context() {
        let mut frame = HollywoodFrame::new_filled(32, 24, [0.15, 0.2, 0.25, 1.0]);
        let mut ctx = HollywoodContext::new();
        let _ = ctx.depth_for(&frame);
        let report = apply_json_with_ctx(&json!({ "god_rays": 0.7 }), &mut frame, None, &mut ctx)
            .expect("atmosphere with ctx ok");
        assert_eq!(report.metrics["depth_cache_reused"], true);
    }
}
