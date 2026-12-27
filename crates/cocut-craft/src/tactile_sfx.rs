//! Pure-Rust 48 kHz tactile micro-synthesizer for studio-grade UI feedback.
//!
//! Synthesizes short, physically inspired anodized-metal clicks, magnetic snaps,
//! titanium dial detents, air-glide morphs, and acoustic confirmation chimes with
//! zero external audio assets.

use serde::{Deserialize, Serialize};
use std::f32::consts::TAU;

/// Output sample rate used by all tactile cues.
pub const SAMPLE_RATE_HZ: u32 = 48_000;
/// Default UI sound master level (quiet, unobtrusive studio floor).
pub const DEFAULT_MASTER_GAIN_DBFS: f32 = -24.0;
/// Minimum configurable master gain in dBFS.
pub const MIN_MASTER_GAIN_DBFS: f32 = -60.0;
/// Maximum configurable master gain in dBFS (safety clamp).
pub const MAX_MASTER_GAIN_DBFS: f32 = -6.0;
/// Minimum cooldown between consecutive `CameraDialDetent` triggers.
pub const DIAL_MIN_COOLDOWN_MS: u64 = 18;

/// Acoustic voicing profile for interface feedback.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum TactileProfile {
    /// Warm, softly damped luxury acoustics with gentler upper harmonics.
    #[default]
    QuietLuxury,
    /// Crisper titanium transients and tighter mechanical decay.
    PrecisionCamera,
    /// Completely muted; suppresses all synthesis output.
    Silent,
}

/// Discrete tactile feedback cues synthesized on demand.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum TactileCue {
    /// 1.8 ms damped 2.4 kHz + 680 Hz titanium dial detent.
    CameraDialDetent,
    /// 3.5 ms damped mechanical transient click.
    SoftMechanicalClick,
    /// 12 ms warm damped 190 Hz + 380 Hz magnetic thock.
    MagneticSnap,
    /// 4.5 ms crisp shear transient for cuts and splits.
    PrecisionCut,
    /// 35 ms soft filtered air-glide harmonic for studio transitions.
    StudioMorph,
    /// 420 ms warm acoustic fifth bell (C5 + G5).
    RenderCompleteChime,
    /// 180 ms subtle two-note confirmation chime.
    HealthCheckPass,
}

impl TactileCue {
    /// Nominal cue length in milliseconds.
    pub const fn duration_ms(self) -> f32 {
        match self {
            Self::CameraDialDetent => 1.8,
            Self::SoftMechanicalClick => 3.5,
            Self::MagneticSnap => 12.0,
            Self::PrecisionCut => 4.5,
            Self::StudioMorph => 35.0,
            Self::RenderCompleteChime => 420.0,
            Self::HealthCheckPass => 180.0,
        }
    }

    /// Exact sample count at [`SAMPLE_RATE_HZ`].
    pub fn sample_count(self) -> usize {
        ((self.duration_ms() * 0.001) * (SAMPLE_RATE_HZ as f32)).round() as usize
    }
}

/// Stateful tactile synthesizer enforcing profile voicing, cooldowns, and gain clamping.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TactileSoundEngine {
    profile: TactileProfile,
    master_gain_dbfs: f32,
    last_dial_tick_ms: Option<u64>,
    last_cue: Option<(TactileCue, u64)>,
}

impl Default for TactileSoundEngine {
    fn default() -> Self {
        Self::new(TactileProfile::QuietLuxury)
    }
}

impl TactileSoundEngine {
    /// Create a new engine with the given profile and default `-24.0 dBFS` master gain.
    pub fn new(profile: TactileProfile) -> Self {
        Self {
            profile,
            master_gain_dbfs: DEFAULT_MASTER_GAIN_DBFS,
            last_dial_tick_ms: None,
            last_cue: None,
        }
    }

    /// Active voicing profile.
    pub fn profile(&self) -> TactileProfile {
        self.profile
    }

    /// Change the active voicing profile.
    pub fn set_profile(&mut self, profile: TactileProfile) {
        self.profile = profile;
    }

    /// Current master gain in dBFS.
    pub fn master_gain_dbfs(&self) -> f32 {
        self.master_gain_dbfs
    }

    /// Set master gain clamped to `[MIN_MASTER_GAIN_DBFS, MAX_MASTER_GAIN_DBFS]`.
    pub fn set_master_gain_dbfs(&mut self, dbfs: f32) {
        let safe = if dbfs.is_finite() {
            dbfs
        } else {
            DEFAULT_MASTER_GAIN_DBFS
        };
        self.master_gain_dbfs = safe.clamp(MIN_MASTER_GAIN_DBFS, MAX_MASTER_GAIN_DBFS);
    }

