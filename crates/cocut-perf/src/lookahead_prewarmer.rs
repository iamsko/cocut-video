//! Predictive zero-lag 60fps lookahead frame pre-warmer.
//!
//! Prioritizes frames ahead of the playhead along its current travel direction
//! plus an optional MCP agent target window (`DEFAULT_LOOKAHEAD_SECONDS = 8.0`),
//! stores warmed RGBA frames RLE-compressed via [`crate::rle_compress`], and
//! strictly caps resident RAM to `max_memory_bytes <= DEFAULT_MEMORY_CEILING_BYTES`.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use crate::{DEFAULT_MEMORY_CEILING_BYTES, rle_compress, rle_decompress};

/// Default predictive lookahead horizon in seconds.
pub const DEFAULT_LOOKAHEAD_SECONDS: f64 = 8.0;

/// Configuration for [`LookaheadPreWarmer`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LookaheadConfig {
    /// Timeline playback frame rate (clamped to `1.0..=240.0`).
    pub fps: f64,
    /// Forward/directional lookahead horizon in seconds.
    pub lookahead_seconds: f64,
    /// Secondary backward guard horizon in seconds opposite travel direction.
    pub backward_guard_seconds: f64,
    /// Lookahead window around an MCP agent target timestamp.
    pub agent_window_seconds: f64,
    /// Hard compressed RAM budget (always clamped to `<= DEFAULT_MEMORY_CEILING_BYTES`).
    pub max_memory_bytes: usize,
}

impl Default for LookaheadConfig {
    fn default() -> Self {
        Self {
            fps: 60.0,
            lookahead_seconds: DEFAULT_LOOKAHEAD_SECONDS,
            backward_guard_seconds: 1.0,
            agent_window_seconds: 2.0,
            max_memory_bytes: DEFAULT_MEMORY_CEILING_BYTES,
        }
    }
}

impl LookaheadConfig {
    /// Validate and clamp configuration fields into safe finite bounds.
    pub fn sanitized(&self) -> Self {
        let fps = if self.fps.is_finite() {
            self.fps.clamp(1.0, 240.0)
        } else {
            60.0
        };
        let lookahead_seconds = if self.lookahead_seconds.is_finite() {
            self.lookahead_seconds.clamp(0.25, 60.0)
        } else {
            DEFAULT_LOOKAHEAD_SECONDS
        };
        let backward_guard_seconds = if self.backward_guard_seconds.is_finite() {
            self.backward_guard_seconds.clamp(0.0, 10.0)
        } else {
            1.0
        };
        let agent_window_seconds = if self.agent_window_seconds.is_finite() {
            self.agent_window_seconds.clamp(0.25, 16.0)
        } else {
            2.0
        };
        let max_memory_bytes = self.max_memory_bytes.min(DEFAULT_MEMORY_CEILING_BYTES);
        Self {
            fps,
            lookahead_seconds,
            backward_guard_seconds,
            agent_window_seconds,
            max_memory_bytes,
        }
    }
}

/// Runtime telemetry snapshot for [`LookaheadPreWarmer`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LookaheadStats {
    pub cached_frames: usize,
    pub compressed_bytes: usize,
    pub raw_bytes_equivalent: usize,
    pub memory_budget_bytes: usize,
    pub evictions: u64,
    pub cache_hits: u64,
    pub cache_misses: u64,
    pub compression_ratio: f64,
    pub playhead_frame: u64,
    pub direction: i8,
    pub agent_target_frame: Option<u64>,
}

#[derive(Clone, Debug)]
struct WarmedFrame {
    compressed: Vec<u8>,
    raw_len: usize,
    last_touch_tick: u64,
}

/// Predictive RLE-compressed frame cache prioritized along playhead velocity
/// and optional MCP agent target windows.
#[derive(Clone, Debug)]
pub struct LookaheadPreWarmer {
    config: LookaheadConfig,
    playhead_sec: f64,
    velocity: f64,
    agent_target_sec: Option<f64>,
    entries: HashMap<u64, WarmedFrame>,
    compressed_bytes: usize,
    raw_bytes_equivalent: usize,
    tick: u64,
    evictions: u64,
    cache_hits: u64,
    cache_misses: u64,
}

impl LookaheadPreWarmer {
    /// Construct a new pre-warmer with clamped configuration bounds.
    pub fn new(config: LookaheadConfig) -> Self {
        Self {
            config: config.sanitized(),
            playhead_sec: 0.0,
            velocity: 1.0,
            agent_target_sec: None,
            entries: HashMap::new(),
            compressed_bytes: 0,
            raw_bytes_equivalent: 0,
            tick: 0,
            evictions: 0,
            cache_hits: 0,
            cache_misses: 0,
        }
    }

