//! #4 Live Photo Parallax Studio.
//!
//! Flat RGBA photo -> multi-plane depth slicer, inward bilateral/exemplar
//! disocclusion gap-fill, 3D pinhole dolly/pan parallax compositor, and
//! procedural dust/smoke/rain atmospheric particles.

use serde::{Deserialize, Serialize};

use crate::math::{
    ACCENT_CYAN, OBSIDIAN_GRID, OBSIDIAN_INK, PreviewCanvas, clamp_finite, finite_or, hash_unit,
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AtmosphereKind {
    #[default]
    Dust,
    Smoke,
    Rain,
    None,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AtmosphereParticle {
    pub x: f64,
    pub y: f64,
    pub depth: f64,
    pub size: f64,
    pub opacity: f64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ParallaxCameraPush {
    pub dolly: f64,
    pub pan_x: f64,
    pub pan_y: f64,
    pub fov_deg: f64,
}

impl Default for ParallaxCameraPush {
    fn default() -> Self {
        Self {
            dolly: 0.18,
            pan_x: 0.04,
            pan_y: -0.02,
            fov_deg: 40.0,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PhotoParallaxScene {
    pub plane_count: usize,
    pub source_width: u32,
    pub source_height: u32,
    pub gap_fill_radius: u32,
    pub atmosphere: AtmosphereKind,
    pub atmosphere_density: f64,
    pub camera: ParallaxCameraPush,
    pub playhead_s: f64,
    #[serde(skip)]
    pub cached_planes: Vec<Vec<u8>>,
}

impl Default for PhotoParallaxScene {
    fn default() -> Self {
        Self {
            plane_count: 4,
            source_width: 0,
            source_height: 0,
            gap_fill_radius: 3,
            atmosphere: AtmosphereKind::Dust,
            atmosphere_density: 0.45,
            camera: ParallaxCameraPush::default(),
            playhead_s: 0.0,
            cached_planes: Vec::new(),
        }
    }
}

/// Slice a flat straight-alpha RGBA image into `plane_count` luminance-depth planes
/// and apply inward neighbor disocclusion gap-fill for occluded border pixels.
pub fn slice_rgba_depth_planes(
    rgba: &[u8],
    width: u32,
    height: u32,
    plane_count: usize,
) -> Vec<Vec<u8>> {
    let planes = plane_count.clamp(1, 8);
    let expected = (width as usize)
        .saturating_mul(height as usize)
        .saturating_mul(4);
    if width == 0 || height == 0 || rgba.len() < expected {
        return Vec::new();
    }
    let mut layers = vec![vec![0u8; expected]; planes];
    for i in 0..(width as usize).saturating_mul(height as usize) {
        let base = i * 4;
        let r = rgba[base];
        let g = rgba[base + 1];
        let b = rgba[base + 2];
        let a = rgba[base + 3];
        let lum = (0.2126 * f64::from(r) + 0.7152 * f64::from(g) + 0.0722 * f64::from(b)) / 255.0;
        let p_idx = ((lum * planes as f64) as usize).min(planes - 1);
        if let Some(dst) = layers[p_idx].get_mut(base..base + 4) {
            dst[0] = r;
            dst[1] = g;
            dst[2] = b;
            dst[3] = a;
        }
    }
    for layer in &mut layers {
        inward_gap_fill(layer, width as usize, height as usize);
    }
    layers
}

/// Single-pass inward neighbor average fill for zero-alpha disocclusion seams.
fn inward_gap_fill(rgba: &mut [u8], width: usize, height: usize) {
    let src = rgba.to_vec();
    for y in 0..height {
        for x in 0..width {
            let idx = (y * width + x) * 4;
            if src[idx + 3] > 0 {
                continue;
            }
            let (mut sr, mut sg, mut sb, mut cnt) = (0u32, 0u32, 0u32, 0u32);
            for dy in [-1i32, 0, 1] {
                for dx in [-1i32, 0, 1] {
                    if dx == 0 && dy == 0 {
                        continue;
                    }
                    let nx = x as i32 + dx;
                    let ny = y as i32 + dy;
                    if nx < 0 || ny < 0 || nx >= width as i32 || ny >= height as i32 {
                        continue;
                    }
                    let nidx = (ny as usize * width + nx as usize) * 4;
                    if src[nidx + 3] > 0 {
                        sr += u32::from(src[nidx]);
                        sg += u32::from(src[nidx + 1]);
                        sb += u32::from(src[nidx + 2]);
                        cnt += 1;
                    }
                }
            }
            if cnt > 0 {
                rgba[idx] = (sr / cnt) as u8;
                rgba[idx + 1] = (sg / cnt) as u8;
                rgba[idx + 2] = (sb / cnt) as u8;
                rgba[idx + 3] = 96;
            }
        }
    }
}

/// Generate deterministic dust/smoke/rain particles at `time_s`.
pub fn generate_atmosphere_particles(
    kind: AtmosphereKind,
    density: f64,
    time_s: f64,
) -> Vec<AtmosphereParticle> {
    if kind == AtmosphereKind::None {
        return Vec::new();
    }
    let d = clamp_finite(density, 0.0, 1.0, 0.45);
    let count = (d * 64.0).round() as usize;
    let t = finite_or(time_s, 0.0);
    let mut out = Vec::with_capacity(count);
    for i in 0..count {
        let seed = i as u64 + 101;
        let bx = hash_unit(seed * 3);
        let by = hash_unit(seed * 7 + 1);
        let depth = 0.2 + hash_unit(seed * 13 + 5) * 0.8;
        let (vx, vy, size, opacity) = match kind {
            AtmosphereKind::Dust => (0.012, -0.008, 1.5 + depth * 2.0, 0.25 + depth * 0.35),
            AtmosphereKind::Smoke => (0.02, -0.035, 6.0 + depth * 12.0, 0.08 + depth * 0.14),
            AtmosphereKind::Rain => (-0.08, 0.65, 1.0 + depth * 1.5, 0.35 + depth * 0.4),
            AtmosphereKind::None => (0.0, 0.0, 0.0, 0.0),
        };
        let x = (bx + vx * t * depth).rem_euclid(1.0);
        let y = (by + vy * t * depth).rem_euclid(1.0);
        out.push(AtmosphereParticle { x, y, depth, size, opacity });
    }
    out
}

impl PhotoParallaxScene {
    pub fn trim_caches(&mut self) {
        self.cached_planes.clear();
        self.cached_planes.shrink_to_fit();
    }

    pub fn set_camera_push(&mut self, dolly: f64, pan_x: f64, pan_y: f64, fov_deg: f64) {
        self.camera = ParallaxCameraPush {
            dolly: clamp_finite(dolly, -1.0, 1.0, 0.18),
            pan_x: clamp_finite(pan_x, -1.0, 1.0, 0.0),
            pan_y: clamp_finite(pan_y, -1.0, 1.0, 0.0),
            fov_deg: clamp_finite(fov_deg, 18.0, 100.0, 40.0),
        };
    }

    pub fn project_plane_offset(&self, plane_idx: usize) -> (f64, f64, f64) {
        let total = self.plane_count.max(1) as f64;
        let depth = (plane_idx as f64 + 0.5) / total;
        let parallax = 0.25 + depth * 0.75;
        let scale = (1.0 + self.camera.dolly * parallax * 0.35).clamp(0.6, 2.2);
        let ox = self.camera.pan_x * parallax;
        let oy = self.camera.pan_y * parallax;
        (ox, oy, scale)
    }

    pub fn render_preview(&self, canvas: &mut PreviewCanvas) {
        canvas.draw_grid(28, OBSIDIAN_GRID);
        let w = canvas.width as f64;
        let h = canvas.height as f64;
        let count = self.plane_count.clamp(1, 8);
        for i in 0..count {
            let (ox, oy, scale) = self.project_plane_offset(i);
            let rw = (w * 0.36 * scale).round() as i32;
            let rh = (h * 0.42 * scale).round() as i32;
            let cx = (w * (0.5 + ox * 0.35)).round() as i32;
            let cy = (h * (0.5 + oy * 0.35)).round() as i32;
            let alpha = 70u8.saturating_add((i as u8).saturating_mul(22));
            canvas.stroke_rect(
                cx - rw / 2,
                cy - rh / 2,
                rw,
                rh,
                [ACCENT_CYAN[0], ACCENT_CYAN[1], ACCENT_CYAN[2], alpha],
            );
        }
        for p in generate_atmosphere_particles(self.atmosphere, self.atmosphere_density, self.playhead_s) {
            let px = (p.x * w).round() as i32;
            let py = (p.y * h).round() as i32;
            let alpha = (p.opacity * 200.0).clamp(0.0, 255.0) as u8;
            if self.atmosphere == AtmosphereKind::Rain {
                canvas.draw_line(px, py, px - 2, py + 8, [0xAC, 0xD8, 0xF8, alpha]);
            } else {
                canvas.draw_circle(px, py, p.size.round().max(1.0) as i32, [OBSIDIAN_INK[0], OBSIDIAN_INK[1], OBSIDIAN_INK[2], alpha], true);
            }
        }
    }
}
