//! MCP 5.0 Temporal X-Ray, AI Cinematographer, Retention Energy Critic, and
//! Hollywood 20-Power Director Catalog (`cocut://hollywood`).
//!
//! Extends MCP 4.0 single-frame X-Ray into full multi-frame temporal motion,
//! beat-cut synchronization, audio masking/clipping/muffle diagnostics, shot-to-shot
//! auto-matching, and 2-second retention-energy coaching — all routed through the
//! existing `<= 60` default / `6` compact tool ceiling.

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

use cocut_audio_dsp::hollywood_audio::{
    DialogueRescueConfig, DialogueRescueReport, StemSeparationResult, rescue_dialogue,
    separate_stems_and_beats, synthesize_room_tone,
};
use cocut_hollywood::{HollywoodChainStep, HollywoodFrame, catalog, execute_chain, execute_power};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// Deterministic temporal X-Ray audit across frames, audio, beats, and cuts.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TemporalXrayReport {
    pub frame_count: usize,
    pub motion_smoothness_score: f32,
    pub jerky_spike_frames: Vec<usize>,
    pub jump_cut_frames: Vec<usize>,
    pub exposure_flicker_frames: Vec<usize>,
    pub exposure_flicker_score: f32,
    pub skin_tone_drift_shots: Vec<usize>,
    pub skin_tone_max_shift_deg: f32,
    pub beat_cut_avg_error_ms: f32,
    pub beat_cut_max_error_ms: f32,
    pub beat_cut_misaligned_indices: Vec<usize>,
    pub audio_clipping_samples: usize,
    pub muffled_speech_ratio: f32,
    pub music_masking_ratio: f32,
    pub score: u8,
    pub verdict: String,
    pub issues: Vec<String>,
    pub repair_commands: Vec<Value>,
    pub compact_summary: String,
}

/// Per-shot photometric analysis and auto-match summary for AI Cinematographer.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CinematographerShotReport {
    pub shot_index: usize,
    pub exposure_luma_before: f32,
    pub exposure_luma_after: f32,
    pub contrast_std_before: f32,
    pub contrast_std_after: f32,
    pub saturation_before: f32,
    pub saturation_after: f32,
    pub skin_tone_ratio: f32,
    pub gain_applied: f32,
    pub saturation_scale_applied: f32,
    pub is_reference: bool,
    pub flat_or_low_energy: bool,
    pub repair_commands: Vec<Value>,
}

#[derive(Clone, Copy, Debug)]
struct FrameStats {
    mean_luma: f32,
    luma_std: f32,
    mean_sat: f32,
    skin_ratio: f32,
}

#[inline]
fn safe_f32(v: f32) -> f32 {
    if v.is_finite() { v } else { 0.0 }
}

#[inline]
fn px_luma(px: [f32; 4]) -> f32 {
    safe_f32(0.2126 * px[0] + 0.7152 * px[1] + 0.0722 * px[2])
}

#[inline]
fn round2(v: f32) -> f32 {
    (safe_f32(v) * 100.0).round() / 100.0
}

fn mean_abs_frame_diff(a: &HollywoodFrame, b: &HollywoodFrame) -> f32 {
    let w = a.width.min(b.width);
    let h = a.height.min(b.height);
    if w == 0 || h == 0 {
        return 0.0;
    }
    let step_x = (w / 48).max(1);
    let step_y = (h / 48).max(1);
    let mut sum = 0.0_f32;
    let mut count = 0u64;
    let mut y = 0;
    while y < h {
        let mut x = 0;
        while x < w {
            let la = px_luma(a.pixel(x, y));
            let lb = px_luma(b.pixel(x, y));
            sum += (la - lb).abs();
            count = count.saturating_add(1);
            x = x.saturating_add(step_x);
        }
        y = y.saturating_add(step_y);
    }
    if count == 0 { 0.0 } else { sum / count as f32 }
}

fn median_f32(values: &[f32]) -> f32 {
    if values.is_empty() {
        return 0.0;
    }
    let mut sorted = values.to_vec();
    sorted.sort_by(|a, b| a.total_cmp(b));
    let mid = sorted.len() / 2;
    if sorted.len() % 2 == 1 {
        sorted.get(mid).copied().unwrap_or(0.0)
    } else {
        let lo = sorted.get(mid.saturating_sub(1)).copied().unwrap_or(0.0);
        let hi = sorted.get(mid).copied().unwrap_or(lo);
        0.5 * (lo + hi)
    }
}

fn analyze_motion(frames: &[HollywoodFrame]) -> (f32, Vec<usize>, Vec<usize>) {
    if frames.len() < 2 {
        return (100.0, Vec::new(), Vec::new());
    }
    let mut diffs = Vec::with_capacity(frames.len().saturating_sub(1));
    for pair in frames.windows(2) {
        if let (Some(a), Some(b)) = (pair.first(), pair.get(1)) {
            diffs.push(mean_abs_frame_diff(a, b));
        }
    }
    let med = median_f32(&diffs);
    let spike_thresh = (med * 2.5).max(0.28);
    let mut jerky = Vec::new();
    let mut jump_cuts = Vec::new();
    for (idx, &d) in diffs.iter().enumerate() {
        let frame_idx = idx.saturating_add(1);
        if d > spike_thresh {
            jerky.push(frame_idx);
        } else if d > 0.14 && d <= 0.28 && (d - med).abs() > 0.08 {
            jump_cuts.push(frame_idx);
        }
    }
    let penalty = (jerky.len() as f32 * 12.0 + jump_cuts.len() as f32 * 6.0).min(60.0);
    let smoothness = (100.0 - penalty).clamp(0.0, 100.0);
    (smoothness, jerky, jump_cuts)
}