    /// Update the active playhead time, playback velocity (negative = reverse),
    /// and optional MCP agent target timestamp.
    pub fn set_focus(&mut self, playhead_sec: f64, velocity: f64, agent_target_sec: Option<f64>) {
        self.playhead_sec = if playhead_sec.is_finite() {
            playhead_sec.max(0.0)
        } else {
            0.0
        };
        self.velocity = if velocity.is_finite() { velocity } else { 1.0 };
        self.agent_target_sec = agent_target_sec
            .filter(|t| t.is_finite())
            .map(|t| t.max(0.0));
    }

    /// Return the sanitized configuration currently enforced.
    pub fn config(&self) -> &LookaheadConfig {
        &self.config
    }

    /// Plan up to `count` unique frame indices to pre-warm in priority order.
    ///
    /// Frames are ordered along the playhead's travel direction up to
    /// `lookahead_seconds`, interleaved with frames around `agent_target_sec`
    /// when present, followed by a short opposite-direction scrub guard.
    pub fn plan_frame_indices(&self, count: usize) -> Vec<u64> {
        if count == 0 {
            return Vec::new();
        }
        let playhead_frame = self.sec_to_frame(self.playhead_sec);
        let dir: i64 = if self.velocity < 0.0 { -1 } else { 1 };
        let ahead_limit = (self.config.lookahead_seconds * self.config.fps).ceil().max(1.0) as u64;
        let guard_limit = (self.config.backward_guard_seconds * self.config.fps).ceil().max(0.0) as u64;

        let mut planned = Vec::with_capacity(count);
        let mut seen = std::collections::HashSet::with_capacity(count * 2);

        push_unique(&mut planned, &mut seen, playhead_frame, count);

        let agent_candidates = self.build_agent_window_candidates();
        let mut agent_idx = 0usize;

        for step in 1..=ahead_limit {
            if planned.len() >= count {
                break;
            }
            if let Some(frame) = step_frame(playhead_frame, dir, step) {
                push_unique(&mut planned, &mut seen, frame, count);
            }
            if step % 3 == 0 && agent_idx < agent_candidates.len() {
                push_unique(&mut planned, &mut seen, agent_candidates[agent_idx], count);
                agent_idx += 1;
            }
        }

        while agent_idx < agent_candidates.len() && planned.len() < count {
            push_unique(&mut planned, &mut seen, agent_candidates[agent_idx], count);
            agent_idx += 1;
        }

        let rev_dir = -dir;
        for step in 1..=guard_limit {
            if planned.len() >= count {
                break;
            }
            if let Some(frame) = step_frame(playhead_frame, rev_dir, step) {
                push_unique(&mut planned, &mut seen, frame, count);
            }
        }

        planned
    }

    /// Compress and store an RGBA frame, evicting distant/LRU frames as needed
    /// to remain strictly within `max_memory_bytes`.
    pub fn store_warmed_frame(&mut self, frame_idx: u64, rgba: &[u8]) {
        if self.config.max_memory_bytes == 0 {
            return;
        }
        let compressed = rle_compress(rgba);
        if compressed.len() > self.config.max_memory_bytes {
            return;
        }
        self.tick = self.tick.saturating_add(1);
        let comp_len = compressed.len();
        let raw_len = rgba.len();

        if let Some(prev) = self.entries.remove(&frame_idx) {
            self.compressed_bytes = self.compressed_bytes.saturating_sub(prev.compressed.len());
            self.raw_bytes_equivalent = self.raw_bytes_equivalent.saturating_sub(prev.raw_len);
        }

        while self.compressed_bytes.saturating_add(comp_len) > self.config.max_memory_bytes {
            if !self.evict_one(Some(frame_idx)) {
                break;
            }
        }

        if self.compressed_bytes.saturating_add(comp_len) <= self.config.max_memory_bytes {
            self.entries.insert(
                frame_idx,
                WarmedFrame {
                    compressed,
                    raw_len,
                    last_touch_tick: self.tick,
                },
            );
            self.compressed_bytes = self.compressed_bytes.saturating_add(comp_len);
            self.raw_bytes_equivalent = self.raw_bytes_equivalent.saturating_add(raw_len);
        }
    }

