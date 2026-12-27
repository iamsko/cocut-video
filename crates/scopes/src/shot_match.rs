//! Real-Time Video Scopes summary + Skin-Tone I-Line check + One-Click Auto Shot Match
//! (Reinhard CIE L*a*b* mean/stddev color & exposure transfer).
//!
//! Optimized for weak laptops: 256-entry sRGB→linear lookup tables, subsampled stats collection,
//! tight scalar loops with zero heap allocations during per-pixel transfer, zero `unsafe`, and
//! zero panics.

use cocut_color::rgb_to_ycbcr;
use serde::{Deserialize, Serialize};

use crate::{
    Matrix, Params, ParadeType, SKIN_TONE_DEG, Signal, WaveformType, angle_deg, parade,
    vectorscope_yuv, waveform,
};

// ============================================================================
// 1. Real-Time Subsampled Scopes + Skin-Tone I-Line Check
// ============================================================================

/// Broadcast I-line skin-tone hue verification on the YUV vectorscope.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SkinToneReport {
    /// Fraction of sampled pixels that fall inside the skin-tone detection wedge (`0.0..=1.0`).
    pub skin_pixel_fraction: f32,
    /// Mean vectorscope hue angle (degrees CCW from +Cb) of detected skin pixels.
    pub mean_hue_deg: f32,
    /// Broadcast NTSC I-line reference angle (`123.0°`).
    pub i_line_target_deg: f32,
    /// Signed angular deviation (`mean_hue_deg - i_line_target_deg`) in degrees.
    pub deviation_deg: f32,
    /// True when skin tones sit within ±8° of the broadcast I-line (or when no skin pixels exist).
    pub within_broadcast_tolerance: bool,
}

/// Compact real-time Waveform, RGB Parade, and Vectorscope snapshot for UI overlays & agents.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RealtimeScopeSnapshot {
    pub signal_width: usize,
    pub signal_height: usize,
    pub waveform_luma_min: f32,
    pub waveform_luma_max: f32,
    pub waveform_luma_mean: f32,
    /// Mean normalized `[R, G, B]` code levels (`0.0..=1.0`).
    pub parade_means: [f32; 3],
    /// Peak normalized `[R, G, B]` code levels (`0.0..=1.0`).
    pub parade_peaks: [f32; 3],
    /// Vectorscope mean `[Cb, Cr]`.
    pub vectorscope_mean_cb_cr: [f32; 2],
    /// Peak chroma radius `sqrt(Cb² + Cr²)`.
    pub vectorscope_max_chroma: f32,
    /// Non-zero populated waveform trace cells (sanity/activity metric).
    pub waveform_active_cells: usize,
    /// Non-zero populated RGB parade trace cells.
    pub parade_active_cells: usize,
    pub skin_tone: SkinToneReport,
}

/// Compute real-time subsampled Waveform, RGB Parade, Vectorscope, and skin-tone I-line report
/// from an RGBA8 frame in milliseconds.
pub fn analyze_realtime_scopes(
    rgba: &[u8],
    width: usize,
    height: usize,
    matrix: Matrix,
) -> RealtimeScopeSnapshot {
    let signal = Signal::from_rgba8(width, height, rgba);
    analyze_realtime_scopes_signal(&signal, matrix)
}

