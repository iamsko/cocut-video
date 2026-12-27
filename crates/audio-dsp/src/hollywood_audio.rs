//! Hollywood Audio DSP for CoCut `v3.0.0` (layer L1, dependency-free, `wasm32`-clean).
//!
//! * **Power #9 (`stem_energy`)** — [`separate_stems_and_beats`]: multi-band biquad crossovers
//!   plus transient/sustained energy gating producing 5 stems (`kick`, `snare`, `bass`, `vocals`,
//!   `melody`), onset-strength peak-picked beat timestamps, normalized energy curve, and an
//!   autocorrelation BPM estimate (60–190 BPM).
//! * **Power #17 (`dialogue_rescue`)** — [`rescue_dialogue`]: cascaded harmonic hum notch filter,
//!   high-pass curvature + median spike de-clicker with linear interpolation repair, STFT
//!   Wiener-style spectral noise reduction, vocal bandpass isolation, exponential-tail de-reverb
//!   suppression, and optional subtle room-tone matching.
//! * **Deterministic room tone** — [`synthesize_room_tone`]: xorshift64\* AR(1) noise shaped to
//!   match the RMS and 1-pole spectral tilt of a reference noise slice.

use std::f64::consts::PI;

use crate::biquad::{Biquad, Coeffs, FilterType};
use crate::fft::Fft;
use crate::{flush, flush32};

const BUTTER_Q: f64 = std::f64::consts::FRAC_1_SQRT_2;
const FLOOR_DB: f32 = -120.0;

// ============================================================================
// Public Contract Types
// ============================================================================

/// Result of 5-stem separation, onset beat picking, energy analysis, and BPM estimation.
#[derive(Clone, Debug, PartialEq)]
pub struct StemSeparationResult {
    pub sample_rate: u32,
    pub kick: Vec<f32>,
    pub snare: Vec<f32>,
    pub bass: Vec<f32>,
    pub vocals: Vec<f32>,
    pub melody: Vec<f32>,
    pub beat_times_sec: Vec<f32>,
    pub energy_curve: Vec<f32>,
    pub bpm_estimate: f32,
}

/// Configuration parameters for [`rescue_dialogue`].
#[derive(Clone, Debug, PartialEq)]
pub struct DialogueRescueConfig {
    /// Spectral noise reduction strength in `0.0..=1.0`.
    pub noise_reduction: f32,
    /// Exponential-tail de-reverb suppression strength in `0.0..=1.0`.
    pub de_reverb: f32,
    /// Fundamental mains hum frequency in Hz (e.g. `50.0` or `60.0`); `<= 0.0` bypasses.
    pub hum_hz: f32,
    /// Impulsive click/pop detection and repair sensitivity in `0.0..=1.0`.
    pub de_click: f32,
    /// Vocal bandpass isolation wet/dry mix in `0.0..=1.0`.
    pub voice_isolation: f32,
    /// Subtle synthesized room-tone gap fill level in `0.0..=1.0`.
    pub room_tone_match: f32,
}

impl Default for DialogueRescueConfig {
    fn default() -> Self {
        Self {
            noise_reduction: 0.65,
            de_reverb: 0.35,
            hum_hz: 60.0,
            de_click: 0.6,
            voice_isolation: 0.5,
            room_tone_match: 0.15,
        }
    }
}

/// Output audio and restoration telemetry from [`rescue_dialogue`].
#[derive(Clone, Debug, PartialEq)]
pub struct DialogueRescueReport {
    pub cleaned: Vec<f32>,
    pub noise_floor_db_before: f32,
    pub noise_floor_db_after: f32,
    pub clicks_repaired: usize,
    pub snr_gain_db: f32,
}

// ============================================================================
// Internal DSP Helpers
// ============================================================================

#[inline]
fn safe_sample(v: f32) -> f32 {
    if v.is_finite() { v } else { 0.0 }
}

#[inline]
fn clamp01(v: f32) -> f32 {
    if v.is_finite() { v.clamp(0.0, 1.0) } else { 0.0 }
}

#[inline]
fn sanitize_sr(sample_rate: u32) -> f64 {
    if sample_rate == 0 {
        48_000.0
    } else {
        (sample_rate as f64).clamp(8_000.0, 384_000.0)
    }
}

#[inline]
fn time_coeff(ms: f32, sr: f64) -> f64 {
    let tau = (ms.max(0.05) as f64) * 1e-3 * sr.max(1.0);
    (-1.0 / tau).exp()
}

#[inline]
fn lin_to_db(x: f32) -> f32 {
    if x.is_finite() && x > 1e-6 {
        (20.0 * x.log10()).clamp(FLOOR_DB, 20.0)
    } else {
        FLOOR_DB
    }
}

#[inline]
fn rms_of(slice: &[f32]) -> f32 {
    if slice.is_empty() {
        return 0.0;
    }
    let mut sum = 0.0f64;
    for &v in slice {
        let s = safe_sample(v) as f64;
        sum += s * s;
    }
    (sum / slice.len() as f64).sqrt() as f32
}

/// Two cascaded biquad sections (4th-order Linkwitz-Riley-style slope).
#[derive(Clone, Copy, Debug, Default)]
struct Biquad2 {
    a: Biquad,
    b: Biquad,
}

impl Biquad2 {
    #[inline]
    fn tick(&mut self, c: &Coeffs, x: f64) -> f64 {
        let y = self.a.tick(c, x);
        self.b.tick(c, y)
    }
}

/// Asymmetric peak/RMS-like envelope follower.
#[derive(Clone, Copy, Debug, Default)]
struct EnvFollower {
    val: f64,
}

impl EnvFollower {
    #[inline]
    fn tick(&mut self, x: f64, atk: f64, rel: f64) -> f64 {
        let a = if x.is_finite() { x.abs() } else { 0.0 };
        let coeff = if a > self.val { atk } else { rel };
        self.val = flush(coeff * self.val + (1.0 - coeff) * a);
        self.val
    }
}

/// Band-pass cascade built from two HP and two LP 2nd-order sections.
#[derive(Clone, Copy, Debug)]
struct BandCascade {
    hp_c: Coeffs,
    lp_c: Coeffs,
    hp: Biquad2,
    lp: Biquad2,
}

