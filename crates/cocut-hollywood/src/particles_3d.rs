#![forbid(unsafe_code)]

use crate::{HollywoodExecutionReport, HollywoodFrame, HollywoodPowerSpec};
use serde_json::{Value, json};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ParticleMode {
    Sparks,
    Ribbons,
    InkTrails,
    Shatter,
    EnergyArcs,
}

impl ParticleMode {
    fn from_str(s: &str) -> Self {
        match s.to_ascii_lowercase().as_str() {
            "ribbons" | "ribbon" => Self::Ribbons,
            "ink_trails" | "ink" => Self::InkTrails,
            "shatter" => Self::Shatter,
            "energy_arcs" | "arcs" | "energy" => Self::EnergyArcs,
            _ => Self::Sparks,
        }
    }

    fn as_str(self) -> &'static str {
        match self {
            Self::Sparks => "sparks",
            Self::Ribbons => "ribbons",
            Self::InkTrails => "ink_trails",
            Self::Shatter => "shatter",
            Self::EnergyArcs => "energy_arcs",
        }
    }
}

#[derive(Clone, Debug)]
struct ParticlesConfig {
    mode: ParticleMode,
    count: usize,
    time_sec: f32,
    gravity: f32,
    turbulence: f32,
    audio_energy: f32,
    seed: u64,
    depth_clip: bool,
    intensity: f32,
}

impl ParticlesConfig {
    fn from_json(params: &Value) -> Self {
        Self {
            mode: ParticleMode::from_str(
                params
                    .get("mode")
                    .and_then(Value::as_str)
                    .unwrap_or("sparks"),
            ),
            count: params
                .get("count")
                .and_then(Value::as_u64)
                .map(|v| v as usize)
                .unwrap_or(96)
                .clamp(1, 600),
            time_sec: get_f32(params, "time_sec", 0.65).clamp(0.0, 600.0),
            gravity: get_f32(params, "gravity", 0.65).clamp(-4.0, 4.0),
            turbulence: get_f32(params, "turbulence", 0.4).clamp(0.0, 3.0),
            audio_energy: get_f32(params, "audio_energy", 0.6).clamp(0.0, 2.0),
            seed: params
                .get("seed")
                .and_then(Value::as_u64)
                .unwrap_or(1337),
            depth_clip: params
                .get("depth_clip")
                .and_then(Value::as_bool)
                .unwrap_or(true),
            intensity: get_f32(params, "intensity", 0.9).clamp(0.0, 2.0),
        }
    }
}

struct Rng64(u64);

impl Rng64 {
    fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    fn next_f32(&mut self) -> f32 {
        (self.next_u64() >> 40) as f32 / ((1u64 << 24) as f32)
    }

    fn range(&mut self, lo: f32, hi: f32) -> f32 {
        lo + (hi - lo) * self.next_f32()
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
        id: "particles_3d",
        number: 15,
        name: "3D Perspective Particle System",
        category: "vfx",
        summary: "Deterministic 3D pinhole-projected particle engine (sparks, ribbons, ink trails, shatter shards, energy arcs) with gravity, turbulence, audio-energy reactivity, bloom splats, and depth z-clipping.",
        pro_equivalent: "Trapcode Particular / After Effects Particle World / Houdini POP",
        params_schema: json!({
            "type": "object",
            "properties": {
                "mode": { "type": "string", "enum": ["sparks", "ribbons", "ink_trails", "shatter", "energy_arcs"], "default": "sparks" },
                "count": { "type": "integer", "minimum": 1, "maximum": 600, "default": 96 },
                "time_sec": { "type": "number", "minimum": 0.0, "maximum": 600.0, "default": 0.65 },
                "gravity": { "type": "number", "minimum": -4.0, "maximum": 4.0, "default": 0.65 },
                "turbulence": { "type": "number", "minimum": 0.0, "maximum": 3.0, "default": 0.4 },
                "audio_energy": { "type": "number", "minimum": 0.0, "maximum": 2.0, "default": 0.6 },
                "seed": { "type": "integer", "minimum": 0, "default": 1337 },
                "depth_clip": { "type": "boolean", "default": true },
                "intensity": { "type": "number", "minimum": 0.0, "maximum": 2.0, "default": 0.9 }
            }
        }),
    }
}

fn particle_color(mode: ParticleMode, t: f32) -> [f32; 3] {
    match mode {
        ParticleMode::Sparks => [1.0, 0.55 + 0.35 * (1.0 - t), 0.14 + 0.25 * (1.0 - t)],
        ParticleMode::Ribbons => [0.22 + 0.65 * t, 0.72, 1.0 - 0.2 * t],
        ParticleMode::InkTrails => [0.06, 0.05, 0.08],
        ParticleMode::Shatter => [0.78, 0.88, 0.98],
        ParticleMode::EnergyArcs => [0.35, 0.88, 1.0],
    }
}