/// Compute real-time scopes snapshot directly from a decimated [`Signal`].
pub fn analyze_realtime_scopes_signal(signal: &Signal, matrix: Matrix) -> RealtimeScopeSnapshot {
    if signal.is_empty() {
        return RealtimeScopeSnapshot {
            signal_width: 0,
            signal_height: 0,
            waveform_luma_min: 0.0,
            waveform_luma_max: 0.0,
            waveform_luma_mean: 0.0,
            parade_means: [0.0; 3],
            parade_peaks: [0.0; 3],
            vectorscope_mean_cb_cr: [0.0; 2],
            vectorscope_max_chroma: 0.0,
            waveform_active_cells: 0,
            parade_active_cells: 0,
            skin_tone: SkinToneReport {
                skin_pixel_fraction: 0.0,
                mean_hue_deg: SKIN_TONE_DEG,
                i_line_target_deg: SKIN_TONE_DEG,
                deviation_deg: 0.0,
                within_broadcast_tolerance: true,
            },
        };
    }

    let params = Params { matrix, clamp: true, rows: 128, vector_size: 127 };
    let wf = waveform(signal, WaveformType::Luma, &params);
    let pr = parade(signal, ParadeType::Rgb, &params);
    let vs = vectorscope_yuv(signal, &params);

    let wf_active: usize = wf.traces.iter().map(|g| g.data.iter().filter(|&&c| c > 0).count()).sum();
    let pr_active: usize = pr.traces.iter().map(|g| g.data.iter().filter(|&&c| c > 0).count()).sum();

    let (mut y_min, mut y_max, mut y_sum) = (1.0f32, 0.0f32, 0.0f64);
    let mut rgb_sum = [0.0f64; 3];
    let mut rgb_max = [0.0f32; 3];
    let mut max_chroma = 0.0f32;

    // Skin-tone circular mean accumulator around SKIN_TONE_DEG (123°).
    let mut skin_count = 0usize;
    let mut skin_sin = 0.0f64;
    let mut skin_cos = 0.0f64;

    for &[r, g, b] in &signal.rgb {
        let [y, cb, cr] = rgb_to_ycbcr(r, g, b, matrix);
        y_min = y_min.min(y);
        y_max = y_max.max(y);
        y_sum += y as f64;
        for (c, v) in [r, g, b].into_iter().enumerate() {
            rgb_sum[c] += v as f64;
            if v > rgb_max[c] {
                rgb_max[c] = v;
            }
        }
        let chroma = cb.hypot(cr);
        if chroma > max_chroma {
            max_chroma = chroma;
        }
        if (0.04..=0.35).contains(&chroma) && (0.15..=0.90).contains(&y) {
            let deg = angle_deg(cb, cr);
            let diff = signed_angle_diff_deg(deg, SKIN_TONE_DEG);
            if diff.abs() <= 32.0 {
                let rad = (deg as f64).to_radians();
                skin_sin += rad.sin();
                skin_cos += rad.cos();
                skin_count += 1;
            }
        }
    }

    let n = signal.len().max(1) as f64;
    let skin_tone = build_skin_tone_report(skin_count, signal.len(), skin_sin, skin_cos);

    RealtimeScopeSnapshot {
        signal_width: signal.w,
        signal_height: signal.h,
        waveform_luma_min: y_min,
        waveform_luma_max: y_max,
        waveform_luma_mean: (y_sum / n) as f32,
        parade_means: [(rgb_sum[0] / n) as f32, (rgb_sum[1] / n) as f32, (rgb_sum[2] / n) as f32],
        parade_peaks: rgb_max,
        vectorscope_mean_cb_cr: vs.mean,
        vectorscope_max_chroma: max_chroma,
        waveform_active_cells: wf_active,
        parade_active_cells: pr_active,
        skin_tone,
    }
}

fn signed_angle_diff_deg(a: f32, b: f32) -> f32 {
    let mut d = (a - b) % 360.0;
    if d > 180.0 {
        d -= 360.0;
    } else if d < -180.0 {
        d += 360.0;
    }
    d
}

fn build_skin_tone_report(count: usize, total: usize, sin_sum: f64, cos_sum: f64) -> SkinToneReport {
    if count == 0 || total == 0 {
        return SkinToneReport {
            skin_pixel_fraction: 0.0,
            mean_hue_deg: SKIN_TONE_DEG,
            i_line_target_deg: SKIN_TONE_DEG,
            deviation_deg: 0.0,
            within_broadcast_tolerance: true,
        };
    }
    let mean_hue = sin_sum.atan2(cos_sum).to_degrees().rem_euclid(360.0) as f32;
    let dev = signed_angle_diff_deg(mean_hue, SKIN_TONE_DEG);
    SkinToneReport {
        skin_pixel_fraction: (count as f32) / (total as f32),
        mean_hue_deg: mean_hue,
        i_line_target_deg: SKIN_TONE_DEG,
        deviation_deg: dev,
        within_broadcast_tolerance: dev.abs() <= 8.0,
    }
}

// ============================================================================
// 2. One-Click Auto Shot Match (Reinhard CIE L*a*b* Mean/Stddev Transfer)
// ============================================================================

/// First- and second-order CIE L*a*b* distribution statistics of a shot.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LabStats {
    /// Mean `[L*, a*, b*]`.
    pub mean: [f32; 3],
    /// Standard deviation `[L*, a*, b*]`.
    pub std_dev: [f32; 3],
    pub sample_count: usize,
}

/// Reinhard CIE L*a*b* color & exposure transfer grade mapping Clip B → Clip A.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ShotMatchGrade {
    pub reference: LabStats,
    pub target: LabStats,
    pub l_scale: f32,
    pub l_offset: f32,
    pub a_scale: f32,
    pub a_offset: f32,
    pub b_scale: f32,
    pub b_offset: f32,
    /// Blend strength in `0.0..=1.0`.
    pub strength: f32,
    /// Human-readable exposure difference estimate (stops).
    pub exposure_delta_stops: f32,
    /// Human-readable temperature shift (Δb*).
    pub temperature_shift: f32,
    /// Human-readable tint shift (Δa*).
    pub tint_shift: f32,
}

