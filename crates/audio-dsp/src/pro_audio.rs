//! Studio-level Edit (Video) audio DSP power tools — pure Rust, zero external dependencies,
//! `wasm32`-clean, weak-laptop-optimized O(N) streaming DSP.
//!
//! 1. **Beat-Sync Auto-Cut & Transient Snap** ([`detect_beats_and_bpm`]):
//!    Spectral-flux + log-energy onset detector and autocorrelation BPM estimator returning
//!    beat markers, downbeats, drop intensity, auto-cut points, and speed-ramp snap points.
//! 2. **Broadcast Audio Mastering Rack + Auto-Ducking** ([`AudioMasteringRack`], [`AutoDucker`]):
//!    Real-time streaming Voice Isolation gate, split-band De-Esser, 3-band parametric EQ,
//!    soft-knee Compressor, integrated EBU R128 / ITU-R BS.1770 loudness normalizer
//!    (`-14 LUFS` / `-16 LUFS` / `-23 LUFS`), true-peak limiter, and sidechain speech Auto-Ducking.
//! 3. **Magnetic Silence Remover ("Jump-Cut Turbo")** ([`detect_speech_segments`]):
//!    Streaming RMS + zero-crossing silence detector with hysteresis, configurable dB threshold,
//!    minimum silence duration, and breath-padding, plus click-free crossfade jump-cut assembly.
//! 4. **Multi-Cam Audio Waveform Auto-Sync** ([`find_multicam_sync_offset_samples`], [`sync_multicam_angles`]):
//!    Coarse FFT envelope cross-correlation + fine sample-accurate refinement for 2–4 camera
//!    angles, plus live `1/2/3/4` angle-switch event tracking.

use std::f64::consts::PI;

use crate::biquad::{Biquad, Coeffs, FilterType};
use crate::fft::Fft;
use crate::loudness::{LoudnessMeter, normalize_gain_db};
use crate::{block_len, db_to_gain, flush, flush32};

// ============================================================================
// Shared DSP helpers
// ============================================================================

#[inline]
fn lin_to_db(x: f32) -> f32 {
    if x <= 1e-10 { -200.0 } else { 20.0 * x.log10() }
}

#[inline]
fn time_coeff(ms: f32, sample_rate: f64) -> f32 {
    let tau = (ms.max(0.05) as f64) * 1e-3 * sample_rate.max(1.0);
    (-1.0 / tau).exp() as f32
}

#[inline]
fn safe_sample(v: f32) -> f32 {
    if v.is_finite() { v } else { 0.0 }
}

#[inline]
fn sanitize_sr(sr: f64) -> f64 {
    if sr.is_finite() { sr.clamp(8_000.0, 384_000.0) } else { 48_000.0 }
}

// ============================================================================
// 1. Beat-Sync Auto-Cut & Transient Snap
// ============================================================================

/// Configuration for [`detect_beats_and_bpm`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BeatSyncConfig {
    pub sample_rate: f64,
    pub min_bpm: f64,
    pub max_bpm: f64,
    /// Adaptive peak-picking multiplier over local rolling mean (higher = fewer, stronger beats).
    pub sensitivity: f32,
    /// Beats per measure for downbeat tagging (typically 4).
    pub beats_per_bar: usize,
    /// Analysis hop in samples (512 @ 48 kHz ≈ 10.67 ms).
    pub hop_size: usize,
}

impl Default for BeatSyncConfig {
    fn default() -> Self {
        Self {
            sample_rate: 48_000.0,
            min_bpm: 60.0,
            max_bpm: 200.0,
            sensitivity: 1.35,
            beats_per_bar: 4,
            hop_size: 512,
        }
    }
}

/// A detected musical beat or strong transient.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BeatMarker {
    pub time_sec: f64,
    pub sample_index: usize,
    /// Normalized transient strength in `0.0..=1.0`.
    pub strength: f32,
    pub is_downbeat: bool,
    pub is_drop: bool,
}

/// Suggested speed-ramp curve around a high-impact beat or drop.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SpeedRampPoint {
    pub time_sec: f64,
    pub pre_speed: f32,
    pub hit_speed: f32,
    pub post_speed: f32,
    pub duration_sec: f64,
}

/// Complete beat, tempo, and auto-cut analysis result.
#[derive(Clone, Debug, PartialEq)]
pub struct BeatSyncAnalysis {
    pub bpm: f64,
    /// Autocorrelation tempo confidence in `0.0..=1.0`.
    pub confidence: f32,
    pub beats: Vec<BeatMarker>,
    pub downbeats: Vec<f64>,
    pub cut_points_sec: Vec<f64>,
    pub speed_ramps: Vec<SpeedRampPoint>,
    /// Peak drop intensity in `0.0..=1.0`.
    pub drop_intensity: f32,
}

/// Detect beats, BPM, downbeats, drops, auto-cut points, and speed-ramp targets from mono audio.
pub fn detect_beats_and_bpm(mono: &[f32], cfg: &BeatSyncConfig) -> BeatSyncAnalysis {
    detect_beats_and_bpm_planar(&[mono], cfg)
}

/// Detect beats and BPM directly from planar channels without copying full audio to a mono buffer.
pub fn detect_beats_and_bpm_planar(channels: &[&[f32]], cfg: &BeatSyncConfig) -> BeatSyncAnalysis {
    let n = channels.iter().map(|c| c.len()).min().unwrap_or(0);
    let sr = sanitize_sr(cfg.sample_rate);
    let hop = cfg.hop_size.clamp(128, 2048);
    let win = (hop * 2).next_power_of_two().clamp(512, 2048);

    if n < win || channels.is_empty() {
        return BeatSyncAnalysis {
            bpm: 0.0,
            confidence: 0.0,
            beats: Vec::new(),
            downbeats: Vec::new(),
            cut_points_sec: Vec::new(),
            speed_ramps: Vec::new(),
            drop_intensity: 0.0,
        };
    }

    let (onset_env, frame_energy) = compute_onset_envelope(channels, n, win, hop);
    let fps = sr / hop as f64;
    let (bpm, confidence) = estimate_bpm_autocorr(&onset_env, fps, cfg.min_bpm, cfg.max_bpm);
    let beats = pick_beat_markers(&onset_env, &frame_energy, cfg, bpm, hop, sr);
    build_beat_analysis(bpm, confidence, beats)
}

/// Snap an arbitrary timeline timestamp to the nearest beat within `max_snap_sec`.
pub fn snap_time_to_nearest_beat(time_sec: f64, analysis: &BeatSyncAnalysis, max_snap_sec: f64) -> f64 {
    if analysis.beats.is_empty() || !max_snap_sec.is_finite() || max_snap_sec <= 0.0 {
        return time_sec;
    }
    let mut best_time = time_sec;
    let mut best_dist = max_snap_sec;
    for b in &analysis.beats {
        let d = (b.time_sec - time_sec).abs();
        if d <= best_dist {
            best_dist = d;
            best_time = b.time_sec;
        }
    }
    best_time
}

fn compute_onset_envelope(channels: &[&[f32]], n: usize, win: usize, hop: usize) -> (Vec<f32>, Vec<f32>) {
    let frames = (n - win) / hop + 1;
    let half = win / 2 + 1;
    let fft = Fft::new(win);
    let hann: Vec<f32> = (0..win)
        .map(|i| (0.5 - 0.5 * (2.0 * PI * i as f64 / win as f64).cos()) as f32)
        .collect();
    let inv_ch = 1.0 / (channels.len().max(1) as f32);

    let mut re = vec![0.0f32; win];
    let mut im = vec![0.0f32; win];
    let mut prev_mag = vec![0.0f32; half];
    let mut onset_env = Vec::with_capacity(frames);
    let mut frame_energy = Vec::with_capacity(frames);
    let mut prev_log_e = 0.0f32;

    for f in 0..frames {
        let base = f * hop;
        let mut e_sum = 0.0f32;
        for i in 0..win {
            let mut s = 0.0f32;
            for ch in channels {
                s += safe_sample(ch[base + i]);
            }
            s *= inv_ch;
            e_sum += s * s;
            re[i] = s * hann[i];
            im[i] = 0.0;
        }
        fft.forward(&mut re, &mut im);

        let mut flux = 0.0f32;
        for k in 1..half {
            let mag = (re[k] * re[k] + im[k] * im[k]).sqrt();
            let log_mag = (1.0 + 10.0 * mag).ln();
            let diff = log_mag - prev_mag[k];
            if diff > 0.0 {
                flux += diff;
            }
            prev_mag[k] = log_mag;
        }

        let rms = (e_sum / win as f32).sqrt();
        let log_e = (1.0 + 100.0 * rms).ln();
        let e_flux = (log_e - prev_log_e).max(0.0);
        prev_log_e = log_e;

        onset_env.push(flux / (half as f32) + 0.65 * e_flux);
        frame_energy.push(rms);
    }

    (onset_env, frame_energy)
}

