#![forbid(unsafe_code)]
#![cfg_attr(
    not(test),
    deny(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::unimplemented,
        clippy::todo,
        clippy::unreachable
    )
)]

//! `cocut-hollywood` — Real-time, Rayon-parallelized mathematical VFX, optical,
//! camera physics, depth relighting, tracking, morphing, and kinetic typography
//! algorithms for CoCut v3.

pub mod atmosphere;
pub mod camera_physics;
pub mod depth_relight;
pub mod hyper_track;
pub mod kinetic_type;
pub mod match_morph;
pub mod optical_film;
pub mod spiderverse;

pub mod aces_look_dna;
pub mod camera_solver;
pub mod clean_plate;
pub mod film_stocks;
pub mod mesh_warp;
pub mod mocap_rig;
pub mod particles_3d;
pub mod restore_upscale;
pub mod sky_relight;

pub mod keyframe_graph;
pub mod scene_3d_graph;
pub mod scopes_lut;

pub mod registry;

pub use registry::{catalog, execute_chain, execute_power, execute_power_with_ctx, power_spec};

/// Linear-light floating-point RGBA frame buffer (`width * height * 4` floats).
#[derive(Clone, Debug, PartialEq)]
pub struct HollywoodFrame {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<f32>,
}

impl HollywoodFrame {
    /// Creates a frame filled with the given RGBA pixel value.
    #[must_use]
    pub fn new_filled(width: u32, height: u32, px: [f32; 4]) -> Self {
        let count = (width as usize).saturating_mul(height as usize);
        let mut rgba = Vec::with_capacity(count.saturating_mul(4));
        for _ in 0..count {
            rgba.extend_from_slice(&px);
        }
        Self {
            width,
            height,
            rgba,
        }
    }

    /// Converts packed 8-bit RGBA bytes into normalized `[0.0, 1.0]` floats.
    #[must_use]
    pub fn from_rgba8(width: u32, height: u32, bytes: &[u8]) -> Self {
        let total = (width as usize)
            .saturating_mul(height as usize)
            .saturating_mul(4);
        let mut rgba = vec![0.0_f32; total];
        let copy_len = total.min(bytes.len());
        for i in 0..copy_len {
            if let (Some(dst), Some(src)) = (rgba.get_mut(i), bytes.get(i)) {
                *dst = f32::from(*src) / 255.0;
            }
        }
        Self {
            width,
            height,
            rgba,
        }
    }

    /// Encodes the frame as clamped, rounded 8-bit RGBA bytes.
    #[must_use]
    pub fn to_rgba8(&self) -> Vec<u8> {
        let total = (self.width as usize)
            .saturating_mul(self.height as usize)
            .saturating_mul(4);
        let mut out = vec![0_u8; total];
        let copy_len = total.min(self.rgba.len());
        for i in 0..copy_len {
            if let (Some(dst), Some(src)) = (out.get_mut(i), self.rgba.get(i)) {
                *dst = (clamp01(*src) * 255.0).round() as u8;
            }
        }
        out
    }

    /// Returns the RGBA pixel at `(x, y)`, clamping coordinates to frame bounds.
    /// Never panics on empty or undersized buffers.
    #[must_use]
    pub fn pixel(&self, x: u32, y: u32) -> [f32; 4] {
        if self.width == 0 || self.height == 0 {
            return [0.0; 4];
        }
        let cx = x.min(self.width.saturating_sub(1));
        let cy = y.min(self.height.saturating_sub(1));
        let idx = (cy as usize)
            .saturating_mul(self.width as usize)
            .saturating_add(cx as usize)
            .saturating_mul(4);
        let (Some(r), Some(g), Some(b), Some(a)) = (
            self.rgba.get(idx),
            self.rgba.get(idx.saturating_add(1)),
            self.rgba.get(idx.saturating_add(2)),
            self.rgba.get(idx.saturating_add(3)),
        ) else {
            return [0.0; 4];
        };
        [sanitize(*r), sanitize(*g), sanitize(*b), sanitize(*a)]
    }