fn analyze_beat_cuts(beat_times_sec: &[f32], cut_times_sec: &[f32]) -> (f32, f32, Vec<usize>) {
    if beat_times_sec.is_empty() || cut_times_sec.is_empty() {
        return (0.0, 0.0, Vec::new());
    }
    let mut sum_ms = 0.0_f32;
    let mut max_ms = 0.0_f32;
    let mut misaligned = Vec::new();
    let mut valid_cuts = 0usize;
    for (idx, &cut_t) in cut_times_sec.iter().enumerate() {
        if !cut_t.is_finite() {
            continue;
        }
        let mut best_err = f32::MAX;
        for &beat_t in beat_times_sec {
            if beat_t.is_finite() {
                let err = (cut_t - beat_t).abs();
                if err < best_err {
                    best_err = err;
                }
            }
        }
        if best_err < f32::MAX {
            let err_ms = best_err * 1000.0;
            sum_ms += err_ms;
            if err_ms > max_ms {
                max_ms = err_ms;
            }
            if err_ms > 85.0 {
                misaligned.push(idx);
            }
            valid_cuts = valid_cuts.saturating_add(1);
        }
    }
    let avg_ms = if valid_cuts == 0 { 0.0 } else { sum_ms / valid_cuts as f32 };
    (avg_ms, max_ms, misaligned)
}

fn one_pole_alpha(cutoff_hz: f32, sample_rate: u32) -> f32 {
    let sr = sample_rate.max(1) as f32;
    let dt = 1.0 / sr;
    let rc = 1.0 / (core::f32::consts::TAU * cutoff_hz.max(1.0));
    (dt / (rc + dt)).clamp(0.0, 1.0)
}

fn analyze_audio_health(audio_mono: &[f32], sample_rate: u32) -> (usize, f32, f32) {
    if audio_mono.is_empty() || sample_rate == 0 {
        return (0, 0.0, 0.0);
    }
    let a_low = one_pole_alpha(300.0, sample_rate);
    let a_high = one_pole_alpha(4000.0, sample_rate);

    let mut lp_low = 0.0_f32;
    let mut lp_high = 0.0_f32;
    let mut clip_count = 0usize;
    let mut e_low = 0.0_f64;
    let mut e_voice = 0.0_f64;
    let mut e_high = 0.0_f64;

    for &raw in audio_mono {
        let s = safe_f32(raw);
        if s.abs() >= 0.999 {
            clip_count = clip_count.saturating_add(1);
        }
        lp_low += a_low * (s - lp_low);
        lp_high += a_high * (s - lp_high);
        let voice_band = lp_high - lp_low;
        let high_band = s - lp_high;
        e_low += f64::from(lp_low * lp_low);
        e_voice += f64::from(voice_band * voice_band);
        e_high += f64::from(high_band * high_band);
    }

    let muffled_ratio = if e_voice > 1e-12 {
        (e_low / e_voice) as f32
    } else if e_low > 1e-9 {
        10.0
    } else {
        0.0
    };
    let music_masking_ratio = if e_voice > 1e-12 {
        ((e_low + e_high) / e_voice) as f32
    } else {
        0.0
    };
    (clip_count, muffled_ratio.min(20.0), music_masking_ratio.min(20.0))
}

fn frame_mean_luma(frame: &HollywoodFrame) -> f32 {
    if frame.width == 0 || frame.height == 0 {
        return 0.0;
    }
    let step_x = (frame.width / 48).max(1);
    let step_y = (frame.height / 48).max(1);
    let mut sum = 0.0_f64;
    let mut count = 0u64;
    let mut y = 0;
    while y < frame.height {
        let mut x = 0;
        while x < frame.width {
            sum += f64::from(px_luma(frame.pixel(x, y)));
            count = count.saturating_add(1);
            x = x.saturating_add(step_x);
        }
        y = y.saturating_add(step_y);
    }
    if count == 0 { 0.0 } else { (sum / count as f64) as f32 }
}

/// Detects alternating frame-luma exposure flicker oscillations (e.g. LED/fluorescent banding).
/// Returns `(flicker_frame_indices, severity_0_to_100)`.
fn analyze_exposure_flicker(frames: &[HollywoodFrame]) -> (Vec<usize>, f32) {
    if frames.len() < 3 {
        return (Vec::new(), 0.0);
    }
    let lumas: Vec<f32> = frames.iter().map(frame_mean_luma).collect();
    let mut deltas = Vec::with_capacity(lumas.len().saturating_sub(1));
    for pair in lumas.windows(2) {
        if let (Some(&a), Some(&b)) = (pair.first(), pair.get(1)) {
            deltas.push(safe_f32(b - a));
        }
    }
    let mean_d = if deltas.is_empty() {
        0.0
    } else {
        deltas.iter().copied().sum::<f32>() / deltas.len() as f32
    };
    let var_d = if deltas.is_empty() {
        0.0
    } else {
        deltas
            .iter()
            .map(|&d| {
                let diff = d - mean_d;
                diff * diff
            })
            .sum::<f32>()
            / deltas.len() as f32
    };

    let mut flicker_frames = Vec::new();
    let mut amp_sum = 0.0_f32;
    for i in 0..deltas.len().saturating_sub(1) {
        let d0 = deltas.get(i).copied().unwrap_or(0.0);
        let d1 = deltas.get(i.saturating_add(1)).copied().unwrap_or(0.0);
        // Alternating polarity spike exceeding 6% luma swing on both sides.
        if d0 * d1 < 0.0 && d0.abs() > 0.06 && d1.abs() > 0.06 {
            flicker_frames.push(i.saturating_add(1));
            amp_sum += 0.5 * (d0.abs() + d1.abs());
        }
    }

    let severity = if flicker_frames.is_empty() {
        0.0
    } else {
        let avg_amp = amp_sum / flicker_frames.len() as f32;
        let var_boost = (var_d.sqrt() * 80.0).min(30.0);
        (avg_amp * 180.0 + flicker_frames.len() as f32 * 8.0 + var_boost).clamp(5.0, 100.0)
    };
    (flicker_frames, severity)
}