fn estimate_bpm_autocorr(onset: &[f32], fps: f64, min_bpm: f64, max_bpm: f64) -> (f64, f32) {
    let min_b = min_bpm.clamp(40.0, 240.0);
    let max_b = max_bpm.clamp(min_b + 5.0, 280.0);
    let min_lag = ((60.0 * fps) / max_b).floor().max(2.0) as usize;
    let max_lag = ((60.0 * fps) / min_b).ceil() as usize;
    if onset.len() <= min_lag + 2 {
        return (0.0, 0.0);
    }
    let max_lag = max_lag.min(onset.len() / 2);
    if max_lag <= min_lag {
        return (0.0, 0.0);
    }

    let mean: f64 = onset.iter().map(|&v| v as f64).sum::<f64>() / onset.len() as f64;
    let centered: Vec<f64> = onset.iter().map(|&v| v as f64 - mean).collect();
    let var_sum: f64 = centered.iter().map(|&v| v * v).sum();
    if var_sum <= 1e-12 {
        return (0.0, 0.0);
    }

    let mut scores = vec![0.0f64; max_lag + 1];
    let mut best_lag = min_lag;
    let mut best_score = f64::NEG_INFINITY;
    let mut best_raw = 0.0f64;

    for lag in min_lag..=max_lag {
        let count = centered.len() - lag;
        let mut acc = 0.0f64;
        for i in 0..count {
            acc += centered[i] * centered[i + lag];
        }
        let norm = (acc / var_sum).max(0.0);
        let bpm = 60.0 * fps / lag as f64;
        // Gentle perceptual weighting centered around 120 BPM to discourage half/double-time errors.
        let oct = (bpm / 120.0).log2();
        let prior = (-0.5 * (oct / 0.85).powi(2)).exp();
        let weighted = norm * (0.65 + 0.35 * prior);
        scores[lag] = weighted;
        if weighted > best_score {
            best_score = weighted;
            best_lag = lag;
            best_raw = norm;
        }
    }

    // Parabolic refinement around best_lag.
    let refined_lag = if best_lag > min_lag && best_lag < max_lag {
        let a = scores[best_lag - 1];
        let b = scores[best_lag];
        let c = scores[best_lag + 1];
        let denom = a - 2.0 * b + c;
        if denom.abs() > 1e-12 {
            let delta = (0.5 * (a - c) / denom).clamp(-0.5, 0.5);
            best_lag as f64 + delta
        } else {
            best_lag as f64
        }
    } else {
        best_lag as f64
    };

    let bpm = (60.0 * fps / refined_lag).clamp(min_b, max_b);
    let confidence = best_raw.clamp(0.0, 1.0) as f32;
    (bpm, confidence)
}

fn pick_beat_markers(
    onset: &[f32],
    energy: &[f32],
    cfg: &BeatSyncConfig,
    bpm: f64,
    hop: usize,
    sr: f64,
) -> Vec<BeatMarker> {
    if onset.len() < 3 {
        return Vec::new();
    }
    let max_onset = onset.iter().copied().fold(0.0f32, f32::max);
    if max_onset <= 1e-5 {
        return Vec::new();
    }

    let fps = sr / hop as f64;
    let est_period = if bpm > 1.0 { (60.0 * fps / bpm).round() as usize } else { (fps * 0.45) as usize };
    let min_gap = ((est_period as f64) * 0.55).round().max(2.0) as usize;
    let sens = cfg.sensitivity.clamp(0.8, 4.0);
    let half_win = (fps * 0.35).round().clamp(4.0, 32.0) as usize;
    let mut prefix = Vec::with_capacity(onset.len() + 1);
    prefix.push(0.0f64);
    for &v in onset {
        prefix.push(prefix[prefix.len() - 1] + v as f64);
    }

    let mut e_prefix = Vec::with_capacity(energy.len() + 1);
    e_prefix.push(0.0f64);
    for &v in energy {
        e_prefix.push(e_prefix[e_prefix.len() - 1] + v as f64);
    }

    let global_mean = prefix[onset.len()] / onset.len() as f64;
    let mut raw_peaks: Vec<(usize, f32, bool)> = Vec::new();
    let mut last_idx: Option<usize> = None;

    for i in 1..(onset.len() - 1) {
        let cur = onset[i];
        if cur < onset[i - 1] || cur <= onset[i + 1] {
            continue;
        }
        let lo = i.saturating_sub(half_win);
        let hi = (i + half_win + 1).min(onset.len());
        let local_mean = (prefix[hi] - prefix[lo]) / (hi - lo).max(1) as f64;
        let thresh = (local_mean * sens as f64).max(global_mean * 1.15).max(max_onset as f64 * 0.12);
        if (cur as f64) < thresh {
            continue;
        }
        if let Some(prev) = last_idx
            && i.saturating_sub(prev) < min_gap
        {
            if let Some(last) = raw_peaks.last_mut()
                && cur > last.1
            {
                let is_drop = detect_local_drop(i, energy, &e_prefix, half_win);
                *last = (i, cur, is_drop);
                last_idx = Some(i);
            }
            continue;
        }
        let is_drop = detect_local_drop(i, energy, &e_prefix, half_win);
        raw_peaks.push((i, cur, is_drop));
        last_idx = Some(i);
    }

    let bpb = cfg.beats_per_bar.max(1);
    let mut markers = Vec::with_capacity(raw_peaks.len());
    for (idx, (frame_idx, val, is_drop)) in raw_peaks.into_iter().enumerate() {
        let sample_index = frame_idx * hop;
        let time_sec = sample_index as f64 / sr;
        let strength = (val / max_onset).clamp(0.0, 1.0);
        markers.push(BeatMarker {
            time_sec,
            sample_index,
            strength,
            is_downbeat: idx % bpb == 0,
            is_drop,
        });
    }
    markers
}

fn detect_local_drop(i: usize, energy: &[f32], e_prefix: &[f64], half_win: usize) -> bool {
    let pre_lo = i.saturating_sub(half_win * 2);
    let pre_hi = i.max(pre_lo + 1);
    let post_hi = (i + half_win).min(energy.len());
    if post_hi <= i {
        return false;
    }
    let pre_mean = (e_prefix[pre_hi] - e_prefix[pre_lo]) / (pre_hi - pre_lo).max(1) as f64;
    let post_mean = (e_prefix[post_hi] - e_prefix[i]) / (post_hi - i).max(1) as f64;
    post_mean > pre_mean * 1.75 && post_mean > 0.08
}

fn build_beat_analysis(bpm: f64, confidence: f32, beats: Vec<BeatMarker>) -> BeatSyncAnalysis {
    let mut downbeats = Vec::new();
    let mut cut_points_sec = Vec::new();
    let mut speed_ramps = Vec::new();
    let mut drop_intensity = 0.0f32;

    for b in &beats {
        if b.is_downbeat {
            downbeats.push(b.time_sec);
        }
        if b.is_downbeat || b.is_drop || b.strength >= 0.65 {
            cut_points_sec.push(b.time_sec);
        }
        if b.is_drop || (b.is_downbeat && b.strength >= 0.78) {
            drop_intensity = drop_intensity.max(b.strength);
            speed_ramps.push(SpeedRampPoint {
                time_sec: b.time_sec,
                pre_speed: 0.45,
                hit_speed: if b.is_drop { 2.4 } else { 1.75 },
                post_speed: 1.0,
                duration_sec: 0.35,
            });
        }
    }

    BeatSyncAnalysis {
        bpm,
        confidence,
        beats,
        downbeats,
        cut_points_sec,
        speed_ramps,
        drop_intensity,
    }
}

// ============================================================================
// 2. Broadcast Audio Mastering Rack + Auto-Ducking
// ============================================================================