impl BandCascade {
    fn new(sr: f64, lo_hz: f64, hi_hz: f64) -> Self {
        Self {
            hp_c: Coeffs::design(FilterType::HighPass, sr, lo_hz, BUTTER_Q, 0.0),
            lp_c: Coeffs::design(FilterType::LowPass, sr, hi_hz, BUTTER_Q, 0.0),
            hp: Biquad2::default(),
            lp: Biquad2::default(),
        }
    }

    #[inline]
    fn tick(&mut self, x: f64) -> f64 {
        let y = self.hp.tick(&self.hp_c, x);
        self.lp.tick(&self.lp_c, y)
    }
}

/// Small deterministic PRNG (xorshift64*).
#[derive(Clone, Copy, Debug)]
struct XorShift64(u64);

impl XorShift64 {
    fn new(seed: u64) -> Self {
        let s = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
        Self(s)
    }

    #[inline]
    fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    /// Uniform value in `[-1.0, 1.0)`.
    #[inline]
    fn uniform_f64(&mut self) -> f64 {
        ((self.next_u64() >> 40) as f64 / (1u64 << 24) as f64) * 2.0 - 1.0
    }

    /// Zero-mean, unit-variance bell-shaped white noise sample (sum of 3 uniforms in `[-1, 1]`).
    #[inline]
    fn unit_noise(&mut self) -> f64 {
        self.uniform_f64() + self.uniform_f64() + self.uniform_f64()
    }
}

fn median_in_place(vals: &mut [f32]) -> f32 {
    if vals.is_empty() {
        return 0.0;
    }
    vals.sort_unstable_by(|a, b| a.total_cmp(b));
    let mid = vals.len() / 2;
    if vals.len() % 2 == 1 {
        vals[mid]
    } else {
        0.5 * (vals[mid - 1] + vals[mid])
    }
}

/// Compute per-frame RMS levels for noise/signal floor estimation.
fn frame_rms_levels(buf: &[f32], sr: f64) -> Vec<f32> {
    if buf.is_empty() {
        return Vec::new();
    }
    let frame_len = ((sr * 0.025).round() as usize).clamp(32, 2048);
    if buf.len() <= frame_len {
        return vec![rms_of(buf)];
    }
    let mut levels = Vec::with_capacity(buf.len().div_ceil(frame_len));
    for chunk in buf.chunks(frame_len) {
        levels.push(rms_of(chunk));
    }
    levels
}

/// Estimate `(noise_floor_db, active_signal_db)` from frame RMS statistics.
fn estimate_floor_and_signal_db(buf: &[f32], sr: f64) -> (f32, f32) {
    let mut levels = frame_rms_levels(buf, sr);
    if levels.is_empty() {
        return (FLOOR_DB, FLOOR_DB);
    }
    levels.sort_unstable_by(|a, b| a.total_cmp(b));
    let n = levels.len();
    let low_count = (n / 5).max(1);
    let mut low_sq = 0.0f64;
    for &v in &levels[..low_count] {
        low_sq += (v as f64) * (v as f64);
    }
    let noise_rms = (low_sq / low_count as f64).sqrt() as f32;

    let high_count = (n / 4).max(1);
    let high_start = n.saturating_sub(high_count);
    let mut high_sq = 0.0f64;
    for &v in &levels[high_start..] {
        high_sq += (v as f64) * (v as f64);
    }
    let sig_rms = (high_sq / high_count as f64).sqrt() as f32;

    (lin_to_db(noise_rms), lin_to_db(sig_rms))
}

// ============================================================================
// Power #9: Stem Separation, Beat Picking, Energy Curve, and BPM Estimation
// ============================================================================

/// Separate mono audio into 5 stems (`kick`, `snare`, `bass`, `vocals`, `melody`) using
/// multi-band biquad crossovers and transient/sustained energy gating, and extract onset
/// beat timestamps, a normalized energy curve, and an autocorrelation BPM estimate (60–190 BPM).
pub fn separate_stems_and_beats(mono: &[f32], sample_rate: u32) -> StemSeparationResult {
    let sr = sanitize_sr(sample_rate);
    let out_sr = if sample_rate == 0 { 48_000 } else { sample_rate };
    let n = mono.len();
    if n == 0 {
        return StemSeparationResult {
            sample_rate: out_sr,
            kick: Vec::new(),
            snare: Vec::new(),
            bass: Vec::new(),
            vocals: Vec::new(),
            melody: Vec::new(),
            beat_times_sec: Vec::new(),
            energy_curve: Vec::new(),
            bpm_estimate: 0.0,
        };
    }

    let mut kick_band = BandCascade::new(sr, 40.0, 130.0);
    let mut bass_band = BandCascade::new(sr, 40.0, 220.0);
    let mut snare_body_band = BandCascade::new(sr, 180.0, 500.0);
    let mut snare_crack_band = BandCascade::new(sr, 2_000.0, 6_000.0);
    let mut vocal_band = BandCascade::new(sr, 300.0, 3_400.0);

    let fast_atk = time_coeff(1.5, sr);
    let fast_rel = time_coeff(25.0, sr);
    let slow_atk = time_coeff(60.0, sr);
    let slow_rel = time_coeff(220.0, sr);
    let gate_atk = time_coeff(1.0, sr);
    let kick_hold_rel = time_coeff(85.0, sr);
    let snare_hold_rel = time_coeff(65.0, sr);

    let mut env_kick_fast = EnvFollower::default();
    let mut env_kick_slow = EnvFollower::default();
    let mut env_kick_gate = EnvFollower::default();

    let mut env_bass_fast = EnvFollower::default();
    let mut env_bass_slow = EnvFollower::default();

    let mut env_snare_fast = EnvFollower::default();
    let mut env_snare_slow = EnvFollower::default();
    let mut env_snare_gate = EnvFollower::default();

    let mut kick = Vec::with_capacity(n);
    let mut snare = Vec::with_capacity(n);
    let mut bass = Vec::with_capacity(n);
    let mut vocals = Vec::with_capacity(n);
    let mut melody = Vec::with_capacity(n);
    let mut perc_mix = Vec::with_capacity(n);

    for &raw in mono {
        let x = safe_sample(raw) as f64;

        let kb = kick_band.tick(x);
        let bb = bass_band.tick(x);
        let sb = snare_body_band.tick(x);
        let sc = snare_crack_band.tick(x);
        let vb = vocal_band.tick(x);

        // Kick (40–130 Hz transient).
        let kf = env_kick_fast.tick(kb, fast_atk, fast_rel);
        let ks = env_kick_slow.tick(kb, slow_atk, slow_rel);
        let t_kick = ((kf - 1.1 * ks) / (kf + 1e-6)).clamp(0.0, 1.0);
        let k_gate = env_kick_gate.tick(t_kick, gate_atk, kick_hold_rel).powf(0.8);
        let k_out = flush32((kb * k_gate) as f32);

        // Snare (180–500 Hz body + 2–6 kHz crack transient).
        let sn_raw = 0.65 * sb + 0.55 * sc;
        let sf = env_snare_fast.tick(sn_raw, fast_atk, fast_rel);
        let ss = env_snare_slow.tick(sn_raw, slow_atk, slow_rel);
        let t_snare = ((sf - 1.1 * ss) / (sf + 1e-6)).clamp(0.0, 1.0);
        let s_gate = env_snare_gate.tick(t_snare, gate_atk, snare_hold_rel).powf(0.8);
        let s_out = flush32((sn_raw * s_gate) as f32);

        // Bass (40–220 Hz sustained, reduced during kick hits).
        let bf = env_bass_fast.tick(bb, fast_atk, fast_rel);
        let bs = env_bass_slow.tick(bb, slow_atk, slow_rel);
        let sust_ratio = (bs / (bf + 1e-6)).clamp(0.0, 1.0);
        let b_gate = (0.25 + 0.75 * sust_ratio) * (1.0 - 0.6 * k_gate);
        let b_out = flush32(((bb - 0.7 * k_out as f64) * b_gate) as f32);

        // Vocals (300–3.4 kHz formant-focused, ducked on drum transients).
        let v_gate = (1.0 - 0.7 * s_gate - 0.3 * k_gate).clamp(0.0, 1.0);
        let v_out = flush32((vb * v_gate) as f32);

        // Melody (exact residual harmonic mid/high ensuring full reconstruction).
        let m_out = flush32(safe_sample(raw) - k_out - s_out - b_out - v_out);

        kick.push(k_out);
        snare.push(s_out);
        bass.push(b_out);
        vocals.push(v_out);
        melody.push(m_out);
        perc_mix.push(0.65 * k_out + 0.45 * s_out + 0.35 * safe_sample(raw));
    }

    // Normalized energy curve (~20 ms hop).
    let energy_curve = compute_energy_curve(mono, sr);

    // Onset-strength peak picking and autocorrelation BPM estimate (60–190 BPM).
    let (beat_times_sec, bpm_estimate) = detect_beats_and_bpm_from_onset(&perc_mix, sr);

    StemSeparationResult {
        sample_rate: out_sr,
        kick,
        snare,
        bass,
        vocals,
        melody,
        beat_times_sec,
        energy_curve,
        bpm_estimate,
    }
}