    /// Linear amplitude multiplier corresponding to [`Self::master_gain_dbfs`].
    pub fn master_gain_linear(&self) -> f32 {
        10.0_f32.powf(self.master_gain_dbfs / 20.0)
    }

    /// Clear cooldown state (useful after clock reset or scene reload).
    pub fn reset_cooldown(&mut self) {
        self.last_dial_tick_ms = None;
        self.last_cue = None;
    }

    /// Most recently permitted cue and its timestamp in milliseconds.
    pub fn last_cue(&self) -> Option<(TactileCue, u64)> {
        self.last_cue
    }

    /// Check rate limits and record the cue trigger time if permitted.
    pub fn can_trigger(&mut self, cue: TactileCue, now_ms: u64) -> bool {
        if self.profile == TactileProfile::Silent {
            return false;
        }
        if cue == TactileCue::CameraDialDetent {
            if let Some(prev) = self.last_dial_tick_ms
                && now_ms >= prev
                && now_ms.saturating_sub(prev) < DIAL_MIN_COOLDOWN_MS
            {
                return false;
            }
            self.last_dial_tick_ms = Some(now_ms);
        }
        self.last_cue = Some((cue, now_ms));
        true
    }

    /// Trigger a mono cue respecting profile silence and cooldown rate limiting.
    pub fn trigger_mono(&mut self, cue: TactileCue, now_ms: u64) -> Option<Vec<f32>> {
        if !self.can_trigger(cue, now_ms) {
            return None;
        }
        Some(self.synthesize_mono(cue))
    }

    /// Trigger an interleaved stereo cue with equal-power pan in `[-1.0, 1.0]`.
    pub fn trigger_stereo(&mut self, cue: TactileCue, now_ms: u64, pan: f32) -> Option<Vec<f32>> {
        if !self.can_trigger(cue, now_ms) {
            return None;
        }
        Some(self.synthesize_stereo(cue, pan))
    }

    /// Synthesize a mono cue at [`SAMPLE_RATE_HZ`] ignoring cooldowns.
    /// Returns an empty buffer when [`TactileProfile::Silent`] is active.
    pub fn synthesize_mono(&self, cue: TactileCue) -> Vec<f32> {
        if self.profile == TactileProfile::Silent {
            return Vec::new();
        }
        let n = cue.sample_count();
        let voicing = Voicing::from_profile(self.profile);
        let mut samples = match cue {
            TactileCue::CameraDialDetent => synth_dial_detent(n, voicing),
            TactileCue::SoftMechanicalClick => synth_soft_click(n, voicing),
            TactileCue::MagneticSnap => synth_magnetic_snap(n, voicing),
            TactileCue::PrecisionCut => synth_precision_cut(n, voicing),
            TactileCue::StudioMorph => synth_studio_morph(n, voicing),
            TactileCue::RenderCompleteChime => synth_render_chime(n, voicing),
            TactileCue::HealthCheckPass => synth_health_pass(n, voicing),
        };
        apply_edge_taper(&mut samples);
        let gain = self.master_gain_linear();
        for s in &mut samples {
            *s = (*s * gain).clamp(-0.98, 0.98);
        }
        samples
    }

    /// Synthesize an interleaved stereo cue with equal-power pan in `[-1.0, 1.0]`.
    pub fn synthesize_stereo(&self, cue: TactileCue, pan: f32) -> Vec<f32> {
        let mono = self.synthesize_mono(cue);
        if mono.is_empty() {
            return Vec::new();
        }
        let p = if pan.is_finite() {
            pan.clamp(-1.0, 1.0)
        } else {
            0.0
        };
        let angle = (p + 1.0) * 0.25 * std::f32::consts::PI;
        let left_gain = angle.cos();
        let right_gain = angle.sin();
        let mut out = Vec::with_capacity(mono.len() * 2);
        for s in mono {
            out.push((s * left_gain).clamp(-0.98, 0.98));
            out.push((s * right_gain).clamp(-0.98, 0.98));
        }
        out
    }
}