    /// Writes `px` at `(x, y)` if in bounds; otherwise does nothing.
    pub fn set_pixel(&mut self, x: u32, y: u32, px: [f32; 4]) {
        if x >= self.width || y >= self.height {
            return;
        }
        let idx = (y as usize)
            .saturating_mul(self.width as usize)
            .saturating_add(x as usize)
            .saturating_mul(4);
        if let Some([r, g, b, a]) = self.rgba.get_mut(idx..idx.saturating_add(4)) {
            *r = sanitize(px[0]);
            *g = sanitize(px[1]);
            *b = sanitize(px[2]);
            *a = sanitize(px[3]);
        }
    }

    /// Bilinearly samples the frame at floating-point pixel coordinates `(x, y)`.
    /// Coordinates are clamped to valid bounds; non-finite coordinates yield zero.
    #[must_use]
    pub fn sample_bilinear(&self, x: f32, y: f32) -> [f32; 4] {
        if self.width == 0 || self.height == 0 || !x.is_finite() || !y.is_finite() {
            return [0.0; 4];
        }
        let max_x = self.width.saturating_sub(1);
        let max_y = self.height.saturating_sub(1);
        let fx = x.clamp(0.0, max_x as f32);
        let fy = y.clamp(0.0, max_y as f32);

        let x0 = fx.floor() as u32;
        let y0 = fy.floor() as u32;
        let x1 = x0.saturating_add(1).min(max_x);
        let y1 = y0.saturating_add(1).min(max_y);

        let tx = fx - x0 as f32;
        let ty = fy - y0 as f32;

        let p00 = self.pixel(x0, y0);
        let p10 = self.pixel(x1, y0);
        let p01 = self.pixel(x0, y1);
        let p11 = self.pixel(x1, y1);

        let mut out = [0.0_f32; 4];
        for c in 0..4 {
            let top = lerp(p00[c], p10[c], tx);
            let bot = lerp(p01[c], p11[c], tx);
            out[c] = sanitize(lerp(top, bot, ty));
        }
        out
    }
}

/// Shared per-frame analysis cache reused across chained Hollywood Power passes.
#[derive(Clone, Debug, Default)]
pub struct HollywoodContext {
    pub cached_luma: Option<(u32, u32, Vec<f32>)>,
    pub cached_depth: Option<(u32, u32, Vec<f32>)>,
}

impl HollywoodContext {
    /// Creates an empty analysis cache.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Clears cached luma and depth planes (call after dimension or geometry changes).
    pub fn invalidate(&mut self) {
        self.cached_luma = None;
        self.cached_depth = None;
    }

    /// Returns a cached luma plane for `frame`, computing and storing it when missing or mismatched.
    pub fn luma_for(&mut self, frame: &HollywoodFrame) -> &[f32] {
        let w = frame.width;
        let h = frame.height;
        let needed = (w as usize).saturating_mul(h as usize);
        let hit = self
            .cached_luma
            .as_ref()
            .is_some_and(|(cw, ch, buf)| *cw == w && *ch == h && buf.len() == needed);
        if !hit {
            let plane = build_luma_plane(frame);
            self.cached_luma = Some((w, h, plane));
        }
        match self.cached_luma.as_ref() {
            Some((_, _, buf)) => buf.as_slice(),
            None => &[],
        }
    }

    /// Returns a cached edge-refined depth map for `frame`, computing it via
    /// `depth_relight::estimate_depth` when missing or mismatched.
    pub fn depth_for(&mut self, frame: &HollywoodFrame) -> &[f32] {
        let w = frame.width;
        let h = frame.height;
        let needed = (w as usize).saturating_mul(h as usize);
        let hit = self
            .cached_depth
            .as_ref()
            .is_some_and(|(cw, ch, buf)| *cw == w && *ch == h && buf.len() == needed);
        if !hit {
            let plane = crate::depth_relight::estimate_depth(frame);
            self.cached_depth = Some((w, h, plane));
        }
        match self.cached_depth.as_ref() {
            Some((_, _, buf)) => buf.as_slice(),
            None => &[],
        }
    }
}

/// Single step inside a multi-pass Hollywood Power execution chain.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct HollywoodChainStep {
    pub id: String,
    pub params: serde_json::Value,
    #[serde(default)]
    pub bypassed: bool,
}