fn compute_energy_curve(mono: &[f32], sr: f64) -> Vec<f32> {
    if mono.is_empty() {
        return Vec::new();
    }
    let hop = ((sr * 0.020).round() as usize).clamp(64, 2048);
    let mut curve = Vec::with_capacity(mono.len().div_ceil(hop));
    let mut max_e = 0.0f32;
    for chunk in mono.chunks(hop) {
        let e = rms_of(chunk);
        if e > max_e {
            max_e = e;
        }
        curve.push(e);
    }
    if max_e > 1e-9 {
        let inv = 1.0 / max_e;
        for v in &mut curve {
            *v = (*v * inv).clamp(0.0, 1.0);
        }
    } else {
        curve.fill(0.0);
    }
    curve
}

fn detect_beats_and_bpm_from_onset(perc: &[f32], sr: f64) -> (Vec<f32>, f32) {
    let n = perc.len();
    if n == 0 {
        return (Vec::new(), 0.0);
    }
    let hop = ((sr * 0.010).round() as usize).clamp(32, 1024);
    let win = hop.saturating_mul(2);
    let fps = sr / (hop as f64);

    // Overlapping 20 ms RMS frames stepping by 10 ms to suppress 60 Hz cycle ripple.
    let n_frames = n.div_ceil(hop);
    let mut log_energy = Vec::with_capacity(n_frames);
    let mut start = 0usize;
    while start < n {
        let end = (start + win).min(n);
        let e = rms_of(&perc[start..end]);
        log_energy.push((1.0 + 100.0 * e).ln());
        start += hop;
    }

    if log_energy.is_empty() {
        return (Vec::new(), 0.0);
    }

    let mut onset = vec![0.0f32; log_energy.len()];
    let mut max_onset = 0.0f32;
    onset[0] = log_energy[0].max(0.0);
    if onset[0] > max_onset {
        max_onset = onset[0];
    }
    for i in 1..log_energy.len() {
        let diff = (log_energy[i] - log_energy[i - 1]).max(0.0);
        onset[i] = diff;
        if diff > max_onset {
            max_onset = diff;
        }
    }

    // Silence / ultra-quiet floor guard.
    if max_onset < 0.02 {
        return (Vec::new(), 0.0);
    }
    let inv_max = 1.0 / max_onset;
    for v in &mut onset {
        *v *= inv_max;
    }

    // Adaptive peak picking with refractory distance (~280 ms).
    let local_radius = ((fps * 0.15).round() as usize).clamp(4, 24);
    let min_dist = ((fps * 0.28).round() as usize).max(1);
    let mut peak_frames: Vec<usize> = Vec::new();

    for i in 0..onset.len() {
        let curr = onset[i];
        let prev = if i > 0 { onset[i - 1] } else { 0.0 };
        let next = if i + 1 < onset.len() { onset[i + 1] } else { 0.0 };
        if curr < prev || curr < next {
            continue;
        }
        let lo = i.saturating_sub(local_radius);
        let hi = (i + local_radius + 1).min(onset.len());
        let mut sum = 0.0f32;
        for &v in &onset[lo..hi] {
            sum += v;
        }
        let mean = sum / (hi - lo).max(1) as f32;
        let thresh = (mean * 1.45 + 0.12).min(0.95);
        if curr <= thresh {
            continue;
        }

        if let Some(&last_idx) = peak_frames.last()
            && i - last_idx < min_dist
        {
            if curr > onset[last_idx]
                && let Some(slot) = peak_frames.last_mut()
            {
                *slot = i;
            }
            continue;
        }
        peak_frames.push(i);
    }

    let beat_times_sec: Vec<f32> = peak_frames
        .iter()
        .map(|&f| ((f * hop + hop / 2) as f64 / sr) as f32)
        .collect();

    // Autocorrelation BPM estimation across 60..=190 BPM with gentle 120 BPM octave prior.
    let lag_min = ((fps * 60.0 / 190.0).floor() as usize).max(1);
    let lag_max = ((fps * 60.0 / 60.0).ceil() as usize).min(onset.len().saturating_sub(1));

    let bpm_estimate = if lag_max > lag_min {
        let span = lag_max - lag_min + 1;
        let mut scores = vec![0.0f64; span];
        let mut best_idx = 0usize;
        let mut best_score = 0.0f64;
        for (idx, lag) in (lag_min..=lag_max).enumerate() {
            let overlap = onset.len() - lag;
            let mut sum = 0.0f64;
            for i in 0..overlap {
                sum += (onset[i] as f64) * (onset[i + lag] as f64);
            }
            let bpm = (60.0 * fps) / (lag as f64);
            let z = (bpm - 120.0) / 45.0;
            let prior = 1.0 + 0.08 * (-0.5 * z * z).exp();
            let score = (sum / overlap.max(1) as f64) * prior;
            scores[idx] = score;
            if score > best_score {
                best_score = score;
                best_idx = idx;
            }
        }

        if best_score > 1e-8 {
            let mut refined_lag = (lag_min + best_idx) as f64;
            if best_idx > 0 && best_idx + 1 < span {
                let s_prev = scores[best_idx - 1];
                let s_curr = scores[best_idx];
                let s_next = scores[best_idx + 1];
                let denom = s_prev - 2.0 * s_curr + s_next;
                if denom.abs() > 1e-12 {
                    let delta = (0.5 * (s_prev - s_next) / denom).clamp(-0.5, 0.5);
                    refined_lag += delta;
                }
            }
            ((60.0 * fps) / refined_lag.max(1.0)).clamp(60.0, 190.0) as f32
        } else {
            median_ibi_bpm(&beat_times_sec)
        }
    } else {
        median_ibi_bpm(&beat_times_sec)
    };

    (beat_times_sec, bpm_estimate)
}