/// Parameters for [`AudioMasteringRack`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MasteringConfig {
    pub voice_isolation_enabled: bool,
    pub noise_gate_db: f32,
    /// `0.0..=1.0` attenuation depth on non-voice background noise.
    pub voice_isolation_strength: f32,
    pub deesser_enabled: bool,
    pub deesser_freq_hz: f64,
    pub deesser_threshold_db: f32,
    pub deesser_reduction_db: f32,
    pub eq_low_db: f64,
    pub eq_mid_db: f64,
    pub eq_high_db: f64,
    pub comp_threshold_db: f32,
    pub comp_ratio: f32,
    pub comp_knee_db: f32,
    pub comp_attack_ms: f32,
    pub comp_release_ms: f32,
    pub comp_makeup_db: f32,
    /// Target integrated loudness in LUFS (`-14.0` YouTube/Streaming, `-16.0` Podcast, `-23.0` EBU R128).
    pub target_lufs: f64,
    /// Soft brickwall true-peak ceiling in dBTP (typically `-1.0`).
    pub true_peak_ceiling_dbtp: f64,
}

impl Default for MasteringConfig {
    fn default() -> Self {
        Self::youtube_minus_14()
    }
}

impl MasteringConfig {
    pub fn youtube_minus_14() -> Self {
        Self {
            voice_isolation_enabled: true,
            noise_gate_db: -42.0,
            voice_isolation_strength: 0.65,
            deesser_enabled: true,
            deesser_freq_hz: 6_500.0,
            deesser_threshold_db: -18.0,
            deesser_reduction_db: 6.0,
            eq_low_db: 1.5,
            eq_mid_db: 2.0,
            eq_high_db: 1.0,
            comp_threshold_db: -16.0,
            comp_ratio: 3.0,
            comp_knee_db: 6.0,
            comp_attack_ms: 8.0,
            comp_release_ms: 120.0,
            comp_makeup_db: 2.0,
            target_lufs: -14.0,
            true_peak_ceiling_dbtp: -1.0,
        }
    }

    pub fn podcast_minus_16() -> Self {
        Self { target_lufs: -16.0, eq_mid_db: 2.5, voice_isolation_strength: 0.75, ..Self::youtube_minus_14() }
    }

    pub fn broadcast_minus_23() -> Self {
        Self { target_lufs: -23.0, comp_ratio: 2.5, comp_makeup_db: 1.0, ..Self::youtube_minus_14() }
    }
}

/// Summary produced after offline/batch mastering with integrated LUFS normalization.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MasteringReport {
    pub input_lufs: f64,
    pub output_lufs: f64,
    pub applied_normalize_db: f64,
    pub max_gain_reduction_db: f32,
    pub output_true_peak_dbtp: f64,
}

/// Sidechain Auto-Ducking configuration.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AutoDuckConfig {
    /// Speech detection threshold in dBFS.
    pub threshold_db: f32,
    /// Attenuation applied to music bed while speech is active (negative dB, e.g. `-12.0`).
    pub duck_amount_db: f32,
    pub attack_ms: f32,
    pub hold_ms: f32,
    pub release_ms: f32,
}

impl Default for AutoDuckConfig {
    fn default() -> Self {
        Self {
            threshold_db: -30.0,
            duck_amount_db: -12.0,
            attack_ms: 25.0,
            hold_ms: 180.0,
            release_ms: 350.0,
        }
    }
}

/// Real-time streaming sidechain Auto-Ducker (zero allocations in `process_sidechain`).
#[derive(Clone, Debug)]
pub struct AutoDucker {
    sample_rate: f64,
    cfg: AutoDuckConfig,
    env: f32,
    gain: f32,
    hold_counter: usize,
    hold_samples: usize,
    env_attack: f32,
    env_release: f32,
    gain_attack: f32,
    gain_release: f32,
}

impl AutoDucker {
    pub fn new(sample_rate: f64, cfg: AutoDuckConfig) -> Self {
        let sr = sanitize_sr(sample_rate);
        let mut d = Self {
            sample_rate: sr,
            cfg,
            env: 0.0,
            gain: 1.0,
            hold_counter: 0,
            hold_samples: 0,
            env_attack: 0.0,
            env_release: 0.0,
            gain_attack: 0.0,
            gain_release: 0.0,
        };
        d.update_coeffs();
        d
    }

    pub fn set_config(&mut self, cfg: AutoDuckConfig) {
        self.cfg = cfg;
        self.update_coeffs();
    }

    pub fn reset(&mut self) {
        self.env = 0.0;
        self.gain = 1.0;
        self.hold_counter = 0;
    }

    fn update_coeffs(&mut self) {
        self.hold_samples = ((self.cfg.hold_ms.max(0.0) as f64) * 1e-3 * self.sample_rate).round() as usize;
        self.env_attack = time_coeff(5.0, self.sample_rate);
        self.env_release = time_coeff(40.0, self.sample_rate);
        self.gain_attack = time_coeff(self.cfg.attack_ms, self.sample_rate);
        self.gain_release = time_coeff(self.cfg.release_ms, self.sample_rate);
    }

    /// Attenuate `music` channels smoothly whenever `speech_sidechain` exceeds `threshold_db`.
    /// Returns the peak attenuation applied in dB (positive number, e.g. `12.0` means `-12 dB`).
    pub fn process_sidechain(&mut self, music: &mut [&mut [f32]], speech_sidechain: &[&[f32]]) -> f32 {
        let n_music = block_len(music);
        let n_sc = speech_sidechain.iter().map(|c| c.len()).min().unwrap_or(0);
        let n = n_music.min(n_sc);
        if n == 0 {
            return 0.0;
        }
        let thr_lin = db_to_gain(self.cfg.threshold_db.clamp(-80.0, 0.0));
        let duck_lin = db_to_gain(self.cfg.duck_amount_db.clamp(-48.0, 0.0));
        let sc_ch = speech_sidechain.len().max(1) as f32;
        let mut min_gain = 1.0f32;

        for i in 0..n {
            let mut sc_abs = 0.0f32;
            for ch in speech_sidechain {
                sc_abs += safe_sample(ch[i]).abs();
            }
            sc_abs /= sc_ch;
            let c_env = if sc_abs > self.env { self.env_attack } else { self.env_release };
            self.env = flush32(c_env * self.env + (1.0 - c_env) * sc_abs);

            let target_gain = if self.env >= thr_lin {
                self.hold_counter = self.hold_samples;
                duck_lin
            } else if self.hold_counter > 0 {
                self.hold_counter -= 1;
                duck_lin
            } else {
                1.0
            };

            let c_gain = if target_gain < self.gain { self.gain_attack } else { self.gain_release };
            self.gain = flush32(c_gain * self.gain + (1.0 - c_gain) * target_gain);
            if self.gain < min_gain {
                min_gain = self.gain;
            }
            for ch in music.iter_mut() {
                ch[i] = safe_sample(ch[i]) * self.gain;
            }
        }
        (-lin_to_db(min_gain)).max(0.0)
    }
}

#[derive(Clone, Copy)]
struct StripRates {
    env_fast: f32,
    env_slow: f32,
    gate_att: f32,
    gate_rel: f32,
}

#[derive(Clone, Debug)]
struct ChannelStripState {
    hpf: Biquad,
    voice_bp: Biquad,
    deess_bp: Biquad,
    eq_low: Biquad,
    eq_mid: Biquad,
    eq_high: Biquad,
    voice_env: f32,
    wide_env: f32,
    gate_gain: f32,
    deess_env: f32,
}

impl Default for ChannelStripState {
    fn default() -> Self {
        Self {
            hpf: Biquad::new(),
            voice_bp: Biquad::new(),
            deess_bp: Biquad::new(),
            eq_low: Biquad::new(),
            eq_mid: Biquad::new(),
            eq_high: Biquad::new(),
            voice_env: 0.0,
            wide_env: 0.0,
            gate_gain: 1.0,
            deess_env: 0.0,
        }
    }
}

/// Real-time streaming Broadcast Audio Mastering Rack.
///
/// Pre-allocates all channel filter states and EBU R128 loudness meter at construction so
/// [`AudioMasteringRack::process_block`] performs zero heap allocations.
#[derive(Clone, Debug)]
pub struct AudioMasteringRack {
    sample_rate: f64,
    channels: usize,
    cfg: MasteringConfig,
    strips: Vec<ChannelStripState>,
    hpf_c: Coeffs,
    voice_bp_c: Coeffs,
    deess_bp_c: Coeffs,
    eq_low_c: Coeffs,
    eq_mid_c: Coeffs,
    eq_high_c: Coeffs,
    comp_env: f32,
    comp_attack: f32,
    comp_release: f32,
    meter: LoudnessMeter,
    ducker: AutoDucker,
    max_gr_db: f32,
}

