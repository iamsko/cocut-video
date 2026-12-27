//! Shared deterministic math sanitization, easing curves, color helpers, and
//! lightweight Obsidian-themed RGBA software canvas primitives.

use serde::{Deserialize, Serialize};

/// Obsidian dark background `#0B0D12`.
pub const OBSIDIAN_BG: [u8; 4] = [0x0B, 0x0D, 0x12, 0xFF];
/// Elevated surface `#13161E`.
pub const OBSIDIAN_PANEL: [u8; 4] = [0x13, 0x16, 0x1E, 0xFF];
/// Subtle hairline border `#222735`.
pub const OBSIDIAN_GRID: [u8; 4] = [0x22, 0x27, 0x35, 0xFF];
/// Primary ink `#ECEFF4`.
pub const OBSIDIAN_INK: [u8; 4] = [0xEC, 0xEF, 0xF4, 0xFF];
/// Cyan forensic accent `#38BDF8`.
pub const ACCENT_CYAN: [u8; 4] = [0x38, 0xBD, 0xF8, 0xFF];
/// Amber highlight accent `#F59E0B`.
pub const ACCENT_AMBER: [u8; 4] = [0xF5, 0x9E, 0x0B, 0xFF];
/// Crimson evidence accent `#EF4444`.
pub const ACCENT_RED: [u8; 4] = [0xEF, 0x44, 0x44, 0xFF];
/// Emerald metric accent `#10B981`.
pub const ACCENT_EMERALD: [u8; 4] = [0x10, 0xB9, 0x81, 0xFF];

/// Replace NaN/Inf with `fallback`.
#[inline]
pub fn finite_or(val: f64, fallback: f64) -> f64 {
    if val.is_finite() { val } else { fallback }
}

/// Replace NaN/Inf with `fallback` and clamp to `[min_v, max_v]`.
#[inline]
pub fn clamp_finite(val: f64, min_v: f64, max_v: f64, fallback: f64) -> f64 {
    let lo = if min_v.is_finite() { min_v } else { 0.0 };
    let hi = if max_v.is_finite() { max_v.max(lo) } else { lo };
    finite_or(val, fallback).clamp(lo, hi)
}

/// Smooth ease-in-out cubic on `0..=1`.
#[inline]
pub fn ease_in_out_cubic(t: f64) -> f64 {
    let x = clamp_finite(t, 0.0, 1.0, 0.0);
    if x < 0.5 {
        4.0 * x * x * x
    } else {
        1.0 - (-2.0 * x + 2.0).powi(3) * 0.5
    }
}

/// Smooth ease-out cubic on `0..=1`.
#[inline]
pub fn ease_out_cubic(t: f64) -> f64 {
    let x = clamp_finite(t, 0.0, 1.0, 0.0);
    1.0 - (1.0 - x).powi(3)
}

/// Smooth Hermite step on `0..=1`.
#[inline]
pub fn smoothstep(t: f64) -> f64 {
    let x = clamp_finite(t, 0.0, 1.0, 0.0);
    x * x * (3.0 - 2.0 * x)
}

/// Deterministic splitmix64-style pseudo-random `f64` in `0.0..1.0`.
#[inline]
pub fn hash_unit(seed: u64) -> f64 {
    let mut z = seed.wrapping_add(0x9E37_79B9_7F4A_7C15);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^= z >> 31;
    let mant = (z >> 11) as f64;
    mant * (1.0 / ((1u64 << 53) as f64))
}

/// Lightweight serializable 2D vector (`f64`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Vec2 {
    pub x: f64,
    pub y: f64,
}

impl Vec2 {
    pub const fn new(x: f64, y: f64) -> Self {
        Self { x, y }
    }

    pub fn sanitized(self) -> Self {
        Self {
            x: finite_or(self.x, 0.0),
            y: finite_or(self.y, 0.0),
        }
    }

    pub fn add(self, other: Self) -> Self {
        Self::new(self.x + other.x, self.y + other.y)
    }