fn median_ibi_bpm(beat_times_sec: &[f32]) -> f32 {
    if beat_times_sec.len() < 2 {
        return 0.0;
    }
    let mut ibis = Vec::with_capacity(beat_times_sec.len() - 1);
    for w in beat_times_sec.windows(2) {
        let dt = w[1] - w[0];
        if dt.is_finite() && dt > 1e-4 {
            ibis.push(dt);
        }
    }
    if ibis.is_empty() {
        return 0.0;
    }
    let med = median_in_place(&mut ibis);
    if med > 1e-4 {
        (60.0 / med).clamp(60.0, 190.0)
    } else {
        0.0
    }
}

// ============================================================================
// Power #17: Dialogue Rescue Pipeline
// ============================================================================

/// Clean and rescue noisy dialogue using cascaded harmonic hum notch filtering, impulsive
/// spike de-clicking, STFT Wiener-style noise reduction, vocal bandpass isolation,
/// exponential-tail de-reverb suppression, and optional subtle room-tone fill.
pub fn rescue_dialogue(
    mono: &[f32],
    sample_rate: u32,
    cfg: &DialogueRescueConfig,
) -> DialogueRescueReport {
    if mono.is_empty() {
        return DialogueRescueReport {
            cleaned: Vec::new(),
            noise_floor_db_before: FLOOR_DB,
            noise_floor_db_after: FLOOR_DB,
            clicks_repaired: 0,
            snr_gain_db: 0.0,
        };
    }

    let sr = sanitize_sr(sample_rate);
    let mut buf: Vec<f32> = mono.iter().map(|&v| safe_sample(v)).collect();

    let (noise_floor_db_before, signal_db_before) = estimate_floor_and_signal_db(&buf, sr);

    // 1. Cascaded harmonic hum notch filter (fundamental + 2nd/3rd/4th harmonics).
    if cfg.hum_hz.is_finite() && (20.0..=400.0).contains(&cfg.hum_hz) {
        apply_hum_notch(&mut buf, sr, cfg.hum_hz as f64);
    }

    // 2. Impulsive median/curvature de-click detector & linear interpolation repair.
    let dc_amt = clamp01(cfg.de_click);
    let clicks_repaired = if dc_amt > 0.0 {
        repair_clicks(&mut buf, dc_amt)
    } else {
        0
    };

    // 3. STFT spectral Wiener-style noise reduction.
    let nr_amt = clamp01(cfg.noise_reduction);
    if nr_amt > 0.0 {
        apply_spectral_noise_reduction(&mut buf, sr, nr_amt);
    }

    // 4. Vocal bandpass isolation (85 Hz–7.5 kHz + subtle 2.4 kHz intelligibility focus).
    let vi_amt = clamp01(cfg.voice_isolation);
    if vi_amt > 0.0 {
        apply_voice_isolation(&mut buf, sr, vi_amt);
    }

    // 5. Exponential-tail de-reverb suppression.
    let dr_amt = clamp01(cfg.de_reverb);
    if dr_amt > 0.0 {
        apply_de_reverb(&mut buf, sr, dr_amt);
    }

    // 6. Optional subtle room-tone gap fill (derived from quietest post-NR slice).
    let rt_amt = clamp01(cfg.room_tone_match);
    if rt_amt > 0.0 {
        apply_room_tone_match(&mut buf, sr, rt_amt);
    }

    // Final denormal/non-finite sanitization.
    for v in &mut buf {
        *v = flush32(safe_sample(*v));
    }

    let (noise_floor_db_after, signal_db_after) = estimate_floor_and_signal_db(&buf, sr);
    let snr_gain_db = if signal_db_before > FLOOR_DB + 5.0 || signal_db_after > FLOOR_DB + 5.0 {
        let snr_before = signal_db_before - noise_floor_db_before;
        let snr_after = signal_db_after - noise_floor_db_after;
        let gain = snr_after - snr_before;
        if gain.is_finite() { gain } else { 0.0 }
    } else {
        0.0
    };

    DialogueRescueReport {
        cleaned: buf,
        noise_floor_db_before,
        noise_floor_db_after,
        clicks_repaired,
        snr_gain_db,
    }
}