/// Aggregate execution report returned after running a chained Hollywood Power graph.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct HollywoodChainReport {
    pub steps_applied: usize,
    pub steps_skipped: usize,
    pub width: u32,
    pub height: u32,
    pub depth_cache_reused: bool,
    pub reports: Vec<HollywoodExecutionReport>,
    pub summary: String,
}

/// O(1)-per-pixel sliding-window horizontal box blur for packed RGBA `f32` buffers.
/// Coordinates outside `[0, w - 1]` are clamped to edge pixels. Never panics.
#[must_use]
pub(crate) fn horizontal_box_blur_rgba(src: &[f32], w: u32, h: u32, radius: usize) -> Vec<f32> {
    let w_us = w as usize;
    let h_us = h as usize;
    let Some(pixel_count) = w_us.checked_mul(h_us) else {
        return Vec::new();
    };
    let Some(total) = pixel_count.checked_mul(4) else {
        return Vec::new();
    };
    if w_us == 0 || h_us == 0 {
        return Vec::new();
    }
    if src.len() < total {
        return src.to_vec();
    }
    if radius == 0 || w_us == 1 {
        return src.get(..total).map_or_else(Vec::new, <[f32]>::to_vec);
    }

    let r = radius.min(w_us.saturating_mul(2).min(8192));
    let win = r.saturating_mul(2).saturating_add(1);
    let inv = 1.0_f64 / win as f64;
    let row_floats = w_us.saturating_mul(4);
    let max_x = w_us.saturating_sub(1);
    let mut dst = vec![0.0_f32; total];

    use rayon::iter::{IndexedParallelIterator, ParallelIterator};
    use rayon::slice::ParallelSliceMut;

    dst.par_chunks_exact_mut(row_floats)
        .enumerate()
        .for_each(|(y, out_row)| {
            let row_off = y.saturating_mul(row_floats);
            let Some(in_row) = src.get(row_off..row_off.saturating_add(row_floats)) else {
                return;
            };

            let mut acc = [0.0_f64; 4];
            let left_mult = r.saturating_add(1) as f64;
            for c in 0..4 {
                acc[c] = f64::from(sanitize(in_row.get(c).copied().unwrap_or(0.0))) * left_mult;
            }
            let inner_hi = r.min(max_x);
            for ix in 1..=inner_hi {
                let base = ix.saturating_mul(4);
                for c in 0..4 {
                    acc[c] +=
                        f64::from(sanitize(in_row.get(base.saturating_add(c)).copied().unwrap_or(0.0)));
                }
            }
            if r > max_x {
                let right_mult = r.saturating_sub(max_x) as f64;
                let base = max_x.saturating_mul(4);
                for c in 0..4 {
                    acc[c] += f64::from(sanitize(
                        in_row.get(base.saturating_add(c)).copied().unwrap_or(0.0),
                    )) * right_mult;
                }
            }

            for x in 0..w_us {
                let out_base = x.saturating_mul(4);
                for c in 0..4 {
                    if let Some(slot) = out_row.get_mut(out_base.saturating_add(c)) {
                        *slot = sanitize((acc[c] * inv) as f32);
                    }
                }
                if x.saturating_add(1) < w_us {
                    let rem_x = x.checked_sub(r).unwrap_or(0).min(max_x);
                    let add_x = x.saturating_add(r).saturating_add(1).min(max_x);
                    let rem_base = rem_x.saturating_mul(4);
                    let add_base = add_x.saturating_mul(4);
                    for c in 0..4 {
                        let rem_v = f64::from(sanitize(
                            in_row.get(rem_base.saturating_add(c)).copied().unwrap_or(0.0),
                        ));
                        let add_v = f64::from(sanitize(
                            in_row.get(add_base.saturating_add(c)).copied().unwrap_or(0.0),
                        ));
                        acc[c] += add_v - rem_v;
                    }
                }
            }
        });

    dst
}