impl Default for ShotMatchGrade {
    fn default() -> Self {
        Self {
            reference: LabStats::default(),
            target: LabStats::default(),
            l_scale: 1.0,
            l_offset: 0.0,
            a_scale: 1.0,
            a_offset: 0.0,
            b_scale: 1.0,
            b_offset: 0.0,
            strength: 1.0,
            exposure_delta_stops: 0.0,
            temperature_shift: 0.0,
            tint_shift: 0.0,
        }
    }
}

fn srgb_u8_to_linear_lut() -> [f32; 256] {
    std::array::from_fn(|i| {
        let c = i as f32 / 255.0;
        if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
    })
}

const LINEAR_TO_SRGB_LUT_LEN: usize = 4096;

fn linear_to_srgb_u8_lut() -> [u8; LINEAR_TO_SRGB_LUT_LEN] {
    std::array::from_fn(|i| {
        let c = i as f32 / (LINEAR_TO_SRGB_LUT_LEN - 1) as f32;
        let s = if c <= 0.0031308 { c * 12.92 } else { 1.055 * c.powf(1.0 / 2.4) - 0.055 };
        (s.clamp(0.0, 1.0) * 255.0).round() as u8
    })
}

#[inline]
fn linear_to_srgb_u8_fast(v: f32, lut: &[u8; LINEAR_TO_SRGB_LUT_LEN]) -> u8 {
    let idx = ((v.clamp(0.0, 1.0) * (LINEAR_TO_SRGB_LUT_LEN - 1) as f32) + 0.5) as usize;
    lut[idx.min(LINEAR_TO_SRGB_LUT_LEN - 1)]
}

#[inline]
fn lab_f(t: f32) -> f32 {
    const EPSILON: f32 = 216.0 / 24389.0;
    const KAPPA: f32 = 24389.0 / 27.0;
    if t > EPSILON { t.cbrt() } else { (KAPPA * t + 16.0) / 116.0 }
}

#[inline]
fn lab_f_inv(f: f32) -> f32 {
    const DELTA: f32 = 6.0 / 29.0;
    if f > DELTA { f * f * f } else { 3.0 * DELTA * DELTA * (f - 4.0 / 29.0) }
}

#[inline]
fn linear_rgb_to_lab(r: f32, g: f32, b: f32) -> [f32; 3] {
    // Rec.709 / sRGB linear -> CIE XYZ (D65 normalized by white point [0.95047, 1.0, 1.08883]).
    let xn = (0.4124564 * r + 0.3575761 * g + 0.1804375 * b) / 0.95047;
    let yn = 0.2126729 * r + 0.7151522 * g + 0.0721750 * b;
    let zn = (0.0193339 * r + 0.1191920 * g + 0.9503041 * b) / 1.08883;

    let fx = lab_f(xn.max(0.0));
    let fy = lab_f(yn.max(0.0));
    let fz = lab_f(zn.max(0.0));

    [116.0 * fy - 16.0, 500.0 * (fx - fy), 200.0 * (fy - fz)]
}

#[inline]
fn lab_to_linear_rgb(l: f32, a: f32, b: f32) -> [f32; 3] {
    let fy = (l + 16.0) / 116.0;
    let fx = fy + a / 500.0;
    let fz = fy - b / 200.0;

    let x = lab_f_inv(fx) * 0.95047;
    let y = lab_f_inv(fy);
    let z = lab_f_inv(fz) * 1.08883;

    let r = 3.2404542 * x - 1.5371385 * y - 0.4985314 * z;
    let g = -0.9692660 * x + 1.8760108 * y + 0.0415560 * z;
    let bl = 0.0556434 * x - 0.2040259 * y + 1.0572252 * z;
    [r, g, bl]
}