fn sim_pos(p0: [f32; 3], vel: [f32; 3], age: f32, phase: f32, cfg: &ParticlesConfig) -> [f32; 3] {
    let e_boost = 1.0 + cfg.audio_energy * 0.55;
    let tx = (age * 3.1 + phase).sin() * cfg.turbulence * 0.28 * e_boost;
    let ty = (age * 2.4 + phase * 1.7).cos() * cfg.turbulence * 0.18 * e_boost;
    let tz = (age * 2.9 - phase).sin() * cfg.turbulence * 0.22;
    [
        p0[0] + vel[0] * age * e_boost + tx,
        p0[1] + vel[1] * age * e_boost + 0.5 * cfg.gravity * age * age + ty,
        p0[2] + vel[2] * age + tz,
    ]
}

fn project(p: [f32; 3], w: f32, h: f32) -> Option<(f32, f32, f32)> {
    if p[2] <= 0.35 || p[2] > 12.0 {
        return None;
    }
    let focal = h * 0.92;
    let sx = w * 0.5 + (p[0] * focal) / p[2];
    let sy = h * 0.5 + (p[1] * focal) / p[2];
    if sx.is_finite() && sy.is_finite() {
        Some((sx, sy, p[2]))
    } else {
        None
    }
}

fn splat_bloom(
    frame: &mut HollywoodFrame,
    pos: [f32; 2],
    radius: f32,
    color: [f32; 3],
    weight: f32,
    additive: bool,
) -> usize {
    let (sx, sy) = (pos[0], pos[1]);
    let r = radius.ceil().clamp(1.0, 14.0) as i32;
    let cx = sx.round() as i32;
    let cy = sy.round() as i32;
    let inv_r2 = 1.0 / (radius * radius).max(0.5);
    let mut touched = 0usize;
    for y in (cy - r).max(0)..=(cy + r).min(frame.height as i32 - 1) {
        let dy = y as f32 - sy;
        for x in (cx - r).max(0)..=(cx + r).min(frame.width as i32 - 1) {
            let dx = x as f32 - sx;
            let fall = (-(dx * dx + dy * dy) * inv_r2 * 2.2).exp() * weight;
            if fall < 0.01 {
                continue;
            }
            let cur = frame.pixel(x as u32, y as u32);
            let next = if additive {
                [
                    sanitize(cur[0] + color[0] * fall),
                    sanitize(cur[1] + color[1] * fall),
                    sanitize(cur[2] + color[2] * fall),
                    cur[3],
                ]
            } else {
                let a = fall.clamp(0.0, 0.92);
                [
                    sanitize(cur[0] * (1.0 - a) + color[0] * a),
                    sanitize(cur[1] * (1.0 - a) + color[1] * a),
                    sanitize(cur[2] * (1.0 - a) + color[2] * a),
                    cur[3],
                ]
            };
            frame.set_pixel(x as u32, y as u32, next);
            touched += 1;
        }
    }
    touched
}

fn draw_shard(
    frame: &mut HollywoodFrame,
    pos: [f32; 2],
    size: f32,
    angle: f32,
    color: [f32; 3],
    weight: f32,
) -> usize {
    let (sx, sy) = (pos[0], pos[1]);
    let r = size.ceil().clamp(2.0, 12.0) as i32;
    let cx = sx.round() as i32;
    let cy = sy.round() as i32;
    let cos_a = angle.cos();
    let sin_a = angle.sin();
    let mut touched = 0usize;
    for y in (cy - r).max(0)..=(cy + r).min(frame.height as i32 - 1) {
        for x in (cx - r).max(0)..=(cx + r).min(frame.width as i32 - 1) {
            let dx = x as f32 - sx;
            let dy = y as f32 - sy;
            let rx = (dx * cos_a - dy * sin_a) / size.max(1.0);
            let ry = (dx * sin_a + dy * cos_a) / size.max(1.0);
            if rx + ry < 0.7 && rx - ry * 0.6 > -0.6 && ry > -0.55 {
                let cur = frame.pixel(x as u32, y as u32);
                let shade = (0.55 + 0.45 * (rx + 0.5)).clamp(0.25, 1.0);
                let a = (weight * 0.8).clamp(0.0, 0.9);
                frame.set_pixel(
                    x as u32,
                    y as u32,
                    [
                        sanitize(cur[0] * (1.0 - a) + color[0] * shade * a),
                        sanitize(cur[1] * (1.0 - a) + color[1] * shade * a),
                        sanitize(cur[2] * (1.0 - a) + color[2] * shade * a),
                        cur[3],
                    ],
                );
                touched += 1;
            }
        }
    }
    touched
}