/// True O(1)-per-pixel sliding-window separable horizontal + vertical RGBA box blur.
/// Bounds-clamped on all edges with `f64` running accumulators to avoid drift; never panics.
#[must_use]
pub fn separable_box_blur_rgba(src: &[f32], w: u32, h: u32, radius: usize) -> Vec<f32> {
    let w_us = w as usize;
    let h_us = h as usize;
    let Some(pixel_count) = w_us.checked_mul(h_us) else {
        return Vec::new();
    };
    let Some(total) = pixel_count.checked_mul(4) else {
        return Vec::new();
    };
    if w_us == 0 || h_us == 0 {
        return Vec::new();
    }
    if src.len() < total {
        return src.to_vec();
    }
    if radius == 0 {
        return src.get(..total).map_or_else(Vec::new, <[f32]>::to_vec);
    }

    let horiz = horizontal_box_blur_rgba(src, w, h, radius);
    if h_us == 1 {
        return horiz;
    }

    let r = radius.min(h_us.saturating_mul(2).min(8192));
    let win = r.saturating_mul(2).saturating_add(1);
    let inv = 1.0_f64 / win as f64;
    let row_floats = w_us.saturating_mul(4);
    let max_y = h_us.saturating_sub(1);
    let mut dst = vec![0.0_f32; total];
    let mut acc = vec![0.0_f64; row_floats];

    let top_mult = r.saturating_add(1) as f64;
    if let Some(top_row) = horiz.get(0..row_floats) {
        for i in 0..row_floats {
            if let Some(a) = acc.get_mut(i) {
                *a = f64::from(sanitize(top_row.get(i).copied().unwrap_or(0.0))) * top_mult;
            }
        }
    }
    let inner_hi = r.min(max_y);
    for iy in 1..=inner_hi {
        let off = iy.saturating_mul(row_floats);
        if let Some(row) = horiz.get(off..off.saturating_add(row_floats)) {
            for i in 0..row_floats {
                if let Some(a) = acc.get_mut(i) {
                    *a += f64::from(sanitize(row.get(i).copied().unwrap_or(0.0)));
                }
            }
        }
    }
    if r > max_y {
        let bot_mult = r.saturating_sub(max_y) as f64;
        let off = max_y.saturating_mul(row_floats);
        if let Some(bot_row) = horiz.get(off..off.saturating_add(row_floats)) {
            for i in 0..row_floats {
                if let Some(a) = acc.get_mut(i) {
                    *a += f64::from(sanitize(bot_row.get(i).copied().unwrap_or(0.0))) * bot_mult;
                }
            }
        }
    }

    for y in 0..h_us {
        let dst_off = y.saturating_mul(row_floats);
        if let Some(out_row) = dst.get_mut(dst_off..dst_off.saturating_add(row_floats)) {
            for i in 0..row_floats {
                let v = acc.get(i).copied().unwrap_or(0.0);
                if let Some(slot) = out_row.get_mut(i) {
                    *slot = sanitize((v * inv) as f32);
                }
            }
        }
        if y.saturating_add(1) < h_us {
            let rem_y = y.checked_sub(r).unwrap_or(0).min(max_y);
            let add_y = y.saturating_add(r).saturating_add(1).min(max_y);
            let rem_off = rem_y.saturating_mul(row_floats);
            let add_off = add_y.saturating_mul(row_floats);
            if let (Some(rem_row), Some(add_row)) = (
                horiz.get(rem_off..rem_off.saturating_add(row_floats)),
                horiz.get(add_off..add_off.saturating_add(row_floats)),
            ) {
                for i in 0..row_floats {
                    let rem_v = f64::from(sanitize(rem_row.get(i).copied().unwrap_or(0.0)));
                    let add_v = f64::from(sanitize(add_row.get(i).copied().unwrap_or(0.0)));
                    if let Some(a) = acc.get_mut(i) {
                        *a += add_v - rem_v;
                    }
                }
            }
        }
    }

    dst
}