impl AudioMasteringRack {
    pub fn new(sample_rate: f64, channels: usize, cfg: MasteringConfig) -> Self {
        let sr = sanitize_sr(sample_rate);
        let ch = channels.max(1);
        let mut rack = Self {
            sample_rate: sr,
            channels: ch,
            cfg,
            strips: vec![ChannelStripState::default(); ch],
            hpf_c: Coeffs::IDENTITY,
            voice_bp_c: Coeffs::IDENTITY,
            deess_bp_c: Coeffs::IDENTITY,
            eq_low_c: Coeffs::IDENTITY,
            eq_mid_c: Coeffs::IDENTITY,
            eq_high_c: Coeffs::IDENTITY,
            comp_env: 0.0,
            comp_attack: 0.0,
            comp_release: 0.0,
            meter: LoudnessMeter::new(sr, ch),
            ducker: AutoDucker::new(sr, AutoDuckConfig::default()),
            max_gr_db: 0.0,
        };
        rack.rebuild_coeffs();
        rack
    }

    pub fn set_config(&mut self, cfg: MasteringConfig) {
        self.cfg = cfg;
        self.rebuild_coeffs();
    }

    pub fn set_duck_config(&mut self, duck_cfg: AutoDuckConfig) {
        self.ducker.set_config(duck_cfg);
    }

    pub fn reset(&mut self) {
        for s in &mut self.strips {
            *s = ChannelStripState::default();
        }
        self.comp_env = 0.0;
        self.max_gr_db = 0.0;
        self.meter.reset();
        self.ducker.reset();
    }

    fn rebuild_coeffs(&mut self) {
        let sr = self.sample_rate;
        let q_shelf = std::f64::consts::FRAC_1_SQRT_2;
        self.hpf_c = Coeffs::design(FilterType::HighPass, sr, 80.0, q_shelf, 0.0);
        self.voice_bp_c = Coeffs::design(FilterType::BandPass, sr, 1_100.0, 0.7, 0.0);
        self.deess_bp_c = Coeffs::design(
            FilterType::BandPass,
            sr,
            self.cfg.deesser_freq_hz.clamp(3_000.0, 12_000.0),
            2.0,
            0.0,
        );
        self.eq_low_c = Coeffs::design(FilterType::LowShelf, sr, 100.0, q_shelf, self.cfg.eq_low_db.clamp(-18.0, 18.0));
        self.eq_mid_c = Coeffs::design(FilterType::Peaking, sr, 2_800.0, 1.1, self.cfg.eq_mid_db.clamp(-18.0, 18.0));
        self.eq_high_c = Coeffs::design(FilterType::HighShelf, sr, 10_000.0, q_shelf, self.cfg.eq_high_db.clamp(-18.0, 18.0));
        self.comp_attack = time_coeff(self.cfg.comp_attack_ms, sr);
        self.comp_release = time_coeff(self.cfg.comp_release_ms, sr);
    }

    /// Real-time zero-allocation streaming block processor:
    /// Voice Isolation -> Split-band De-Esser -> 3-Band EQ -> Soft-Knee Compressor -> BS.1770 Meter.
    pub fn process_block(&mut self, channels: &mut [&mut [f32]]) {
        let n = block_len(channels);
        let active_ch = channels.len().min(self.channels);
        if n == 0 || active_ch == 0 {
            return;
        }
        let makeup = db_to_gain(self.cfg.comp_makeup_db.clamp(-12.0, 24.0));
        let rates = StripRates {
            env_fast: time_coeff(4.0, self.sample_rate),
            env_slow: time_coeff(45.0, self.sample_rate),
            gate_att: time_coeff(6.0, self.sample_rate),
            gate_rel: time_coeff(80.0, self.sample_rate),
        };

        for i in 0..n {
            let mut linked_peak = 0.0f32;
            for ch in 0..active_ch {
                let raw = safe_sample(channels[ch][i]);
                let x = self.process_channel_strip(ch, raw, rates);
                channels[ch][i] = x;
                let a = x.abs();
                if a > linked_peak {
                    linked_peak = a;
                }
            }
            let comp_gain = self.tick_compressor(linked_peak) * makeup;
            for ch in 0..active_ch {
                channels[ch][i] = flush32(channels[ch][i] * comp_gain);
            }
        }

        // Feed loudness meter without heap allocation by passing up to 8 channel slices on stack.
        let mut ro: [&[f32]; 8] = [&[]; 8];
        let count = active_ch.min(8);
        for ch in 0..count {
            ro[ch] = &channels[ch][..n];
        }
        self.meter.process(&ro[..count]);
    }

    fn process_channel_strip(&mut self, ch: usize, raw: f32, rates: StripRates) -> f32 {
        let s = &mut self.strips[ch];
        let mut x = raw as f64;

        // 1. Voice Isolation & Spectral Gate De-Noise
        if self.cfg.voice_isolation_enabled {
            x = s.hpf.tick(&self.hpf_c, x);
            let voiced = s.voice_bp.tick(&self.voice_bp_c, x).abs() as f32;
            let wide = x.abs() as f32;
            s.voice_env = flush32(rates.env_fast * s.voice_env + (1.0 - rates.env_fast) * voiced);
            s.wide_env = flush32(rates.env_slow * s.wide_env + (1.0 - rates.env_slow) * wide);

            let level_db = lin_to_db(s.wide_env);
            let thr = self.cfg.noise_gate_db.clamp(-80.0, -6.0);
            let ratio = (s.voice_env / (s.wide_env + 1e-6)).clamp(0.0, 1.0);
            let strength = self.cfg.voice_isolation_strength.clamp(0.0, 1.0);
            let floor = 1.0 - 0.92 * strength;

            let target_gate = if level_db >= thr {
                (0.35 + 0.65 * ratio).clamp(floor, 1.0)
            } else {
                let below = (thr - level_db).clamp(0.0, 24.0) / 24.0;
                (1.0 - below * strength).clamp(floor, 1.0)
            };
            let cg = if target_gate > s.gate_gain { rates.gate_att } else { rates.gate_rel };
            s.gate_gain = flush32(cg * s.gate_gain + (1.0 - cg) * target_gate);
            x *= s.gate_gain as f64;
        }

        // 2. Split-band De-Esser
        if self.cfg.deesser_enabled {
            let sib = s.deess_bp.tick(&self.deess_bp_c, x);
            let sib_abs = sib.abs() as f32;
            s.deess_env = flush32(rates.env_fast * s.deess_env + (1.0 - rates.env_fast) * sib_abs);
            let sib_db = lin_to_db(s.deess_env);
            let excess = (sib_db - self.cfg.deesser_threshold_db).max(0.0);
            if excess > 0.0 {
                let max_red = self.cfg.deesser_reduction_db.clamp(0.0, 18.0);
                let red_db = (excess * 0.65).min(max_red);
                let g = db_to_gain(-red_db) as f64;
                x -= sib * (1.0 - g);
            }
        }

        // 3. 3-Band Parametric EQ
        x = s.eq_low.tick(&self.eq_low_c, x);
        x = s.eq_mid.tick(&self.eq_mid_c, x);
        x = s.eq_high.tick(&self.eq_high_c, x);
        flush(x) as f32
    }

    fn tick_compressor(&mut self, peak: f32) -> f32 {
        let coeff = if peak > self.comp_env { self.comp_attack } else { self.comp_release };
        self.comp_env = flush32(coeff * self.comp_env + (1.0 - coeff) * peak);
        let in_db = lin_to_db(self.comp_env);
        let thr = self.cfg.comp_threshold_db.clamp(-60.0, 0.0);
        let ratio = self.cfg.comp_ratio.clamp(1.0, 20.0);
        let knee = self.cfg.comp_knee_db.clamp(0.0, 24.0);
        let half_knee = knee * 0.5;
        let over = in_db - thr;

        let gr_db = if knee > 1e-3 && over > -half_knee && over < half_knee {
            let x = over + half_knee;
            ((1.0 / ratio - 1.0) * x * x) / (2.0 * knee)
        } else if over >= half_knee {
            over * (1.0 / ratio - 1.0)
        } else {
            0.0
        };
        let red = (-gr_db).max(0.0);
        if red > self.max_gr_db {
            self.max_gr_db = red;
        }
        db_to_gain(gr_db)
    }

    /// Run sidechain auto-ducking on a music bed using speech as sidechain.
    pub fn process_auto_duck(&mut self, music: &mut [&mut [f32]], speech_sidechain: &[&[f32]]) -> f32 {
        self.ducker.process_sidechain(music, speech_sidechain)
    }