/// Encode floating-point samples (`-1.0..=1.0`) into a standard 16-bit PCM WAV byte vector.
pub fn encode_wav_pcm16(samples: &[f32], channels: u16, sample_rate: u32) -> Vec<u8> {
    let ch = channels.max(1);
    let sr = sample_rate.max(1);
    let data_bytes = samples.len().saturating_mul(2) as u32;
    let byte_rate = sr.saturating_mul(u32::from(ch)).saturating_mul(2);
    let block_align = ch.saturating_mul(2);
    let riff_size = 36u32.saturating_add(data_bytes);

    let mut wav = Vec::with_capacity(44 + samples.len().saturating_mul(2));
    wav.extend_from_slice(b"RIFF");
    wav.extend_from_slice(&riff_size.to_le_bytes());
    wav.extend_from_slice(b"WAVE");
    wav.extend_from_slice(b"fmt ");
    wav.extend_from_slice(&16u32.to_le_bytes());
    wav.extend_from_slice(&1u16.to_le_bytes()); // PCM
    wav.extend_from_slice(&ch.to_le_bytes());
    wav.extend_from_slice(&sr.to_le_bytes());
    wav.extend_from_slice(&byte_rate.to_le_bytes());
    wav.extend_from_slice(&block_align.to_le_bytes());
    wav.extend_from_slice(&16u16.to_le_bytes());
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&data_bytes.to_le_bytes());

    for &s in samples {
        let clamped = if s.is_finite() {
            s.clamp(-1.0, 1.0)
        } else {
            0.0
        };
        let pcm = (clamped * 32_767.0).round() as i16;
        wav.extend_from_slice(&pcm.to_le_bytes());
    }
    wav
}

#[derive(Debug, Clone, Copy)]
struct Voicing {
    brightness: f32,
    decay_mul: f32,
    air_lp: f32,
}

impl Voicing {
    fn from_profile(profile: TactileProfile) -> Self {
        match profile {
            TactileProfile::PrecisionCamera => Self {
                brightness: 1.15,
                decay_mul: 1.18,
                air_lp: 0.42,
            },
            TactileProfile::QuietLuxury | TactileProfile::Silent => Self {
                brightness: 0.82,
                decay_mul: 0.92,
                air_lp: 0.24,
            },
        }
    }
}

struct XorShift64(u64);

impl XorShift64 {
    fn next_bipolar(&mut self) -> f32 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        let unit = ((x >> 40) as f32) / ((1u32 << 24) as f32);
        unit * 2.0 - 1.0
    }
}

fn synth_dial_detent(n: usize, v: Voicing) -> Vec<f32> {
    let mut out = Vec::with_capacity(n);
    let mut rng = XorShift64(0xD1A1_0048_1234_5678);
    let sr = SAMPLE_RATE_HZ as f32;
    for i in 0..n {
        let t = i as f32 / sr;
        let env_hi = (-t * 2_900.0 * v.decay_mul).exp();
        let env_lo = (-t * 1_650.0 * v.decay_mul).exp();
        let body = 0.56 * v.brightness * (TAU * 2_400.0 * t).sin() * env_hi
            + 0.44 * (TAU * 680.0 * t).sin() * env_lo;
        let micro_ping = 0.14 * v.brightness * rng.next_bipolar() * (-t * 5_800.0).exp();
        out.push((body + micro_ping).tanh());
    }
    out
}

fn synth_soft_click(n: usize, v: Voicing) -> Vec<f32> {
    let mut out = Vec::with_capacity(n);
    let mut rng = XorShift64(0xC11C_0099_ABCD_EF01);
    let mut lp = 0.0_f32;
    let sr = SAMPLE_RATE_HZ as f32;
    for i in 0..n {
        let t = i as f32 / sr;
        lp += v.air_lp * (rng.next_bipolar() - lp);
        let env_body = (-t * 1_250.0 * v.decay_mul).exp();
        let env_tick = (-t * 2_800.0 * v.decay_mul).exp();
        let tone = 0.52 * (TAU * 520.0 * t).sin() * env_body
            + 0.30 * v.brightness * (TAU * 1_720.0 * t).sin() * env_tick;
        let noise = 0.25 * lp * env_tick;
        out.push((tone + noise).tanh());
    }
    out
}

fn synth_magnetic_snap(n: usize, v: Voicing) -> Vec<f32> {
    let mut out = Vec::with_capacity(n);
    let sr = SAMPLE_RATE_HZ as f32;
    for i in 0..n {
        let t = i as f32 / sr;
        let env_sub = (-t * 320.0 * v.decay_mul).exp();
        let env_harm = (-t * 540.0 * v.decay_mul).exp();
        let env_latch = (-t * 2_400.0 * v.decay_mul).exp();
        let f_glide = 190.0 + 38.0 * (-t * 700.0).exp();
        let thock = 0.62 * (TAU * f_glide * t).sin() * env_sub
            + 0.34 * (TAU * 380.0 * t).sin() * env_harm
            + 0.16 * v.brightness * (TAU * 1_900.0 * t).sin() * env_latch;
        out.push(thock.tanh());
    }
    out
}