/// Edge-preserving joint bilateral filter refining `raw_depth` guided by image `luma`,
/// snapping depth silhouettes tightly to subject edges instead of haloing.
#[must_use]
pub fn joint_bilateral_depth(
    raw_depth: &[f32],
    luma: &[f32],
    w: u32,
    h: u32,
    radius: i32,
    sigma_range: f32,
) -> Vec<f32> {
    let w_us = w as usize;
    let h_us = h as usize;
    let Some(total) = w_us.checked_mul(h_us) else {
        return Vec::new();
    };
    if total == 0 {
        return Vec::new();
    }
    if raw_depth.len() < total {
        return raw_depth.iter().map(|&v| clamp01(v)).collect();
    }
    let r = radius.clamp(0, 8);
    if r == 0 || luma.len() < total {
        return raw_depth
            .get(..total)
            .map_or_else(Vec::new, |s| s.iter().map(|&v| clamp01(v)).collect());
    }

    let sig_r = sanitize(sigma_range).max(0.01);
    let inv_2sig_r2 = 1.0 / (2.0 * sig_r * sig_r);
    let sig_s = (r as f32 * 0.65).max(0.75);
    let inv_2sig_s2 = 1.0 / (2.0 * sig_s * sig_s);
    let side = (r.saturating_mul(2).saturating_add(1)) as usize;
    let mut spatial = vec![0.0_f32; side.saturating_mul(side)];
    for dy in -r..=r {
        for dx in -r..=r {
            let idx = ((dy + r) as usize)
                .saturating_mul(side)
                .saturating_add((dx + r) as usize);
            if let Some(slot) = spatial.get_mut(idx) {
                let d2 = (dx.saturating_mul(dx).saturating_add(dy.saturating_mul(dy))) as f32;
                *slot = (-d2 * inv_2sig_s2).exp();
            }
        }
    }

    let mut out = vec![0.0_f32; total];
    use rayon::iter::{IndexedParallelIterator, ParallelIterator};
    use rayon::slice::ParallelSliceMut;

    out.par_chunks_exact_mut(w_us)
        .enumerate()
        .for_each(|(y_us, row)| {
            let y = y_us as i32;
            for (x_us, slot) in row.iter_mut().enumerate() {
                let x = x_us as i32;
                let center_l = sample_gray(luma, w, h, x, y);
                let mut num = 0.0_f32;
                let mut den = 0.0_f32;
                for dy in -r..=r {
                    let s_row = ((dy + r) as usize).saturating_mul(side);
                    for dx in -r..=r {
                        let ws = spatial
                            .get(s_row.saturating_add((dx + r) as usize))
                            .copied()
                            .unwrap_or(1.0);
                        let nl = sample_gray(luma, w, h, x + dx, y + dy);
                        let dl = nl - center_l;
                        let wr = (-(dl * dl) * inv_2sig_r2).exp();
                        let wt = ws * wr;
                        let nd = sanitize(sample_gray(raw_depth, w, h, x + dx, y + dy));
                        num += nd * wt;
                        den += wt;
                    }
                }
                *slot = if den > 1e-6 {
                    clamp01(num / den)
                } else {
                    clamp01(sample_gray(raw_depth, w, h, x, y))
                };
            }
        });

    out
}

/// Static catalog specification describing a single Hollywood Power.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct HollywoodPowerSpec {
    pub id: &'static str,
    pub number: u8,
    pub name: &'static str,
    pub category: &'static str,
    pub summary: &'static str,
    pub pro_equivalent: &'static str,
    pub params_schema: serde_json::Value,
}

/// Execution report returned after running a Hollywood Power on a frame.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct HollywoodExecutionReport {
    pub power_id: String,
    pub applied: bool,
    pub width: u32,
    pub height: u32,
    pub metrics: serde_json::Value,
    pub summary: String,
}

#[inline]
pub(crate) fn sanitize(v: f32) -> f32 {
    if v.is_finite() { v } else { 0.0 }
}

#[inline]
pub(crate) fn clamp01(v: f32) -> f32 {
    sanitize(v).clamp(0.0, 1.0)
}

#[inline]
pub(crate) fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

#[inline]
pub(crate) fn smoothstep(edge0: f32, edge1: f32, x: f32) -> f32 {
    let span = edge1 - edge0;
    if span.abs() < 1e-6 {
        return if x >= edge1 { 1.0 } else { 0.0 };
    }
    let t = clamp01((x - edge0) / span);
    t * t * (3.0 - 2.0 * t)
}

#[inline]
pub(crate) fn luma(px: [f32; 4]) -> f32 {
    sanitize(0.2126 * px[0] + 0.7152 * px[1] + 0.0722 * px[2])
}

