//! Shared zero-`unsafe`, zero-panic synthetic fixture builders and timing helpers
//! for the unified 11-studio CoCut weak-laptop stress-test harness.

#![forbid(unsafe_code)]
#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::unimplemented,
    clippy::todo,
    clippy::unreachable
)]

use std::f64::consts::PI;

/// Synthesize a deterministic 120 BPM drum + speech-envelope stereo pair for weak-laptop audio stress tests.
pub fn synth_beat_and_speech_stereo(sample_rate: f64, seconds: f64, bpm: f64) -> (Vec<f32>, Vec<f32>) {
    let sr = sample_rate.clamp(8_000.0, 192_000.0);
    let n = ((sr * seconds.max(0.1)).round() as usize).max(1);
    let mut left = vec![0.0f32; n];
    let mut right = vec![0.0f32; n];

    let beat_samples = ((60.0 * sr / bpm.clamp(40.0, 240.0)).round() as usize).max(1);
    let mut idx = (sr * 0.25) as usize;
    let mut beat_num = 0usize;
    while idx + 1_600 < n {
        let amp = if beat_num % 4 == 0 { 0.85 } else { 0.55 };
        for k in 0..1_600 {
            let t = k as f64 / sr;
            let env = (-t * 30.0).exp();
            let freq = 135.0 * (-t * 18.0).exp() + 55.0;
            let s = (amp * env * (2.0 * PI * freq * t).sin()) as f32;
            left[idx + k] += s;
            right[idx + k] += s * 0.96;
        }
        idx += beat_samples;
        beat_num += 1;
    }
    (left, right)
}

/// Synthesize alternating speech bursts and silent gaps for Jump-Cut silence removal stress testing.
pub fn synth_speech_with_silences(sample_rate: f64, seconds: f64) -> (Vec<f32>, Vec<f32>) {
    let sr = sample_rate.clamp(8_000.0, 192_000.0);
    let n = ((sr * seconds.max(0.1)).round() as usize).max(1);
    let mut left = vec![0.0f32; n];
    let mut right = vec![0.0f32; n];

    let cycle = (sr * 2.0) as usize;
    let active = (sr * 1.1) as usize;
    for i in 0..n {
        let pos = i % cycle.max(1);
        if pos < active {
            let t = i as f64 / sr;
            let voice = 0.18 * (2.0 * PI * 240.0 * t).sin() + 0.08 * (2.0 * PI * 1_450.0 * t).sin();
            left[i] = voice as f32;
            right[i] = (voice * 0.95) as f32;
        }
    }
    (left, right)
}

/// Synthesize a deterministic RGBA8 frame with smooth gradients and skin/highlight accents.
pub fn synth_rgba8_frame(width: usize, height: usize, base_rgb: [u8; 3]) -> Vec<u8> {
    let len = width.saturating_mul(height).saturating_mul(4);
    let mut out = vec![0u8; len];
    if width == 0 || height == 0 {
        return out;
    }
    for y in 0..height {
        let gy = ((y * 36) / height) as i32 - 18;
        let row = y * width * 4;
        for x in 0..width {
            let gx = ((x * 28) / width) as i32 - 14;
            let i = row + x * 4;
            out[i] = (i32::from(base_rgb[0]) + gx + gy).clamp(0, 255) as u8;
            out[i + 1] = (i32::from(base_rgb[1]) + gx / 2 + gy).clamp(0, 255) as u8;
            out[i + 2] = (i32::from(base_rgb[2]) - gx / 2 + gy).clamp(0, 255) as u8;
            out[i + 3] = 255;
        }
    }
    out
}

/// Check that every sample in a slice is finite (`!NaN && !Inf`) and within `[-max_abs, max_abs]`.
pub fn all_samples_finite_and_bounded(samples: &[f32], max_abs: f32) -> bool {
    samples.iter().all(|&s| s.is_finite() && s.abs() <= max_abs)
}

/// Synthesize a deterministic 30-second interleaved stereo formant voiceover spanning
/// Silence (`Rest`), `A`, `I`, `O`, `U`, and high-frequency fricative (`FV`) segments.
pub fn synth_formant_voiceover_stereo(sample_rate: u32, total_secs: usize) -> Vec<f32> {
    let sr = sample_rate.clamp(8_000, 192_000);
    let secs = total_secs.clamp(6, 120);
    let total_mono = (sr as usize).saturating_mul(secs);
    let mut stereo = vec![0.0f32; total_mono.saturating_mul(2)];
    let sr_f = sr as f32;
    let tau = std::f32::consts::TAU;
    let seg_len = (total_mono / 6).max(1);
    let mut lfsr = 0x1234_5678u32;

    for i in 0..total_mono {
        let t = (i as f32) / sr_f;
        let seg = i / seg_len;
        let s = match seg {
            0 => 0.0,
            1 => 0.36 * (tau * 820.0 * t).sin() + 0.24 * (tau * 1_240.0 * t).sin(),
            2 => 0.36 * (tau * 310.0 * t).sin() + 0.28 * (tau * 2_550.0 * t).sin(),
            3 => 0.36 * (tau * 520.0 * t).sin() + 0.24 * (tau * 880.0 * t).sin(),
            4 => 0.34 * (tau * 300.0 * t).sin() + 0.20 * (tau * 700.0 * t).sin(),
            _ => {
                lfsr = lfsr.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                let n = (((lfsr >> 16) as f32) / 32_768.0) - 1.0;
                0.28 * n * (tau * 4_800.0 * t).sin()
            }
        };
        stereo[i * 2] = s;
        stereo[i * 2 + 1] = s;
    }
    stereo
}

/// Synthesize a deterministic multi-paragraph editorial manuscript for 100-page linked text flow.
pub fn synth_editorial_manuscript(paragraph_count: usize) -> String {
    let count = paragraph_count.clamp(1, 2_000);
    let mut out = String::with_capacity(count.saturating_mul(380));
    for p in 0..count {
        out.push_str("Paragraph ");
        out.push_str(&p.to_string());
        out.push_str(" explores clean typographic rhythm, balanced column cadence, print preflight precision, and rapid multi-page reflow across modern creative publishing studios without clipping or losing any word across spreads. ");
        out.push_str("Designers combine editorial hierarchy with automated master numbering, crisp vector curves, and instant delivery for press and screen.\n");
    }
    out
}