    /// Current integrated BS.1770 loudness in LUFS measured so far.
    pub fn integrated_lufs(&self) -> f64 {
        self.meter.integrated()
    }

    /// Full broadcast mastering pass:
    /// 1) Measure input LUFS, 2) Run real-time rack in blocks, 3) Normalize integrated LUFS to
    /// `cfg.target_lufs` with soft brickwall true-peak limiting at `cfg.true_peak_ceiling_dbtp`,
    /// 4) Verify final loudness & true peak.
    pub fn master_planar(&mut self, channels: &mut [&mut [f32]]) -> MasteringReport {
        let n = block_len(channels);
        let active_ch = channels.len().min(self.channels);
        if n == 0 || active_ch == 0 {
            return MasteringReport {
                input_lufs: f64::NEG_INFINITY,
                output_lufs: f64::NEG_INFINITY,
                applied_normalize_db: 0.0,
                max_gain_reduction_db: 0.0,
                output_true_peak_dbtp: f64::NEG_INFINITY,
            };
        }

        // Measure pre-mastering integrated LUFS.
        let mut pre_meter = LoudnessMeter::new(self.sample_rate, active_ch);
        {
            let ro: Vec<&[f32]> = channels.iter().take(active_ch).map(|c| &c[..n]).collect();
            pre_meter.process(&ro);
        }
        let input_lufs = pre_meter.integrated();

        // Process through the rack in streaming 1024-sample chunks (zero extra audio buffers).
        self.reset();
        let mut offset = 0;
        let block = 1024;
        while offset < n {
            let end = (offset + block).min(n);
            let mut slice_ptrs: Vec<&mut [f32]> = channels.iter_mut().take(active_ch).map(|c| &mut c[offset..end]).collect();
            self.process_block(&mut slice_ptrs);
            offset = end;
        }

        // Compute EBU R128 loudness normalization gain.
        let post_rack_lufs = self.meter.integrated();
        let gain_db = normalize_gain_db(post_rack_lufs, self.cfg.target_lufs).clamp(-24.0, 24.0);
        let norm_lin = db_to_gain(gain_db as f32);
        let ceiling_lin = db_to_gain(self.cfg.true_peak_ceiling_dbtp.clamp(-6.0, -0.1) as f32);

        // Apply loudness gain + smooth tanh soft-ceiling limiter so true peaks never clip.
        for ch in channels.iter_mut().take(active_ch) {
            for sample in &mut ch[..n] {
                let v = *sample * norm_lin;
                *sample = soft_limit(v, ceiling_lin);
            }
        }

        // Measure final output loudness and true peak.
        let mut post_meter = LoudnessMeter::new(self.sample_rate, active_ch);
        {
            let ro: Vec<&[f32]> = channels.iter().take(active_ch).map(|c| &c[..n]).collect();
            post_meter.process(&ro);
        }
        let summary = post_meter.summary();

        MasteringReport {
            input_lufs,
            output_lufs: summary.integrated_lufs,
            applied_normalize_db: gain_db,
            max_gain_reduction_db: self.max_gr_db,
            output_true_peak_dbtp: summary.true_peak_dbtp,
        }
    }
}

#[inline]
fn soft_limit(x: f32, ceiling: f32) -> f32 {
    let c = ceiling.max(1e-4);
    let knee = c * 0.85;
    let a = x.abs();
    if a <= knee {
        return x;
    }
    let headroom = (c - knee).max(1e-4);
    let shaped = knee + headroom * ((a - knee) / headroom).tanh();
    x.signum() * shaped.min(c)
}

// ============================================================================
// 3. Magnetic Silence Remover ("Jump-Cut Turbo")
// ============================================================================

/// Parameters for [`detect_speech_segments`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SilenceRemoveConfig {
    pub sample_rate: f64,
    /// RMS threshold below which audio is considered silence (e.g. `-36.0` dBFS).
    pub threshold_db: f32,
    /// Minimum contiguous silence duration to cut out, in milliseconds.
    pub min_silence_ms: f64,
    /// Minimum speech island duration to keep, in milliseconds.
    pub min_speech_ms: f64,
    /// Padding added before and after each kept speech segment to preserve natural breaths.
    pub breath_padding_ms: f64,
    /// Analysis frame step in milliseconds (default 10 ms).
    pub frame_ms: f64,
}

impl Default for SilenceRemoveConfig {
    fn default() -> Self {
        Self {
            sample_rate: 48_000.0,
            threshold_db: -36.0,
            min_silence_ms: 350.0,
            min_speech_ms: 120.0,
            breath_padding_ms: 60.0,
            frame_ms: 10.0,
        }
    }
}

/// A clean speech keep-range ready for magnetic ripple-cut.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SpeechSegment {
    pub start_sample: usize,
    pub end_sample: usize,
    pub start_sec: f64,
    pub end_sec: f64,
    pub peak_db: f32,
}

/// Complete jump-cut silence removal plan.
#[derive(Clone, Debug, PartialEq)]
pub struct SilenceRemovalPlan {
    pub keep_segments: Vec<SpeechSegment>,
    pub removed_ranges_sec: Vec<(f64, f64)>,
    pub total_input_sec: f64,
    pub total_kept_sec: f64,
    pub saved_sec: f64,
}

/// Streaming O(N) RMS + zero-crossing silence detector returning clean keep-ranges.
pub fn detect_speech_segments(channels: &[&[f32]], cfg: &SilenceRemoveConfig) -> SilenceRemovalPlan {
    let n = channels.iter().map(|c| c.len()).min().unwrap_or(0);
    let sr = sanitize_sr(cfg.sample_rate);
    let total_input_sec = n as f64 / sr;
    if n == 0 || channels.is_empty() {
        return SilenceRemovalPlan {
            keep_segments: Vec::new(),
            removed_ranges_sec: Vec::new(),
            total_input_sec,
            total_kept_sec: 0.0,
            saved_sec: 0.0,
        };
    }

    let frame_len = ((cfg.frame_ms.clamp(2.0, 50.0) * 1e-3) * sr).round().max(16.0) as usize;
    let active_frames = classify_speech_frames(channels, n, frame_len, cfg.threshold_db);
    let raw_ranges = merge_and_pad_speech_ranges(&active_frames, frame_len, n, sr, cfg);
    finalize_silence_plan(channels, raw_ranges, n, sr)
}

fn classify_speech_frames(channels: &[&[f32]], n: usize, frame_len: usize, threshold_db: f32) -> Vec<bool> {
    let n_frames = n.div_ceil(frame_len);
    let mut active = Vec::with_capacity(n_frames);
    let thr_enter = threshold_db.clamp(-80.0, -3.0);
    let thr_exit = (thr_enter - 3.0).max(-85.0);
    let inv_ch = 1.0 / channels.len().max(1) as f32;
    let mut in_speech = false;

    for f in 0..n_frames {
        let start = f * frame_len;
        let end = (start + frame_len).min(n);
        let len = (end - start).max(1);
        let mut sum_sq = 0.0f64;
        let mut zcr = 0usize;
        let mut prev_sign = false;
        for i in start..end {
            let mut s = 0.0f32;
            for ch in channels {
                s += safe_sample(ch[i]);
            }
            s *= inv_ch;
            sum_sq += (s as f64) * (s as f64);
            let sign = s >= 0.0;
            if i > start && sign != prev_sign {
                zcr += 1;
            }
            prev_sign = sign;
        }
        let rms = (sum_sq / len as f64).sqrt() as f32;
        let rms_db = lin_to_db(rms);
        let zcr_ratio = zcr as f32 / len as f32;

        // Reject ultra-high-frequency single-frame hiss spikes barely above threshold.
        let is_click_hiss = zcr_ratio > 0.65 && rms_db < thr_enter + 4.0;
        if in_speech {
            if rms_db < thr_exit {
                in_speech = false;
            }
        } else if rms_db >= thr_enter && !is_click_hiss {
            in_speech = true;
        }
        active.push(in_speech);
    }
    active
}

