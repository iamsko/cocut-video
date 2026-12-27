//! #6 Infinite Zoom World Canvas.
//!
//! Log-scale `exp2(octave)` floating-origin multi-octave scene pyramid for
//! `0.0..=64.0+` octave zoom transitions with zero f32 jitter and cross-octave mip blending.

use serde::{Deserialize, Serialize};

use crate::math::{
    ACCENT_AMBER, ACCENT_CYAN, OBSIDIAN_GRID, PreviewCanvas, Vec2, clamp_finite, finite_or,
    smoothstep,
};

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct OctaveLayer {
    pub id: String,
    pub label: String,
    pub octave: f64,
    pub center: Vec2,
    pub tint: [f32; 3],
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct FloatingOriginCamera {
    pub octave: f64,
    pub origin_x: f64,
    pub origin_y: f64,
}

impl Default for FloatingOriginCamera {
    fn default() -> Self {
        Self {
            octave: 0.0,
            origin_x: 0.0,
            origin_y: 0.0,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct OctaveSample {
    pub id: String,
    pub label: String,
    pub octave: f64,
    pub relative_scale_log2: f64,
    pub local_scale_f32: f32,
    pub blend_weight: f64,
    pub offset_local: [f32; 2],
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct InfiniteZoomScene {
    pub layers: Vec<OctaveLayer>,
    pub camera: FloatingOriginCamera,
}

/// Evaluate cross-octave mip blend weights using a smooth triangular tent kernel.
/// Returns `(layer_id, relative_scale, weight)` where weights are finite in `0..=1`.
pub fn evaluate_octave_weights(layers: &[OctaveLayer], camera_octave: f64) -> Vec<OctaveSample> {
    let cam_oct = clamp_finite(camera_octave, -16.0, 128.0, 0.0);
    let mut out = Vec::with_capacity(layers.len());
    for layer in layers {
        let diff = clamp_finite(layer.octave - cam_oct, -64.0, 64.0, 0.0);
        let dist = diff.abs();
        let raw_w = (1.0 - dist / 1.5).clamp(0.0, 1.0);
        let weight = smoothstep(raw_w);
        // Clamp exponent sent to f32 exp2 so local rendering never overflows or suffers f32 jitter.
        let safe_diff = diff.clamp(-12.0, 12.0);
        let local_scale = safe_diff.exp2() as f32;
        out.push(OctaveSample {
            id: layer.id.clone(),
            label: layer.label.clone(),
            octave: finite_or(layer.octave, 0.0),
            relative_scale_log2: diff,
            local_scale_f32: if local_scale.is_finite() { local_scale } else { 1.0 },
            blend_weight: weight,
            offset_local: [
                (finite_or(layer.center.x, 0.0) * f64::from(local_scale)).clamp(-1e4, 1e4) as f32,
                (finite_or(layer.center.y, 0.0) * f64::from(local_scale)).clamp(-1e4, 1e4) as f32,
            ],
        });
    }
    out
}

impl InfiniteZoomScene {
    pub fn add_layer(&mut self, mut layer: OctaveLayer) {
        layer.octave = clamp_finite(layer.octave, -16.0, 128.0, 0.0);
        layer.center = layer.center.sanitized();
        self.layers.push(layer);
        self.layers.sort_by(|a, b| a.octave.total_cmp(&b.octave));
    }

    pub fn evaluate_at_octave(&mut self, octave: f64) -> Vec<OctaveSample> {
        let clamped = clamp_finite(octave, -16.0, 128.0, 0.0);
        self.camera.octave = clamped;
        evaluate_octave_weights(&self.layers, clamped)
    }

    pub fn render_preview(&self, canvas: &mut PreviewCanvas) {
        canvas.draw_grid(32, OBSIDIAN_GRID);
        let cx = canvas.width as i32 / 2;
        let cy = canvas.height as i32 / 2;
        let max_r = canvas.width.min(canvas.height) as f64 * 0.44;
        let samples = evaluate_octave_weights(&self.layers, self.camera.octave);
        if samples.is_empty() {
            for k in 0..5 {
                let frac = (self.camera.octave.fract() + k as f64) / 5.0;
                let r = (frac * max_r).max(6.0) as i32;
                let alpha = ((1.0 - frac) * 200.0 + 30.0).clamp(0.0, 255.0) as u8;
                canvas.stroke_rect(cx - r, cy - r, r * 2, r * 2, [ACCENT_CYAN[0], ACCENT_CYAN[1], ACCENT_CYAN[2], alpha]);
            }
            return;
        }
        for s in samples {
            if s.blend_weight <= 0.01 {
                continue;
            }
            let r = (f64::from(s.local_scale_f32.clamp(0.1, 4.0)) * max_r * 0.55).max(8.0) as i32;
            let alpha = (s.blend_weight * 235.0).clamp(0.0, 255.0) as u8;
            let col = if s.relative_scale_log2.abs() < 0.35 {
                [ACCENT_AMBER[0], ACCENT_AMBER[1], ACCENT_AMBER[2], alpha]
            } else {
                [ACCENT_CYAN[0], ACCENT_CYAN[1], ACCENT_CYAN[2], alpha]
            };
            canvas.stroke_rect(cx - r, cy - r, r * 2, r * 2, col);
        }
        canvas.draw_circle(cx, cy, 4, ACCENT_AMBER, true);
    }
}