fn synth_precision_cut(n: usize, v: Voicing) -> Vec<f32> {
    let mut out = Vec::with_capacity(n);
    let mut rng = XorShift64(0x5EAC_0707_1357_2468);
    let mut prev_noise = 0.0_f32;
    let sr = SAMPLE_RATE_HZ as f32;
    for i in 0..n {
        let t = i as f32 / sr;
        let raw = rng.next_bipolar();
        let hp = raw - prev_noise;
        prev_noise = raw;
        let env_shear = (-t * 1_450.0 * v.decay_mul).exp();
        let env_edge = (-t * 2_900.0 * v.decay_mul).exp();
        let sweep = 2_800.0 - 1_600.0 * (t / 0.0045).clamp(0.0, 1.0);
        let blade = 0.42 * v.brightness * (TAU * sweep * t).sin() * env_edge
            + 0.34 * (TAU * 840.0 * t).sin() * env_shear
            + 0.24 * hp * env_edge;
        out.push(blade.tanh());
    }
    out
}

fn synth_studio_morph(n: usize, v: Voicing) -> Vec<f32> {
    let mut out = Vec::with_capacity(n);
    let mut rng = XorShift64(0x00A1_4F0F_7788_99AA);
    let mut lp = 0.0_f32;
    let mut phase_a = 0.0_f32;
    let mut phase_b = 0.0_f32;
    let sr = SAMPLE_RATE_HZ as f32;
    let denom = n.max(1) as f32;
    for i in 0..n {
        let u = i as f32 / denom;
        let env = (std::f32::consts::PI * u).sin().powf(1.25);
        let freq_a = 240.0 + 180.0 * u;
        let freq_b = freq_a * 1.5;
        phase_a += TAU * freq_a / sr;
        phase_b += TAU * freq_b / sr;
        lp += (v.air_lp * 0.45) * (rng.next_bipolar() - lp);
        let harmonic = 0.50 * phase_a.sin() + 0.24 * v.brightness * phase_b.sin();
        let air = 0.26 * lp;
        out.push(((harmonic + air) * env).tanh());
    }
    out
}

fn synth_render_chime(n: usize, v: Voicing) -> Vec<f32> {
    let mut out = Vec::with_capacity(n);
    let sr = SAMPLE_RATE_HZ as f32;
    let c5 = 523.25_f32;
    let g5 = 783.99_f32;
    for i in 0..n {
        let t = i as f32 / sr;
        let env_fund = (-t * 6.8 * v.decay_mul).exp();
        let env_fifth = (-t * 8.4 * v.decay_mul).exp();
        let env_shimmer = (-t * 16.0 * v.decay_mul).exp();
        let sig = 0.46 * (TAU * c5 * t).sin() * env_fund
            + 0.36 * (TAU * g5 * t).sin() * env_fifth
            + 0.12 * v.brightness * (TAU * (c5 * 2.0) * t).sin() * env_shimmer
            + 0.08 * v.brightness * (TAU * (g5 * 2.0) * t).sin() * env_shimmer;
        out.push(sig.tanh());
    }
    out
}

fn synth_health_pass(n: usize, v: Voicing) -> Vec<f32> {
    let mut out = Vec::with_capacity(n);
    let sr = SAMPLE_RATE_HZ as f32;
    let e5 = 659.25_f32;
    let a5 = 880.0_f32;
    let second_start = 0.072_f32;
    for i in 0..n {
        let t = i as f32 / sr;
        let first = (TAU * e5 * t).sin() * (-t * 28.0 * v.decay_mul).exp() * 0.52;
        let second = if t >= second_start {
            let t2 = t - second_start;
            let env2 = (-t2 * 20.0 * v.decay_mul).exp();
            let over = 0.14 * v.brightness * (TAU * (a5 * 2.0) * t2).sin() * (-t2 * 38.0).exp();
            (0.56 * (TAU * a5 * t2).sin() + over) * env2
        } else {
            0.0
        };
        out.push((first + second).tanh());
    }
    out
}