fn merge_and_pad_speech_ranges(
    active: &[bool],
    frame_len: usize,
    total_samples: usize,
    sr: f64,
    cfg: &SilenceRemoveConfig,
) -> Vec<(usize, usize)> {
    let min_silence_samples = ((cfg.min_silence_ms.max(0.0) * 1e-3) * sr).round() as usize;
    let min_speech_samples = ((cfg.min_speech_ms.max(0.0) * 1e-3) * sr).round() as usize;
    let pad_samples = ((cfg.breath_padding_ms.max(0.0) * 1e-3) * sr).round() as usize;

    // 1. Collect contiguous active runs in sample coordinates.
    let mut runs: Vec<(usize, usize)> = Vec::new();
    let mut run_start: Option<usize> = None;
    for (idx, &is_speech) in active.iter().enumerate() {
        if is_speech && run_start.is_none() {
            run_start = Some(idx * frame_len);
        } else if !is_speech
            && let Some(st) = run_start.take()
        {
            runs.push((st, (idx * frame_len).min(total_samples)));
        }
    }
    if let Some(st) = run_start {
        runs.push((st, total_samples));
    }

    // 2. Bridge short silences (< min_silence_samples).
    let mut bridged: Vec<(usize, usize)> = Vec::new();
    for (s, e) in runs {
        if let Some(last) = bridged.last_mut()
            && s.saturating_sub(last.1) < min_silence_samples
        {
            last.1 = e;
        } else {
            bridged.push((s, e));
        }
    }

    // 3. Filter micro-blips (< min_speech_samples), apply breath padding, and merge overlaps.
    let mut padded: Vec<(usize, usize)> = Vec::new();
    for (s, e) in bridged {
        if e.saturating_sub(s) < min_speech_samples {
            continue;
        }
        let ps = s.saturating_sub(pad_samples);
        let pe = (e + pad_samples).min(total_samples);
        if let Some(last) = padded.last_mut()
            && ps <= last.1
        {
            last.1 = last.1.max(pe);
        } else {
            padded.push((ps, pe));
        }
    }
    padded
}

fn finalize_silence_plan(
    channels: &[&[f32]],
    ranges: Vec<(usize, usize)>,
    total_samples: usize,
    sr: f64,
) -> SilenceRemovalPlan {
    let mut keep_segments = Vec::with_capacity(ranges.len());
    let mut removed_ranges_sec = Vec::new();
    let mut cursor = 0usize;
    let mut kept_samples = 0usize;

    for (start, end) in ranges {
        if start > cursor {
            removed_ranges_sec.push((cursor as f64 / sr, start as f64 / sr));
        }
        let mut peak = 0.0f32;
        for ch in channels {
            let s = start.min(ch.len());
            let e = end.min(ch.len()).max(s);
            for &v in &ch[s..e] {
                let a = safe_sample(v).abs();
                if a > peak {
                    peak = a;
                }
            }
        }
        keep_segments.push(SpeechSegment {
            start_sample: start,
            end_sample: end,
            start_sec: start as f64 / sr,
            end_sec: end as f64 / sr,
            peak_db: lin_to_db(peak),
        });
        kept_samples += end.saturating_sub(start);
        cursor = end;
    }
    if cursor < total_samples {
        removed_ranges_sec.push((cursor as f64 / sr, total_samples as f64 / sr));
    }

    let total_input_sec = total_samples as f64 / sr;
    let total_kept_sec = kept_samples as f64 / sr;
    SilenceRemovalPlan {
        keep_segments,
        removed_ranges_sec,
        total_input_sec,
        total_kept_sec,
        saved_sec: (total_input_sec - total_kept_sec).max(0.0),
    }
}

/// Assemble jump-cut planar audio from [`SilenceRemovalPlan`] with short linear crossfades so
/// cut boundaries never click.
pub fn apply_jump_cut_audio(
    channels: &[&[f32]],
    plan: &SilenceRemovalPlan,
    crossfade_samples: usize,
) -> Vec<Vec<f32>> {
    let n_ch = channels.len();
    if n_ch == 0 || plan.keep_segments.is_empty() {
        return vec![Vec::new(); n_ch];
    }
    let total_len: usize = plan.keep_segments.iter().map(|s| s.end_sample.saturating_sub(s.start_sample)).sum();
    let mut out: Vec<Vec<f32>> = (0..n_ch).map(|_| Vec::with_capacity(total_len)).collect();
    let fade = crossfade_samples.min(2048);

    for (seg_idx, seg) in plan.keep_segments.iter().enumerate() {
        let len = seg.end_sample.saturating_sub(seg.start_sample);
        if len == 0 {
            continue;
        }
        let local_fade = fade.min(len / 2);
        for (ch_idx, ch) in channels.iter().enumerate() {
            let dst = &mut out[ch_idx];
            let s = seg.start_sample.min(ch.len());
            let e = seg.end_sample.min(ch.len()).max(s);
            let src = &ch[s..e];
            let base = dst.len();
            dst.extend_from_slice(src);
            if seg_idx > 0 && local_fade > 1 {
                for k in 0..local_fade {
                    let t = k as f32 / local_fade as f32;
                    dst[base + k] *= t;
                }
            }
            if seg_idx + 1 < plan.keep_segments.len() && local_fade > 1 {
                let tail_start = dst.len().saturating_sub(local_fade);
                for k in 0..local_fade {
                    let t = 1.0 - (k as f32 / local_fade as f32);
                    dst[tail_start + k] *= t;
                }
            }
        }
    }
    out
}

// ============================================================================
// 4. Multi-Cam Audio Waveform Auto-Sync
// ============================================================================

/// Configuration for multi-camera waveform alignment.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MulticamSyncConfig {
    pub sample_rate: f64,
    /// Maximum absolute offset to search in seconds (default 15.0 s).
    pub max_offset_sec: f64,
    /// Coarse envelope decimation factor (default 64 samples).
    pub envelope_hop: usize,
}

impl Default for MulticamSyncConfig {
    fn default() -> Self {
        Self {
            sample_rate: 48_000.0,
            max_offset_sec: 15.0,
            envelope_hop: 64,
        }
    }
}

/// Sync result for one camera angle relative to reference angle 0.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AngleSyncResult {
    pub angle_index: usize,
    /// Positive means this angle starts LATER than the reference (shift it right / advance ref).
    /// Specifically: `target[i + offset_samples] ≈ reference[i]`.
    pub offset_samples: i64,
    pub offset_sec: f64,
    pub confidence: f32,
}

/// Reason a multi-cam angle switch event occurred.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AngleSwitchReason {
    ManualKey,
    ActiveSpeaker,
    BeatCut,
}

/// A live or automatic multi-cam cut event (`angle` is 1..=4, matching hotkeys `1/2/3/4`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AngleSwitchEvent {
    pub time_sec: f64,
    pub angle: u8,
    pub reason: AngleSwitchReason,
}

/// Full multi-camera alignment and switch timeline for 2–4 camera angles.
#[derive(Clone, Debug, PartialEq)]
pub struct MulticamSyncPlan {
    pub reference_angle: usize,
    pub angles: Vec<AngleSyncResult>,
    pub switch_events: Vec<AngleSwitchEvent>,
}

impl MulticamSyncPlan {
    /// Record a live `1/2/3/4` angle switch at `time_sec` (keeps switch list sorted).
    pub fn record_angle_switch(&mut self, time_sec: f64, angle_key_1_to_4: u8) -> bool {
        let max_angle = self.angles.len().clamp(1, 4) as u8;
        if !(1..=max_angle).contains(&angle_key_1_to_4) || !time_sec.is_finite() || time_sec < 0.0 {
            return false;
        }
        let ev = AngleSwitchEvent {
            time_sec,
            angle: angle_key_1_to_4,
            reason: AngleSwitchReason::ManualKey,
        };
        self.switch_events.push(ev);
        self.switch_events.sort_by(|a, b| a.time_sec.total_cmp(&b.time_sec));
        true
    }
}

/// Fast coarse-to-fine FFT cross-correlation returning `(offset_samples, confidence)`.
///
/// Convention: `target[i + offset_samples] ≈ reference[i]`.
pub fn find_multicam_sync_offset_samples(
    reference: &[f32],
    target: &[f32],
    cfg: &MulticamSyncConfig,
) -> (i64, f32) {
    if reference.len() < 128 || target.len() < 128 {
        return (0, 0.0);
    }
    let sr = sanitize_sr(cfg.sample_rate);
    let hop = cfg.envelope_hop.clamp(16, 256);
    let max_lag_samples = ((cfg.max_offset_sec.clamp(0.1, 120.0) * sr).round() as usize)
        .min(reference.len().max(target.len()));

    let env_ref = decimated_energy_envelope(reference, hop);
    let env_tgt = decimated_energy_envelope(target, hop);
    let max_env_lag = (max_lag_samples / hop).max(1);
    let (coarse_lag_frames, coarse_conf) = fft_cross_correlate_lag(&env_ref, &env_tgt, max_env_lag);
    let coarse_samples = coarse_lag_frames * (hop as i64);

    // Fine sample-accurate refinement around coarse peak.
    let refine_radius = (hop as i64) * 2;
    let (fine_lag, fine_conf) = refine_sample_offset(reference, target, coarse_samples, refine_radius);
    let confidence = fine_conf.max(coarse_conf * 0.85).clamp(0.0, 1.0);
    (fine_lag, confidence)
}