#[inline]
pub(crate) fn hash2(x: i32, y: i32, seed: u32) -> f32 {
    let mut h = (x as u32)
        .wrapping_mul(374_761_393)
        .wrapping_add((y as u32).wrapping_mul(668_265_263))
        .wrapping_add(seed.wrapping_mul(1_442_695_041));
    h = (h ^ (h >> 13)).wrapping_mul(1_274_126_177);
    h ^= h >> 16;
    (h & 0x00FF_FFFF) as f32 / 16_777_215.0
}

pub(crate) fn value_noise(x: f32, y: f32, seed: u32) -> f32 {
    let sx = sanitize(x);
    let sy = sanitize(y);
    let xi = sx.floor() as i32;
    let yi = sy.floor() as i32;
    let fx = sx - xi as f32;
    let fy = sy - yi as f32;
    let ux = fx * fx * (3.0 - 2.0 * fx);
    let uy = fy * fy * (3.0 - 2.0 * fy);

    let n00 = hash2(xi, yi, seed);
    let n10 = hash2(xi.wrapping_add(1), yi, seed);
    let n01 = hash2(xi, yi.wrapping_add(1), seed);
    let n11 = hash2(xi.wrapping_add(1), yi.wrapping_add(1), seed);

    lerp(lerp(n00, n10, ux), lerp(n01, n11, ux), uy)
}

pub(crate) fn fbm2(x: f32, y: f32, seed: u32, octaves: u32) -> f32 {
    let count = octaves.clamp(1, 6);
    let mut sum = 0.0_f32;
    let mut amp = 0.5_f32;
    let mut freq = 1.0_f32;
    let mut norm = 0.0_f32;
    for oct in 0..count {
        sum += amp * value_noise(x * freq, y * freq, seed.wrapping_add(oct.wrapping_mul(101)));
        norm += amp;
        freq *= 2.03;
        amp *= 0.5;
    }
    if norm > 0.0 { sum / norm } else { 0.0 }
}

pub(crate) fn json_f32(
    v: &serde_json::Value,
    key: &str,
    default: f32,
    min: f32,
    max: f32,
) -> f32 {
    let (lo, hi) = if min <= max { (min, max) } else { (max, min) };
    let raw = v
        .get(key)
        .and_then(serde_json::Value::as_f64)
        .map_or(default, |n| n as f32);
    sanitize(raw).clamp(lo, hi)
}

pub(crate) fn json_u32(
    v: &serde_json::Value,
    key: &str,
    default: u32,
    min: u32,
    max: u32,
) -> u32 {
    let (lo, hi) = if min <= max { (min, max) } else { (max, min) };
    let raw = v
        .get(key)
        .and_then(serde_json::Value::as_u64)
        .map_or(default, |n| n.min(u64::from(u32::MAX)) as u32);
    raw.clamp(lo, hi)
}

pub(crate) fn json_bool(v: &serde_json::Value, key: &str, default: bool) -> bool {
    v.get(key)
        .and_then(serde_json::Value::as_bool)
        .unwrap_or(default)
}

pub(crate) fn json_str<'a>(v: &'a serde_json::Value, key: &str, default: &'a str) -> &'a str {
    v.get(key)
        .and_then(serde_json::Value::as_str)
        .unwrap_or(default)
}

pub(crate) fn has_valid_buffer(frame: &HollywoodFrame) -> bool {
    if frame.width == 0 || frame.height == 0 {
        return false;
    }
    let needed = (frame.width as usize)
        .saturating_mul(frame.height as usize)
        .saturating_mul(4);
    frame.rgba.len() >= needed
}

pub(crate) fn skipped_report(id: &str, frame: &HollywoodFrame) -> HollywoodExecutionReport {
    HollywoodExecutionReport {
        power_id: id.to_owned(),
        applied: false,
        width: frame.width,
        height: frame.height,
        metrics: serde_json::json!({ "reason": "empty_or_invalid_frame" }),
        summary: format!("{id} skipped: empty or invalid frame buffer"),
    }
}