fn depth_occlusion_ok(frame: &HollywoodFrame, sx: f32, sy: f32, z: f32) -> bool {
    let x = sx.round().clamp(0.0, (frame.width - 1) as f32) as u32;
    let y = sy.round().clamp(0.0, (frame.height - 1) as f32) as u32;
    let p = frame.pixel(x, y);
    let luma = 0.2126 * p[0] + 0.7152 * p[1] + 0.0722 * p[2];
    let est_depth = 1.1 + (1.0 - y as f32 / frame.height.max(1) as f32) * 3.0 + (1.0 - luma) * 1.4;
    z <= est_depth + 2.2
}

pub fn apply_json(
    params: &Value,
    frame: &mut HollywoodFrame,
    _prev: Option<&HollywoodFrame>,
) -> Result<HollywoodExecutionReport, String> {
    if !frame_valid(frame) {
        return Ok(HollywoodExecutionReport {
            power_id: "particles_3d".to_string(),
            applied: false,
            width: frame.width,
            height: frame.height,
            metrics: json!({ "reason": "empty_or_invalid_frame" }),
            summary: "Skipped particles_3d on empty frame.".to_string(),
        });
    }
    let cfg = ParticlesConfig::from_json(params);
    let w = frame.width as f32;
    let h = frame.height as f32;
    let mut rng = Rng64(cfg.seed);
    let additive = cfg.mode != ParticleMode::InkTrails;
    let mut visible = 0usize;
    let mut z_clipped = 0usize;
    let mut splat_pixels = 0usize;
    let trail_steps = match cfg.mode {
        ParticleMode::Ribbons | ParticleMode::InkTrails => 8,
        ParticleMode::EnergyArcs => 6,
        _ => 3,
    };

    for i in 0..cfg.count {
        let p0 = [
            rng.range(-0.45, 0.45),
            rng.range(-0.35, 0.35),
            rng.range(1.4, 4.4),
        ];
        let vel = [
            rng.range(-1.2, 1.2),
            rng.range(-1.4, 0.4),
            rng.range(-0.8, 0.8),
        ];
        let life = rng.range(0.6, 2.2);
        let phase = rng.range(0.0, std::f32::consts::TAU);
        let base_age = (cfg.time_sec + phase * 0.2) % life;
        let t_norm = (i as f32) / (cfg.count.max(1) as f32);
        let color = particle_color(cfg.mode, t_norm);
        let mut any_vis = false;

        for s in 0..trail_steps {
            let age = (base_age - s as f32 * 0.04).max(0.0);
            let mut pos = sim_pos(p0, vel, age, phase, &cfg);
            if cfg.mode == ParticleMode::EnergyArcs {
                pos[0] += ((age * 24.0 + s as f32 * 2.3).sin()) * 0.06 * (1.0 + cfg.audio_energy);
            }
            let Some((sx, sy, z)) = project(pos, w, h) else {
                z_clipped += 1;
                continue;
            };
            if cfg.depth_clip && !depth_occlusion_ok(frame, sx, sy, z) {
                z_clipped += 1;
                continue;
            }
            any_vis = true;
            let fade = (1.0 - s as f32 / trail_steps as f32) * (1.0 - base_age / life * 0.4);
            let weight = fade * cfg.intensity * (0.75 + cfg.audio_energy * 0.35);
            let radius = (4.8 / z).clamp(1.2, 9.0) * (1.0 - s as f32 * 0.08);
            splat_pixels += if cfg.mode == ParticleMode::Shatter && s == 0 {
                draw_shard(frame, [sx, sy], radius * 1.4, age * 4.5 + phase, color, weight)
            } else {
                splat_bloom(frame, [sx, sy], radius, color, weight * 0.65, additive)
            };
        }
        if any_vis {
            visible += 1;
        }
    }

    Ok(HollywoodExecutionReport {
        power_id: "particles_3d".to_string(),
        applied: true,
        width: frame.width,
        height: frame.height,
        metrics: json!({
            "mode": cfg.mode.as_str(),
            "particle_count": cfg.count,
            "visible_count": visible,
            "z_clipped_count": z_clipped,
            "audio_energy": cfg.audio_energy,
            "splat_pixels": splat_pixels
        }),
        summary: format!(
            "Rendered {visible}/{} 3D {} particles ({splat_pixels} splat pixels, {z_clipped} clipped).",
            cfg.count,
            cfg.mode.as_str()
        ),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn particles_3d_supports_all_modes_deterministically() {
        for mode in ["sparks", "ribbons", "ink_trails", "shatter", "energy_arcs"] {
            let mut a = HollywoodFrame::new_filled(64, 48, [0.25, 0.28, 0.32, 1.0]);
            let mut b = a.clone();
            let params = json!({ "mode": mode, "count": 48, "seed": 99, "audio_energy": 1.1 });
            let ra = apply_json(&params, &mut a, None).expect("particles a ok");
            let rb = apply_json(&params, &mut b, None).expect("particles b ok");
            assert!(ra.applied && rb.applied);
            assert_eq!(a.rgba, b.rgba, "mode {mode} must be deterministic");
            assert!(a.rgba.iter().all(|v| v.is_finite()));
        }
    }
}