    pub fn sub(self, other: Self) -> Self {
        Self::new(self.x - other.x, self.y - other.y)
    }

    pub fn scale(self, s: f64) -> Self {
        Self::new(self.x * s, self.y * s)
    }

    pub fn length(self) -> f64 {
        (self.x * self.x + self.y * self.y).sqrt()
    }

    pub fn normalized(self) -> Self {
        let len = self.length();
        if len > 1e-12 && len.is_finite() {
            Self::new(self.x / len, self.y / len)
        } else {
            Self::new(1.0, 0.0)
        }
    }

    pub fn distance(self, other: Self) -> f64 {
        self.sub(other).length()
    }

    pub fn lerp(self, other: Self, t: f64) -> Self {
        let u = clamp_finite(t, 0.0, 1.0, 0.0);
        Self::new(self.x + (other.x - self.x) * u, self.y + (other.y - self.y) * u)
    }
}

/// Lightweight serializable 3D vector (`f64`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Vec3 {
    pub x: f64,
    pub y: f64,
    pub z: f64,
}

impl Vec3 {
    pub const fn new(x: f64, y: f64, z: f64) -> Self {
        Self { x, y, z }
    }

    pub fn sanitized(self) -> Self {
        Self {
            x: finite_or(self.x, 0.0),
            y: finite_or(self.y, 0.0),
            z: finite_or(self.z, 0.0),
        }
    }

    pub fn add(self, other: Self) -> Self {
        Self::new(self.x + other.x, self.y + other.y, self.z + other.z)
    }

    pub fn sub(self, other: Self) -> Self {
        Self::new(self.x - other.x, self.y - other.y, self.z - other.z)
    }

    pub fn scale(self, s: f64) -> Self {
        Self::new(self.x * s, self.y * s, self.z * s)
    }

    pub fn dot(self, other: Self) -> f64 {
        self.x * other.x + self.y * other.y + self.z * other.z
    }

    pub fn cross(self, other: Self) -> Self {
        Self::new(
            self.y * other.z - self.z * other.y,
            self.z * other.x - self.x * other.z,
            self.x * other.y - self.y * other.x,
        )
    }

    pub fn length(self) -> f64 {
        self.dot(self).max(0.0).sqrt()
    }

    pub fn normalized(self) -> Self {
        let len = self.length();
        if len > 1e-12 && len.is_finite() {
            Self::new(self.x / len, self.y / len, self.z / len)
        } else {
            Self::new(0.0, 1.0, 0.0)
        }
    }

    pub fn distance(self, other: Self) -> f64 {
        self.sub(other).length()
    }

    pub fn lerp(self, other: Self, t: f64) -> Self {
        let u = clamp_finite(t, 0.0, 1.0, 0.0);
        Self::new(
            self.x + (other.x - self.x) * u,
            self.y + (other.y - self.y) * u,
            self.z + (other.z - self.z) * u,
        )
    }
}

/// Minimal straight-alpha RGBA8 software canvas for Obsidian studio previews.
pub struct PreviewCanvas {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}

impl PreviewCanvas {
    pub fn new(width: u32, height: u32, bg: [u8; 4]) -> Self {
        let w = width.max(1);
        let h = height.max(1);
        let total = (w as usize).saturating_mul(h as usize);
        let mut pixels = Vec::with_capacity(total.saturating_mul(4));
        for _ in 0..total {
            pixels.extend_from_slice(&bg);
        }
        Self { width: w, height: h, pixels }
    }

