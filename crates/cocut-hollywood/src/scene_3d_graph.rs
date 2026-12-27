#![forbid(unsafe_code)]

//! 3D Perspective Plane Compositor, Exact 8×8 DLT Homography Solver & Corner-Pin Warp.

use crate::{HollywoodFrame, clamp01, has_valid_buffer, sanitize};
use rayon::iter::{IndexedParallelIterator, ParallelIterator};
use rayon::slice::ParallelSliceMut;
use serde::{Deserialize, Serialize};

/// Pinhole cinema camera for [`composite_3d_scene`].
///
/// The default camera sits at `[0.0, 0.0, -3.2]` looking along `+Z` with `+Y` up
/// and `+X` right.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Camera3D {
    pub pos: [f32; 3],
    pub yaw_deg: f32,
    pub pitch_deg: f32,
    pub roll_deg: f32,
    pub fov_deg: f32,
    pub near: f32,
    pub far: f32,
    pub dof_focus_dist: f32,
    pub dof_strength: f32,
}

impl Default for Camera3D {
    fn default() -> Self {
        Self {
            pos: [0.0, 0.0, -3.2],
            yaw_deg: 0.0,
            pitch_deg: 0.0,
            roll_deg: 0.0,
            fov_deg: 45.0,
            near: 0.1,
            far: 100.0,
            dof_focus_dist: 3.2,
            dof_strength: 0.0,
        }
    }
}

/// Textured 3D card/plane layer inside [`composite_3d_scene`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Layer3D {
    pub id: String,
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<f32>,
    pub pos: [f32; 3],
    pub rot_deg: [f32; 3],
    pub scale: [f32; 2],
    pub opacity: f32,
    #[serde(default)]
    pub cast_shadow: bool,
    #[serde(default)]
    pub corner_pin: Option<[[f32; 2]; 4]>,
}

const SINGULAR_EPS: f64 = 1e-12;
const PROJ_W_EPS: f64 = 1e-9;