/// Align 2–4 camera angles automatically against angle 0 and seed an initial switch event.
pub fn sync_multicam_angles(angles: &[&[f32]], cfg: &MulticamSyncConfig) -> MulticamSyncPlan {
    let sr = sanitize_sr(cfg.sample_rate);
    let count = angles.len().min(4);
    let mut results = Vec::with_capacity(count);
    if count == 0 {
        return MulticamSyncPlan {
            reference_angle: 0,
            angles: results,
            switch_events: Vec::new(),
        };
    }

    results.push(AngleSyncResult {
        angle_index: 0,
        offset_samples: 0,
        offset_sec: 0.0,
        confidence: 1.0,
    });

    let reference = angles[0];
    for idx in 1..count {
        let (off, conf) = find_multicam_sync_offset_samples(reference, angles[idx], cfg);
        results.push(AngleSyncResult {
            angle_index: idx,
            offset_samples: off,
            offset_sec: off as f64 / sr,
            confidence: conf,
        });
    }

    let switch_events = vec![AngleSwitchEvent {
        time_sec: 0.0,
        angle: 1,
        reason: AngleSwitchReason::ActiveSpeaker,
    }];

    MulticamSyncPlan {
        reference_angle: 0,
        angles: results,
        switch_events,
    }
}

fn decimated_energy_envelope(samples: &[f32], hop: usize) -> Vec<f32> {
    let frames = samples.len() / hop;
    let mut env = Vec::with_capacity(frames);
    let inv = 1.0 / hop as f32;
    for f in 0..frames {
        let slice = &samples[f * hop..(f + 1) * hop];
        let mut sum = 0.0f32;
        for &v in slice {
            sum += safe_sample(v).abs();
        }
        env.push(sum * inv);
    }
    env
}

fn fft_cross_correlate_lag(a: &[f32], b: &[f32], max_lag: usize) -> (i64, f32) {
    if a.len() < 4 || b.len() < 4 {
        return (0, 0.0);
    }
    let fft_len = (a.len() + b.len()).next_power_of_two().clamp(16, 1 << 18);
    let fft = Fft::new(fft_len);

    let mean_a = a.iter().map(|&v| v as f64).sum::<f64>() / a.len() as f64;
    let mean_b = b.iter().map(|&v| v as f64).sum::<f64>() / b.len() as f64;

    let mut ra = vec![0.0f32; fft_len];
    let mut ia = vec![0.0f32; fft_len];
    let mut rb = vec![0.0f32; fft_len];
    let mut ib = vec![0.0f32; fft_len];

    let mut ea = 0.0f64;
    for (i, &v) in a.iter().take(fft_len).enumerate() {
        let d = (v as f64 - mean_a) as f32;
        ra[i] = d;
        ea += (d as f64) * (d as f64);
    }
    let mut eb = 0.0f64;
    for (i, &v) in b.iter().take(fft_len).enumerate() {
        let d = (v as f64 - mean_b) as f32;
        rb[i] = d;
        eb += (d as f64) * (d as f64);
    }
    let denom = (ea * eb).sqrt();
    if denom <= 1e-12 {
        return (0, 0.0);
    }

    fft.forward(&mut ra, &mut ia);
    fft.forward(&mut rb, &mut ib);

    // Cross-power spectrum: conj(A) * B -> peak at lag `k` where `b[i + k] ≈ a[i]`.
    for k in 0..fft_len {
        let cr = ra[k] * rb[k] + ia[k] * ib[k];
        let ci = ra[k] * ib[k] - ia[k] * rb[k];
        ra[k] = cr;
        ia[k] = ci;
    }
    fft.inverse(&mut ra, &mut ia);

    let inv_n = 1.0 / (fft_len as f64);
    let lim = max_lag.min(fft_len / 2 - 1);
    let mut best_lag: i64 = 0;
    let mut best_val = f64::NEG_INFINITY;

    // Positive lags: 0..=lim
    for lag in 0..=lim {
        let v = (ra[lag] as f64) * inv_n / denom;
        if v > best_val {
            best_val = v;
            best_lag = lag as i64;
        }
    }
    // Negative lags: fft_len - lim .. fft_len
    for lag in 1..=lim {
        let idx = fft_len - lag;
        let v = (ra[idx] as f64) * inv_n / denom;
        if v > best_val {
            best_val = v;
            best_lag = -(lag as i64);
        }
    }
    (best_lag, best_val.clamp(0.0, 1.0) as f32)
}

fn refine_sample_offset(reference: &[f32], target: &[f32], coarse: i64, radius: i64) -> (i64, f32) {
    // Select the highest-energy 8192-sample window in `reference` that overlaps `target` at `coarse`.
    let win_len = 8192usize.min(reference.len()).min(target.len());
    if win_len < 64 {
        return (coarse, 0.0);
    }
    let valid_start = (-coarse + radius).max(0) as usize;
    let valid_end = (reference.len() as i64)
        .min(target.len() as i64 - coarse - radius)
        .max(0) as usize;
    if valid_end <= valid_start + 64 {
        return (coarse, 0.0);
    }
    let span = valid_end - valid_start;
    let actual_win = win_len.min(span);

    // Find peak-energy anchor inside valid overlap so silence doesn't fool refinement.
    let step = (actual_win / 4).max(128);
    let mut best_anchor = valid_start;
    let mut best_e = -1.0f64;
    let mut pos = valid_start;
    while pos + actual_win <= valid_end {
        let e: f64 = reference[pos..pos + actual_win].iter().step_by(8).map(|&x| (x as f64) * (x as f64)).sum();
        if e > best_e {
            best_e = e;
            best_anchor = pos;
        }
        pos += step;
    }

    let r_slice = &reference[best_anchor..best_anchor + actual_win];
    let er: f64 = r_slice.iter().map(|&x| (x as f64) * (x as f64)).sum();
    if er <= 1e-12 {
        return (coarse, 0.0);
    }

    let mut best_lag = coarse;
    let mut best_corr = f64::NEG_INFINITY;
    for lag in (coarse - radius)..=(coarse + radius) {
        let t_start = best_anchor as i64 + lag;
        if t_start < 0 || (t_start as usize + actual_win) > target.len() {
            continue;
        }
        let t_slice = &target[t_start as usize..t_start as usize + actual_win];
        let mut dot = 0.0f64;
        let mut et = 0.0f64;
        for i in 0..actual_win {
            let rv = r_slice[i] as f64;
            let tv = t_slice[i] as f64;
            dot += rv * tv;
            et += tv * tv;
        }
        let d = (er * et).sqrt();
        if d > 1e-12 {
            let c = dot / d;
            if c > best_corr {
                best_corr = c;
                best_lag = lag;
            }
        }
    }

    (best_lag, best_corr.clamp(0.0, 1.0) as f32)
}

// ============================================================================
// Unit & Weak-Laptop Performance Stress Tests
// ============================================================================

#[cfg(test)]
mod tests {
    use std::f64::consts::PI;
    use std::time::Instant;

    use super::{
        AngleSwitchReason, AudioMasteringRack, AutoDuckConfig, AutoDucker, BeatSyncConfig, MasteringConfig,
        MulticamSyncConfig, SilenceRemoveConfig, apply_jump_cut_audio, detect_beats_and_bpm,
        detect_beats_and_bpm_planar, detect_speech_segments, find_multicam_sync_offset_samples,
        snap_time_to_nearest_beat, sync_multicam_angles,
    };

    fn synth_drum_track(bpm: f64, sr: f64, seconds: f64) -> Vec<f32> {
        let n = (sr * seconds) as usize;
        let mut out = vec![0.0f32; n];
        let beat_samples = (60.0 * sr / bpm).round() as usize;
        let mut idx = (sr * 0.25) as usize;
        let mut beat_num = 0usize;
        while idx + 2000 < n {
            let amp = if beat_num % 4 == 0 { 0.95 } else { 0.65 };
            for k in 0..2000 {
                let t = k as f64 / sr;
                let env = (-t * 28.0).exp();
                let freq = 140.0 * (-t * 18.0).exp() + 55.0;
                out[idx + k] += (amp * env * (2.0 * PI * freq * t).sin()) as f32;
            }
            idx += beat_samples;
            beat_num += 1;
        }
        out
    }

