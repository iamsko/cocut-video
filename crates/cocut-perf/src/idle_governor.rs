//! Idle studio lifecycle governor targeting 0 MB idle RAM on weak laptops.

use std::collections::BTreeMap;
use std::time::Duration;

use serde::{Deserialize, Serialize};

/// Policy controlling when idle creative studios should be unloaded.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StudioBudgetConfig {
    /// Seconds of inactivity after which a non-pinned studio emits an unload signal.
    pub idle_unload_after_secs: u64,
    /// Maximum number of active studios before the oldest non-pinned studio is evicted.
    pub max_concurrent_active: usize,
    /// Studio slugs that must never be automatically unloaded.
    pub pinned_studios: Vec<String>,
}

impl Default for StudioBudgetConfig {
    fn default() -> Self {
        Self {
            idle_unload_after_secs: 90,
            max_concurrent_active: 2,
            pinned_studios: Vec::new(),
        }
    }
}

/// Reason an [`UnloadSignal`] was emitted.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum UnloadReason {
    IdleTimeout,
    MemoryPressure,
}

/// Signal instructing the shell/host to release a studio's runtime memory.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct UnloadSignal {
    pub studio_slug: String,
    pub idle_secs: u64,
    pub estimated_freed_bytes: u64,
    pub reason: UnloadReason,
}

/// Tracked memory and activity record for one studio slug.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StudioUsage {
    pub slug: String,
    pub active: bool,
    pub loaded: bool,
    pub last_active_ms: u64,
    pub ram_bytes: u64,
}

/// Tracks last-active timestamps per studio slug and emits unload signals past budget.
#[derive(Clone, Debug)]
pub struct IdleStudioGovernor {
    config: StudioBudgetConfig,
    studios: BTreeMap<String, StudioUsage>,
}

impl IdleStudioGovernor {
    /// Construct a governor with a simple idle timeout duration.
    pub fn new(idle_unload_after: Duration) -> Self {
        Self::with_config(StudioBudgetConfig {
            idle_unload_after_secs: idle_unload_after.as_secs(),
            ..StudioBudgetConfig::default()
        })
    }

    /// Construct a governor with an explicit [`StudioBudgetConfig`].
    pub fn with_config(config: StudioBudgetConfig) -> Self {
        Self { config, studios: BTreeMap::new() }
    }

    /// Read the active configuration.
    pub fn config(&self) -> &StudioBudgetConfig {
        &self.config
    }

    /// Mark `slug` as currently active at `now_ms` with an estimated RAM footprint.
    pub fn touch(&mut self, slug: &str, ram_bytes: u64, now_ms: u64) {
        let entry = self.studios.entry(slug.to_string()).or_insert_with(|| StudioUsage {
            slug: slug.to_string(),
            active: true,
            loaded: true,
            last_active_ms: now_ms,
            ram_bytes,
        });
        entry.active = true;
        entry.loaded = true;
        entry.last_active_ms = now_ms;
        entry.ram_bytes = ram_bytes;
    }

    /// Mark `slug` as backgrounded/inactive (eligible for unloading once idle past budget).
    pub fn mark_inactive(&mut self, slug: &str, now_ms: u64) {
        if let Some(entry) = self.studios.get_mut(slug) {
            entry.active = false;
            entry.last_active_ms = now_ms;
        }
    }

    /// Record that the host finished unloading `slug` (drops tracked RAM to 0 bytes).
    pub fn confirm_unloaded(&mut self, slug: &str) {
        if let Some(entry) = self.studios.get_mut(slug) {
            entry.active = false;
            entry.loaded = false;
            entry.ram_bytes = 0;
        }
    }

    /// Evaluate all tracked studios at `now_ms` and return unload signals for those past budget.
    pub fn poll_unload_signals(&mut self, now_ms: u64) -> Vec<UnloadSignal> {
        let threshold_ms = self.config.idle_unload_after_secs.saturating_mul(1000);
        let mut signals = self.collect_idle_signals(now_ms, threshold_ms);
        self.collect_pressure_signals(now_ms, &mut signals);
        for sig in &signals {
            self.confirm_unloaded(&sig.studio_slug);
        }
        signals
    }

    /// Return slugs of currently loaded studios.
    pub fn loaded_studios(&self) -> Vec<&str> {
        self.studios.values().filter(|s| s.loaded).map(|s| s.slug.as_str()).collect()
    }

    /// Return slugs of currently active (foreground) studios.
    pub fn active_studios(&self) -> Vec<&str> {
        self.studios.values().filter(|s| s.active && s.loaded).map(|s| s.slug.as_str()).collect()
    }