pub(crate) fn sample_gray(gray: &[f32], w: u32, h: u32, x: i32, y: i32) -> f32 {
    if w == 0 || h == 0 {
        return 0.0;
    }
    let cx = x.clamp(0, w.saturating_sub(1) as i32) as usize;
    let cy = y.clamp(0, h.saturating_sub(1) as i32) as usize;
    gray.get(cy.saturating_mul(w as usize).saturating_add(cx))
        .copied()
        .unwrap_or(0.0)
}

pub(crate) fn build_luma_plane(frame: &HollywoodFrame) -> Vec<f32> {
    let w = frame.width as usize;
    let h = frame.height as usize;
    let mut gray = vec![0.0_f32; w.saturating_mul(h)];
    for y in 0..h {
        let row = y.saturating_mul(w);
        for x in 0..w {
            if let Some(slot) = gray.get_mut(row.saturating_add(x)) {
                *slot = luma(frame.pixel(x as u32, y as u32));
            }
        }
    }
    gray
}

#[cfg(test)]
mod tests {
    use super::{
        HollywoodContext, HollywoodFrame, catalog, clamp01, fbm2, joint_bilateral_depth,
        separable_box_blur_rgba, smoothstep,
    };

    #[test]
    fn frame_roundtrip_and_bounds_safety() {
        let mut f = HollywoodFrame::new_filled(4, 3, [0.2, 0.4, 0.8, 1.0]);
        assert_eq!(f.pixel(99, 99), [0.2, 0.4, 0.8, 1.0]);
        f.set_pixel(99, 99, [1.0, 0.0, 0.0, 1.0]);
        assert_eq!(f.pixel(3, 2), [0.2, 0.4, 0.8, 1.0]);

        f.set_pixel(1, 1, [0.5, 0.25, 0.75, 1.0]);
        let bytes = f.to_rgba8();
        let restored = HollywoodFrame::from_rgba8(4, 3, &bytes);
        let p = restored.pixel(1, 1);
        assert!((p[0] - 0.5).abs() < 0.01);
        assert!((p[1] - 0.25).abs() < 0.01);
        assert!((p[2] - 0.75).abs() < 0.01);

        let empty = HollywoodFrame::new_filled(0, 0, [1.0; 4]);
        assert_eq!(empty.pixel(0, 0), [0.0; 4]);
        assert_eq!(empty.sample_bilinear(0.5, 0.5), [0.0; 4]);
        assert_eq!(f.sample_bilinear(f32::NAN, 1.0), [0.0; 4]);
    }

    #[test]
    fn scalar_helpers_stay_finite() {
        assert_eq!(clamp01(f32::NAN), 0.0);
        assert_eq!(clamp01(f32::INFINITY), 0.0);
        assert_eq!(clamp01(1.5), 1.0);
        assert_eq!(smoothstep(0.5, 0.5, 0.6), 1.0);
        let n = fbm2(1.25, 2.75, 7, 4);
        assert!(n.is_finite() && (0.0..=1.0).contains(&n));
    }

    #[test]
    fn separable_box_blur_matches_naive_reference() {
        let w = 9_u32;
        let h = 7_u32;
        let radius = 3_usize;
        let mut src = vec![0.0_f32; (w * h * 4) as usize];
        for y in 0..h {
            for x in 0..w {
                let idx = ((y * w + x) * 4) as usize;
                src[idx] = ((x * 3 + y * 5) % 11) as f32 / 10.0;
                src[idx + 1] = ((x * 7 + y * 2) % 13) as f32 / 12.0;
                src[idx + 2] = if x == 4 && y == 3 { 1.0 } else { 0.1 };
                src[idx + 3] = 1.0;
            }
        }
        let fast = separable_box_blur_rgba(&src, w, h, radius);
        let r = radius as i32;
        let win = (radius * 2 + 1) as f32;
        let mut tmp = vec![0.0_f32; src.len()];
        for y in 0..h as i32 {
            for x in 0..w as i32 {
                for c in 0..4 {
                    let mut sum = 0.0_f32;
                    for dx in -r..=r {
                        let sx = (x + dx).clamp(0, w as i32 - 1);
                        sum += src[((y * w as i32 + sx) * 4) as usize + c];
                    }
                    tmp[((y * w as i32 + x) * 4) as usize + c] = sum / win;
                }
            }
        }
        let mut naive = vec![0.0_f32; src.len()];
        for y in 0..h as i32 {
            for x in 0..w as i32 {
                for c in 0..4 {
                    let mut sum = 0.0_f32;
                    for dy in -r..=r {
                        let sy = (y + dy).clamp(0, h as i32 - 1);
                        sum += tmp[((sy * w as i32 + x) * 4) as usize + c];
                    }
                    naive[((y * w as i32 + x) * 4) as usize + c] = sum / win;
                }
            }
        }
        for (a, b) in fast.iter().zip(naive.iter()) {
            assert!((a - b).abs() < 1e-4, "blur mismatch: {a} vs {b}");
        }
        assert!(separable_box_blur_rgba(&[], 0, 0, 4).is_empty());
        assert_eq!(separable_box_blur_rgba(&src, w, h, 0), src);
        // Oversized radius > dimensions must clamp safely and stay finite.
        let wide = separable_box_blur_rgba(&src, w, h, 25);
        assert_eq!(wide.len(), src.len());
        assert!(wide.iter().all(|v| v.is_finite()));
    }

