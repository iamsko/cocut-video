//! "Copy Ninja" edit-DNA extractor & style transfer engine (`#24`).
//!
//! Analyzes a reference clip's frames and stereo PCM audio to extract cut
//! cadence timestamps, ASL, acceleration, camera zoom/shake curves, 3-zone
//! shadow/mid/high color LUT, halation radius, spring subtitle bounce curve,
//! and SFX transient hit offsets relative to cuts.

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

use serde::{Deserialize, Serialize};

use crate::{CraftError, RgbaFrame, pixel_luma};

/// 3-zone RGB gain multipliers extracted from shadows, midtones, and highlights.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct ZoneColorLut {
    pub shadow_rgb: [f32; 3],
    pub mid_rgb: [f32; 3],
    pub high_rgb: [f32; 3],
}

impl Default for ZoneColorLut {
    fn default() -> Self {
        Self {
            shadow_rgb: [1.0, 1.0, 1.0],
            mid_rgb: [1.0, 1.0, 1.0],
            high_rgb: [1.0, 1.0, 1.0],
        }
    }
}

/// Spring-damper subtitle bounce parameters inferred from edit tempo.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct SpringSubtitleCurve {
    pub stiffness: f32,
    pub damping: f32,
    pub overshoot_ratio: f32,
}

impl Default for SpringSubtitleCurve {
    fn default() -> Self {
        Self {
            stiffness: 220.0,
            damping: 20.0,
            overshoot_ratio: 0.12,
        }
    }
}

/// Complete extracted editing style fingerprint.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct NinjaStyleBlueprint {
    pub cut_timestamps_sec: Vec<f64>,
    pub average_shot_len_sec: f64,
    pub cadence_acceleration: f64,
    pub camera_zoom_curve: Vec<f32>,
    pub camera_shake_curve: Vec<f32>,
    pub color_lut: ZoneColorLut,
    pub halation_radius: f32,
    pub halation_intensity: f32,
    pub subtitle_spring: SpringSubtitleCurve,
    pub sfx_hit_offsets_sec: Vec<f64>,
    pub fps: f64,
}

/// Pure-Rust reference clip DNA extractor and frame applier.
#[derive(Clone, Copy, Debug, Default)]
pub struct CopyNinjaExtractor;

impl CopyNinjaExtractor {
    /// Extract a [`NinjaStyleBlueprint`] from video frames and interleaved stereo PCM.
    pub fn extract_dna(
        frames: &[RgbaFrame],
        stereo_pcm: &[f32],
        sample_rate: u32,
        fps: f64,
    ) -> Result<NinjaStyleBlueprint, CraftError> {
        if frames.is_empty() {
            return Err(CraftError::EmptyRecording {
                context: "copy_ninja extract_dna",
            });
        }
        if !fps.is_finite() || fps <= 0.0 {
            return Err(CraftError::InvalidParameter {
                name: "fps",
                reason: "must be finite and greater than zero",
            });
        }
        if sample_rate == 0 {
            return Err(CraftError::InvalidParameter {
                name: "sample_rate",
                reason: "must be greater than zero",
            });
        }
        let first = &frames[0];
        let _ = RgbaFrame::expected_byte_len(first.width, first.height)?;

        let cut_timestamps_sec = detect_cut_timestamps(frames, fps);
        let total_dur = (frames.len() as f64) / fps;
        let (average_shot_len_sec, cadence_acceleration) =
            compute_cadence_metrics(&cut_timestamps_sec, total_dur);
        let (camera_zoom_curve, camera_shake_curve) = extract_camera_curves(frames);
        let color_lut = extract_zone_lut(frames);
        let (halation_radius, halation_intensity) = estimate_halation_metrics(frames);
        let subtitle_spring = infer_spring_curve(average_shot_len_sec);
        let sfx_hit_offsets_sec =
            detect_sfx_offsets(stereo_pcm, sample_rate, &cut_timestamps_sec);

        Ok(NinjaStyleBlueprint {
            cut_timestamps_sec,
            average_shot_len_sec,
            cadence_acceleration,
            camera_zoom_curve,
            camera_shake_curve,
            color_lut,
            halation_radius,
            halation_intensity,
            subtitle_spring,
            sfx_hit_offsets_sec,
            fps,
        })
    }