/// Compute CIE L*a*b* mean and standard deviation of an RGBA8 frame using spatial stride `stride_px`.
pub fn compute_lab_stats_rgba(rgba: &[u8], width: usize, height: usize, stride_px: usize) -> LabStats {
    let Some(req) = width.checked_mul(height).and_then(|px| px.checked_mul(4)) else {
        return LabStats::default();
    };
    if req == 0 || rgba.len() < req {
        return LabStats::default();
    }
    let lut = srgb_u8_to_linear_lut();
    let step = stride_px.max(1);

    let mut sum = [0.0f64; 3];
    let mut sum_sq = [0.0f64; 3];
    let mut count = 0usize;

    for y in (0..height).step_by(step) {
        let row = &rgba[y * width * 4..(y + 1) * width * 4];
        for x in (0..width).step_by(step) {
            let i = x * 4;
            if row[i + 3] == 0 {
                continue;
            }
            let lab = linear_rgb_to_lab(lut[row[i] as usize], lut[row[i + 1] as usize], lut[row[i + 2] as usize]);
            for c in 0..3 {
                let v = lab[c] as f64;
                sum[c] += v;
                sum_sq[c] += v * v;
            }
            count += 1;
        }
    }

    if count == 0 {
        return LabStats::default();
    }
    let n = count as f64;
    let mut mean = [0.0f32; 3];
    let mut std_dev = [0.0f32; 3];
    for c in 0..3 {
        let m = sum[c] / n;
        let var = (sum_sq[c] / n - m * m).max(0.0);
        mean[c] = m as f32;
        std_dev[c] = var.sqrt() as f32;
    }
    LabStats { mean, std_dev, sample_count: count }
}

/// Compute a Reinhard CIE L*a*b* [`ShotMatchGrade`] to match Clip B (`target_b`) to Clip A (`ref_a`).
pub fn compute_shot_match_grade(
    ref_a_rgba: &[u8],
    ref_size: (usize, usize),
    target_b_rgba: &[u8],
    target_size: (usize, usize),
    strength: f32,
) -> ShotMatchGrade {
    let ref_stride = ref_size.0.div_ceil(240).max(1);
    let tgt_stride = target_size.0.div_ceil(240).max(1);
    let reference = compute_lab_stats_rgba(ref_a_rgba, ref_size.0, ref_size.1, ref_stride);
    let target = compute_lab_stats_rgba(target_b_rgba, target_size.0, target_size.1, tgt_stride);
    compute_shot_match_from_stats(reference, target, strength)
}

/// Compute [`ShotMatchGrade`] directly from precomputed [`LabStats`].
pub fn compute_shot_match_from_stats(reference: LabStats, target: LabStats, strength: f32) -> ShotMatchGrade {
    let safe_scale = |r_std: f32, t_std: f32| -> f32 {
        if t_std < 1.0 || r_std < 1.0 {
            1.0
        } else {
            (r_std / t_std).clamp(0.35, 3.0)
        }
    };
    let l_scale = safe_scale(reference.std_dev[0], target.std_dev[0]);
    let a_scale = safe_scale(reference.std_dev[1], target.std_dev[1]);
    let b_scale = safe_scale(reference.std_dev[2], target.std_dev[2]);

    // y_out = (x - mean_t) * scale + mean_r = x * scale + (mean_r - mean_t * scale)
    let l_offset = reference.mean[0] - target.mean[0] * l_scale;
    let a_offset = reference.mean[1] - target.mean[1] * a_scale;
    let b_offset = reference.mean[2] - target.mean[2] * b_scale;

    let exposure_delta_stops = ((reference.mean[0] - target.mean[0]) / 20.0).clamp(-4.0, 4.0);
    let tint_shift = reference.mean[1] - target.mean[1];
    let temperature_shift = reference.mean[2] - target.mean[2];

    ShotMatchGrade {
        reference,
        target,
        l_scale,
        l_offset,
        a_scale,
        a_offset,
        b_scale,
        b_offset,
        strength: strength.clamp(0.0, 1.0),
        exposure_delta_stops,
        temperature_shift,
        tint_shift,
    }
}

/// Apply [`ShotMatchGrade`] in-place onto an RGBA8 framebuffer, preserving alpha.
pub fn apply_shot_match_rgba(target_b_rgba: &mut [u8], grade: &ShotMatchGrade) {
    let strength = grade.strength.clamp(0.0, 1.0);
    if strength <= 1e-4 {
        return;
    }
    let inv = 1.0 - strength;
    let lut_in = srgb_u8_to_linear_lut();
    let lut_out = linear_to_srgb_u8_lut();

    for px in target_b_rgba.chunks_exact_mut(4) {
        if px[3] == 0 {
            continue;
        }
        let lab = linear_rgb_to_lab(lut_in[px[0] as usize], lut_in[px[1] as usize], lut_in[px[2] as usize]);
        let nl = (lab[0] * grade.l_scale + grade.l_offset).clamp(0.0, 100.0);
        let na = (lab[1] * grade.a_scale + grade.a_offset).clamp(-128.0, 127.0);
        let nb = (lab[2] * grade.b_scale + grade.b_offset).clamp(-128.0, 127.0);

        let bl = lab[0] * inv + nl * strength;
        let ba = lab[1] * inv + na * strength;
        let bb = lab[2] * inv + nb * strength;

        let [r, g, b] = lab_to_linear_rgb(bl, ba, bb);
        px[0] = linear_to_srgb_u8_fast(r, &lut_out);
        px[1] = linear_to_srgb_u8_fast(g, &lut_out);
        px[2] = linear_to_srgb_u8_fast(b, &lut_out);
    }
}