    #[test]
    fn joint_bilateral_depth_preserves_sharp_silhouette() {
        let w = 16_u32;
        let h = 8_u32;
        let mut luma = vec![0.1_f32; (w * h) as usize];
        let mut raw = vec![0.2_f32; (w * h) as usize];
        for y in 0..h {
            for x in (w / 2)..w {
                let idx = (y * w + x) as usize;
                luma[idx] = 0.9;
                raw[idx] = 0.85;
            }
        }
        let refined = joint_bilateral_depth(&raw, &luma, w, h, 2, 0.08);
        let left = refined[(4 * w + (w / 2 - 1)) as usize];
        let right = refined[(4 * w + (w / 2)) as usize];
        assert!(
            right - left > 0.6,
            "expected sharp edge across silhouette, got left={left}, right={right}"
        );
    }

    #[test]
    fn hollywood_context_caches_and_invalidates() {
        let frame = HollywoodFrame::new_filled(16, 12, [0.3, 0.5, 0.7, 1.0]);
        let mut ctx = HollywoodContext::new();
        assert!(ctx.cached_luma.is_none());
        assert!(ctx.cached_depth.is_none());
        let l_len = ctx.luma_for(&frame).len();
        let d_len = ctx.depth_for(&frame).len();
        assert_eq!(l_len, 16 * 12);
        assert_eq!(d_len, 16 * 12);
        assert!(ctx.cached_luma.is_some());
        assert!(ctx.cached_depth.is_some());
        let ptr_before = ctx.cached_depth.as_ref().map(|(_, _, v)| v.as_ptr());
        let _ = ctx.depth_for(&frame);
        let ptr_after = ctx.cached_depth.as_ref().map(|(_, _, v)| v.as_ptr());
        assert_eq!(ptr_before, ptr_after, "expected depth cache pointer reuse");
        ctx.invalidate();
        assert!(ctx.cached_luma.is_none());
        assert!(ctx.cached_depth.is_none());
    }

    #[test]
    fn wave1_schemas_use_normalized_json_schema_properties() {
        let wave1_ids = [
            "depth_relight",
            "hyper_track",
            "camera_physics",
            "optical_film",
            "atmosphere",
            "spiderverse",
            "match_morph",
            "kinetic_type",
        ];
        let all = catalog();
        for id in wave1_ids {
            let spec = all
                .iter()
                .find(|s| s.id == id)
                .expect("wave1 spec must exist in catalog");
            assert_eq!(spec.params_schema.get("type").and_then(|v| v.as_str()), Some("object"));
            let props = spec
                .params_schema
                .get("properties")
                .and_then(|v| v.as_object())
                .expect("wave1 spec must have properties object");
            assert!(!props.is_empty(), "{id} must declare properties");
            for (k, prop) in props {
                assert!(
                    prop.get("min").is_none() && prop.get("max").is_none(),
                    "{id}.{k} must use minimum/maximum instead of min/max"
                );
                assert!(
                    prop.get("type").and_then(|v| v.as_str()).is_some(),
                    "{id}.{k} must declare a JSON schema type"
                );
            }
        }
    }
}