    /// Apply a blueprint's zoom, shake, 3-zone LUT, and halation onto a frame at `time_sec`.
    pub fn apply_blueprint_to_frame(
        frame: &RgbaFrame,
        bp: &NinjaStyleBlueprint,
        time_sec: f64,
    ) -> Result<RgbaFrame, CraftError> {
        let _ = RgbaFrame::expected_byte_len(frame.width, frame.height)?;
        let w = frame.width;
        let h = frame.height;
        let t = if time_sec.is_finite() { time_sec.max(0.0) } else { 0.0 };
        let fps = if bp.fps.is_finite() && bp.fps > 0.0 { bp.fps } else { 24.0 };
        let f_pos = (t * fps) as f32;

        let zoom = sample_curve(&bp.camera_zoom_curve, f_pos, 1.0).clamp(0.85, 1.35);
        let shake = sample_curve(&bp.camera_shake_curve, f_pos, 0.0).clamp(0.0, 0.08);
        let dx = (t as f32 * 37.0).sin() * shake * (w as f32) * 0.15;
        let dy = (t as f32 * 53.0).cos() * shake * (h as f32) * 0.15;

        let cx = (w as f32 - 1.0) * 0.5;
        let cy = (h as f32 - 1.0) * 0.5;
        let halo_strength = bp.halation_intensity.clamp(0.0, 0.35);
        let mut pixels = vec![0u8; frame.pixels.len()];

        for y in 0..h {
            let sy = ((y as f32 - cy) / zoom + cy + dy).clamp(0.0, (h - 1) as f32);
            for x in 0..w {
                let sx = ((x as f32 - cx) / zoom + cx + dx).clamp(0.0, (w - 1) as f32);
                let rgba = sample_bilinear(frame, sx, sy);
                let graded = apply_zone_lut_and_halation(rgba, &bp.color_lut, halo_strength);
                let idx = ((y as usize) * (w as usize) + (x as usize)) * 4;
                pixels[idx..idx + 4].copy_from_slice(&graded);
            }
        }
        RgbaFrame::from_raw(w, h, pixels)
    }
}

fn detect_cut_timestamps(frames: &[RgbaFrame], fps: f64) -> Vec<f64> {
    if frames.len() < 2 {
        return Vec::new();
    }
    let mut diffs = Vec::with_capacity(frames.len() - 1);
    for pair in frames.windows(2) {
        diffs.push(mean_abs_rgb_delta(&pair[0], &pair[1]));
    }
    let mut sorted = diffs.clone();
    sorted.sort_by(|a, b| a.total_cmp(b));
    let median = sorted[sorted.len() / 2];
    let threshold = (median * 2.8 + 18.0).clamp(20.0, 140.0);

    let mut cuts = Vec::new();
    for (idx, &d) in diffs.iter().enumerate() {
        if d >= threshold {
            cuts.push(((idx + 1) as f64) / fps);
        }
    }
    cuts
}

fn mean_abs_rgb_delta(a: &RgbaFrame, b: &RgbaFrame) -> f32 {
    let w = a.width.min(b.width);
    let h = a.height.min(b.height);
    if w == 0 || h == 0 {
        return 0.0;
    }
    let step_x = (w / 32).max(1);
    let step_y = (h / 32).max(1);
    let mut sum = 0.0_f32;
    let mut count = 0u32;
    let mut y = 0;
    while y < h {
        let mut x = 0;
        while x < w {
            if let (Some(pa), Some(pb)) = (a.pixel(x, y), b.pixel(x, y)) {
                sum += (f32::from(pa[0]) - f32::from(pb[0])).abs()
                    + (f32::from(pa[1]) - f32::from(pb[1])).abs()
                    + (f32::from(pa[2]) - f32::from(pb[2])).abs();
                count += 3;
            }
            x += step_x;
        }
        y += step_y;
    }
    if count == 0 { 0.0 } else { sum / (count as f32) }
}