#[inline]
fn dot3(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

#[inline]
fn sub3(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

#[inline]
fn add3(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

#[inline]
fn mul3(v: [f64; 3], s: f64) -> [f64; 3] {
    [v[0] * s, v[1] * s, v[2] * s]
}

#[inline]
fn normalize3(v: [f64; 3]) -> Option<[f64; 3]> {
    let len_sq = dot3(v, v);
    if !len_sq.is_finite() || len_sq < 1e-20 {
        return None;
    }
    let inv = 1.0 / len_sq.sqrt();
    Some([v[0] * inv, v[1] * inv, v[2] * inv])
}

#[inline]
fn sanitize_f64(v: f32) -> f64 {
    let d = f64::from(v);
    if d.is_finite() { d } else { 0.0 }
}

/// Rotates a vector by `R_y(yaw) * R_x(pitch) * R_z(roll)` (radians).
fn rotate_yxz(v: [f64; 3], yaw: f64, pitch: f64, roll: f64) -> [f64; 3] {
    // 1. Roll around Z
    let (sr, cr) = roll.sin_cos();
    let x1 = v[0] * cr - v[1] * sr;
    let y1 = v[0] * sr + v[1] * cr;
    let z1 = v[2];

    // 2. Pitch around X
    let (sp, cp) = pitch.sin_cos();
    let x2 = x1;
    let y2 = y1 * cp - z1 * sp;
    let z2 = y1 * sp + z1 * cp;

    // 3. Yaw around Y
    let (sy, cy) = yaw.sin_cos();
    let x3 = x2 * cy + z2 * sy;
    let y3 = y2;
    let z3 = -x2 * sy + z2 * cy;

    [x3, y3, z3]
}

#[inline]
fn det_3x3(h: &[f64; 9]) -> f64 {
    h[0] * (h[4] * h[8] - h[5] * h[7])
        - h[1] * (h[3] * h[8] - h[5] * h[6])
        + h[2] * (h[3] * h[7] - h[4] * h[6])
}

#[inline]
fn mul_3x3(a: &[f64; 9], b: &[f64; 9]) -> [f64; 9] {
    let mut out = [0.0_f64; 9];
    for r in 0..3 {
        for c in 0..3 {
            out[r * 3 + c] =
                a[r * 3] * b[c] + a[r * 3 + 1] * b[3 + c] + a[r * 3 + 2] * b[6 + c];
        }
    }
    out
}

/// Computes isotropic Hartley similarity normalization `(T, T_inv, normalized_pts)`.
fn hartley_normalize(pts: [[f64; 2]; 4]) -> Result<([f64; 9], [f64; 9], [[f64; 2]; 4]), String> {
    let mut cx = 0.0_f64;
    let mut cy = 0.0_f64;
    for p in pts {
        if !p[0].is_finite() || !p[1].is_finite() {
            return Err("Homography input contains non-finite coordinates".to_owned());
        }
        cx += p[0];
        cy += p[1];
    }
    cx *= 0.25;
    cy *= 0.25;

    let mut mean_dist = 0.0_f64;
    for p in pts {
        mean_dist += (p[0] - cx).hypot(p[1] - cy);
    }
    mean_dist *= 0.25;
    if !mean_dist.is_finite() || mean_dist < SINGULAR_EPS {
        return Err("Singular homography: degenerate coincident points".to_owned());
    }

    let s = std::f64::consts::SQRT_2 / mean_dist;
    let inv_s = mean_dist / std::f64::consts::SQRT_2;

    let mut norm = [[0.0_f64; 2]; 4];
    for i in 0..4 {
        norm[i] = [(pts[i][0] - cx) * s, (pts[i][1] - cy) * s];
    }
    let t = [s, 0.0, -s * cx, 0.0, s, -s * cy, 0.0, 0.0, 1.0];
    let t_inv = [inv_s, 0.0, cx, 0.0, inv_s, cy, 0.0, 0.0, 1.0];
    Ok((t, t_inv, norm))
}

/// Solves an 8×8 linear system `A x = b` via Gaussian elimination with partial pivoting.
fn solve_8x8(mut a: [[f64; 8]; 8], mut b: [f64; 8]) -> Result<[f64; 8], String> {
    for col in 0..8 {
        let mut pivot_row = col;
        let mut max_abs = a[col][col].abs();
        for row in (col + 1)..8 {
            let v = a[row][col].abs();
            if v > max_abs {
                max_abs = v;
                pivot_row = row;
            }
        }
        if !max_abs.is_finite() || max_abs < SINGULAR_EPS {
            return Err("Singular homography: collinear or degenerate quad".to_owned());
        }
        if pivot_row != col {
            a.swap(col, pivot_row);
            b.swap(col, pivot_row);
        }
        let pivot = a[col][col];
        for row in (col + 1)..8 {
            let factor = a[row][col] / pivot;
            a[row][col] = 0.0;
            for k in (col + 1)..8 {
                a[row][k] -= factor * a[col][k];
            }
            b[row] -= factor * b[col];
        }
    }

    let mut x = [0.0_f64; 8];
    for col in (0..8).rev() {
        let mut sum = b[col];
        for k in (col + 1)..8 {
            sum -= a[col][k] * x[k];
        }
        let diag = a[col][col];
        if !diag.is_finite() || diag.abs() < SINGULAR_EPS {
            return Err("Singular homography during back-substitution".to_owned());
        }
        let val = sum / diag;
        if !val.is_finite() {
            return Err("Homography solution became non-finite".to_owned());
        }
        x[col] = val;
    }
    Ok(x)
}

/// Computes the exact 3×3 projective homography mapping `src` to `dst` using the
/// 8×8 Direct Linear Transform with Hartley conditioning and partial-pivoting
/// Gaussian elimination, normalized so `h[8] = 1.0`.
pub fn solve_homography_dlt(
    src: [[f64; 2]; 4],
    dst: [[f64; 2]; 4],
) -> Result<[f64; 9], String> {
    let (t_src, _t_src_inv, ns) = hartley_normalize(src)?;
    let (_t_dst, t_dst_inv, nd) = hartley_normalize(dst)?;

    let mut a = [[0.0_f64; 8]; 8];
    let mut b = [0.0_f64; 8];

    for i in 0..4 {
        let x = ns[i][0];
        let y = ns[i][1];
        let u = nd[i][0];
        let v = nd[i][1];
        let r0 = i * 2;
        let r1 = r0 + 1;

        a[r0] = [x, y, 1.0, 0.0, 0.0, 0.0, -u * x, -u * y];
        b[r0] = u;

        a[r1] = [0.0, 0.0, 0.0, x, y, 1.0, -v * x, -v * y];
        b[r1] = v;
    }

    let x = solve_8x8(a, b)?;
    let h_norm = [x[0], x[1], x[2], x[3], x[4], x[5], x[6], x[7], 1.0];
    let norm_det = det_3x3(&h_norm);
    if !norm_det.is_finite() || norm_det.abs() < SINGULAR_EPS {
        return Err("Singular homography: determinant is zero".to_owned());
    }

    let tmp = mul_3x3(&h_norm, &t_src);
    let mut h = mul_3x3(&t_dst_inv, &tmp);

    if !h[8].is_finite() || h[8].abs() < SINGULAR_EPS {
        return Err("Singular homography: projective scale h[8] near zero".to_owned());
    }
    let inv_h8 = 1.0 / h[8];
    for slot in &mut h {
        *slot *= inv_h8;
        if !slot.is_finite() {
            return Err("Homography contains non-finite entries".to_owned());
        }
    }
    h[8] = 1.0;
    Ok(h)
}

/// Computes the exact cofactor inverse of a row-major 3×3 homography matrix.
pub fn invert_homography_3x3(h: [f64; 9]) -> Result<[f64; 9], String> {
    if h.iter().any(|v| !v.is_finite()) {
        return Err("Cannot invert homography with non-finite entries".to_owned());
    }
    let det = det_3x3(&h);
    if !det.is_finite() || det.abs() < SINGULAR_EPS {
        return Err("Singular homography matrix: |det| < 1e-12".to_owned());
    }
    let inv_det = 1.0 / det;
    let inv = [
        (h[4] * h[8] - h[5] * h[7]) * inv_det,
        (h[2] * h[7] - h[1] * h[8]) * inv_det,
        (h[1] * h[5] - h[2] * h[4]) * inv_det,
        (h[5] * h[6] - h[3] * h[8]) * inv_det,
        (h[0] * h[8] - h[2] * h[6]) * inv_det,
        (h[2] * h[3] - h[0] * h[5]) * inv_det,
        (h[3] * h[7] - h[4] * h[6]) * inv_det,
        (h[1] * h[6] - h[0] * h[7]) * inv_det,
        (h[0] * h[4] - h[1] * h[3]) * inv_det,
    ];
    if inv.iter().any(|v| !v.is_finite()) {
        return Err("Inverted homography contains non-finite entries".to_owned());
    }
    Ok(inv)
}

/// Projects 2D point `(x, y)` through a row-major 3×3 homography matrix with safe
/// perspective divide (`|w| > 1e-9`).
#[must_use]
pub fn project_homography(h: [f64; 9], x: f64, y: f64) -> Option<(f64, f64)> {
    if !x.is_finite() || !y.is_finite() {
        return None;
    }
    let w = h[6] * x + h[7] * y + h[8];
    if !w.is_finite() || w.abs() <= PROJ_W_EPS {
        return None;
    }
    let ox = (h[0] * x + h[1] * y + h[2]) / w;
    let oy = (h[3] * x + h[4] * y + h[5]) / w;
    if ox.is_finite() && oy.is_finite() {
        Some((ox, oy))
    } else {
        None
    }
}

/// Bilinearly warps `src` into a transparent `(out_w, out_h)` canvas so its four
/// corners map onto `dst_corners` (TL, TR, BR, BL pixel coordinates).
pub fn warp_corner_pin(
    src: &HollywoodFrame,
    dst_corners: [[f32; 2]; 4],
    out_w: u32,
    out_h: u32,
) -> Result<HollywoodFrame, String> {
    if out_w == 0 || out_h == 0 {
        return Err("Output dimensions must be non-zero".to_owned());
    }
    if !has_valid_buffer(src) {
        return Err("Source frame buffer is empty or truncated".to_owned());
    }
    let total_px = (out_w as usize)
        .checked_mul(out_h as usize)
        .ok_or_else(|| "Output dimensions overflow usize".to_owned())?;
    let total_floats = total_px
        .checked_mul(4)
        .ok_or_else(|| "Output RGBA buffer size overflows usize".to_owned())?;

    let max_x = f64::from(src.width.saturating_sub(1).max(1));
    let max_y = f64::from(src.height.saturating_sub(1).max(1));
    let src_corners = [[0.0, 0.0], [max_x, 0.0], [max_x, max_y], [0.0, max_y]];
    let dst_f64 = [
        [f64::from(dst_corners[0][0]), f64::from(dst_corners[0][1])],
        [f64::from(dst_corners[1][0]), f64::from(dst_corners[1][1])],
        [f64::from(dst_corners[2][0]), f64::from(dst_corners[2][1])],
        [f64::from(dst_corners[3][0]), f64::from(dst_corners[3][1])],
    ];

    let h = solve_homography_dlt(src_corners, dst_f64)?;
    let h_inv = invert_homography_3x3(h)?;

    let row_floats = (out_w as usize).saturating_mul(4);
    let mut rgba = vec![0.0_f32; total_floats];
    let eps = 1e-4_f64;

    rgba.par_chunks_exact_mut(row_floats)
        .enumerate()
        .for_each(|(oy, row)| {
            let oy_f = oy as f64;
            for ox in 0..(out_w as usize) {
                let Some((sx, sy)) = project_homography(h_inv, ox as f64, oy_f) else {
                    continue;
                };
                if sx >= -eps && sx <= max_x + eps && sy >= -eps && sy <= max_y + eps {
                    let px = src.sample_bilinear(
                        sx.clamp(0.0, max_x) as f32,
                        sy.clamp(0.0, max_y) as f32,
                    );
                    let base = ox.saturating_mul(4);
                    if let Some(dst_px) = row.get_mut(base..base.saturating_add(4)) {
                        dst_px.copy_from_slice(&px);
                    }
                }
            }
        });

    Ok(HollywoodFrame {
        width: out_w,
        height: out_h,
        rgba,
    })
}

struct PreparedLayer<'a> {
    width: u32,
    height: u32,
    rgba: &'a [f32],
    pos: [f64; 3],
    u_axis: [f64; 3],
    v_axis: [f64; 3],
    normal: [f64; 3],
    half_w: f64,
    half_h: f64,
    opacity: f32,
    cast_shadow: bool,
    pin_inv: Option<[f64; 9]>,
}

impl<'a> PreparedLayer<'a> {
    fn from_layer(layer: &'a Layer3D) -> Option<Self> {
        let needed = (layer.width as usize)
            .checked_mul(layer.height as usize)?
            .checked_mul(4)?;
        if layer.width == 0 || layer.height == 0 || layer.rgba.len() < needed {
            return None;
        }
        let opacity = clamp01(layer.opacity);
        if opacity <= 0.0 {
            return None;
        }
        let half_w = 0.5 * sanitize_f64(layer.scale[0]).abs();
        let half_h = 0.5 * sanitize_f64(layer.scale[1]).abs();
        if !half_w.is_finite() || !half_h.is_finite() || half_w < 1e-6 || half_h < 1e-6 {
            return None;
        }

        let rx = sanitize_f64(layer.rot_deg[0]).to_radians();
        let ry = sanitize_f64(layer.rot_deg[1]).to_radians();
        let rz = sanitize_f64(layer.rot_deg[2]).to_radians();
        let u_axis = rotate_yxz([1.0, 0.0, 0.0], ry, rx, rz);
        let v_axis = rotate_yxz([0.0, 1.0, 0.0], ry, rx, rz);
        let normal = rotate_yxz([0.0, 0.0, 1.0], ry, rx, rz);

        let pin_inv = layer.corner_pin.and_then(|corners| {
            let max_abs = corners
                .iter()
                .flat_map(|c| c.iter())
                .fold(0.0_f64, |acc, &v| acc.max(sanitize_f64(v).abs()));
            let (sx, sy) = if max_abs > 2.0 {
                (
                    1.0 / f64::from(layer.width.saturating_sub(1).max(1)),
                    1.0 / f64::from(layer.height.saturating_sub(1).max(1)),
                )
            } else {
                (1.0, 1.0)
            };
            let dst_uv = [
                [sanitize_f64(corners[0][0]) * sx, sanitize_f64(corners[0][1]) * sy],
                [sanitize_f64(corners[1][0]) * sx, sanitize_f64(corners[1][1]) * sy],
                [sanitize_f64(corners[2][0]) * sx, sanitize_f64(corners[2][1]) * sy],
                [sanitize_f64(corners[3][0]) * sx, sanitize_f64(corners[3][1]) * sy],
            ];
            let unit_uv = [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]];
            let h = solve_homography_dlt(unit_uv, dst_uv).ok()?;
            invert_homography_3x3(h).ok()
        });

        Some(Self {
            width: layer.width,
            height: layer.height,
            rgba: layer.rgba.as_slice(),
            pos: [
                sanitize_f64(layer.pos[0]),
                sanitize_f64(layer.pos[1]),
                sanitize_f64(layer.pos[2]),
            ],
            u_axis,
            v_axis,
            normal,
            half_w,
            half_h,
            opacity,
            cast_shadow: layer.cast_shadow,
            pin_inv,
        })
    }

    fn sample_uv(&self, u: f64, v: f64) -> [f32; 4] {
        let max_x = self.width.saturating_sub(1);
        let max_y = self.height.saturating_sub(1);
        let fx = (u.clamp(0.0, 1.0) * f64::from(max_x)) as f32;
        let fy = (v.clamp(0.0, 1.0) * f64::from(max_y)) as f32;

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
            let top = p00[c] + (p10[c] - p00[c]) * tx;
            let bot = p01[c] + (p11[c] - p01[c]) * tx;
            out[c] = sanitize(top + (bot - top) * ty);
        }
        out
    }

    #[inline]
    fn pixel(&self, x: u32, y: u32) -> [f32; 4] {
        let idx = (y as usize)
            .saturating_mul(self.width as usize)
            .saturating_add(x as usize)
            .saturating_mul(4);
        let (Some(&r), Some(&g), Some(&b), Some(&a)) = (
            self.rgba.get(idx),
            self.rgba.get(idx.saturating_add(1)),
            self.rgba.get(idx.saturating_add(2)),
            self.rgba.get(idx.saturating_add(3)),
        ) else {
            return [0.0; 4];
        };
        [sanitize(r), sanitize(g), sanitize(b), clamp01(a)]
    }

    /// Intersects a ray with this plane, returning `(t_ray, u, v)` when inside bounds.
    fn intersect(&self, origin: [f64; 3], dir: [f64; 3]) -> Option<(f64, f64, f64)> {
        let denom = dot3(dir, self.normal);
        if denom.abs() < 1e-7 {
            return None;
        }
        let t = dot3(sub3(self.pos, origin), self.normal) / denom;
        if !t.is_finite() || t <= 0.0 {
            return None;
        }
        let hit = add3(origin, mul3(dir, t));
        let rel = sub3(hit, self.pos);
        let lu = dot3(rel, self.u_axis) / self.half_w;
        let lv = dot3(rel, self.v_axis) / self.half_h;
        let raw_u = (lu + 1.0) * 0.5;
        let raw_v = (1.0 - lv) * 0.5;

        let (su, sv) = if let Some(pin_inv) = self.pin_inv {
            project_homography(pin_inv, raw_u, raw_v)?
        } else {
            (raw_u, raw_v)
        };
        if (0.0..=1.0).contains(&su) && (0.0..=1.0).contains(&sv) {
            Some((t, su, sv))
        } else {
            None
        }
    }
}