/// Mean YCbCr skin-sector hue angle in degrees `(Cb, Cr)` for a frame, if enough skin pixels exist.
fn frame_mean_skin_hue_deg(frame: &HollywoodFrame) -> Option<f32> {
    if frame.width == 0 || frame.height == 0 {
        return None;
    }
    let step_x = (frame.width / 48).max(1);
    let step_y = (frame.height / 48).max(1);
    let mut sum_cb = 0.0_f64;
    let mut sum_cr = 0.0_f64;
    let mut skin_count = 0u64;
    let mut total_count = 0u64;
    let mut y = 0;
    while y < frame.height {
        let mut x = 0;
        while x < frame.width {
            let px = frame.pixel(x, y);
            let r = safe_f32(px[0]).clamp(0.0, 1.0);
            let g = safe_f32(px[1]).clamp(0.0, 1.0);
            let b = safe_f32(px[2]).clamp(0.0, 1.0);
            let luma_y = 0.299 * r + 0.587 * g + 0.114 * b;
            let cb = (b - luma_y) * 0.564;
            let cr = (r - luma_y) * 0.713;
            let chroma = (cb * cb + cr * cr).sqrt();
            let hue_deg = cr.atan2(cb).to_degrees();
            // Broad YCbCr quadrant-II skin hue sector catches both healthy and drifted skin tones.
            if (0.10..=0.95).contains(&luma_y)
                && (0.04..=0.42).contains(&chroma)
                && (85.0..=170.0).contains(&hue_deg)
            {
                sum_cb += f64::from(cb);
                sum_cr += f64::from(cr);
                skin_count = skin_count.saturating_add(1);
            }
            total_count = total_count.saturating_add(1);
            x = x.saturating_add(step_x);
        }
        y = y.saturating_add(step_y);
    }
    let min_needed = (total_count / 12).max(2);
    if skin_count < min_needed {
        return None;
    }
    let mean_cb = (sum_cb / skin_count as f64) as f32;
    let mean_cr = (sum_cr / skin_count as f64) as f32;
    Some(mean_cr.atan2(mean_cb).to_degrees())
}

#[inline]
fn shortest_angle_diff_deg(a: f32, b: f32) -> f32 {
    let mut d = (a - b) % 360.0;
    if d > 180.0 {
        d -= 360.0;
    } else if d < -180.0 {
        d += 360.0;
    }
    d
}

/// Detects cross-shot YCbCr skin-tone hue drift relative to the first skin-bearing frame.
/// Returns `(drifted_frame_indices, max_shift_deg, ref_idx)`.
fn analyze_skin_tone_drift(frames: &[HollywoodFrame]) -> (Vec<usize>, f32, usize) {
    let mut ref_hue: Option<(usize, f32)> = None;
    let mut drifted = Vec::new();
    let mut max_shift = 0.0_f32;
    for (idx, frame) in frames.iter().enumerate() {
        let Some(hue) = frame_mean_skin_hue_deg(frame) else {
            continue;
        };
        match ref_hue {
            None => ref_hue = Some((idx, hue)),
            Some((_, base)) => {
                let shift = shortest_angle_diff_deg(hue, base).abs();
                if shift > max_shift {
                    max_shift = shift;
                }
                if shift > 10.0 {
                    drifted.push(idx);
                }
            }
        }
    }
    let ref_idx = ref_hue.map_or(0, |(idx, _)| idx);
    (drifted, max_shift, ref_idx)
}

/// Audits motion smoothness, jump cuts, exposure flicker, YCbCr skin-tone drift,
/// beat-cut alignment error, clipping, muffled speech energy, and music masking,
/// returning repair commands JSON.
pub fn temporal_xray_audit(
    frames: &[HollywoodFrame],
    audio_mono: &[f32],
    sample_rate: u32,
    beat_times_sec: &[f32],
    cut_times_sec: &[f32],
) -> TemporalXrayReport {
    let (smoothness, jerky, jump_cuts) = analyze_motion(frames);
    let (flicker_frames, flicker_severity) = analyze_exposure_flicker(frames);
    let (skin_drift_shots, skin_max_shift_deg, skin_ref_idx) = analyze_skin_tone_drift(frames);
    let (beat_avg_ms, beat_max_ms, misaligned_cuts) = analyze_beat_cuts(beat_times_sec, cut_times_sec);
    let (clip_samples, muffled_ratio, masking_ratio) = analyze_audio_health(audio_mono, sample_rate);

    let mut score = 100.0_f32;
    let mut issues = Vec::new();
    let mut repairs = Vec::new();

    if !jerky.is_empty() {
        score -= (jerky.len() as f32 * 8.0).min(28.0);
        issues.push(format!("Detected {} jerky motion spike frame(s)", jerky.len()));
        repairs.push(json!({
            "command": "hollywood.execute",
            "params": {"id": "camera_physics", "params": {"mode": "stabilize", "strength": 0.45}},
            "reason": "Smooth sudden motion spikes across consecutive frames"
        }));
    }
    if !jump_cuts.is_empty() {
        score -= (jump_cuts.len() as f32 * 4.0).min(16.0);
        issues.push(format!("Detected {} potential jump-cut frame(s)", jump_cuts.len()));
        repairs.push(json!({
            "command": "hollywood.execute",
            "params": {"id": "match_morph", "params": {"blend": 0.35}},
            "reason": "Bridge jump cuts with optical-flow morph"
        }));
    }
    if !flicker_frames.is_empty() {
        score -= (flicker_frames.len() as f32 * 6.0).min(20.0);
        issues.push(format!(
            "Detected {} exposure-flicker oscillation frame(s) (severity {:.1})",
            flicker_frames.len(),
            flicker_severity
        ));
        repairs.push(json!({
            "command": "hollywood.execute",
            "params": {"id": "restore_upscale", "params": {"deflicker": 0.85, "temporal_blend": 0.45}},
            "reason": "Stabilize alternating frame-luma exposure flicker"
        }));
    }
    if !skin_drift_shots.is_empty() {
        score -= (skin_drift_shots.len() as f32 * 5.0).min(18.0);
        issues.push(format!(
            "Detected YCbCr skin-tone hue drift on {} shot(s) (max {:.1} deg)",
            skin_drift_shots.len(),
            skin_max_shift_deg
        ));
        repairs.push(json!({
            "command": "hollywood.cinematographer",
            "params": {"reference_idx": skin_ref_idx, "wb_strength": 0.85, "strength": 0.8},
            "reason": "Match drifted YCbCr skin-tone hues back toward reference shot"
        }));
    }
    if !misaligned_cuts.is_empty() {
        score -= (misaligned_cuts.len() as f32 * 5.0).min(20.0);
        issues.push(format!(
            "{} cut(s) misaligned with beat grid (avg {:.1} ms, max {:.1} ms)",
            misaligned_cuts.len(),
            beat_avg_ms,
            beat_max_ms
        ));
        repairs.push(json!({
            "command": "hollywood.stems",
            "params": {"snap_cuts_to_beats": true},
            "reason": "Re-extract kick/snare beats and snap misaligned cuts"
        }));
    }
    if clip_samples > 0 {
        score -= ((clip_samples as f32).sqrt() * 2.0).min(22.0);
        issues.push(format!("Audio clipping on {clip_samples} sample(s)"));
        repairs.push(json!({
            "command": "edit.audioMaster",
            "params": {"targetLufs": -14.0, "truePeakDb": -1.0},
            "reason": "Eliminate digital clipping with true-peak limiting"
        }));
    }
    if muffled_ratio > 1.8 {
        score -= 10.0;
        issues.push(format!("Muffled speech balance (low/voice ratio {muffled_ratio:.2})"));
        repairs.push(json!({
            "command": "hollywood.dialogueRescue",
            "params": {"voice_isolation": 0.75, "noise_reduction": 0.45, "de_reverb": 0.35},
            "reason": "Boost vocal clarity and cut muddy low-mid buildup"
        }));
    }
    if masking_ratio > 2.2 {
        score -= 10.0;
        issues.push(format!("Music masking dialogue (mask ratio {masking_ratio:.2})"));
        repairs.push(json!({
            "command": "hollywood.stems",
            "params": {"duck_non_vocal_db": -6.0},
            "reason": "Separate stems and duck music beneath voice"
        }));
    }

    let final_score = score.round().clamp(0.0, 100.0) as u8;
    let verdict = if final_score >= 80 {
        "PASS"
    } else if final_score >= 50 {
        "NEEDS_FIX"
    } else {
        "CRITICAL_FAIL"
    }
    .to_string();

    let compact_summary = format!(
        "TemporalXRay {final_score}/100 ({verdict}) | smooth={smoothness:.0} jerky={} jump={} flicker={} skinDrift={}({skin_max_shift_deg:.1}deg) beatErr={beat_avg_ms:.1}ms clips={clip_samples} muffle={muffled_ratio:.2} mask={masking_ratio:.2}",
        jerky.len(),
        jump_cuts.len(),
        flicker_frames.len(),
        skin_drift_shots.len(),
    );

    TemporalXrayReport {
        frame_count: frames.len(),
        motion_smoothness_score: round2(smoothness),
        jerky_spike_frames: jerky,
        jump_cut_frames: jump_cuts,
        exposure_flicker_frames: flicker_frames,
        exposure_flicker_score: round2(flicker_severity),
        skin_tone_drift_shots: skin_drift_shots,
        skin_tone_max_shift_deg: round2(skin_max_shift_deg),
        beat_cut_avg_error_ms: round2(beat_avg_ms),
        beat_cut_max_error_ms: round2(beat_max_ms),
        beat_cut_misaligned_indices: misaligned_cuts,
        audio_clipping_samples: clip_samples,
        muffled_speech_ratio: round2(muffled_ratio),
        music_masking_ratio: round2(masking_ratio),
        score: final_score,
        verdict,
        issues,
        repair_commands: repairs,
        compact_summary,
    }
}