fn compute_cadence_metrics(cuts: &[f64], total_dur: f64) -> (f64, f64) {
    if cuts.is_empty() {
        return (total_dur.max(0.0), 0.0);
    }
    let mut shot_lens = Vec::with_capacity(cuts.len() + 1);
    let mut prev = 0.0;
    for &c in cuts {
        if c > prev {
            shot_lens.push(c - prev);
            prev = c;
        }
    }
    if total_dur > prev {
        shot_lens.push(total_dur - prev);
    }
    let asl = if shot_lens.is_empty() {
        total_dur
    } else {
        shot_lens.iter().sum::<f64>() / (shot_lens.len() as f64)
    };
    let accel = if shot_lens.len() >= 2 {
        let first_len = shot_lens[0].max(0.05);
        let last_len = shot_lens[shot_lens.len() - 1].max(0.05);
        let rate_start = 1.0 / first_len;
        let rate_end = 1.0 / last_len;
        (rate_end - rate_start) / total_dur.max(0.1)
    } else {
        0.0
    };
    (asl, accel)
}

fn extract_camera_curves(frames: &[RgbaFrame]) -> (Vec<f32>, Vec<f32>) {
    let mut zoom = Vec::with_capacity(frames.len());
    let mut shake = Vec::with_capacity(frames.len());
    let mut base_spread = 0.0_f32;
    let mut prev_centroid = (0.5_f32, 0.5_f32);

    for (i, frame) in frames.iter().enumerate() {
        let (cx, cy, spread) = frame_luma_moments(frame);
        if i == 0 {
            base_spread = spread.max(0.05);
            prev_centroid = (cx, cy);
            zoom.push(1.0);
            shake.push(0.0);
        } else {
            let z = (base_spread / spread.max(0.05)).clamp(0.9, 1.25);
            let dist = ((cx - prev_centroid.0).powi(2) + (cy - prev_centroid.1).powi(2)).sqrt();
            prev_centroid = (cx, cy);
            zoom.push(z);
            shake.push(dist.clamp(0.0, 0.25));
        }
    }
    (zoom, shake)
}

fn frame_luma_moments(frame: &RgbaFrame) -> (f32, f32, f32) {
    let w = frame.width;
    let h = frame.height;
    let step_x = (w / 24).max(1);
    let step_y = (h / 24).max(1);
    let mut sum_w = 0.0_f32;
    let mut sum_x = 0.0_f32;
    let mut sum_y = 0.0_f32;
    let mut pts = Vec::new();
    let mut y = 0;
    while y < h {
        let ny = (y as f32) / (h.max(1) as f32);
        let mut x = 0;
        while x < w {
            let nx = (x as f32) / (w.max(1) as f32);
            let luma = frame.pixel(x, y).map(pixel_luma).unwrap_or(0.0);
            sum_w += luma;
            sum_x += nx * luma;
            sum_y += ny * luma;
            pts.push((nx, ny, luma));
            x += step_x;
        }
        y += step_y;
    }
    if sum_w <= 1e-4 {
        return (0.5, 0.5, 0.25);
    }
    let cx = sum_x / sum_w;
    let cy = sum_y / sum_w;
    let mut var = 0.0_f32;
    for (nx, ny, luma) in pts {
        let d2 = (nx - cx) * (nx - cx) + (ny - cy) * (ny - cy);
        var += d2 * luma;
    }
    (cx, cy, (var / sum_w).sqrt())
}

fn extract_zone_lut(frames: &[RgbaFrame]) -> ZoneColorLut {
    let mut acc = [[0.0_f64; 3]; 3];
    let mut counts = [0u64; 3];
    for frame in frames.iter().take(12) {
        let total = (frame.width as usize) * (frame.height as usize);
        let stride = (total / 512).max(1);
        let mut idx = 0usize;
        while idx < total {
            let b = idx * 4;
            let rgba = [
                frame.pixels[b],
                frame.pixels[b + 1],
                frame.pixels[b + 2],
                frame.pixels[b + 3],
            ];
            let luma = pixel_luma(rgba);
            let zone = if luma < 0.33 { 0 } else if luma < 0.67 { 1 } else { 2 };
            acc[zone][0] += f64::from(rgba[0]) / 255.0;
            acc[zone][1] += f64::from(rgba[1]) / 255.0;
            acc[zone][2] += f64::from(rgba[2]) / 255.0;
            counts[zone] += 1;
            idx += stride;
        }
    }
    ZoneColorLut {
        shadow_rgb: zone_gain(acc[0], counts[0]),
        mid_rgb: zone_gain(acc[1], counts[1]),
        high_rgb: zone_gain(acc[2], counts[2]),
    }
}