/// Applies a fixed-tap depth-scaled circle-of-confusion blur for cinema DoF.
fn apply_dof_pass(
    src: &[f32],
    depths: &[f32],
    w: u32,
    h: u32,
    focus_dist: f32,
    strength: f32,
) -> Vec<f32> {
    let w_us = w as usize;
    let h_us = h as usize;
    let row_floats = w_us.saturating_mul(4);
    let mut dst = vec![0.0_f32; src.len()];
    let focus = sanitize(focus_dist).max(0.25);
    let str_amt = sanitize(strength).clamp(0.0, 2.0);
    let max_x = w_us.saturating_sub(1) as i32;
    let max_y = h_us.saturating_sub(1) as i32;

    const DISC: [(f32, f32); 12] = [
        (1.0, 0.0),
        (0.5, 0.866_025_4),
        (-0.5, 0.866_025_4),
        (-1.0, 0.0),
        (-0.5, -0.866_025_4),
        (0.5, -0.866_025_4),
        (0.5, 0.25),
        (-0.5, 0.25),
        (0.0, 0.55),
        (0.0, -0.55),
        (0.45, -0.35),
        (-0.45, -0.35),
    ];

    dst.par_chunks_exact_mut(row_floats)
        .enumerate()
        .for_each(|(y_us, out_row)| {
            let y_i = y_us as i32;
            for x_us in 0..w_us {
                let d_idx = y_us.saturating_mul(w_us).saturating_add(x_us);
                let z = sanitize(depths.get(d_idx).copied().unwrap_or(focus));
                let coc = (((z - focus).abs() / focus) * str_amt * 3.5).clamp(0.0, 6.0);
                let base = x_us.saturating_mul(4);
                let center_idx = y_us.saturating_mul(row_floats).saturating_add(base);
                let (Some(&cr), Some(&cg), Some(&cb), Some(&ca)) = (
                    src.get(center_idx),
                    src.get(center_idx.saturating_add(1)),
                    src.get(center_idx.saturating_add(2)),
                    src.get(center_idx.saturating_add(3)),
                ) else {
                    continue;
                };
                if coc < 0.25 {
                    if let Some(slot) = out_row.get_mut(base..base.saturating_add(4)) {
                        slot.copy_from_slice(&[cr, cg, cb, ca]);
                    }
                    continue;
                }

                let mut sr = cr;
                let mut sg = cg;
                let mut sb = cb;
                let mut sa = ca;
                let mut wt = 1.0_f32;
                let x_i = x_us as i32;
                for (ox, oy) in DISC {
                    let sx = (x_i + (ox * coc).round() as i32).clamp(0, max_x) as usize;
                    let sy = (y_i + (oy * coc).round() as i32).clamp(0, max_y) as usize;
                    let s_idx = sy
                        .saturating_mul(row_floats)
                        .saturating_add(sx.saturating_mul(4));
                    if let (Some(&r), Some(&g), Some(&b), Some(&a)) = (
                        src.get(s_idx),
                        src.get(s_idx.saturating_add(1)),
                        src.get(s_idx.saturating_add(2)),
                        src.get(s_idx.saturating_add(3)),
                    ) {
                        sr += r;
                        sg += g;
                        sb += b;
                        sa += a;
                        wt += 1.0;
                    }
                }
                let inv = 1.0 / wt;
                if let Some(slot) = out_row.get_mut(base..base.saturating_add(4)) {
                    slot.copy_from_slice(&[
                        sanitize(sr * inv),
                        sanitize(sg * inv),
                        sanitize(sb * inv),
                        clamp01(sa * inv),
                    ]);
                }
            }
        });

    dst
}