fn compute_frame_stats(frame: &HollywoodFrame) -> FrameStats {
    if frame.width == 0 || frame.height == 0 {
        return FrameStats { mean_luma: 0.0, luma_std: 0.0, mean_sat: 0.0, skin_ratio: 0.0 };
    }
    let step_x = (frame.width / 64).max(1);
    let step_y = (frame.height / 64).max(1);
    let mut sum_l = 0.0_f64;
    let mut sum_l2 = 0.0_f64;
    let mut sum_sat = 0.0_f64;
    let mut skin = 0u64;
    let mut n = 0u64;

    let mut y = 0;
    while y < frame.height {
        let mut x = 0;
        while x < frame.width {
            let px = frame.pixel(x, y);
            let l = px_luma(px);
            let max_c = px[0].max(px[1]).max(px[2]);
            let min_c = px[0].min(px[1]).min(px[2]);
            let sat = if max_c > 1e-4 { (max_c - min_c) / max_c } else { 0.0 };
            if px[0] > 0.25 && px[0] > px[1] && px[1] > px[2] && (px[0] - px[2]) > 0.08 && sat < 0.72 {
                skin = skin.saturating_add(1);
            }
            sum_l += f64::from(l);
            sum_l2 += f64::from(l * l);
            sum_sat += f64::from(safe_f32(sat));
            n = n.saturating_add(1);
            x = x.saturating_add(step_x);
        }
        y = y.saturating_add(step_y);
    }
    if n == 0 {
        return FrameStats { mean_luma: 0.0, luma_std: 0.0, mean_sat: 0.0, skin_ratio: 0.0 };
    }
    let inv = 1.0 / n as f64;
    let mean_l = sum_l * inv;
    let var = (sum_l2 * inv - mean_l * mean_l).max(0.0);
    FrameStats {
        mean_luma: mean_l as f32,
        luma_std: var.sqrt() as f32,
        mean_sat: (sum_sat * inv) as f32,
        skin_ratio: (skin as f64 * inv) as f32,
    }
}

fn apply_match_transform(frame: &mut HollywoodFrame, src_stats: FrameStats, target: FrameStats) -> (f32, f32) {
    let gain = if src_stats.mean_luma > 0.01 {
        (target.mean_luma / src_stats.mean_luma).clamp(0.55, 1.85)
    } else {
        1.0
    };
    let sat_scale = if src_stats.mean_sat > 0.01 {
        (target.mean_sat / src_stats.mean_sat).clamp(0.65, 1.55)
    } else {
        1.0
    };
    let contrast = if src_stats.luma_std > 0.01 {
        (target.luma_std / src_stats.luma_std).clamp(0.8, 1.35)
    } else {
        1.0
    };

    let matched_pivot = (src_stats.mean_luma * gain).clamp(0.0, 1.0);
    for px in frame.rgba.chunks_exact_mut(4) {
        let r = safe_f32(px[0]) * gain;
        let g = safe_f32(px[1]) * gain;
        let b = safe_f32(px[2]) * gain;
        let l = 0.2126 * r + 0.7152 * g + 0.0722 * b;
        let rr = matched_pivot + (r - matched_pivot) * contrast;
        let gg = matched_pivot + (g - matched_pivot) * contrast;
        let bb = matched_pivot + (b - matched_pivot) * contrast;
        px[0] = (l + (rr - l) * sat_scale).clamp(0.0, 1.0);
        px[1] = (l + (gg - l) * sat_scale).clamp(0.0, 1.0);
        px[2] = (l + (bb - l) * sat_scale).clamp(0.0, 1.0);
        px[3] = safe_f32(px[3]).clamp(0.0, 1.0);
    }
    (gain, sat_scale)
}