/// Apply a short raised-cosine attack and release taper to guarantee click-free edges.
fn apply_edge_taper(samples: &mut [f32]) {
    let len = samples.len();
    if len < 4 {
        return;
    }
    let max_half = len / 2;
    let attack = (len / 20).clamp(1, 16).min(max_half);
    let release = (len / 12).clamp(1, 48).min(max_half);
    for (i, sample) in samples.iter_mut().take(attack).enumerate() {
        let u = i as f32 / attack as f32;
        let w = 0.5 - 0.5 * (std::f32::consts::PI * u).cos();
        *sample *= w;
    }
    for i in 0..release {
        let idx = len - 1 - i;
        let u = i as f32 / release as f32;
        let w = 0.5 - 0.5 * (std::f32::consts::PI * u).cos();
        samples[idx] *= w;
    }
}

#[cfg(test)]
mod tests {
    use crate::tactile_sfx::{
        DEFAULT_MASTER_GAIN_DBFS, DIAL_MIN_COOLDOWN_MS, MAX_MASTER_GAIN_DBFS,
        MIN_MASTER_GAIN_DBFS, SAMPLE_RATE_HZ, TactileCue, TactileProfile, TactileSoundEngine,
        encode_wav_pcm16,
    };

    #[test]
    fn default_engine_gain_and_profile() {
        let engine = TactileSoundEngine::default();
        assert_eq!(engine.profile(), TactileProfile::QuietLuxury);
        assert!((engine.master_gain_dbfs() - DEFAULT_MASTER_GAIN_DBFS).abs() < 1e-4);
    }

    #[test]
    fn master_gain_clamps_to_safe_range() {
        let mut engine = TactileSoundEngine::default();
        engine.set_master_gain_dbfs(0.0);
        assert!((engine.master_gain_dbfs() - MAX_MASTER_GAIN_DBFS).abs() < 1e-4);
        engine.set_master_gain_dbfs(-120.0);
        assert!((engine.master_gain_dbfs() - MIN_MASTER_GAIN_DBFS).abs() < 1e-4);
    }

    #[test]
    fn all_cues_synthesize_expected_lengths_and_stay_bounded() {
        let engine = TactileSoundEngine::new(TactileProfile::PrecisionCamera);
        let cues = [
            TactileCue::CameraDialDetent,
            TactileCue::SoftMechanicalClick,
            TactileCue::MagneticSnap,
            TactileCue::PrecisionCut,
            TactileCue::StudioMorph,
            TactileCue::RenderCompleteChime,
            TactileCue::HealthCheckPass,
        ];
        for cue in cues {
            let buf = engine.synthesize_mono(cue);
            assert_eq!(buf.len(), cue.sample_count());
            assert!(buf.iter().all(|s| s.is_finite() && s.abs() <= 0.98));
            assert!(buf.iter().any(|s| s.abs() > 1e-5));
        }
    }

    #[test]
    fn dial_detent_cooldown_rate_limits() {
        let mut engine = TactileSoundEngine::default();
        assert!(engine.trigger_mono(TactileCue::CameraDialDetent, 100).is_some());
        assert!(
            engine
                .trigger_mono(TactileCue::CameraDialDetent, 100 + DIAL_MIN_COOLDOWN_MS - 1)
                .is_none()
        );
        assert!(
            engine
                .trigger_mono(TactileCue::CameraDialDetent, 100 + DIAL_MIN_COOLDOWN_MS)
                .is_some()
        );
    }

    #[test]
    fn silent_profile_suppresses_output() {
        let mut engine = TactileSoundEngine::new(TactileProfile::Silent);
        assert!(engine.trigger_mono(TactileCue::MagneticSnap, 0).is_none());
        assert!(engine.synthesize_stereo(TactileCue::RenderCompleteChime, 0.0).is_empty());
    }

    #[test]
    fn stereo_panning_and_wav_header_are_valid() {
        let engine = TactileSoundEngine::default();
        let stereo = engine.synthesize_stereo(TactileCue::MagneticSnap, -1.0);
        assert_eq!(stereo.len(), TactileCue::MagneticSnap.sample_count() * 2);
        let right_energy: f32 = stereo.iter().skip(1).step_by(2).map(|v| v.abs()).sum();
        assert!(right_energy < 1e-5);

        let wav = encode_wav_pcm16(&stereo, 2, SAMPLE_RATE_HZ);
        assert_eq!(&wav[0..4], b"RIFF");
        assert_eq!(&wav[8..12], b"WAVE");
        assert_eq!(&wav[36..40], b"data");
        assert_eq!(wav.len(), 44 + stereo.len() * 2);
    }
}