fn zone_gain(sum: [f64; 3], count: u64) -> [f32; 3] {
    if count == 0 {
        return [1.0, 1.0, 1.0];
    }
    let mr = sum[0] / (count as f64);
    let mg = sum[1] / (count as f64);
    let mb = sum[2] / (count as f64);
    let avg = ((mr + mg + mb) / 3.0).max(0.05);
    [
        (mr / avg).clamp(0.75, 1.35) as f32,
        (mg / avg).clamp(0.75, 1.35) as f32,
        (mb / avg).clamp(0.75, 1.35) as f32,
    ]
}

fn estimate_halation_metrics(frames: &[RgbaFrame]) -> (f32, f32) {
    let mut bright_ratio = 0.0_f32;
    let sample_n = frames.len().min(8).max(1);
    for frame in frames.iter().take(sample_n) {
        let total = (frame.width as usize) * (frame.height as usize);
        let mut bright = 0u64;
        for idx in 0..total {
            let b = idx * 4;
            let luma = pixel_luma([
                frame.pixels[b],
                frame.pixels[b + 1],
                frame.pixels[b + 2],
                frame.pixels[b + 3],
            ]);
            if luma > 0.82 {
                bright += 1;
            }
        }
        bright_ratio += (bright as f32) / (total.max(1) as f32);
    }
    let avg_bright = bright_ratio / (sample_n as f32);
    let radius = (2.0 + avg_bright * 14.0).clamp(2.0, 16.0);
    let intensity = (avg_bright * 0.6).clamp(0.0, 0.35);
    (radius, intensity)
}

fn infer_spring_curve(asl_sec: f64) -> SpringSubtitleCurve {
    let tempo = (1.5 / asl_sec.clamp(0.25, 8.0)).clamp(0.4, 2.5) as f32;
    let stiffness = (160.0 + tempo * 120.0).clamp(120.0, 500.0);
    let damping = (14.0 + tempo * 9.0).clamp(10.0, 36.0);
    let zeta = damping / (2.0 * stiffness.sqrt());
    let overshoot = if zeta < 1.0 {
        (-std::f32::consts::PI * zeta / (1.0 - zeta * zeta).sqrt()).exp()
    } else {
        0.0
    };
    SpringSubtitleCurve {
        stiffness,
        damping,
        overshoot_ratio: overshoot.clamp(0.0, 0.5),
    }
}

fn detect_sfx_offsets(stereo_pcm: &[f32], sample_rate: u32, cuts: &[f64]) -> Vec<f64> {
    if stereo_pcm.len() < 4 || cuts.is_empty() {
        return Vec::new();
    }
    let sr = sample_rate as f64;
    let win_frames = (sample_rate as usize / 50).max(8); // 20 ms window
    let total_frames = stereo_pcm.len() / 2;
    let mut energies = Vec::with_capacity(total_frames / win_frames + 1);
    let mut f = 0usize;
    while f + win_frames <= total_frames {
        let mut sq = 0.0_f32;
        for i in f..(f + win_frames) {
            let l = stereo_pcm[i * 2];
            let r = stereo_pcm[i * 2 + 1];
            let mono = 0.5 * (l + r);
            if mono.is_finite() {
                sq += mono * mono;
            }
        }
        let rms = (sq / (win_frames as f32)).sqrt();
        let t = ((f + win_frames / 2) as f64) / sr;
        energies.push((t, rms));
        f += win_frames;
    }
    if energies.is_empty() {
        return Vec::new();
    }
    let mut sorted_rms: Vec<f32> = energies.iter().map(|e| e.1).collect();
    sorted_rms.sort_by(|a, b| a.total_cmp(b));
    let median = sorted_rms[sorted_rms.len() / 2];
    let spike_thresh = (median * 3.0).max(0.18);

    let mut offsets = Vec::new();
    let mut last_hit = -1.0_f64;
    for (t, rms) in energies {
        if rms >= spike_thresh && (t - last_hit) >= 0.08 {
            last_hit = t;
            let mut best_offset = 0.0_f64;
            let mut best_abs = f64::MAX;
            for &cut in cuts {
                let off = t - cut;
                if off.abs() < best_abs {
                    best_abs = off.abs();
                    best_offset = off;
                }
            }
            if best_abs <= 1.0 {
                offsets.push(best_offset);
            }
        }
    }
    offsets
}