fn suggest_shot_repairs(stats: FrameStats, shot_idx: usize) -> (bool, Vec<Value>) {
    let mut repairs = Vec::new();
    if stats.luma_std < 0.08 {
        repairs.push(json!({
            "command": "hollywood.execute",
            "params": {"id": "depth_relight", "shot_index": shot_idx, "params": {"key_intensity": 0.65, "rim_intensity": 0.35}},
            "reason": "Lift flat contrast with 3D key/rim relighting"
        }));
    }
    if stats.mean_luma < 0.14 || stats.mean_luma > 0.86 {
        repairs.push(json!({
            "command": "hollywood.execute",
            "params": {"id": "optical_film", "shot_index": shot_idx, "params": {"halation": 0.25, "aces_rolloff": 0.8}},
            "reason": "Recover dynamic range with ACES filmic roll-off"
        }));
    }
    if stats.mean_sat < 0.12 {
        repairs.push(json!({
            "command": "hollywood.execute",
            "params": {"id": "camera_physics", "shot_index": shot_idx, "params": {"mode": "handheld", "intensity": 0.25}},
            "reason": "Add subtle cinematic energy to low-saturation shot"
        }));
    }
    let flat = !repairs.is_empty();
    if flat && shot_idx > 0 {
        repairs.push(json!({
            "command": "hollywood.execute",
            "params": {"id": "match_morph", "shot_index": shot_idx, "params": {"blend": 0.2}},
            "reason": "Smooth visual continuity into low-energy shot"
        }));
    }
    (flat, repairs)
}

/// Power #10 AI Cinematographer: audits exposure/contrast/saturation/skin tones,
/// auto-matches every shot toward `shots[reference_idx]`, and flags flat shots
/// with concrete Hollywood power repair commands.
pub fn ai_cinematographer_audit_and_match(
    shots: &mut [HollywoodFrame],
    reference_idx: usize,
) -> Vec<CinematographerShotReport> {
    if shots.is_empty() {
        return Vec::new();
    }
    let ref_idx = reference_idx.min(shots.len().saturating_sub(1));
    let ref_stats = match shots.get(ref_idx) {
        Some(f) => compute_frame_stats(f),
        None => return Vec::new(),
    };

    let mut reports = Vec::with_capacity(shots.len());
    for (idx, shot) in shots.iter_mut().enumerate() {
        let before = compute_frame_stats(shot);
        let is_ref = idx == ref_idx;
        let (gain, sat_scale, after) = if is_ref {
            (1.0, 1.0, before)
        } else {
            let (g, s) = apply_match_transform(shot, before, ref_stats);
            let a = compute_frame_stats(shot);
            (g, s, a)
        };
        let (flat, repairs) = suggest_shot_repairs(before, idx);
        reports.push(CinematographerShotReport {
            shot_index: idx,
            exposure_luma_before: round2(before.mean_luma),
            exposure_luma_after: round2(after.mean_luma),
            contrast_std_before: round2(before.luma_std),
            contrast_std_after: round2(after.luma_std),
            saturation_before: round2(before.mean_sat),
            saturation_after: round2(after.mean_sat),
            skin_tone_ratio: round2(before.skin_ratio),
            gain_applied: round2(gain),
            saturation_scale_applied: round2(sat_scale),
            is_reference: is_ref,
            flat_or_low_energy: flat,
            repair_commands: repairs,
        });
    }
    reports
}

/// Flags every ~2-second dead-air or flat-energy window with exact timestamps
/// and a suggested AI agent Hollywood power call.
pub fn retention_energy_critic(
    energy_curve: &[f32],
    motion_curve: &[f32],
    window_sec: f32,
) -> Value {
    let step = if window_sec.is_finite() && window_sec > 0.05 { window_sec } else { 0.5 };
    let total_len = energy_curve.len().max(motion_curve.len());
    let group_size = ((2.0 / step).round() as usize).max(1);
    let mut flags = Vec::new();
    let mut idx = 0usize;

    while idx < total_len {
        let end_idx = idx.saturating_add(group_size).min(total_len);
        let mut e_sum = 0.0_f32;
        let mut e_min = f32::MAX;
        let mut e_max = f32::MIN;
        let mut e_cnt = 0usize;
        let mut m_sum = 0.0_f32;
        let mut m_cnt = 0usize;

        for i in idx..end_idx {
            if let Some(&e) = energy_curve.get(i) {
                let se = safe_f32(e);
                e_sum += se;
                e_min = e_min.min(se);
                e_max = e_max.max(se);
                e_cnt = e_cnt.saturating_add(1);
            }
            if let Some(&m) = motion_curve.get(i) {
                m_sum += safe_f32(m);
                m_cnt = m_cnt.saturating_add(1);
            }
        }
        let avg_e = if e_cnt == 0 { 0.0 } else { e_sum / e_cnt as f32 };
        let e_span = if e_cnt == 0 { 0.0 } else { (e_max - e_min).max(0.0) };
        let avg_m = if m_cnt == 0 { 0.0 } else { m_sum / m_cnt as f32 };

        let dead_air = e_cnt > 0 && avg_e < 0.12;
        let flat_energy = e_cnt > 1 && e_span < 0.04 && avg_m < 0.18;
        let static_visual = m_cnt > 0 && avg_m < 0.08;

        if dead_air || flat_energy || static_visual {
            let start_sec = idx as f32 * step;
            let end_sec = end_idx as f32 * step;
            let (reason, power, params) = if dead_air {
                (
                    "dead_air_low_audio_energy",
                    "kinetic_type",
                    json!({"text": "KEY POINT", "bass_pulse": 0.85, "depth_behind_subject": true}),
                )
            } else if static_visual {
                (
                    "static_low_motion_window",
                    "camera_physics",
                    json!({"mode": "dolly_zoom", "intensity": 0.5}),
                )
            } else {
                (
                    "flat_energy_plateau",
                    "spiderverse",
                    json!({"echo_strength": 0.45, "stepped_fps": 12}),
                )
            };
            flags.push(json!({
                "start_sec": round2(start_sec),
                "end_sec": round2(end_sec),
                "avg_energy": round2(avg_e),
                "avg_motion": round2(avg_m),
                "reason": reason,
                "suggested_power_call": {
                    "command": "hollywood.execute",
                    "params": {"id": power, "params": params}
                }
            }));
        }
        idx = end_idx;
    }

    let total_dur = total_len as f32 * step;
    let retention_score = if total_len == 0 {
        100u8
    } else {
        let windows = ((total_len + group_size - 1) / group_size).max(1) as f32;
        let flagged_ratio = flags.len() as f32 / windows;
        ((1.0 - flagged_ratio * 0.75) * 100.0).round().clamp(0.0, 100.0) as u8
    };

    json!({
        "window_sec": round2(step),
        "duration_sec": round2(total_dur),
        "retention_score": retention_score,
        "flagged_count": flags.len(),
        "flagged_windows": flags,
    })
}