    /// Retrieve and decompress a warmed RGBA frame if present.
    pub fn fetch_warmed_frame(&mut self, frame_idx: u64) -> Option<Vec<u8>> {
        self.tick = self.tick.saturating_add(1);
        let tick = self.tick;
        let (compressed, raw_len) = {
            let entry = self.entries.get_mut(&frame_idx)?;
            entry.last_touch_tick = tick;
            (entry.compressed.clone(), entry.raw_len)
        };
        match rle_decompress(&compressed, raw_len) {
            Ok(bytes) => {
                self.cache_hits = self.cache_hits.saturating_add(1);
                Some(bytes)
            }
            Err(_) => {
                if let Some(bad) = self.entries.remove(&frame_idx) {
                    self.compressed_bytes = self.compressed_bytes.saturating_sub(bad.compressed.len());
                    self.raw_bytes_equivalent = self.raw_bytes_equivalent.saturating_sub(bad.raw_len);
                }
                self.cache_misses = self.cache_misses.saturating_add(1);
                None
            }
        }
    }

    /// Evict farthest/oldest frames until resident compressed bytes fit inside budget.
    pub fn trim_to_budget(&mut self) {
        self.config = self.config.sanitized();
        while self.compressed_bytes > self.config.max_memory_bytes {
            if !self.evict_one(None) {
                break;
            }
        }
    }

    /// Return current memory, hit-rate, and focus telemetry.
    pub fn stats(&self) -> LookaheadStats {
        let compression_ratio = if self.raw_bytes_equivalent == 0 {
            1.0
        } else {
            self.compressed_bytes as f64 / self.raw_bytes_equivalent as f64
        };
        let direction = if self.velocity < 0.0 { -1 } else { 1 };
        LookaheadStats {
            cached_frames: self.entries.len(),
            compressed_bytes: self.compressed_bytes,
            raw_bytes_equivalent: self.raw_bytes_equivalent,
            memory_budget_bytes: self.config.max_memory_bytes,
            evictions: self.evictions,
            cache_hits: self.cache_hits,
            cache_misses: self.cache_misses,
            compression_ratio,
            playhead_frame: self.sec_to_frame(self.playhead_sec),
            direction,
            agent_target_frame: self.agent_target_sec.map(|s| self.sec_to_frame(s)),
        }
    }

    fn sec_to_frame(&self, sec: f64) -> u64 {
        let clamped = if sec.is_finite() { sec.max(0.0) } else { 0.0 };
        (clamped * self.config.fps).floor() as u64
    }

    fn build_agent_window_candidates(&self) -> Vec<u64> {
        let Some(target_sec) = self.agent_target_sec else {
            return Vec::new();
        };
        let center = self.sec_to_frame(target_sec);
        let radius = ((self.config.agent_window_seconds * 0.5) * self.config.fps)
            .ceil()
            .max(1.0) as u64;
        let mut out = Vec::with_capacity((radius as usize).saturating_mul(2).saturating_add(1).min(512));
        out.push(center);
        for d in 1..=radius.min(256) {
            out.push(center.saturating_add(d));
            if let Some(prev) = center.checked_sub(d) {
                out.push(prev);
            }
        }
        out
    }

    fn eviction_score(&self, frame_idx: u64, entry: &WarmedFrame) -> (u64, u64) {
        let playhead_frame = self.sec_to_frame(self.playhead_sec);
        let mut best_dist = frame_idx.abs_diff(playhead_frame);
        let behind = if self.velocity < 0.0 {
            frame_idx > playhead_frame
        } else {
            frame_idx < playhead_frame
        };
        if behind {
            best_dist = best_dist.saturating_mul(3);
        }
        if let Some(agent_sec) = self.agent_target_sec {
            let agent_frame = self.sec_to_frame(agent_sec);
            let agent_dist = frame_idx.abs_diff(agent_frame);
            best_dist = best_dist.min(agent_dist.saturating_mul(2));
        }
        // Higher distance evicted first; tie-break by oldest touch tick.
        (best_dist, u64::MAX - entry.last_touch_tick)
    }

    fn evict_one(&mut self, protect: Option<u64>) -> bool {
        let victim = self
            .entries
            .iter()
            .filter(|(k, _)| Some(**k) != protect)
            .max_by_key(|(k, v)| self.eviction_score(**k, v))
            .map(|(k, _)| *k);

        let Some(frame_idx) = victim else {
            return false;
        };
        if let Some(removed) = self.entries.remove(&frame_idx) {
            self.compressed_bytes = self.compressed_bytes.saturating_sub(removed.compressed.len());
            self.raw_bytes_equivalent = self.raw_bytes_equivalent.saturating_sub(removed.raw_len);
            self.evictions = self.evictions.saturating_add(1);
            true
        } else {
            false
        }
    }
}