    #[inline]
    pub fn blend_px(&mut self, x: i32, y: i32, color: [u8; 4]) {
        if x < 0 || y < 0 || x >= self.width as i32 || y >= self.height as i32 {
            return;
        }
        let idx = ((y as usize) * (self.width as usize) + (x as usize)).saturating_mul(4);
        let Some(dst) = self.pixels.get_mut(idx..idx + 4) else {
            return;
        };
        let a = f32::from(color[3]) / 255.0;
        let inv = 1.0 - a;
        dst[0] = (f32::from(color[0]) * a + f32::from(dst[0]) * inv).round().clamp(0.0, 255.0) as u8;
        dst[1] = (f32::from(color[1]) * a + f32::from(dst[1]) * inv).round().clamp(0.0, 255.0) as u8;
        dst[2] = (f32::from(color[2]) * a + f32::from(dst[2]) * inv).round().clamp(0.0, 255.0) as u8;
        dst[3] = 255;
    }

    pub fn fill_rect(&mut self, x: i32, y: i32, w: i32, h: i32, color: [u8; 4]) {
        let x0 = x.max(0);
        let y0 = y.max(0);
        let x1 = x.saturating_add(w).min(self.width as i32);
        let y1 = y.saturating_add(h).min(self.height as i32);
        for py in y0..y1 {
            for px in x0..x1 {
                self.blend_px(px, py, color);
            }
        }
    }

    pub fn stroke_rect(&mut self, x: i32, y: i32, w: i32, h: i32, color: [u8; 4]) {
        self.draw_line(x, y, x + w, y, color);
        self.draw_line(x + w, y, x + w, y + h, color);
        self.draw_line(x + w, y + h, x, y + h, color);
        self.draw_line(x, y + h, x, y, color);
    }

    pub fn draw_grid(&mut self, step: i32, color: [u8; 4]) {
        let s = step.max(8);
        let mut x = 0i32;
        while x < self.width as i32 {
            self.draw_line(x, 0, x, self.height as i32 - 1, color);
            x = x.saturating_add(s);
        }
        let mut y = 0i32;
        while y < self.height as i32 {
            self.draw_line(0, y, self.width as i32 - 1, y, color);
            y = y.saturating_add(s);
        }
    }

    pub fn draw_line(&mut self, x0: i32, y0: i32, x1: i32, y1: i32, color: [u8; 4]) {
        let dx = (x1 - x0).abs();
        let dy = (y1 - y0).abs();
        let steps = dx.max(dy).max(1);
        for i in 0..=steps {
            let t = i as f32 / steps as f32;
            let px = (x0 as f32 + (x1 - x0) as f32 * t).round() as i32;
            let py = (y0 as f32 + (y1 - y0) as f32 * t).round() as i32;
            self.blend_px(px, py, color);
        }
    }

    pub fn draw_circle(&mut self, cx: i32, cy: i32, radius: i32, color: [u8; 4], fill: bool) {
        let r = radius.max(1);
        let r2 = r.saturating_mul(r);
        let inner = (r - 1).max(0);
        let inner2 = inner.saturating_mul(inner);
        for dy in -r..=r {
            for dx in -r..=r {
                let d2 = dx.saturating_mul(dx).saturating_add(dy.saturating_mul(dy));
                if d2 <= r2 && (fill || d2 >= inner2) {
                    self.blend_px(cx + dx, cy + dy, color);
                }
            }
        }
    }

    pub fn draw_vignette(&mut self) {
        let w = self.width as f32;
        let h = self.height as f32;
        for y in 0..self.height {
            let ny = (y as f32 / h) * 2.0 - 1.0;
            for x in 0..self.width {
                let nx = (x as f32 / w) * 2.0 - 1.0;
                let d = (nx * nx + ny * ny).sqrt();
                let vig = (1.0 - (d - 0.55).max(0.0) * 0.45).clamp(0.45, 1.0);
                let idx = ((y as usize) * (self.width as usize) + (x as usize)).saturating_mul(4);
                if let Some(px) = self.pixels.get_mut(idx..idx + 3) {
                    px[0] = (f32::from(px[0]) * vig).round() as u8;
                    px[1] = (f32::from(px[1]) * vig).round() as u8;
                    px[2] = (f32::from(px[2]) * vig).round() as u8;
                }
            }
        }
    }
}