/// Per-pixel Z-buffered 3D perspective plane compositor with optional projected
/// floor shadow and depth-of-field attenuation.
pub fn composite_3d_scene(
    bg: &HollywoodFrame,
    camera: &Camera3D,
    layers: &[Layer3D],
    light_dir: [f32; 3],
    floor_y: Option<f32>,
) -> Result<HollywoodFrame, String> {
    if !has_valid_buffer(bg) {
        return Err("Background frame buffer is empty or truncated".to_owned());
    }
    let w = bg.width;
    let h = bg.height;
    let w_us = w as usize;
    let h_us = h as usize;
    let total_px = w_us
        .checked_mul(h_us)
        .ok_or_else(|| "Scene dimensions overflow usize".to_owned())?;
    let total_floats = total_px
        .checked_mul(4)
        .ok_or_else(|| "Scene RGBA buffer size overflows usize".to_owned())?;

    let near = sanitize_f64(camera.near).max(1e-4);
    let far = sanitize_f64(camera.far).max(near + 1e-3);
    let fov_rad = sanitize_f64(camera.fov_deg).clamp(5.0, 170.0).to_radians();
    let half_tan = (fov_rad * 0.5).tan();
    let aspect = w_us as f64 / h_us.max(1) as f64;

    let cam_pos = [
        sanitize_f64(camera.pos[0]),
        sanitize_f64(camera.pos[1]),
        sanitize_f64(camera.pos[2]),
    ];
    let yaw = sanitize_f64(camera.yaw_deg).to_radians();
    let pitch = -sanitize_f64(camera.pitch_deg).to_radians();
    let roll = sanitize_f64(camera.roll_deg).to_radians();
    let cam_right = rotate_yxz([1.0, 0.0, 0.0], yaw, pitch, roll);
    let cam_up = rotate_yxz([0.0, 1.0, 0.0], yaw, pitch, roll);
    let cam_fwd = rotate_yxz([0.0, 0.0, 1.0], yaw, pitch, roll);

    // Direction from floor point toward light source (always upward component).
    let raw_ld = [
        sanitize_f64(light_dir[0]),
        sanitize_f64(light_dir[1]),
        sanitize_f64(light_dir[2]),
    ];
    let mut to_light = normalize3(raw_ld).unwrap_or([0.28, 0.90, 0.34]);
    if to_light[1] < 0.0 {
        to_light = mul3(to_light, -1.0);
    }
    if to_light[1] < 0.2 {
        to_light[1] = 0.2;
        to_light = normalize3(to_light).unwrap_or([0.0, 1.0, 0.0]);
    }
    let floor_level = floor_y.map(sanitize_f64);

    let prepared: Vec<PreparedLayer<'_>> = layers
        .iter()
        .filter_map(PreparedLayer::from_layer)
        .collect();

    let row_floats = w_us.saturating_mul(4);
    let mut out_rgba = vec![0.0_f32; total_floats];
    let mut depth_buf = vec![far as f32; total_px];
    let inv_w = 1.0 / w_us as f64;
    let inv_h = 1.0 / h_us as f64;

    out_rgba
        .par_chunks_exact_mut(row_floats)
        .zip(depth_buf.par_chunks_exact_mut(w_us))
        .enumerate()
        .for_each(|(py, (out_row, z_row))| {
            let ndc_y = 1.0 - (py as f64 + 0.5) * inv_h * 2.0;
            let mut hits: Vec<(f64, [f32; 4])> = Vec::with_capacity(prepared.len().min(8));

            for px in 0..w_us {
                let ndc_x = (px as f64 + 0.5) * inv_w * 2.0 - 1.0;
                let unnorm = add3(
                    cam_fwd,
                    add3(
                        mul3(cam_right, ndc_x * half_tan * aspect),
                        mul3(cam_up, ndc_y * half_tan),
                    ),
                );
                let Some(ray_dir) = normalize3(unnorm) else {
                    continue;
                };
                let fwd_proj = dot3(ray_dir, cam_fwd).max(1e-6);

                let bg_px = bg.pixel(px as u32, py as u32);
                let mut bg_r = f64::from(bg_px[0]);
                let mut bg_g = f64::from(bg_px[1]);
                let mut bg_b = f64::from(bg_px[2]);
                let bg_a = f64::from(clamp01(bg_px[3]));
                let mut min_z = far;

                // Optional projected floor shadow plane at y = floor_y.
                if let Some(fy) = floor_level
                    && ray_dir[1].abs() > 1e-6
                {
                    let t_floor = (fy - cam_pos[1]) / ray_dir[1];
                    let z_floor = t_floor * fwd_proj;
                    if t_floor > 0.0 && z_floor >= near && z_floor <= far {
                        let fp = add3(cam_pos, mul3(ray_dir, t_floor));
                        let mut atten = 1.0_f64;
                        for layer in &prepared {
                            if !layer.cast_shadow {
                                continue;
                            }
                            if let Some((ts, u, v)) = layer.intersect(fp, to_light) {
                                let sample = layer.sample_uv(u, v);
                                let sa = f64::from(clamp01(sample[3]) * layer.opacity);
                                if sa > 1e-4 {
                                    let edge_u = (u.min(1.0 - u) * 8.0).clamp(0.0, 1.0);
                                    let edge_v = (v.min(1.0 - v) * 8.0).clamp(0.0, 1.0);
                                    let soft = (edge_u * edge_v).sqrt();
                                    let dist_fade = 1.0 / (1.0 + 0.12 * ts);
                                    let darken = (sa * 0.58 * dist_fade * soft).clamp(0.0, 0.72);
                                    atten *= 1.0 - darken;
                                }
                            }
                        }
                        if atten < 1.0 {
                            bg_r *= atten;
                            bg_g *= atten;
                            bg_b *= atten;
                            min_z = z_floor;
                        }
                    }
                }

                // Intersect ray against every active 3D layer plane.
                hits.clear();
                for layer in &prepared {
                    if let Some((t_hit, u, v)) = layer.intersect(cam_pos, ray_dir) {
                        let z_cam = t_hit * fwd_proj;
                        if z_cam >= near && z_cam <= far {
                            let mut px_l = layer.sample_uv(u, v);
                            px_l[3] = clamp01(px_l[3] * layer.opacity);
                            if px_l[3] > 1e-5 {
                                hits.push((z_cam, px_l));
                            }
                        }
                    }
                }

                hits.sort_by(|a, b| a.0.total_cmp(&b.0));

                let mut acc_r = 0.0_f64;
                let mut acc_g = 0.0_f64;
                let mut acc_b = 0.0_f64;
                let mut acc_a = 0.0_f64;
                if let Some((nearest_z, _)) = hits.first() {
                    min_z = min_z.min(*nearest_z);
                }

                for (_, sample) in &hits {
                    let src_a = f64::from(clamp01(sample[3]));
                    let wt = (1.0 - acc_a) * src_a;
                    acc_r += wt * f64::from(sample[0]);
                    acc_g += wt * f64::from(sample[1]);
                    acc_b += wt * f64::from(sample[2]);
                    acc_a += wt;
                    if acc_a >= 0.9999 {
                        break;
                    }
                }

                let rem = 1.0 - acc_a;
                let base = px.saturating_mul(4);
                if let Some(slot) = out_row.get_mut(base..base.saturating_add(4)) {
                    slot[0] = sanitize((acc_r + rem * bg_r) as f32);
                    slot[1] = sanitize((acc_g + rem * bg_g) as f32);
                    slot[2] = sanitize((acc_b + rem * bg_b) as f32);
                    slot[3] = clamp01((acc_a + rem * bg_a) as f32);
                }
                if let Some(z_slot) = z_row.get_mut(px) {
                    *z_slot = min_z as f32;
                }
            }
        });

    let final_rgba = if sanitize(camera.dof_strength) > 1e-4 {
        apply_dof_pass(
            &out_rgba,
            &depth_buf,
            w,
            h,
            camera.dof_focus_dist,
            camera.dof_strength,
        )
    } else {
        out_rgba
    };

    Ok(HollywoodFrame {
        width: w,
        height: h,
        rgba: final_rgba,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn homography_identity_and_inverse() {
        let quad = [[0.0, 0.0], [100.0, 0.0], [100.0, 80.0], [0.0, 80.0]];
        let h = solve_homography_dlt(quad, quad).expect("identity solve ok");
        let expected = [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0];
        for i in 0..9 {
            assert!((h[i] - expected[i]).abs() < 1e-9, "index {i}: {}", h[i]);
        }
        let h_inv = invert_homography_3x3(h).expect("identity inv ok");
        for i in 0..9 {
            assert!((h_inv[i] - expected[i]).abs() < 1e-9);
        }
    }

    #[test]
    fn homography_trapezoid_round_trip() {
        let src = [[0.0, 0.0], [199.0, 0.0], [199.0, 99.0], [0.0, 99.0]];
        let dst = [[30.0, 12.0], [172.0, 20.0], [190.0, 94.0], [8.0, 88.0]];
        let h = solve_homography_dlt(src, dst).expect("trapezoid solve ok");
        let h_inv = invert_homography_3x3(h).expect("trapezoid inv ok");
        for i in 0..4 {
            let (px, py) = project_homography(h, src[i][0], src[i][1]).expect("forward ok");
            assert!((px - dst[i][0]).abs() < 1e-7);
            assert!((py - dst[i][1]).abs() < 1e-7);
            let (bx, by) = project_homography(h_inv, px, py).expect("inverse ok");
            assert!((bx - src[i][0]).abs() < 1e-7);
            assert!((by - src[i][1]).abs() < 1e-7);
        }
    }

    #[test]
    fn homography_rejects_singular_quad() {
        let collinear = [[0.0, 0.0], [10.0, 0.0], [20.0, 0.0], [30.0, 0.0]];
        let dst = [[0.0, 0.0], [10.0, 0.0], [10.0, 10.0], [0.0, 10.0]];
        assert!(solve_homography_dlt(collinear, dst).is_err());
        let zero_det = [1.0, 2.0, 3.0, 2.0, 4.0, 6.0, 0.0, 0.0, 1.0];
        assert!(invert_homography_3x3(zero_det).is_err());
    }

    #[test]
    fn warp_corner_pin_places_pixels_in_quad() {
        let src = HollywoodFrame::new_filled(16, 16, [0.9, 0.2, 0.1, 1.0]);
        let dst = [[8.0, 8.0], [24.0, 10.0], [26.0, 24.0], [6.0, 26.0]];
        let out = warp_corner_pin(&src, dst, 32, 32).expect("warp ok");
        assert_eq!(out.width, 32);
        assert_eq!(out.height, 32);
        assert_eq!(out.pixel(0, 0)[3], 0.0);
        let center = out.pixel(16, 16);
        assert!(center[0] > 0.85 && center[3] > 0.99);
    }

    #[test]
    fn scene_z_order_occlusion_independent_of_slice_order() {
        let bg = HollywoodFrame::new_filled(32, 32, [0.1, 0.1, 0.1, 1.0]);
        let cam = Camera3D::default();
        let near_red = Layer3D {
            id: "near".to_owned(),
            width: 8,
            height: 8,
            rgba: HollywoodFrame::new_filled(8, 8, [1.0, 0.0, 0.0, 1.0]).rgba,
            pos: [0.0, 0.0, -0.5],
            rot_deg: [0.0, 0.0, 0.0],
            scale: [1.5, 1.5],
            opacity: 1.0,
            cast_shadow: false,
            corner_pin: None,
        };
        let far_blue = Layer3D {
            id: "far".to_owned(),
            width: 8,
            height: 8,
            rgba: HollywoodFrame::new_filled(8, 8, [0.0, 0.0, 1.0, 1.0]).rgba,
            pos: [0.0, 0.0, 0.8],
            rot_deg: [0.0, 0.0, 0.0],
            scale: [2.0, 2.0],
            opacity: 1.0,
            cast_shadow: false,
            corner_pin: None,
        };

        let out_a = composite_3d_scene(&bg, &cam, &[far_blue.clone(), near_red.clone()], [0.0, 1.0, 0.0], None)
            .expect("order a ok");
        let out_b = composite_3d_scene(&bg, &cam, &[near_red, far_blue], [0.0, 1.0, 0.0], None)
            .expect("order b ok");

        let ca = out_a.pixel(16, 16);
        let cb = out_b.pixel(16, 16);
        assert!(ca[0] > 0.99 && ca[2] < 0.01, "expected red, got {ca:?}");
        assert!((ca[0] - cb[0]).abs() < 1e-5 && (ca[2] - cb[2]).abs() < 1e-5);
    }

    #[test]
    fn scene_floor_shadow_darkens_floor_below_caster() {
        let bg = HollywoodFrame::new_filled(48, 48, [0.7, 0.7, 0.7, 1.0]);
        let cam = Camera3D {
            pos: [0.0, 0.3, -3.5],
            pitch_deg: -6.0,
            ..Camera3D::default()
        };
        let caster = Layer3D {
            id: "caster".to_owned(),
            width: 8,
            height: 8,
            rgba: HollywoodFrame::new_filled(8, 8, [0.9, 0.8, 0.7, 1.0]).rgba,
            pos: [0.0, 0.2, 0.0],
            rot_deg: [0.0, 0.0, 0.0],
            scale: [1.4, 1.0],
            opacity: 1.0,
            cast_shadow: true,
            corner_pin: None,
        };
        let with_shadow =
            composite_3d_scene(&bg, &cam, &[caster.clone()], [0.1, 1.0, 0.25], Some(-0.55))
                .expect("shadow ok");
        let no_shadow = composite_3d_scene(&bg, &cam, &[caster], [0.1, 1.0, 0.25], None)
            .expect("no shadow ok");

        let mut min_ratio = 1.0_f32;
        for y in 24..48 {
            for x in 12..36 {
                let ws = with_shadow.pixel(x, y)[0];
                let ns = no_shadow.pixel(x, y)[0];
                if ns > 0.1 {
                    min_ratio = min_ratio.min(ws / ns);
                }
            }
        }
        assert!(min_ratio < 0.9, "expected darkened floor shadow, min_ratio={min_ratio}");
    }
}