/// Convert `StemSeparationResult` to JSON without requiring `serde` inside `cocut-audio-dsp`.
pub fn stem_result_to_json(res: &StemSeparationResult) -> Value {
    json!({
        "sample_rate": res.sample_rate,
        "bpm_estimate": round2(res.bpm_estimate),
        "beat_count": res.beat_times_sec.len(),
        "beat_times_sec": res.beat_times_sec,
        "energy_curve": res.energy_curve,
        "stem_lengths": {
            "kick": res.kick.len(),
            "snare": res.snare.len(),
            "bass": res.bass.len(),
            "vocals": res.vocals.len(),
            "melody": res.melody.len(),
        }
    })
}

/// Parse `DialogueRescueConfig` from JSON with cinematic defaults.
pub fn dialogue_config_from_json(v: &Value) -> DialogueRescueConfig {
    let pick = |k: &str, d: f32| {
        v.get(k)
            .and_then(Value::as_f64)
            .map_or(d, |n| safe_f32(n as f32))
    };
    DialogueRescueConfig {
        noise_reduction: pick("noise_reduction", 0.5).clamp(0.0, 1.0),
        de_reverb: pick("de_reverb", 0.35).clamp(0.0, 1.0),
        hum_hz: pick("hum_hz", 60.0).clamp(0.0, 120.0),
        de_click: pick("de_click", 0.5).clamp(0.0, 1.0),
        voice_isolation: pick("voice_isolation", 0.65).clamp(0.0, 1.0),
        room_tone_match: pick("room_tone_match", 0.25).clamp(0.0, 1.0),
    }
}

/// Convert `DialogueRescueReport` to JSON without requiring `serde` inside `cocut-audio-dsp`.
pub fn dialogue_report_to_json(r: &DialogueRescueReport) -> Value {
    json!({
        "cleaned_len": r.cleaned.len(),
        "noise_floor_db_before": round2(r.noise_floor_db_before),
        "noise_floor_db_after": round2(r.noise_floor_db_after),
        "clicks_repaired": r.clicks_repaired,
        "snr_gain_db": round2(r.snr_gain_db),
    })
}

/// Director helper for executing a stem separation + beat audit pass from JSON.
pub fn run_stem_energy_helper(samples: &[f32], sample_rate: u32) -> Value {
    let stems = separate_stems_and_beats(samples, sample_rate);
    stem_result_to_json(&stems)
}

/// Director helper for running Power #17 Dialogue Rescue + optional room tone fill.
pub fn run_dialogue_rescue_helper(samples: &[f32], sample_rate: u32, params: &Value) -> Value {
    let cfg = dialogue_config_from_json(params);
    let report = rescue_dialogue(samples, sample_rate, &cfg);
    let room_tone_len = if params.get("include_room_tone").and_then(Value::as_bool).unwrap_or(false) {
        synthesize_room_tone(samples, samples.len().min(sample_rate as usize), 42).len()
    } else {
        0
    };
    let mut out = dialogue_report_to_json(&report);
    if let Value::Object(map) = &mut out {
        map.insert("room_tone_len".into(), json!(room_tone_len));
    }
    out
}

/// Director helper to execute one of the 20 Hollywood powers on a frame.
pub fn run_hollywood_director_power(
    id: &str,
    params: &Value,
    frame: &mut HollywoodFrame,
    prev: Option<&HollywoodFrame>,
) -> Result<Value, String> {
    let report = execute_power(id, params, frame, prev)?;
    serde_json::to_value(report).map_err(|e| e.to_string())
}

/// Director helper to execute a multi-power Hollywood chain sharing one `HollywoodContext`.
pub fn run_hollywood_chain_helper(
    steps_json: &Value,
    frame: &mut HollywoodFrame,
    prev: Option<&HollywoodFrame>,
) -> Result<Value, String> {
    let arr = steps_json
        .as_array()
        .ok_or_else(|| "hollywood chain requires `steps` array".to_string())?;
    let mut steps = Vec::with_capacity(arr.len());
    for (idx, item) in arr.iter().enumerate() {
        let id = item
            .get("id")
            .and_then(Value::as_str)
            .filter(|s| !s.trim().is_empty())
            .ok_or_else(|| format!("chain step {idx} missing `id` string"))?;
        steps.push(HollywoodChainStep {
            id: id.to_owned(),
            params: item.get("params").cloned().unwrap_or_else(|| json!({})),
            bypassed: item.get("bypassed").and_then(Value::as_bool).unwrap_or(false),
        });
    }
    let report = execute_chain(&steps, frame, prev)?;
    serde_json::to_value(report).map_err(|e| e.to_string())
}