// ============================================================================
// Unit & Weak-Laptop 1080p Stress Tests
// ============================================================================

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use crate::Matrix;

    use super::{
        analyze_realtime_scopes, apply_shot_match_rgba, compute_lab_stats_rgba,
        compute_shot_match_grade,
    };

    fn synth_shot(w: usize, h: usize, base_rgb: [u8; 3]) -> Vec<u8> {
        let mut out = vec![0u8; w * h * 4];
        for y in 0..h {
            let gy = ((y * 32) / h.max(1)) as i32 - 16;
            for x in 0..w {
                let gx = ((x * 24) / w.max(1)) as i32 - 12;
                let i = (y * w + x) * 4;
                out[i] = (base_rgb[0] as i32 + gx + gy).clamp(0, 255) as u8;
                out[i + 1] = (base_rgb[1] as i32 + gx / 2 + gy).clamp(0, 255) as u8;
                out[i + 2] = (base_rgb[2] as i32 - gx / 2 + gy).clamp(0, 255) as u8;
                out[i + 3] = 255;
            }
        }
        out
    }

    #[test]
    fn realtime_scopes_detects_skin_tone_on_i_line() {
        // Warm natural skin-tone patch should sit close to NTSC I-line (123°).
        let frame = synth_shot(320, 180, [210, 152, 118]);
        let snap = analyze_realtime_scopes(&frame, 320, 180, Matrix::Bt709);
        assert!(snap.waveform_active_cells > 0);
        assert!(snap.parade_active_cells > 0);
        assert!(snap.skin_tone.skin_pixel_fraction > 0.5);
        assert!(
            snap.skin_tone.deviation_deg.abs() < 20.0,
            "skin hue {:.1}° too far from I-line 123°",
            snap.skin_tone.mean_hue_deg
        );
    }

    #[test]
    fn shot_match_transfers_clip_b_exposure_and_color_to_clip_a() {
        let (w, h) = (320, 180);
        // Clip A: bright warm sunset look.
        let clip_a = synth_shot(w, h, [195, 148, 102]);
        // Clip B: underexposed cool blue look.
        let mut clip_b = synth_shot(w, h, [68, 92, 138]);

        let before = compute_lab_stats_rgba(&clip_b, w, h, 2);
        let grade = compute_shot_match_grade(&clip_a, (w, h), &clip_b, (w, h), 1.0);
        assert!(grade.exposure_delta_stops > 0.5);
        assert!(grade.temperature_shift > 10.0);

        apply_shot_match_rgba(&mut clip_b, &grade);
        let after = compute_lab_stats_rgba(&clip_b, w, h, 2);
        let target_ref = grade.reference;

        let err_before = (before.mean[0] - target_ref.mean[0]).abs()
            + (before.mean[1] - target_ref.mean[1]).abs()
            + (before.mean[2] - target_ref.mean[2]).abs();
        let err_after = (after.mean[0] - target_ref.mean[0]).abs()
            + (after.mean[1] - target_ref.mean[1]).abs()
            + (after.mean[2] - target_ref.mean[2]).abs();
        assert!(
            err_after < err_before * 0.25,
            "shot match failed to converge: err {err_before:.1} -> {err_after:.1}"
        );
    }

    #[test]
    fn stress_1080p_scopes_and_shot_match_timing() {
        let (w, h) = (1920, 1080);
        let clip_a = synth_shot(w, h, [180, 140, 110]);
        let mut clip_b = synth_shot(w, h, [85, 105, 145]);

        let t0 = Instant::now();
        let snap = analyze_realtime_scopes(&clip_a, w, h, Matrix::Bt709);
        let scope_ms = t0.elapsed().as_secs_f64() * 1000.0;
        assert!(snap.signal_width > 0 && snap.signal_height > 0);
        assert!(scope_ms < 500.0, "1080p scopes took {scope_ms:.1} ms");

        let t1 = Instant::now();
        let grade = compute_shot_match_grade(&clip_a, (w, h), &clip_b, (w, h), 1.0);
        apply_shot_match_rgba(&mut clip_b, &grade);
        let match_ms = t1.elapsed().as_secs_f64() * 1000.0;
        assert!(match_ms < 2_500.0, "1080p shot match took {match_ms:.1} ms");
    }
}