    /// Total estimated RAM currently occupied by all loaded studios.
    pub fn total_tracked_ram_bytes(&self) -> u64 {
        self.studios.values().filter(|s| s.loaded).map(|s| s.ram_bytes).sum()
    }

    /// Total estimated RAM currently held by inactive (idle) studios.
    pub fn idle_ram_bytes(&self) -> u64 {
        self.studios.values().filter(|s| s.loaded && !s.active).map(|s| s.ram_bytes).sum()
    }

    /// Inspect tracked status for a studio slug.
    pub fn status(&self, slug: &str) -> Option<&StudioUsage> {
        self.studios.get(slug)
    }

    fn is_pinned(&self, slug: &str) -> bool {
        self.config.pinned_studios.iter().any(|p| p == slug)
    }

    fn collect_idle_signals(&self, now_ms: u64, threshold_ms: u64) -> Vec<UnloadSignal> {
        let mut out = Vec::new();
        for usage in self.studios.values() {
            if !usage.loaded || usage.active || self.is_pinned(&usage.slug) {
                continue;
            }
            let idle_ms = now_ms.saturating_sub(usage.last_active_ms);
            if idle_ms >= threshold_ms {
                out.push(UnloadSignal {
                    studio_slug: usage.slug.clone(),
                    idle_secs: idle_ms / 1000,
                    estimated_freed_bytes: usage.ram_bytes,
                    reason: UnloadReason::IdleTimeout,
                });
            }
        }
        out
    }

    fn collect_pressure_signals(&self, now_ms: u64, out: &mut Vec<UnloadSignal>) {
        if self.config.max_concurrent_active == 0 {
            return;
        }
        let mut candidates: Vec<&StudioUsage> = self
            .studios
            .values()
            .filter(|s| s.loaded && !self.is_pinned(&s.slug) && !out.iter().any(|sig| sig.studio_slug == s.slug))
            .collect();
        let active_count = self.studios.values().filter(|s| s.loaded).count().saturating_sub(out.len());
        if active_count <= self.config.max_concurrent_active {
            return;
        }
        let excess = active_count - self.config.max_concurrent_active;
        candidates.sort_by_key(|s| (s.active, s.last_active_ms));
        for usage in candidates.into_iter().take(excess) {
            out.push(UnloadSignal {
                studio_slug: usage.slug.clone(),
                idle_secs: now_ms.saturating_sub(usage.last_active_ms) / 1000,
                estimated_freed_bytes: usage.ram_bytes,
                reason: UnloadReason::MemoryPressure,
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use crate::idle_governor::{IdleStudioGovernor, StudioBudgetConfig, UnloadReason};

    #[test]
    fn governor_unloads_idle_studios_to_zero_idle_ram() {
        let mut gov = IdleStudioGovernor::new(Duration::from_secs(60));
        gov.touch("photo", 180 * 1024 * 1024, 1_000);
        gov.touch("vector", 96 * 1024 * 1024, 2_000);
        gov.mark_inactive("photo", 10_000);

        // Before 60s timeout: nothing unloaded.
        assert!(gov.poll_unload_signals(50_000).is_empty());
        assert_eq!(gov.idle_ram_bytes(), 180 * 1024 * 1024);

        // After 60s timeout: photo emits IdleTimeout and idle RAM drops to 0.
        let signals = gov.poll_unload_signals(75_000);
        assert_eq!(signals.len(), 1);
        assert_eq!(signals[0].studio_slug, "photo");
        assert_eq!(signals[0].reason, UnloadReason::IdleTimeout);
        assert_eq!(signals[0].idle_secs, 65);
        assert_eq!(gov.idle_ram_bytes(), 0);
        assert_eq!(gov.loaded_studios(), vec!["vector"]);
    }

    #[test]
    fn governor_respects_pins_and_memory_pressure_cap() {
        let cfg = StudioBudgetConfig {
            idle_unload_after_secs: 300,
            max_concurrent_active: 2,
            pinned_studios: vec!["photo".into()],
        };
        let mut gov = IdleStudioGovernor::with_config(cfg);
        gov.touch("photo", 100, 1_000);
        gov.touch("vector", 200, 2_000);
        gov.touch("motion", 300, 3_000);
        gov.mark_inactive("photo", 1_500);

        let signals = gov.poll_unload_signals(10_000);
        assert_eq!(signals.len(), 1);
        assert_eq!(signals[0].studio_slug, "vector");
        assert_eq!(signals[0].reason, UnloadReason::MemoryPressure);
        assert!(gov.status("photo").unwrap().loaded);
    }
}