    #[test]
    fn beat_sync_detects_120_bpm_and_snaps() {
        let sr = 48_000.0;
        let audio = synth_drum_track(120.0, sr, 10.0);
        let cfg = BeatSyncConfig { sample_rate: sr, ..Default::default() };
        let res = detect_beats_and_bpm(&audio, &cfg);
        assert!(
            (res.bpm - 120.0).abs() <= 4.0,
            "expected ~120 BPM, got {:.2} (conf={:.2})",
            res.bpm,
            res.confidence
        );
        assert!(res.beats.len() >= 14, "expected >=14 beats, got {}", res.beats.len());
        assert!(!res.downbeats.is_empty());
        assert!(!res.cut_points_sec.is_empty());

        let first = res.beats[0].time_sec;
        let snapped = snap_time_to_nearest_beat(first + 0.03, &res, 0.08);
        assert!((snapped - first).abs() < 1e-6);
    }

    #[test]
    fn mastering_rack_normalizes_to_minus_14_lufs_and_limits_peaks() {
        let sr = 48_000.0;
        let n = (sr * 4.0) as usize;
        // Quiet dialogue-like speech signal (-28 dBFS average).
        let mut left: Vec<f32> = (0..n)
            .map(|i| {
                let t = i as f64 / sr;
                let mod_env = 0.5 + 0.5 * (2.0 * PI * 2.5 * t).sin();
                (0.05 * mod_env * ((2.0 * PI * 320.0 * t).sin() + 0.4 * (2.0 * PI * 1800.0 * t).sin())) as f32
            })
            .collect();
        let mut right = left.clone();

        let cfg = MasteringConfig::youtube_minus_14();
        let mut rack = AudioMasteringRack::new(sr, 2, cfg);
        let report = rack.master_planar(&mut [&mut left, &mut right]);

        assert!(report.input_lufs.is_finite());
        assert!(report.output_lufs.is_finite());
        assert!(
            (report.output_lufs - (-14.0)).abs() < 2.0,
            "expected ~-14 LUFS, got {:.2} LUFS",
            report.output_lufs
        );
        assert!(
            report.output_true_peak_dbtp <= -0.5,
            "true peak exceeded ceiling: {:.2} dBTP",
            report.output_true_peak_dbtp
        );
    }

    #[test]
    fn auto_ducker_attenuates_music_during_speech() {
        let sr = 48_000.0;
        let n = (sr * 2.0) as usize;
        let mut music: Vec<f32> = (0..n).map(|i| 0.5 * (2.0 * PI * 440.0 * i as f64 / sr).sin() as f32).collect();
        let mut speech = vec![0.0f32; n];
        // Speech active in 0.5s .. 1.2s
        for i in (sr * 0.5) as usize..(sr * 1.2) as usize {
            speech[i] = 0.4 * (2.0 * PI * 300.0 * i as f64 / sr).sin() as f32;
        }
        let mut ducker = AutoDucker::new(sr, AutoDuckConfig::default());
        let peak_duck_db = ducker.process_sidechain(&mut [&mut music], &[&speech]);
        assert!(peak_duck_db >= 9.0, "expected >=9 dB ducking, got {peak_duck_db:.2}");

        let rms_before: f32 = music[0..12_000].iter().map(|v| v * v).sum::<f32>().sqrt();
        let rms_during: f32 = music[36_000..48_000].iter().map(|v| v * v).sum::<f32>().sqrt();
        assert!(rms_during < rms_before * 0.4, "music did not duck cleanly during speech");
    }

    #[test]
    fn silence_remover_extracts_clean_speech_and_saves_time() {
        let sr = 48_000.0;
        let n = (sr * 4.0) as usize;
        let mut audio = vec![0.0f32; n];
        // Two speech bursts: 0.2..1.0s and 2.5..3.5s (1.5s silence in between).
        for &(a, b) in &[(0.2, 1.0), (2.5, 3.5)] {
            for i in (a * sr) as usize..(b * sr) as usize {
                audio[i] = 0.25 * (2.0 * PI * 280.0 * i as f64 / sr).sin() as f32;
            }
        }
        let cfg = SilenceRemoveConfig { sample_rate: sr, ..Default::default() };
        let plan = detect_speech_segments(&[&audio], &cfg);
        assert_eq!(plan.keep_segments.len(), 2);
        assert!(plan.saved_sec > 1.3, "expected >1.3s saved, got {:.2}s", plan.saved_sec);

        let cut = apply_jump_cut_audio(&[&audio], &plan, 128);
        assert_eq!(cut.len(), 1);
        assert!(cut[0].len() < n / 2 + 12_000);
    }

    #[test]
    fn multicam_auto_sync_recovers_exact_sample_offset() {
        let sr = 48_000.0;
        let n = (sr * 4.0) as usize;
        let mut cam1 = vec![0.0f32; n];
        // Broadband clap + speech burst at t=1.0s
        let mut state: u64 = 0x1234_5678_9ABC_DEF0;
        for i in 48_000..72_000 {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            let noise = ((state >> 40) as f32 / (1u64 << 24) as f32) * 2.0 - 1.0;
            let env = (-((i - 48_000) as f64) / 8000.0).exp() as f32;
            cam1[i] = noise * env * 0.8;
        }

        // Shift cam2 by +3742 samples (cam2[i + 3742] == cam1[i]).
        let true_offset: usize = 3_742;
        let mut cam2 = vec![0.0f32; n + true_offset];
        cam2[true_offset..true_offset + n].copy_from_slice(&cam1);

        let cfg = MulticamSyncConfig { sample_rate: sr, max_offset_sec: 5.0, envelope_hop: 64 };
        let (found, conf) = find_multicam_sync_offset_samples(&cam1, &cam2, &cfg);
        assert!(
            (found - true_offset as i64).abs() <= 2,
            "expected offset ~{true_offset}, got {found} (conf={conf:.3})"
        );
        assert!(conf > 0.7, "expected high sync confidence, got {conf:.3}");

        let mut plan = sync_multicam_angles(&[&cam1, &cam2], &cfg);
        assert_eq!(plan.angles.len(), 2);
        assert!(plan.record_angle_switch(1.5, 2));
        assert!(!plan.record_angle_switch(2.0, 4)); // only 2 angles exist
        assert_eq!(plan.switch_events.last().map(|e| e.reason), Some(AngleSwitchReason::ManualKey));
    }

    #[test]
    fn stress_60s_stereo_beat_and_silence_weak_laptop_budget() {
        let sr = 48_000.0;
        let mono = synth_drum_track(128.0, sr, 60.0);
        let right = mono.clone();

        let t0 = Instant::now();
        let beats = detect_beats_and_bpm_planar(&[&mono, &right], &BeatSyncConfig { sample_rate: sr, ..Default::default() });
        let beat_ms = t0.elapsed().as_secs_f64() * 1000.0;
        assert!(beats.bpm > 100.0 && beats.bpm < 150.0, "60s BPM={:.2}", beats.bpm);
        assert!(beats.beats.len() >= 90, "expected >=90 beats in 60s, got {}", beats.beats.len());
        assert!(beat_ms < 5_000.0, "60s beat sync took {beat_ms:.1} ms");

        // 60-second stereo speech track: 20 spoken phrases (1.5s each) separated by 1.5s pauses.
        let n60 = (sr * 60.0) as usize;
        let mut speech_l = vec![0.0f32; n60];
        for seg in 0..20usize {
            let start = ((seg as f64 * 3.0 + 0.2) * sr) as usize;
            let end = ((seg as f64 * 3.0 + 1.7) * sr) as usize;
            for i in start..end.min(n60) {
                speech_l[i] = 0.25 * (2.0 * PI * 260.0 * i as f64 / sr).sin() as f32;
            }
        }
        let speech_r = speech_l.clone();

        let t1 = Instant::now();
        let silence = detect_speech_segments(&[&speech_l, &speech_r], &SilenceRemoveConfig { sample_rate: sr, ..Default::default() });
        let sil_ms = t1.elapsed().as_secs_f64() * 1000.0;
        assert_eq!(silence.keep_segments.len(), 20, "expected 20 speech segments in 60s");
        assert!(silence.saved_sec > 20.0, "expected >20s silence removed, got {:.2}s", silence.saved_sec);
        assert!(sil_ms < 2_500.0, "60s silence detection took {sil_ms:.1} ms");
    }
}