/// Compete 4 cinema look chains on `frame`, score each via `compute_broadcast_scopes`
/// (skin-line alignment, dynamic range stops, RMS contrast minus clip penalties, plus
/// optional `goal` keyword weighting), rank descending, and return `{ goal, winner, variants }`.
pub fn experiment_look_variants(frame: &HollywoodFrame, goal: &str) -> Value {
    let goal_lc = goal.trim().to_ascii_lowercase();
    let presets: [(&str, &str, Vec<HollywoodChainStep>); 4] = [
        (
            "Obsidian Noir",
            "noir",
            vec![
                HollywoodChainStep {
                    id: "depth_relight".to_owned(),
                    params: json!({"key_intensity": 0.72, "rim_intensity": 0.55, "key_kelvin": 5200.0, "rim_kelvin": 8500.0}),
                    bypassed: false,
                },
                HollywoodChainStep {
                    id: "film_stocks".to_owned(),
                    params: json!({"stock": "kodak_2383", "contrast": 1.12, "grain": 0.18}),
                    bypassed: false,
                },
            ],
        ),
        (
            "CineStill Neon",
            "neon",
            vec![
                HollywoodChainStep {
                    id: "film_stocks".to_owned(),
                    params: json!({"stock": "cinestill_800t", "halation": 0.72, "grain": 0.22}),
                    bypassed: false,
                },
                HollywoodChainStep {
                    id: "optical_film".to_owned(),
                    params: json!({"flare": 0.38, "halation": 0.45}),
                    bypassed: false,
                },
            ],
        ),
        (
            "Kodak Golden",
            "warm",
            vec![
                HollywoodChainStep {
                    id: "depth_relight".to_owned(),
                    params: json!({"key_intensity": 0.65, "rim_intensity": 0.35, "key_kelvin": 3600.0, "rim_kelvin": 5600.0}),
                    bypassed: false,
                },
                HollywoodChainStep {
                    id: "atmosphere".to_owned(),
                    params: json!({"god_rays": 0.35, "dust": 0.18}),
                    bypassed: false,
                },
                HollywoodChainStep {
                    id: "film_stocks".to_owned(),
                    params: json!({"stock": "kodak_2383", "grain": 0.12}),
                    bypassed: false,
                },
            ],
        ),
        (
            "Clean Documentary",
            "documentary",
            vec![
                HollywoodChainStep {
                    id: "aces_look_dna".to_owned(),
                    params: json!({"input_space": "rec709", "strength": 0.55}),
                    bypassed: false,
                },
                HollywoodChainStep {
                    id: "depth_relight".to_owned(),
                    params: json!({"key_intensity": 0.35, "rim_intensity": 0.20, "key_kelvin": 5600.0, "rim_kelvin": 6500.0}),
                    bypassed: false,
                },
            ],
        ),
    ];

    let mut variants = Vec::with_capacity(presets.len());
    for (name, tag, steps) in presets {
        let mut candidate = frame.clone();
        let chain_ok = execute_chain(&steps, &mut candidate, None).is_ok();
        let scopes = cocut_hollywood::scopes_lut::compute_broadcast_scopes(&candidate);
        let clip_penalty =
            scopes.highlight_clip_pct * 0.65 + scopes.shadow_crush_pct * 0.5 + scopes.gamut_clip_pct * 0.85;
        let goal_bonus = match tag {
            "noir" if goal_lc.contains("noir") || goal_lc.contains("dark") || goal_lc.contains("moody") => 18.0,
            "neon" if goal_lc.contains("neon") || goal_lc.contains("cyber") || goal_lc.contains("night") || goal_lc.contains("cinestill") => 18.0,
            "warm" if goal_lc.contains("warm") || goal_lc.contains("gold") || goal_lc.contains("sunset") || goal_lc.contains("kodak") => 18.0,
            "documentary" if goal_lc.contains("doc") || goal_lc.contains("clean") || goal_lc.contains("natural") || goal_lc.contains("neutral") => 18.0,
            _ => 0.0,
        };
        let raw_score = scopes.skin_line_alignment_pct * 0.42
            + (scopes.dynamic_range_stops * 7.0).min(42.0)
            + (scopes.contrast_rms * 65.0).min(22.0)
            - clip_penalty
            + goal_bonus
            + if chain_ok { 0.0 } else { -35.0 };
        let score = round2(raw_score.clamp(0.0, 100.0));
        variants.push(json!({
            "name": name,
            "tag": tag,
            "score": score,
            "chain_ok": chain_ok,
            "goal_bonus": goal_bonus,
            "metrics": {
                "skin_line_alignment_pct": round2(scopes.skin_line_alignment_pct),
                "dynamic_range_stops": round2(scopes.dynamic_range_stops),
                "highlight_clip_pct": round2(scopes.highlight_clip_pct),
                "shadow_crush_pct": round2(scopes.shadow_crush_pct),
                "gamut_clip_pct": round2(scopes.gamut_clip_pct),
                "avg_luma": round2(scopes.avg_luma),
                "contrast_rms": round2(scopes.contrast_rms),
            },
            "steps": steps,
        }));
    }

    variants.sort_by(|a, b| {
        let sa = a.get("score").and_then(Value::as_f64).unwrap_or(0.0);
        let sb = b.get("score").and_then(Value::as_f64).unwrap_or(0.0);
        sb.total_cmp(&sa)
    });
    for (idx, item) in variants.iter_mut().enumerate() {
        if let Value::Object(map) = item {
            map.insert("rank".into(), json!(idx + 1));
        }
    }
    let winner = variants.first().cloned().unwrap_or(Value::Null);
    json!({
        "goal": goal,
        "variant_count": variants.len(),
        "winner": winner,
        "variants": variants,
    })
}

/// Build the full `cocut://hollywood` MCP 5.0 catalog resource JSON payload.
pub fn hollywood_catalog_resource_json() -> Value {
    let powers = catalog();
    json!({
        "version": "3.0.0",
        "protocol": "MCP 5.0",
        "resource_uri": "cocut://hollywood",
        "power_count": powers.len(),
        "tool_ceiling": {
            "default_max_tools": 60,
            "compact_gateway_tools": 6
        },
        "capabilities": [
            "temporal_xray",
            "ai_cinematographer",
            "retention_energy_critic",
            "stem_energy",
            "dialogue_rescue",
            "hollywood_20_powers",
            "keyframe_curve_graph",
            "scene_3d_compositor",
            "homography_corner_pin",
            "broadcast_scopes",
            "cube_lut_3d",
            "look_variant_lab"
        ],
        "engine_commands": [
            "hollywood.catalog",
            "hollywood.spec",
            "hollywood.execute",
            "hollywood.chain",
            "hollywood.applyToClip",
            "hollywood.autoGradeSequence",
            "hollywood.stems",
            "hollywood.dialogueRescue",
            "hollywood.cinematographer",
            "hollywood.compose3d",
            "hollywood.cornerPin",
            "hollywood.animateChain",
            "hollywood.evalExpression",
            "hollywood.scopes",
            "hollywood.bakeCubeLut",
            "hollywood.experimentVariants"
        ],
        "powers": powers,
    })
}