fn apply_hum_notch(buf: &mut [f32], sr: f64, f0: f64) {
    let mut filters = Vec::with_capacity(4);
    for h in 1..=4 {
        let freq = f0 * h as f64;
        if freq < sr * 0.45 {
            let q = if h == 1 { 18.0 } else { 22.0 };
            let c = Coeffs::design(FilterType::Notch, sr, freq, q, 0.0);
            filters.push((c, Biquad::new()));
        }
    }
    for (coeffs, bq) in &mut filters {
        bq.process(coeffs, buf);
    }
}

fn repair_clicks(buf: &mut [f32], strength: f32) -> usize {
    let n = buf.len();
    if n < 13 {
        return 0;
    }

    let src = buf.to_vec();
    let mut hp = vec![0.0f32; n];
    for i in 1..(n - 1) {
        hp[i] = (src[i] - 0.5 * (src[i - 1] + src[i + 1])).abs();
    }

    // Higher sensitivity lowers multiplier threshold.
    let k_hp = 12.0 - 6.0 * strength; // 12.0 (gentle) -> 6.0 (aggressive)
    let min_abs = 0.025 + 0.075 * (1.0 - strength); // 0.10 -> 0.025

    let mut is_click = vec![false; n];
    let mut hp_win = [0.0f32; 12];
    let mut val_win = [0.0f32; 9];

    for i in 6..(n - 6) {
        // Local high-pass magnitude scale excluding center sample & immediate neighbors.
        let mut wi = 0usize;
        for off in [i - 6, i - 5, i - 4, i - 3, i - 2, i - 1, i + 1, i + 2, i + 3, i + 4, i + 5, i + 6] {
            hp_win[wi] = hp[off];
            wi += 1;
        }
        let hp_med = median_in_place(&mut hp_win);

        // Local raw signal median (robust against 1-3 sample pops).
        val_win.copy_from_slice(&src[(i - 4)..=(i + 4)]);
        let val_med = median_in_place(&mut val_win);
        let dev_med = (src[i] - val_med).abs();

        let scale = hp_med.max(0.002);
        if hp[i] > k_hp * scale && dev_med > min_abs && dev_med > 0.5 * hp[i] {
            is_click[i] = true;
        }
    }

    // Linearly interpolate across contiguous flagged runs (max width 16 samples).
    let mut clicks_repaired = 0usize;
    let mut i = 1usize;
    while i < n.saturating_sub(1) {
        if !is_click[i] {
            i += 1;
            continue;
        }
        let start = i;
        while i < n.saturating_sub(1) && is_click[i] {
            i += 1;
        }
        let end = i - 1;
        let run_len = end - start + 1;
        if run_len <= 16 {
            let left_idx = start - 1;
            let right_idx = (end + 1).min(n - 1);
            let left_val = src[left_idx];
            let right_val = src[right_idx];
            let span = (right_idx - left_idx) as f32;
            for j in start..=end {
                let t = (j - left_idx) as f32 / span;
                buf[j] = left_val + (right_val - left_val) * t;
            }
            clicks_repaired += 1;
        }
    }

    clicks_repaired
}

fn choose_stft_size(sr: f64) -> usize {
    if sr >= 88_200.0 {
        2048
    } else if sr >= 32_000.0 {
        1024
    } else if sr >= 16_000.0 {
        512
    } else {
        256
    }
}

fn apply_spectral_noise_reduction(buf: &mut [f32], sr: f64, strength: f32) {
    let n = buf.len();
    let fft_size = choose_stft_size(sr);
    if n < fft_size {
        return;
    }

    let hop = fft_size / 4;
    let half = fft_size / 2;
    let fft = Fft::new(fft_size);

    let window: Vec<f32> = (0..fft_size)
        .map(|k| (0.5 * (1.0 - (2.0 * PI * k as f64 / fft_size as f64).cos())) as f32)
        .collect();

    let pad_front = half;
    let total_len = n + fft_size;
    let mut padded = vec![0.0f32; total_len];
    padded[pad_front..(pad_front + n)].copy_from_slice(buf);

    let mut re = vec![0.0f32; fft_size];
    let mut im = vec![0.0f32; fft_size];

    // Pass 1: gather frame energies & magnitude spectra of interior frames (no zero-pad bias).
    let mut frame_starts = Vec::new();
    let mut frame_energies = Vec::new();
    let mut pos = 0usize;
    while pos + fft_size <= total_len {
        frame_starts.push(pos);
        if pos >= pad_front && pos + fft_size <= pad_front + n {
            let mut e = 0.0f64;
            for k in 0..fft_size {
                let s = padded[pos + k] as f64;
                e += s * s;
            }
            frame_energies.push((pos, e));
        }
        pos += hop;
    }

    if frame_energies.is_empty() {
        return;
    }

    frame_energies.sort_unstable_by(|a, b| a.1.total_cmp(&b.1));
    let noise_count = (frame_energies.len() / 5).max(1);
    let mut noise_mag = vec![0.0f32; half + 1];

    for &(f_pos, _) in &frame_energies[..noise_count] {
        for k in 0..fft_size {
            re[k] = padded[f_pos + k] * window[k];
            im[k] = 0.0;
        }
        fft.forward(&mut re, &mut im);
        for k in 0..=half {
            noise_mag[k] += (re[k] * re[k] + im[k] * im[k]).sqrt();
        }
    }
    let inv_nc = 1.0 / noise_count as f32;
    for v in &mut noise_mag {
        *v *= inv_nc;
    }

    // Pass 2: Wiener-style spectral attenuation with Hermitian symmetry and overlap-add.
    let alpha = 1.0 + 2.5 * strength;
    let floor_gain = 10.0f32.powf((-26.0 * strength) / 20.0).clamp(0.02, 1.0);
    let inv_n = 1.0 / fft_size as f32;

    let mut out = vec![0.0f32; total_len];
    let mut w_sum = vec![0.0f32; total_len];
    let mut prev_gain = vec![1.0f32; half + 1];

    for &f_pos in &frame_starts {
        for k in 0..fft_size {
            re[k] = padded[f_pos + k] * window[k];
            im[k] = 0.0;
        }
        fft.forward(&mut re, &mut im);

        for k in 0..=half {
            let mag_sq = re[k] * re[k] + im[k] * im[k];
            let n_amp = alpha * noise_mag[k];
            let n_sq = n_amp * n_amp;
            let raw_g = ((mag_sq - n_sq).max(0.0) / (mag_sq + 1e-12)).sqrt();
            let target_g = raw_g.clamp(floor_gain, 1.0);
            let smooth_g = if target_g > prev_gain[k] {
                0.25 * prev_gain[k] + 0.75 * target_g
            } else {
                0.55 * prev_gain[k] + 0.45 * target_g
            };
            prev_gain[k] = smooth_g;

            re[k] *= smooth_g;
            im[k] *= smooth_g;
            if k > 0 && k < half {
                let sym = fft_size - k;
                re[sym] *= smooth_g;
                im[sym] *= smooth_g;
            }
        }

        fft.inverse(&mut re, &mut im);

        for k in 0..fft_size {
            let w = window[k];
            out[f_pos + k] += (re[k] * inv_n) * w;
            w_sum[f_pos + k] += w * w;
        }
    }

    for i in 0..n {
        let idx = pad_front + i;
        let denom = w_sum[idx];
        buf[i] = if denom > 1e-6 {
            safe_sample(out[idx] / denom)
        } else {
            padded[idx]
        };
    }
}