fn sample_curve(curve: &[f32], pos: f32, fallback: f32) -> f32 {
    if curve.is_empty() {
        return fallback;
    }
    if curve.len() == 1 {
        return curve[0];
    }
    let clamped = pos.clamp(0.0, (curve.len() - 1) as f32);
    let i0 = clamped.floor() as usize;
    let i1 = (i0 + 1).min(curve.len() - 1);
    let t = clamped - (i0 as f32);
    curve[i0] * (1.0 - t) + curve[i1] * t
}

fn sample_bilinear(frame: &RgbaFrame, x: f32, y: f32) -> [f32; 4] {
    let x0 = x.floor() as u32;
    let y0 = y.floor() as u32;
    let x1 = (x0 + 1).min(frame.width - 1);
    let y1 = (y0 + 1).min(frame.height - 1);
    let fx = x - (x0 as f32);
    let fy = y - (y0 as f32);
    let p00 = frame.pixel(x0, y0).unwrap_or([0, 0, 0, 255]);
    let p10 = frame.pixel(x1, y0).unwrap_or(p00);
    let p01 = frame.pixel(x0, y1).unwrap_or(p00);
    let p11 = frame.pixel(x1, y1).unwrap_or(p00);
    let mut out = [0.0_f32; 4];
    for c in 0..4 {
        let top = f32::from(p00[c]) * (1.0 - fx) + f32::from(p10[c]) * fx;
        let bot = f32::from(p01[c]) * (1.0 - fx) + f32::from(p11[c]) * fx;
        out[c] = top * (1.0 - fy) + bot * fy;
    }
    out
}

fn apply_zone_lut_and_halation(rgba: [f32; 4], lut: &ZoneColorLut, halo: f32) -> [u8; 4] {
    let luma = (0.2126 * rgba[0] + 0.7152 * rgba[1] + 0.0722 * rgba[2]) / 255.0;
    let gains = if luma < 0.33 {
        lut.shadow_rgb
    } else if luma < 0.67 {
        lut.mid_rgb
    } else {
        lut.high_rgb
    };
    let bloom = if luma > 0.78 { (luma - 0.78) * 255.0 * halo } else { 0.0 };
    [
        (rgba[0] * gains[0] + bloom).round().clamp(0.0, 255.0) as u8,
        (rgba[1] * gains[1] + bloom * 0.65).round().clamp(0.0, 255.0) as u8,
        (rgba[2] * gains[2] + bloom * 0.35).round().clamp(0.0, 255.0) as u8,
        rgba[3].round().clamp(0.0, 255.0) as u8,
    ]
}

#[cfg(test)]
mod tests {
    use crate::RgbaFrame;
    use crate::copy_ninja::CopyNinjaExtractor;

    #[test]
    fn extracts_cuts_lut_sfx_and_applies_blueprint() {
        let dark = RgbaFrame::filled(32, 32, [20, 24, 48, 255]).expect("dark");
        let warm = RgbaFrame::filled(32, 32, [240, 180, 100, 255]).expect("warm");
        let frames = vec![dark.clone(), dark.clone(), warm.clone(), warm.clone(), dark.clone(), dark];

        let sr = 1000u32;
        let fps = 4.0;
        let mut pcm = vec![0.0_f32; (sr as usize) * 2 * 2]; // 2 seconds stereo
        // Place transient right at first cut (t = 0.5s).
        for i in 495..510 {
            pcm[i * 2] = 0.9;
            pcm[i * 2 + 1] = 0.9;
        }
        let bp = CopyNinjaExtractor::extract_dna(&frames, &pcm, sr, fps).expect("dna");
        assert_eq!(bp.cut_timestamps_sec.len(), 2);
        assert!(bp.average_shot_len_sec > 0.0);
        assert_eq!(bp.camera_zoom_curve.len(), frames.len());
        assert!(bp.subtitle_spring.stiffness >= 120.0);
        assert!(!bp.sfx_hit_offsets_sec.is_empty());
        assert!(bp.sfx_hit_offsets_sec[0].abs() < 0.05);

        let graded = CopyNinjaExtractor::apply_blueprint_to_frame(&warm, &bp, 0.5).expect("apply");
        assert_eq!(graded.width, 32);
        assert_eq!(graded.height, 32);
    }
}