#[cfg(test)]
mod tests {
    use super::{
        ai_cinematographer_audit_and_match, hollywood_catalog_resource_json,
        retention_energy_critic, temporal_xray_audit,
    };
    use cocut_hollywood::HollywoodFrame;

    #[test]
    fn temporal_xray_flags_jerky_beats_and_clipping() {
        let dark = HollywoodFrame::new_filled(16, 16, [0.1, 0.1, 0.1, 1.0]);
        let bright = HollywoodFrame::new_filled(16, 16, [0.9, 0.9, 0.9, 1.0]);
        let frames = vec![dark.clone(), bright, dark.clone(), dark];
        let audio = vec![1.0_f32, -1.0, 0.1, -0.1, 0.05];
        let report = temporal_xray_audit(&frames, &audio, 48_000, &[0.0, 1.0, 2.0], &[0.35, 1.4]);
        assert!(!report.jerky_spike_frames.is_empty());
        assert!(!report.beat_cut_misaligned_indices.is_empty());
        assert_eq!(report.audio_clipping_samples, 2);
        assert!(report.score < 100);
        assert!(!report.repair_commands.is_empty());
    }

    #[test]
    fn cinematographer_matches_exposure_toward_reference() {
        let reference = HollywoodFrame::new_filled(16, 16, [0.55, 0.50, 0.45, 1.0]);
        let dark_shot = HollywoodFrame::new_filled(16, 16, [0.18, 0.16, 0.14, 1.0]);
        let mut shots = vec![reference, dark_shot];
        let reports = ai_cinematographer_audit_and_match(&mut shots, 0);
        assert_eq!(reports.len(), 2);
        assert!(reports[0].is_reference);
        assert!(reports[1].exposure_luma_after > reports[1].exposure_luma_before);
        assert!(reports[1].flat_or_low_energy);
        assert!(!reports[1].repair_commands.is_empty());
    }

    #[test]
    fn retention_critic_flags_dead_air_windows() {
        let energy = [0.05, 0.04, 0.03, 0.05, 0.7, 0.85, 0.65, 0.9];
        let motion = [0.02, 0.02, 0.03, 0.02, 0.6, 0.7, 0.65, 0.8];
        let res = retention_energy_critic(&energy, &motion, 0.5);
        assert_eq!(res["flagged_count"], 1);
        assert_eq!(res["flagged_windows"][0]["start_sec"], 0.0);
        assert_eq!(res["flagged_windows"][0]["end_sec"], 2.0);
    }

    #[test]
    fn temporal_xray_detects_exposure_flicker_and_skin_tone_drift() {
        let dim = HollywoodFrame::new_filled(16, 16, [0.22, 0.22, 0.24, 1.0]);
        let bright = HollywoodFrame::new_filled(16, 16, [0.42, 0.42, 0.44, 1.0]);
        let flicker_seq = vec![dim.clone(), bright.clone(), dim.clone(), bright];
        let f_report = temporal_xray_audit(&flicker_seq, &[], 48_000, &[], &[]);
        assert!(!f_report.exposure_flicker_frames.is_empty());
        assert!(f_report.exposure_flicker_score > 0.0);
        assert!(f_report.repair_commands.iter().any(|r| {
            r["params"]["id"].as_str() == Some("restore_upscale")
        }));

        // Healthy skin -> noticeably green/yellow drifted skin tone.
        let healthy = HollywoodFrame::new_filled(16, 16, [0.78, 0.58, 0.46, 1.0]);
        let drifted = HollywoodFrame::new_filled(16, 16, [0.70, 0.64, 0.42, 1.0]);
        let s_report = temporal_xray_audit(&[healthy.clone(), healthy, drifted], &[], 48_000, &[], &[]);
        assert_eq!(s_report.skin_tone_drift_shots, vec![2]);
        assert!(s_report.skin_tone_max_shift_deg > 10.0);
        assert!(s_report.repair_commands.iter().any(|r| {
            r["command"].as_str() == Some("hollywood.cinematographer")
        }));
    }

    #[test]
    fn catalog_resource_lists_20_powers() {
        let v = hollywood_catalog_resource_json();
        assert_eq!(v["version"], "3.0.0");
        assert_eq!(v["protocol"], "MCP 5.0");
        assert_eq!(v["power_count"], 20);
        let cmds = v["engine_commands"].as_array().cloned().unwrap_or_default();
        assert!(cmds.iter().any(|c| c.as_str() == Some("hollywood.compose3d")));
        assert!(cmds.iter().any(|c| c.as_str() == Some("hollywood.cornerPin")));
        assert!(cmds.iter().any(|c| c.as_str() == Some("hollywood.animateChain")));
        assert!(cmds.iter().any(|c| c.as_str() == Some("hollywood.evalExpression")));
        assert!(cmds.iter().any(|c| c.as_str() == Some("hollywood.scopes")));
        assert!(cmds.iter().any(|c| c.as_str() == Some("hollywood.bakeCubeLut")));
        assert!(cmds.iter().any(|c| c.as_str() == Some("hollywood.experimentVariants")));
    }

    #[test]
    fn experiment_look_variants_ranks_four_looks_and_picks_winner() {
        let mut frame = HollywoodFrame::new_filled(40, 24, [0.16, 0.18, 0.24, 1.0]);
        for y in 6..18 {
            for x in 12..28 {
                frame.set_pixel(x, y, [0.76, 0.56, 0.44, 1.0]);
            }
        }
        let res = super::experiment_look_variants(&frame, "warm golden");
        assert_eq!(res["variant_count"], 4);
        let vars = res["variants"].as_array().cloned().unwrap_or_default();
        assert_eq!(vars.len(), 4);
        assert_eq!(vars[0]["rank"], 1);
        assert!(res["winner"]["name"].as_str().is_some());
        assert_eq!(res["winner"]["name"], vars[0]["name"]);
        assert!(vars[0]["score"].as_f64().unwrap_or(-1.0) >= vars[3]["score"].as_f64().unwrap_or(0.0));
    }
}