fn apply_voice_isolation(buf: &mut [f32], sr: f64, wet: f32) {
    let mut bp = BandCascade::new(sr, 85.0, 7_500.0);
    let presence_c = Coeffs::design(FilterType::Peaking, sr, 2_400.0, 1.0, 2.0);
    let mut presence = Biquad::new();
    let dry = 1.0 - wet;

    for v in buf.iter_mut() {
        let x = *v as f64;
        let iso = presence.tick(&presence_c, bp.tick(x)) as f32;
        *v = dry * (*v) + wet * iso;
    }
}

fn apply_de_reverb(buf: &mut [f32], sr: f64, strength: f32) {
    let fast_atk = time_coeff(2.0, sr);
    let fast_rel = time_coeff(22.0, sr);
    let slow_atk = time_coeff(4.0, sr);
    let slow_rel = time_coeff(380.0, sr);
    let g_atk = time_coeff(3.0, sr);
    let g_rel = time_coeff(20.0, sr);

    let mut env_fast = EnvFollower::default();
    let mut env_slow = EnvFollower::default();
    let mut smooth_gain = 1.0f64;

    for v in buf.iter_mut() {
        let x = *v as f64;
        let ef = env_fast.tick(x, fast_atk, fast_rel);
        let es = env_slow.tick(x, slow_atk, slow_rel);
        let tail_ratio = ((es - ef) / (es + 1e-6)).clamp(0.0, 1.0);
        let target_g = (1.0 - (strength as f64) * 0.90 * tail_ratio.powf(0.75)).clamp(0.08, 1.0);
        let c = if target_g < smooth_gain { g_atk } else { g_rel };
        smooth_gain = flush(c * smooth_gain + (1.0 - c) * target_g);
        *v = (x * smooth_gain) as f32;
    }
}

fn apply_room_tone_match(buf: &mut [f32], sr: f64, amount: f32) {
    let n = buf.len();
    let frame_len = ((sr * 0.025).round() as usize).clamp(32, 2048);
    if n < frame_len {
        return;
    }

    let mut best_start = 0usize;
    let mut best_rms = f32::MAX;
    let mut pos = 0usize;
    while pos + frame_len <= n {
        let r = rms_of(&buf[pos..(pos + frame_len)]);
        if r < best_rms {
            best_rms = r;
            best_start = pos;
        }
        pos += frame_len;
    }

    if best_rms <= 1e-7 {
        return;
    }

    let ref_slice = &buf[best_start..(best_start + frame_len)];
    let tone = synthesize_room_tone(ref_slice, n, 0xC0C7_0017_u64);
    let fill_scale = amount * 0.25;
    let env_atk = time_coeff(5.0, sr);
    let env_rel = time_coeff(40.0, sr);
    let mut env = EnvFollower::default();
    let gate_thresh = (best_rms as f64) * 2.0 + 1e-4;

    for i in 0..n {
        let e = env.tick(buf[i] as f64, env_atk, env_rel);
        let gap = (1.0 - (e / gate_thresh)).clamp(0.0, 1.0) as f32;
        buf[i] += tone[i] * fill_scale * gap;
    }
}

// ============================================================================
// Deterministic Room Tone Synthesis
// ============================================================================

/// Synthesize deterministic room-tone noise matching the RMS level and 1-pole spectral tilt
/// (lag-1 autocorrelation) of `reference_noise`.
pub fn synthesize_room_tone(reference_noise: &[f32], output_len: usize, seed: u64) -> Vec<f32> {
    if output_len == 0 {
        return Vec::new();
    }
    if reference_noise.is_empty() {
        return vec![0.0; output_len];
    }

    let mut sum_sq = 0.0f64;
    let mut sum_cross = 0.0f64;
    let mut prev = 0.0f64;
    for (i, &raw) in reference_noise.iter().enumerate() {
        let x = safe_sample(raw) as f64;
        sum_sq += x * x;
        if i > 0 {
            sum_cross += x * prev;
        }
        prev = x;
    }

    let rms = (sum_sq / reference_noise.len() as f64).sqrt();
    if !rms.is_finite() || rms <= 1e-12 {
        return vec![0.0; output_len];
    }

    let tilt = if sum_sq > 1e-20 && reference_noise.len() > 1 {
        (sum_cross / sum_sq).clamp(-0.98, 0.98)
    } else {
        0.0
    };
    let innov_gain = (1.0 - tilt * tilt).max(0.0).sqrt();

    let mut rng = XorShift64::new(seed);
    let mut out = Vec::with_capacity(output_len);
    let mut y = rng.unit_noise();
    let mut out_sq = 0.0f64;

    for i in 0..output_len {
        if i > 0 {
            y = tilt * y + innov_gain * rng.unit_noise();
        }
        let s = flush32((y * rms) as f32);
        out_sq += (s as f64) * (s as f64);
        out.push(s);
    }

    // Refine RMS match for longer buffers so finite-sample variance stays tight.
    if output_len >= 64 {
        let gen_rms = (out_sq / output_len as f64).sqrt();
        if gen_rms > 1e-12 {
            let corr = (rms / gen_rms) as f32;
            for v in &mut out {
                *v = flush32(*v * corr);
            }
        }
    }

    out
}