fn push_unique(
    out: &mut Vec<u64>,
    seen: &mut std::collections::HashSet<u64>,
    frame: u64,
    max_len: usize,
) {
    if out.len() < max_len && seen.insert(frame) {
        out.push(frame);
    }
}

fn step_frame(base: u64, dir: i64, step: u64) -> Option<u64> {
    if dir >= 0 {
        Some(base.saturating_add(step))
    } else {
        base.checked_sub(step)
    }
}

#[cfg(test)]
mod tests {
    use crate::DEFAULT_MEMORY_CEILING_BYTES;
    use crate::lookahead_prewarmer::{
        DEFAULT_LOOKAHEAD_SECONDS, LookaheadConfig, LookaheadPreWarmer,
    };

    #[test]
    fn forward_plan_and_direction_reversal() {
        let mut pw = LookaheadPreWarmer::new(LookaheadConfig::default());
        pw.set_focus(2.0, 1.0, None);
        let fwd = pw.plan_frame_indices(16);
        assert_eq!(fwd[0], 120);
        assert_eq!(fwd[1], 121);
        assert!(fwd.iter().take(10).all(|&f| f >= 120));

        pw.set_focus(2.0, -1.0, None);
        let rev = pw.plan_frame_indices(16);
        assert_eq!(rev[0], 120);
        assert_eq!(rev[1], 119);
        assert!(rev.iter().take(10).all(|&f| f <= 120));
    }

    #[test]
    fn agent_target_window_is_prioritized_without_duplicates() {
        let mut pw = LookaheadPreWarmer::new(LookaheadConfig::default());
        pw.set_focus(0.0, 1.0, Some(DEFAULT_LOOKAHEAD_SECONDS));
        let plan = pw.plan_frame_indices(20);
        assert_eq!(plan.len(), 20);
        let unique: std::collections::HashSet<u64> = plan.iter().copied().collect();
        assert_eq!(unique.len(), plan.len());
        let target_frame = (DEFAULT_LOOKAHEAD_SECONDS * 60.0) as u64;
        assert!(plan.contains(&target_frame));
    }

    #[test]
    fn budget_clamps_to_ceiling_and_evicts_cleanly() {
        let huge = LookaheadConfig {
            max_memory_bytes: DEFAULT_MEMORY_CEILING_BYTES * 4,
            ..LookaheadConfig::default()
        };
        let clamped = LookaheadPreWarmer::new(huge);
        assert_eq!(clamped.stats().memory_budget_bytes, DEFAULT_MEMORY_CEILING_BYTES);

        let tight = LookaheadConfig {
            fps: 30.0,
            max_memory_bytes: 96,
            ..LookaheadConfig::default()
        };
        let mut pw = LookaheadPreWarmer::new(tight);
        pw.set_focus(1.0, 1.0, None);
        for f in [10u64, 30, 31, 32, 33, 34, 35, 100] {
            // 32-byte pseudo-random pattern compresses to ~33 bytes (>25B, <=96B),
            // so storing 8 frames exceeds 96B and forces distance-based eviction.
            let pattern: Vec<u8> = (0..32).map(|i| ((i as u64).wrapping_mul(37) ^ f.wrapping_mul(13)) as u8).collect();
            pw.store_warmed_frame(f, &pattern);
        }
        let st = pw.stats();
        assert!(st.compressed_bytes <= 96);
        assert!(st.evictions > 0);
        // Playhead frame (30) must stay favored over behind/older frames (10).
        assert!(pw.fetch_warmed_frame(30).is_some());
        assert!(pw.fetch_warmed_frame(10).is_none());
    }

    #[test]
    fn rle_roundtrip_and_nan_safety() {
        let mut pw = LookaheadPreWarmer::new(LookaheadConfig::default());
        pw.set_focus(f64::NAN, f64::INFINITY, Some(-5.0));
        assert_eq!(pw.stats().playhead_frame, 0);
        assert_eq!(pw.stats().direction, 1);

        let frame: Vec<u8> = (0..1024).map(|i| ((i / 16) as u8).wrapping_mul(17)).collect();
        pw.store_warmed_frame(0, &frame);
        let restored = pw.fetch_warmed_frame(0);
        assert_eq!(restored.as_deref(), Some(frame.as_slice()));
        assert_eq!(pw.stats().cache_hits, 1);
        assert!(pw.fetch_warmed_frame(999).is_none());
        pw.trim_to_budget();
        assert!(pw.stats().compressed_bytes <= DEFAULT_MEMORY_CEILING_BYTES);
    }
}