// ============================================================================
// Tests
// ============================================================================

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::{Rng, db, rms, tone_amplitude};

    const SR: u32 = 48_000;

    fn make_kick_train(bpm: f64, duration_sec: f64, sr: u32) -> Vec<f32> {
        let n = (duration_sec * sr as f64) as usize;
        let beat_period = 60.0 / bpm;
        let mut out = vec![0.0f32; n];
        let mut beat_t = 0.0f64;
        while beat_t < duration_sec {
            let start = (beat_t * sr as f64).round() as usize;
            let hit_len = (0.14 * sr as f64) as usize;
            for i in 0..hit_len {
                let idx = start + i;
                if idx >= n {
                    break;
                }
                let t = i as f64 / sr as f64;
                let env = (-t / 0.045).exp();
                let phase = 2.0 * PI * (60.0 * t + 70.0 * 0.015 * (1.0 - (-t / 0.015).exp()));
                out[idx] += (0.85 * env * phase.sin()) as f32;
            }
            beat_t += beat_period;
        }
        out
    }

    fn lag1_autocorr(x: &[f32]) -> f64 {
        let mut sq = 0.0f64;
        let mut cross = 0.0f64;
        for i in 0..x.len() {
            let v = x[i] as f64;
            sq += v * v;
            if i > 0 {
                cross += v * (x[i - 1] as f64);
            }
        }
        if sq <= 1e-20 { 0.0 } else { cross / sq }
    }

    #[test]
    fn separate_stems_lengths_and_finite() {
        let sr = SR as f64;
        let n = SR as usize * 3;
        let mut mix = make_kick_train(120.0, 3.0, SR);
        let mut rng = Rng::new(77);
        for (i, s) in mix.iter_mut().enumerate() {
            let t = i as f64 / sr;
            // Sustained bass + vocal formant + high melody + subtle snare hits.
            let bass = 0.18 * (2.0 * PI * 90.0 * t).sin();
            let vocal = 0.20 * (2.0 * PI * 800.0 * t).sin();
            let melody = 0.12 * (2.0 * PI * 4200.0 * t).sin();
            *s += (bass + vocal + melody) as f32;
            if i % (SR as usize) >= 24_000 && i % (SR as usize) < 25_200 {
                *s += 0.25 * rng.uniform();
            }
        }

        let res = separate_stems_and_beats(&mix, SR);
        assert_eq!(res.sample_rate, SR);
        assert_eq!(res.kick.len(), n);
        assert_eq!(res.snare.len(), n);
        assert_eq!(res.bass.len(), n);
        assert_eq!(res.vocals.len(), n);
        assert_eq!(res.melody.len(), n);
        assert!(!res.energy_curve.is_empty());
        assert!(res.energy_curve.iter().all(|v| v.is_finite() && (0.0..=1.0).contains(v)));
        for stem in [&res.kick, &res.snare, &res.bass, &res.vocals, &res.melody] {
            assert!(stem.iter().all(|v| v.is_finite()));
        }
        // Reconstruction holds to floating-point precision.
        for i in (0..n).step_by(97) {
            let sum = res.kick[i] + res.snare[i] + res.bass[i] + res.vocals[i] + res.melody[i];
            assert!((sum - mix[i]).abs() < 1e-4, "reconstruction mismatch at {i}: {sum} vs {}", mix[i]);
        }
    }

    #[test]
    fn separate_stems_handles_empty_and_non_finite() {
        let empty = separate_stems_and_beats(&[], SR);
        assert!(empty.kick.is_empty());
        assert!(empty.snare.is_empty());
        assert!(empty.bass.is_empty());
        assert!(empty.vocals.is_empty());
        assert!(empty.melody.is_empty());
        assert!(empty.beat_times_sec.is_empty());
        assert!(empty.energy_curve.is_empty());
        assert_eq!(empty.bpm_estimate, 0.0);

        let mut bad = make_kick_train(120.0, 2.0, SR);
        bad[100] = f32::NAN;
        bad[500] = f32::INFINITY;
        bad[900] = f32::NEG_INFINITY;
        let res = separate_stems_and_beats(&bad, SR);
        for stem in [&res.kick, &res.snare, &res.bass, &res.vocals, &res.melody] {
            assert!(stem.iter().all(|v| v.is_finite()));
        }
        assert!(res.bpm_estimate.is_finite());
    }

    #[test]
    fn separate_stems_detects_120_bpm_kick_pulse_train() {
        let kick_train = make_kick_train(120.0, 6.0, SR);
        let res = separate_stems_and_beats(&kick_train, SR);

        assert!(
            (res.bpm_estimate - 120.0).abs() < 3.0,
            "expected ~120 BPM, got {}",
            res.bpm_estimate
        );
        assert!(
            (10..=13).contains(&res.beat_times_sec.len()),
            "expected ~12 beats in 6s at 120 BPM, got {:?}",
            res.beat_times_sec
        );
        let kick_rms = rms(&res.kick);
        let vocal_rms = rms(&res.vocals);
        assert!(
            kick_rms > vocal_rms * 2.0,
            "expected kick RMS ({kick_rms}) >> vocal RMS ({vocal_rms})"
        );
        let avg_ibi: f32 = res
            .beat_times_sec
            .windows(2)
            .map(|w| w[1] - w[0])
            .sum::<f32>()
            / (res.beat_times_sec.len() - 1) as f32;
        assert!((avg_ibi - 0.5).abs() < 0.03, "expected avg IBI ~0.5s, got {avg_ibi}");
    }

    #[test]
    fn separate_stems_tracks_90_and_140_bpm() {
        let r90 = separate_stems_and_beats(&make_kick_train(90.0, 6.0, SR), SR);
        assert!((r90.bpm_estimate - 90.0).abs() < 4.0, "got {} BPM for 90", r90.bpm_estimate);

        let r140 = separate_stems_and_beats(&make_kick_train(140.0, 6.0, SR), SR);
        assert!((r140.bpm_estimate - 140.0).abs() < 4.0, "got {} BPM for 140", r140.bpm_estimate);
    }

    #[test]
    fn rescue_dialogue_hum_notch_clicks_and_snr() {
        let sr = SR as f64;
        let n = SR as usize * 3;
        let mut rng = Rng::new(2026);
        let mut noisy = Vec::with_capacity(n);

        for i in 0..n {
            let t = i as f64 / sr;
            // Synthetic speech syllables (on for 0.35s, pause for 0.25s).
            let phase_cyc = t % 0.60;
            let active = phase_cyc < 0.35;
            let env = if active {
                ((phase_cyc / 0.02).min(1.0) * ((0.35 - phase_cyc) / 0.02).min(1.0)).max(0.0)
            } else {
                0.0
            };
            let speech = env
                * (0.20 * (2.0 * PI * 220.0 * t).sin()
                    + 0.14 * (2.0 * PI * 440.0 * t).sin()
                    + 0.10 * (2.0 * PI * 980.0 * t).sin()
                    + 0.06 * (2.0 * PI * 1950.0 * t).sin());
            let hum = 0.18 * (2.0 * PI * 60.0 * t).sin() + 0.06 * (2.0 * PI * 120.0 * t).sin();
            let hiss = 0.04 * rng.uniform() as f64;
            noisy.push((speech + hum + hiss) as f32);
        }

        // Inject 6 sharp impulsive clicks.
        let click_positions = [12_000, 35_000, 62_000, 88_000, 110_000, 130_000];
        for (k, &pos) in click_positions.iter().enumerate() {
            noisy[pos] = if k % 2 == 0 { 0.95 } else { -0.95 };
        }

        let cfg = DialogueRescueConfig {
            noise_reduction: 0.85,
            de_reverb: 0.4,
            hum_hz: 60.0,
            de_click: 0.8,
            voice_isolation: 0.6,
            room_tone_match: 0.0,
        };
        let report = rescue_dialogue(&noisy, SR, &cfg);

        assert_eq!(report.cleaned.len(), n);
        assert!(report.cleaned.iter().all(|v| v.is_finite()));
        assert!(
            report.clicks_repaired >= 4,
            "expected at least 4 clicks repaired, got {}",
            report.clicks_repaired
        );
        assert!(
            report.noise_floor_db_after < report.noise_floor_db_before - 5.0,
            "expected floor drop: before={}, after={}",
            report.noise_floor_db_before,
            report.noise_floor_db_after
        );
        assert!(
            report.snr_gain_db > 5.0,
            "expected SNR gain > 5 dB, got {}",
            report.snr_gain_db
        );

        let steady = n / 2;
        let hum_before = tone_amplitude(&noisy[steady..], 60.0, sr);
        let hum_after = tone_amplitude(&report.cleaned[steady..], 60.0, sr);
        let hum_drop_db = db(hum_before / hum_after.max(1e-9));
        assert!(
            hum_drop_db > 20.0,
            "expected 60 Hz hum drop > 20 dB, got {hum_drop_db} dB"
        );
    }

    #[test]
    fn rescue_dialogue_de_reverb_attenuates_tail() {
        let sr = SR as f64;
        let n = SR as usize; // 1 s
        let mut sig = vec![0.0f32; n];
        for (i, s) in sig.iter_mut().enumerate() {
            let t = i as f64 / sr;
            let tone = (2.0 * PI * 500.0 * t).sin();
            let env = if t < 0.15 {
                0.7
            } else {
                0.7 * (-(t - 0.15) / 0.16).exp()
            };
            *s = (env * tone) as f32;
        }

        let base_cfg = DialogueRescueConfig {
            noise_reduction: 0.0,
            de_reverb: 0.0,
            hum_hz: 0.0,
            de_click: 0.0,
            voice_isolation: 0.0,
            room_tone_match: 0.0,
        };
        let dry = rescue_dialogue(&sig, SR, &base_cfg);
        let wet = rescue_dialogue(
            &sig,
            SR,
            &DialogueRescueConfig { de_reverb: 0.95, ..base_cfg },
        );

        let tail_start = (0.35 * sr) as usize;
        let tail_end = (0.65 * sr) as usize;
        let dry_tail = rms(&dry.cleaned[tail_start..tail_end]);
        let wet_tail = rms(&wet.cleaned[tail_start..tail_end]);
        assert!(
            wet_tail < dry_tail * 0.65,
            "expected de-reverb tail attenuation: dry={dry_tail}, wet={wet_tail}"
        );
    }

    #[test]
    fn rescue_dialogue_handles_empty_and_silence() {
        let cfg = DialogueRescueConfig::default();
        let empty = rescue_dialogue(&[], SR, &cfg);
        assert!(empty.cleaned.is_empty());
        assert_eq!(empty.clicks_repaired, 0);
        assert!(empty.snr_gain_db.is_finite());

        let silence = vec![0.0f32; 4_096];
        let rep = rescue_dialogue(&silence, SR, &cfg);
        assert_eq!(rep.cleaned.len(), 4_096);
        assert!(rep.cleaned.iter().all(|&v| v == 0.0));
        assert_eq!(rep.clicks_repaired, 0);
        assert!(rep.snr_gain_db.is_finite());
    }

    #[test]
    fn synthesize_room_tone_deterministic_and_matched() {
        let mut rng = Rng::new(11);
        let white_ref: Vec<f32> = (0..4_096).map(|_| 0.08 * rng.uniform()).collect();
        let a = synthesize_room_tone(&white_ref, 4_096, 42);
        let b = synthesize_room_tone(&white_ref, 4_096, 42);
        let c = synthesize_room_tone(&white_ref, 4_096, 99);

        assert_eq!(a.len(), 4_096);
        assert_eq!(a, b, "same seed must be bit-identical");
        assert_ne!(a, c, "different seed must differ");

        let ref_rms = rms(&white_ref);
        let gen_rms = rms(&a);
        assert!(
            (gen_rms - ref_rms).abs() / ref_rms < 0.15,
            "RMS mismatch: ref={ref_rms}, gen={gen_rms}"
        );

        // Low-passed warm room tone should preserve stronger positive lag-1 autocorrelation.
        let mut warm_ref = Vec::with_capacity(4_096);
        let mut y = 0.0f32;
        for &w in &white_ref {
            y = 0.8 * y + 0.6 * w;
            warm_ref.push(y);
        }
        let warm_gen = synthesize_room_tone(&warm_ref, 4_096, 7);
        assert!(
            lag1_autocorr(&warm_gen) > lag1_autocorr(&a) + 0.35,
            "expected warm tone higher lag-1 corr: warm={}, white={}",
            lag1_autocorr(&warm_gen),
            lag1_autocorr(&a)
        );

        assert!(synthesize_room_tone(&white_ref, 0, 1).is_empty());
        assert_eq!(synthesize_room_tone(&[], 128, 1), vec![0.0; 128]);
    }
}
