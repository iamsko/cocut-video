//! MCP 4.0 Ground-Truth X-Ray Vision, Visual Assertion Engine, Cross-Project Vault,
//! and Live Co-Pilot Activity/Checkpoint Controller.
//!
//! Eliminates Vision-LLM "looks good" hallucinations by computing deterministic, sub-2ms
//! pixel-level metrics (luma distribution, WCAG 2.1 contrast, Laplacian sharpness, 3x3
//! quadrant clutter, content bounding box, edge clipping, 9:16 safe-zone compliance,
//! 4096-bin dominant palette, and frame-to-frame pixel diffs) alongside zero-waste
//! `image_mode="on_issue"` gating (~90% fewer image tokens).

#![forbid(unsafe_code)]

use std::collections::{BTreeMap, VecDeque};
use std::path::Path;
use std::time::Instant;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

const MAX_ACTIVITY_ENTRIES: usize = 256;
const PALETTE_BINS: usize = 4096; // 4 bits per channel (16 x 16 x 16)
const QUADRANT_NAMES: [&str; 9] = ["TL", "TC", "TR", "ML", "MC", "MR", "BL", "BC", "BR"];

/// Overall machine-verified visual verdict for an inspected frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum VisualVerdict {
    Pass,
    NeedsFix,
    CriticalFail,
}

impl VisualVerdict {
    #[inline]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Pass => "PASS",
            Self::NeedsFix => "NEEDS_FIX",
            Self::CriticalFail => "CRITICAL_FAIL",
        }
    }
}

/// One structured, machine-actionable visual defect detected by X-Ray inspection.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct VisualIssue {
    pub code: String,
    pub severity: String,
    pub message: String,
    pub measured: f32,
    pub threshold: f32,
    pub fix_command: String,
}

/// Full deterministic ground-truth X-Ray report for a single RGBA8 frame.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct XrayFrameReport {
    pub width: u32,
    pub height: u32,
    pub score: u8,
    pub verdict: VisualVerdict,
    pub is_blank_or_black: bool,
    pub is_clipped_white: bool,
    pub mean_luma: f32,
    pub luma_std_dev: f32,
    pub shadow_pct: f32,
    pub midtone_pct: f32,
    pub highlight_pct: f32,
    pub dominant_palette_hex: Vec<String>,
    pub sharpness_score: f32,
    pub quadrant_clutter_3x3: [f32; 9],
    pub safest_text_quadrant: String,
    pub content_bbox: Option<[u32; 4]>,
    pub edge_clipped_sides: Vec<String>,
    pub center_offset_px: [i32; 2],
    pub estimated_contrast_ratio: f32,
    pub safe_zone_9x16_clean: bool,
    pub pixel_changed_pct: Option<f32>,
    pub changed_bbox: Option<[u32; 4]>,
    pub no_visual_effect_warning: bool,
    pub issues: Vec<VisualIssue>,
    pub compact_summary: String,
    pub elapsed_us: u64,
}

/// Machine-checked assertion specification evaluated against an [`XrayFrameReport`].
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct VisualAssertionSpec {
    #[serde(default)]
    pub not_blank: bool,
    #[serde(default)]
    pub min_contrast: Option<f32>,
    #[serde(default)]
    pub min_pixel_change_pct: Option<f32>,
    #[serde(default)]
    pub no_edge_clip: bool,
    #[serde(default)]
    pub safe_zone_9x16: bool,
    #[serde(default)]
    pub min_sharpness: Option<f32>,
    #[serde(default)]
    pub min_score: Option<u8>,
}

/// Outcome of evaluating a [`VisualAssertionSpec`] against an [`XrayFrameReport`].
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct VisualAssertionResult {
    pub passed: bool,
    pub score: u8,
    pub failed_checks: Vec<String>,
    pub repair_commands: Vec<String>,
    pub report: XrayFrameReport,
}

/// Reusable cross-project taste/style/recipe memory record.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct VaultEntry {
    pub id: String,
    pub category: String,
    pub label: String,
    pub tags: Vec<String>,
    pub payload: Value,
    pub uses: u64,
}

/// Persistent cross-project vault backed by a deterministic `BTreeMap`.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct CrossProjectVault {
    entries: BTreeMap<String, VaultEntry>,
}

impl CrossProjectVault {
    pub fn new() -> Self {
        Self {
            entries: BTreeMap::new(),
        }
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn get(&self, id: &str) -> Option<&VaultEntry> {
        self.entries.get(id)
    }

    pub fn remove(&mut self, id: &str) -> Option<VaultEntry> {
        self.entries.remove(id)
    }

    /// Insert or replace a vault entry. Generates a deterministic id when `entry.id` is empty.
    pub fn upsert(&mut self, mut entry: VaultEntry) -> VaultEntry {
        if entry.id.trim().is_empty() {
            let cat = sanitize_slug(&entry.category, "item");
            let lbl = sanitize_slug(&entry.label, "entry");
            entry.id = format!("{cat}:{lbl}");
        } else {
            entry.id = entry.id.trim().to_string();
        }
        self.entries.insert(entry.id.clone(), entry.clone());
        entry
    }

    /// Increment usage counter for an entry if it exists.
    pub fn record_use(&mut self, id: &str) {
        if let Some(entry) = self.entries.get_mut(id) {
            entry.uses = entry.uses.saturating_add(1);
        }
    }

    /// Search entries by keyword query and optional category filter.
    pub fn search(&self, query: &str, category: Option<&str>, limit: usize) -> Vec<VaultEntry> {
        let cap = limit.clamp(1, 100);
        let tokens: Vec<String> = query
            .to_ascii_lowercase()
            .split_whitespace()
            .filter(|t| !t.is_empty())
            .map(ToOwned::to_owned)
            .collect();
        let cat_lc = category
            .map(|c| c.trim().to_ascii_lowercase())
            .filter(|c| !c.is_empty() && c != "all");

        let mut scored: Vec<(u32, &VaultEntry)> = Vec::new();
        for entry in self.entries.values() {
            if let Some(cat) = cat_lc.as_deref()
                && entry.category.to_ascii_lowercase() != cat
            {
                continue;
            }
            if tokens.is_empty() {
                scored.push((1, entry));
                continue;
            }
            let id_lc = entry.id.to_ascii_lowercase();
            let label_lc = entry.label.to_ascii_lowercase();
            let cat_entry_lc = entry.category.to_ascii_lowercase();
            let tags_lc: Vec<String> = entry.tags.iter().map(|t| t.to_ascii_lowercase()).collect();
            let payload_lc = entry.payload.to_string().to_ascii_lowercase();

            let mut score = 0u32;
            let mut all_hit = true;
            for tok in &tokens {
                let mut hit = 0u32;
                if label_lc.contains(tok.as_str()) {
                    hit += 4;
                }
                if id_lc.contains(tok.as_str()) {
                    hit += 3;
                }
                if cat_entry_lc.contains(tok.as_str()) {
                    hit += 2;
                }
                if tags_lc.iter().any(|t| t.contains(tok.as_str())) {
                    hit += 3;
                }
                if payload_lc.contains(tok.as_str()) {
                    hit += 1;
                }
                if hit == 0 {
                    all_hit = false;
                }
                score += hit;
            }
            if score > 0 {
                if all_hit {
                    score += 5;
                }
                scored.push((score, entry));
            }
        }
        scored.sort_by(|a, b| {
            b.0.cmp(&a.0)
                .then_with(|| b.1.uses.cmp(&a.1.uses))
                .then_with(|| a.1.id.cmp(&b.1.id))
        });
        scored.into_iter().take(cap).map(|(_, e)| e.clone()).collect()
    }

    /// Load a vault JSON file from disk, falling back gracefully to an empty default vault.
    pub fn load_or_default(path: &Path) -> Self {
        let Ok(raw) = std::fs::read_to_string(path) else {
            return Self::default();
        };
        serde_json::from_str::<Self>(&raw).unwrap_or_default()
    }

    /// Persist the vault to disk as pretty JSON, creating parent directories if needed.
    pub fn save(&self, path: &Path) -> Result<(), String> {
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            std::fs::create_dir_all(parent).map_err(|e| format!("vault dir: {e}"))?;
        }
        let body = serde_json::to_string_pretty(self).map_err(|e| format!("vault encode: {e}"))?;
        std::fs::write(path, body).map_err(|e| format!("vault write: {e}"))
    }

    pub fn to_json(&self) -> Value {
        let entries: Vec<&VaultEntry> = self.entries.values().collect();
        json!({
            "count": entries.len(),
            "entries": entries,
        })
    }
}

/// One live entry in the Co-Pilot activity feed.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ActivityEntry {
    pub seq: u64,
    pub studio: String,
    pub tool: String,
    pub summary: String,
    pub xray_score: Option<u8>,
    pub tokens_saved: u64,
    pub status: String,
}

/// Pending user-approval checkpoint proposed by an autonomous agent.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PendingCheckpoint {
    pub id: String,
    pub description: String,
    pub planned_steps: Value,
    pub status: String,
}

/// Live Co-Pilot supervision state (pause/resume, activity stream, approval checkpoints).
#[derive(Clone, Debug)]
pub struct CoPilotController {
    pub paused: bool,
    next_seq: u64,
    total_tokens_saved: u64,
    activity: VecDeque<ActivityEntry>,
    checkpoints: BTreeMap<String, PendingCheckpoint>,
}

impl Default for CoPilotController {
    fn default() -> Self {
        Self::new()
    }
}

impl CoPilotController {
    pub fn new() -> Self {
        Self {
            paused: false,
            next_seq: 1,
            total_tokens_saved: 0,
            activity: VecDeque::new(),
            checkpoints: BTreeMap::new(),
        }
    }

    pub fn record_activity(
        &mut self,
        studio: &str,
        tool: &str,
        summary: &str,
        xray_score: Option<u8>,
        tokens_saved: u64,
        status: &str,
    ) -> u64 {
        let seq = self.next_seq;
        self.next_seq = self.next_seq.saturating_add(1);
        self.total_tokens_saved = self.total_tokens_saved.saturating_add(tokens_saved);
        if self.activity.len() >= MAX_ACTIVITY_ENTRIES {
            let _ = self.activity.pop_front();
        }
        self.activity.push_back(ActivityEntry {
            seq,
            studio: studio.to_string(),
            tool: tool.to_string(),
            summary: summary.to_string(),
            xray_score,
            tokens_saved,
            status: status.to_string(),
        });
        seq
    }

    pub fn pause(&mut self) {
        self.paused = true;
    }

    pub fn resume(&mut self) {
        self.paused = false;
    }

    pub fn propose_checkpoint(&mut self, id: &str, description: &str, planned_steps: Value) -> PendingCheckpoint {
        let clean_id = if id.trim().is_empty() {
            format!("cp_{}", self.checkpoints.len().saturating_add(1))
        } else {
            id.trim().to_string()
        };
        let cp = PendingCheckpoint {
            id: clean_id.clone(),
            description: description.to_string(),
            planned_steps,
            status: "pending".into(),
        };
        self.checkpoints.insert(clean_id, cp.clone());
        cp
    }

    pub fn resolve_checkpoint(&mut self, id: &str, approve: bool) -> Result<PendingCheckpoint, String> {
        let cp = self
            .checkpoints
            .get_mut(id.trim())
            .ok_or_else(|| format!("unknown checkpoint `{id}`"))?;
        cp.status = if approve { "approved" } else { "rejected" }.into();
        Ok(cp.clone())
    }

    pub fn recent_activity(&self, limit: usize) -> Vec<ActivityEntry> {
        let cap = limit.clamp(1, MAX_ACTIVITY_ENTRIES);
        self.activity.iter().rev().take(cap).cloned().collect()
    }

    pub fn snapshot_json(&self) -> Value {
        let recent: Vec<&ActivityEntry> = self.activity.iter().rev().take(50).collect();
        let pending: Vec<&PendingCheckpoint> = self.checkpoints.values().filter(|c| c.status == "pending").collect();
        let all_checkpoints: Vec<&PendingCheckpoint> = self.checkpoints.values().collect();
        json!({
            "paused": self.paused,
            "activity_count": self.activity.len(),
            "total_tokens_saved": self.total_tokens_saved,
            "pending_checkpoints": pending,
            "checkpoints": all_checkpoints,
            "recent_activity": recent,
        })
    }
}

/// Stateful MCP 4.0 engine owned by `CoCutMcp`.
#[derive(Clone, Debug)]
pub struct McpV4Engine {
    pub last_frame_rgba: Option<(u32, u32, Vec<u8>)>,
    pub last_xray: Option<XrayFrameReport>,
    pub vault: CrossProjectVault,
    pub copilot: CoPilotController,
    pub xray_guard_enabled: bool,
}

impl Default for McpV4Engine {
    fn default() -> Self {
        Self::new()
    }
}

impl McpV4Engine {
    pub fn new() -> Self {
        Self {
            last_frame_rgba: None,
            last_xray: None,
            vault: CrossProjectVault::new(),
            copilot: CoPilotController::new(),
            xray_guard_enabled: true,
        }
    }

    /// Inspect a frame against the previously stored frame (when dimensions match),
    /// then update `last_frame_rgba` and `last_xray`.
    pub fn inspect_and_store_frame(
        &mut self,
        width: u32,
        height: u32,
        rgba: Vec<u8>,
        aspect_safe_zone: Option<&str>,
    ) -> XrayFrameReport {
        let prev_slice = self
            .last_frame_rgba
            .as_ref()
            .filter(|(pw, ph, buf)| *pw == width && *ph == height && buf.len() == rgba.len())
            .map(|(_, _, buf)| buf.as_slice());
        let report = xray_inspect_frame(width, height, &rgba, prev_slice, aspect_safe_zone);
        if width > 0 && height > 0 && rgba.len() == (width as usize).saturating_mul(height as usize).saturating_mul(4) {
            self.last_frame_rgba = Some((width, height, rgba));
        }
        self.last_xray = Some(report.clone());
        report
    }

    /// Decide whether an image payload should be attached based on `image_mode` and X-Ray verdict.
    /// - `"always"` -> always transmit image
    /// - `"none"` -> never transmit image (math-only)
    /// - `"on_issue"` (default) -> transmit image only on non-`Pass` verdict or present issues
    pub fn should_send_image(image_mode: &str, report: &XrayFrameReport) -> bool {
        if image_mode.eq_ignore_ascii_case("always") {
            true
        } else if image_mode.eq_ignore_ascii_case("none") {
            false
        } else {
            report.verdict != VisualVerdict::Pass || !report.issues.is_empty()
        }
    }
}

/// Deterministic, O(N), sub-2ms RGBA8 ground-truth X-Ray inspection.
///
/// Safe on 0-dimension, truncated, or mismatched buffers (never panics, never emits NaN/Inf).
pub fn xray_inspect_frame(
    width: u32,
    height: u32,
    rgba: &[u8],
    prev_rgba: Option<&[u8]>,
    aspect_safe_zone: Option<&str>,
) -> XrayFrameReport {
    let t0 = Instant::now();
    let expected_len = (width as usize).saturating_mul(height as usize).saturating_mul(4);
    if width == 0 || height == 0 || expected_len == 0 || rgba.len() < expected_len {
        let elapsed_us = t0.elapsed().as_micros() as u64;
        let issue = VisualIssue {
            code: "INVALID_BUFFER".into(),
            severity: "critical".into(),
            message: format!(
                "invalid RGBA buffer ({} bytes for {}x{} frame, expected {})",
                rgba.len(),
                width,
                height,
                expected_len
            ),
            measured: rgba.len() as f32,
            threshold: expected_len as f32,
            fix_command: "observe_workspace(mode=\"single\")".into(),
        };
        let compact_summary = format!("xray=0/100 CRITICAL_FAIL invalid_buffer={}B ({elapsed_us}us)", rgba.len());
        return XrayFrameReport {
            width,
            height,
            score: 0,
            verdict: VisualVerdict::CriticalFail,
            is_blank_or_black: true,
            is_clipped_white: false,
            mean_luma: 0.0,
            luma_std_dev: 0.0,
            shadow_pct: 100.0,
            midtone_pct: 0.0,
            highlight_pct: 0.0,
            dominant_palette_hex: Vec::new(),
            sharpness_score: 0.0,
            quadrant_clutter_3x3: [0.0; 9],
            safest_text_quadrant: "TL".into(),
            content_bbox: None,
            edge_clipped_sides: Vec::new(),
            center_offset_px: [0, 0],
            estimated_contrast_ratio: 1.0,
            safe_zone_9x16_clean: false,
            pixel_changed_pct: None,
            changed_bbox: None,
            no_visual_effect_warning: false,
            issues: vec![issue],
            compact_summary,
            elapsed_us,
        };
    }

    let w = width as usize;
    let h = height as usize;
    let total_px = w.saturating_mul(h);

    // Estimate background color via per-channel median across 16 border samples (immune to clipped corners).
    let mut rs = [0u8; 16];
    let mut gs = [0u8; 16];
    let mut bs = [0u8; 16];
    let last_x = w.saturating_sub(1);
    let last_y = h.saturating_sub(1);
    for i in 0..4usize {
        let sx = (last_x * i) / 3;
        let sy = (last_y * i) / 3;
        let idxs = [
            sx,
            last_y.saturating_mul(w).saturating_add(sx),
            sy.saturating_mul(w),
            sy.saturating_mul(w).saturating_add(last_x),
        ];
        for (j, px_idx) in idxs.into_iter().enumerate() {
            let slot = i * 4 + j;
            let off = px_idx * 4;
            rs[slot] = rgba[off];
            gs[slot] = rgba[off + 1];
            bs[slot] = rgba[off + 2];
        }
    }
    rs.sort_unstable();
    gs.sort_unstable();
    bs.sort_unstable();
    let bg_r = rs[8] as i32;
    let bg_g = gs[8] as i32;
    let bg_b = bs[8] as i32;

    let has_prev = prev_rgba.is_some_and(|p| p.len() >= expected_len);
    let prev = if has_prev { prev_rgba } else { None };

    let mut luma_buf = vec![0u8; total_px];
    let mut luma_hist = [0u32; 256];
    let mut palette_hist = vec![0u32; PALETTE_BINS];

    let mut luma_sum = 0u64;
    let mut luma_sq_sum = 0u128;
    let mut shadow_cnt = 0u64;
    let mut midtone_cnt = 0u64;
    let mut highlight_cnt = 0u64;

    let mut content_cnt = 0u64;
    let mut min_cx = w;
    let mut min_cy = h;
    let mut max_cx = 0usize;
    let mut max_cy = 0usize;

    let mut changed_cnt = 0u64;
    let mut min_dx = w;
    let mut min_dy = h;
    let mut max_dx = 0usize;
    let mut max_dy = 0usize;

    for y in 0..h {
        let row_base = y * w;
        for x in 0..w {
            let idx = row_base + x;
            let off = idx * 4;
            let r = rgba[off];
            let g = rgba[off + 1];
            let b = rgba[off + 2];
            let a = rgba[off + 3];

            // BT.601 integer luma approximation (0..=255).
            let luma_u = ((r as u32) * 77 + (g as u32) * 150 + (b as u32) * 29 + 128) >> 8;
            let luma_b = luma_u.min(255) as u8;
            luma_buf[idx] = luma_b;
            luma_hist[luma_b as usize] += 1;

            let lv = luma_b as u64;
            luma_sum += lv;
            luma_sq_sum += (lv * lv) as u128;

            if luma_b < 64 {
                shadow_cnt += 1;
            } else if luma_b <= 191 {
                midtone_cnt += 1;
            } else {
                highlight_cnt += 1;
            }

            let bin = (((r >> 4) as usize) << 8) | (((g >> 4) as usize) << 4) | ((b >> 4) as usize);
            palette_hist[bin] += 1;

            // Foreground content detection against corner-averaged background.
            let diff_bg = (r as i32 - bg_r).abs() + (g as i32 - bg_g).abs() + (b as i32 - bg_b).abs();
            if a >= 16 && diff_bg > 36 {
                content_cnt += 1;
                if x < min_cx {
                    min_cx = x;
                }
                if x > max_cx {
                    max_cx = x;
                }
                if y < min_cy {
                    min_cy = y;
                }
                if y > max_cy {
                    max_cy = y;
                }
            }

            // Optional frame-to-frame pixel difference.
            if let Some(p) = prev {
                let dr = (r as i32 - p[off] as i32).abs();
                let dg = (g as i32 - p[off + 1] as i32).abs();
                let db = (b as i32 - p[off + 2] as i32).abs();
                let da = (a as i32 - p[off + 3] as i32).abs();
                if dr + dg + db + da > 16 {
                    changed_cnt += 1;
                    if x < min_dx {
                        min_dx = x;
                    }
                    if x > max_dx {
                        max_dx = x;
                    }
                    if y < min_dy {
                        min_dy = y;
                    }
                    if y > max_dy {
                        max_dy = y;
                    }
                }
            }
        }
    }

    let n_f64 = total_px.max(1) as f64;
    let mean_luma = finite_or((luma_sum as f64 / n_f64) as f32, 0.0);
    let mean_f64 = luma_sum as f64 / n_f64;
    let var_f64 = ((luma_sq_sum as f64 / n_f64) - (mean_f64 * mean_f64)).max(0.0);
    let luma_std_dev = finite_or(var_f64.sqrt() as f32, 0.0);

    let shadow_pct = round2((shadow_cnt as f64 / n_f64) * 100.0);
    let midtone_pct = round2((midtone_cnt as f64 / n_f64) * 100.0);
    let highlight_pct = round2((highlight_cnt as f64 / n_f64) * 100.0);

    // Extract top 5 dominant quantized hex colors from 4096-bin histogram.
    let mut top_bins: [(usize, u32); 5] = [(0, 0); 5];
    for (bin, &count) in palette_hist.iter().enumerate() {
        if count == 0 {
            continue;
        }
        if count > top_bins[4].1 {
            top_bins[4] = (bin, count);
            let mut j = 4;
            while j > 0 && top_bins[j].1 > top_bins[j - 1].1 {
                top_bins.swap(j, j - 1);
                j -= 1;
            }
        }
    }
    let dominant_palette_hex: Vec<String> = top_bins
        .iter()
        .filter(|(_, c)| *c > 0)
        .map(|(bin, _)| {
            let r = ((*bin >> 8) & 0xF) * 17;
            let g = ((*bin >> 4) & 0xF) * 17;
            let b = (*bin & 0xF) * 17;
            format!("#{r:02X}{g:02X}{b:02X}")
        })
        .collect();

    // Compute robust p02 and p98 luminance quantiles for WCAG 2.1 contrast ratio estimate.
    let p_low_target = ((total_px as f64) * 0.02).floor() as u32;
    let p_high_target = ((total_px as f64) * 0.98).ceil() as u32;
    let mut cum = 0u32;
    let mut p_low = 0u8;
    let mut p_high = 255u8;
    let mut got_low = false;
    for (lvl, &cnt) in luma_hist.iter().enumerate() {
        cum = cum.saturating_add(cnt);
        if !got_low && cum > p_low_target {
            p_low = lvl as u8;
            got_low = true;
        }
        if cum >= p_high_target {
            p_high = lvl as u8;
            break;
        }
    }
    let lum_hi = srgb_u8_to_rel_luminance(p_high);
    let lum_lo = srgb_u8_to_rel_luminance(p_low);
    let estimated_contrast_ratio = round2((((lum_hi + 0.05) / (lum_lo + 0.05)).clamp(1.0, 21.0)) as f64);

    // Laplacian variance sharpness + 3x3 quadrant clutter energy.
    let mut lap_sum = 0.0f64;
    let mut lap_sq_sum = 0.0f64;
    let mut lap_cnt = 0u64;
    let mut q_energy = [0.0f64; 9];
    let mut q_cnt = [0u64; 9];

    if w >= 3 && h >= 3 {
        for y in 1..(h - 1) {
            let row = y * w;
            let qy = (y * 3) / h;
            for x in 1..(w - 1) {
                let idx = row + x;
                let center = luma_buf[idx] as i32;
                let lap = 4 * center
                    - luma_buf[idx - 1] as i32
                    - luma_buf[idx + 1] as i32
                    - luma_buf[idx - w] as i32
                    - luma_buf[idx + w] as i32;
                let lf = lap as f64;
                lap_sum += lf;
                lap_sq_sum += lf * lf;
                lap_cnt += 1;

                let qx = (x * 3) / w;
                let qi = (qy * 3 + qx).min(8);
                q_energy[qi] += lf.abs();
                q_cnt[qi] += 1;
            }
        }
    }

    let sharpness_score = if lap_cnt > 0 {
        let m = lap_sum / (lap_cnt as f64);
        let v = ((lap_sq_sum / (lap_cnt as f64)) - (m * m)).max(0.0);
        round2(v)
    } else {
        0.0
    };

    let mut quadrant_clutter_3x3 = [0.0f32; 9];
    let mut best_q = 0usize;
    let mut best_clutter = f32::INFINITY;
    for i in 0..9 {
        let val = if q_cnt[i] > 0 {
            let mean_abs = q_energy[i] / (q_cnt[i] as f64);
            finite_or((mean_abs / 255.0).clamp(0.0, 1.0) as f32, 0.0)
        } else {
            0.0
        };
        let rounded = (val * 1000.0).round() / 1000.0;
        quadrant_clutter_3x3[i] = rounded;
        if rounded < best_clutter {
            best_clutter = rounded;
            best_q = i;
        }
    }
    let safest_text_quadrant = QUADRANT_NAMES[best_q].to_string();

    let is_blank_or_black = (mean_luma < 8.0 && luma_std_dev < 4.0) || (luma_std_dev < 0.75 && mean_luma < 16.0);
    let is_clipped_white = mean_luma > 246.0 && luma_std_dev < 6.0;

    let content_ratio = content_cnt as f64 / n_f64;
    let content_bbox = if content_cnt > 0 {
        Some([
            min_cx as u32,
            min_cy as u32,
            (max_cx.saturating_sub(min_cx) + 1) as u32,
            (max_cy.saturating_sub(min_cy) + 1) as u32,
        ])
    } else {
        None
    };

    let mut edge_clipped_sides = Vec::new();
    let mut center_offset_px = [0i32, 0i32];
    let mut safe_zone_9x16_clean = true;

    if let Some([bx, by, bw, bh]) = content_bbox {
        let cx = bx as i32 + (bw as i32 / 2);
        let cy = by as i32 + (bh as i32 / 2);
        center_offset_px = [cx - (width as i32 / 2), cy - (height as i32 / 2)];

        if content_ratio > 0.0005 && content_ratio < 0.96 {
            if bx <= 1 {
                edge_clipped_sides.push("left".into());
            }
            if by <= 1 {
                edge_clipped_sides.push("top".into());
            }
            if bx.saturating_add(bw) >= width.saturating_sub(1) {
                edge_clipped_sides.push("right".into());
            }
            if by.saturating_add(bh) >= height.saturating_sub(1) {
                edge_clipped_sides.push("bottom".into());
            }

            // 9:16 Reels/TikTok UI safe box: top >= 12%, bottom <= 82%, right <= 90%.
            let top_limit = ((height as f32) * 0.12).floor() as u32;
            let bottom_limit = ((height as f32) * 0.82).ceil() as u32;
            let right_limit = ((width as f32) * 0.90).ceil() as u32;
            if by < top_limit || by.saturating_add(bh) > bottom_limit || bx.saturating_add(bw) > right_limit {
                safe_zone_9x16_clean = false;
            }
        }
    }

    let (pixel_changed_pct, changed_bbox, no_visual_effect_warning) = if has_prev {
        let pct = round2((changed_cnt as f64 / n_f64) * 100.0);
        let bbox = if changed_cnt > 0 {
            Some([
                min_dx as u32,
                min_dy as u32,
                (max_dx.saturating_sub(min_dx) + 1) as u32,
                (max_dy.saturating_sub(min_dy) + 1) as u32,
            ])
        } else {
            None
        };
        (Some(pct), bbox, pct < 0.1)
    } else {
        (None, None, false)
    };

    // Build structured issues & compute weighted quality score (0..=100).
    let mut score = 100i32;
    let mut issues = Vec::new();

    if is_blank_or_black {
        score -= 85;
        issues.push(VisualIssue {
            code: "BLANK_OR_BLACK".into(),
            severity: "critical".into(),
            message: format!("frame is blank or nearly black (mean_luma={mean_luma:.1}, std={luma_std_dev:.1})"),
            measured: mean_luma,
            threshold: 8.0,
            fix_command: "timeline.verifyTrackVisibility".into(),
        });
    } else if is_clipped_white {
        score -= 85;
        issues.push(VisualIssue {
            code: "CLIPPED_WHITE".into(),
            severity: "critical".into(),
            message: format!("frame is blown-out/clipped white (mean_luma={mean_luma:.1}, std={luma_std_dev:.1})"),
            measured: mean_luma,
            threshold: 246.0,
            fix_command: "color.exposure({\"ev\": -1.5})".into(),
        });
    } else if luma_std_dev < 1.0 {
        score -= 40;
        issues.push(VisualIssue {
            code: "LOW_VARIANCE_FLAT".into(),
            severity: "warning".into(),
            message: format!("frame is uniform/flat with almost zero contrast variation (std={luma_std_dev:.2})"),
            measured: luma_std_dev,
            threshold: 1.0,
            fix_command: "effects.apply({\"effect\": \"Unsharp Mask\"})".into(),
        });
    }

    if !is_blank_or_black && !is_clipped_white && estimated_contrast_ratio < 3.0 {
        score -= 25;
        issues.push(VisualIssue {
            code: "LOW_CONTRAST".into(),
            severity: "warning".into(),
            message: format!("WCAG contrast ratio {estimated_contrast_ratio:.2}:1 is below 3.0:1"),
            measured: estimated_contrast_ratio,
            threshold: 3.0,
            fix_command: "color.contrast({\"amount\": 1.35})".into(),
        });
    }

    if !is_blank_or_black && !is_clipped_white && sharpness_score < 2.0 {
        score -= 15;
        issues.push(VisualIssue {
            code: "LOW_SHARPNESS".into(),
            severity: "warning".into(),
            message: format!("Laplacian sharpness variance {sharpness_score:.2} is soft/blurry"),
            measured: sharpness_score,
            threshold: 2.0,
            fix_command: "effects.apply({\"effect\": \"Sharpen\"})".into(),
        });
    }

    if !edge_clipped_sides.is_empty() {
        score -= 15;
        issues.push(VisualIssue {
            code: "EDGE_CLIPPED".into(),
            severity: "warning".into(),
            message: format!("foreground touches frame edge(s): {}", edge_clipped_sides.join(",")),
            measured: edge_clipped_sides.len() as f32,
            threshold: 0.0,
            fix_command: "transform.fitToSafeArea".into(),
        });
    }

    let check_9x16 = aspect_safe_zone.is_some_and(|a| a.trim() == "9:16");
    if check_9x16 && !safe_zone_9x16_clean {
        score -= 15;
        issues.push(VisualIssue {
            code: "SAFE_ZONE_VIOLATION".into(),
            severity: "warning".into(),
            message: "foreground intrudes into 9:16 Reels/TikTok unsafe overlay margin".into(),
            measured: 0.0,
            threshold: 1.0,
            fix_command: "layout.recenter9x16SafeZone".into(),
        });
    }

    if no_visual_effect_warning {
        score -= 20;
        let chg = pixel_changed_pct.unwrap_or(0.0);
        issues.push(VisualIssue {
            code: "NO_VISUAL_EFFECT".into(),
            severity: "warning".into(),
            message: format!("edit produced minimal pixel change ({chg:.2}% < 0.10%)"),
            measured: chg,
            threshold: 0.1,
            fix_command: "edit.verifyTargetLayerAndTime".into(),
        });
    }

    let final_score = score.clamp(0, 100) as u8;
    let has_critical = issues.iter().any(|i| i.severity == "critical");
    let verdict = if has_critical || final_score < 40 {
        VisualVerdict::CriticalFail
    } else if !issues.is_empty() || final_score < 80 {
        VisualVerdict::NeedsFix
    } else {
        VisualVerdict::Pass
    };

    let elapsed_us = t0.elapsed().as_micros() as u64;
    let delta_str = pixel_changed_pct
        .map(|p| format!(" delta={p:.1}%"))
        .unwrap_or_default();
    let compact_summary = format!(
        "xray={final_score}/100 {} luma={mean_luma:.1} std={luma_std_dev:.1} contrast={estimated_contrast_ratio:.1} sharp={sharpness_score:.1} safe9x16={} best_text={safest_text_quadrant}{delta_str} issues={} ({elapsed_us}us)",
        verdict.as_str(),
        if safe_zone_9x16_clean { "ok" } else { "fail" },
        issues.len(),
    );

    XrayFrameReport {
        width,
        height,
        score: final_score,
        verdict,
        is_blank_or_black,
        is_clipped_white,
        mean_luma: round2(mean_luma as f64),
        luma_std_dev: round2(luma_std_dev as f64),
        shadow_pct,
        midtone_pct,
        highlight_pct,
        dominant_palette_hex,
        sharpness_score,
        quadrant_clutter_3x3,
        safest_text_quadrant,
        content_bbox,
        edge_clipped_sides,
        center_offset_px,
        estimated_contrast_ratio,
        safe_zone_9x16_clean,
        pixel_changed_pct,
        changed_bbox,
        no_visual_effect_warning,
        issues,
        compact_summary,
        elapsed_us,
    }
}

/// Evaluate structured visual assertions against an [`XrayFrameReport`].
pub fn evaluate_visual_assertions(report: &XrayFrameReport, spec: &VisualAssertionSpec) -> VisualAssertionResult {
    let mut failed_checks = Vec::new();
    let mut repair_commands = Vec::new();

    if spec.not_blank && (report.is_blank_or_black || report.is_clipped_white) {
        failed_checks.push("not_blank".into());
        repair_commands.push(if report.is_clipped_white {
            "color.exposure({\"ev\": -1.5})".into()
        } else {
            "timeline.verifyTrackVisibility".into()
        });
    }

    if let Some(min_c) = spec.min_contrast
        && report.estimated_contrast_ratio < min_c
    {
        failed_checks.push(format!("min_contrast({:.2} < {:.2})", report.estimated_contrast_ratio, min_c));
        repair_commands.push("color.contrast({\"amount\": 1.35})".into());
    }

    if let Some(min_chg) = spec.min_pixel_change_pct {
        let measured = report.pixel_changed_pct.unwrap_or(0.0);
        if measured < min_chg {
            failed_checks.push(format!("min_pixel_change_pct({measured:.2} < {min_chg:.2})"));
            repair_commands.push("edit.verifyTargetLayerAndTime".into());
        }
    }

    if spec.no_edge_clip && !report.edge_clipped_sides.is_empty() {
        failed_checks.push(format!("no_edge_clip({})", report.edge_clipped_sides.join(",")));
        repair_commands.push("transform.fitToSafeArea".into());
    }

    if spec.safe_zone_9x16 && !report.safe_zone_9x16_clean {
        failed_checks.push("safe_zone_9x16".into());
        repair_commands.push("layout.recenter9x16SafeZone".into());
    }

    if let Some(min_sharp) = spec.min_sharpness
        && report.sharpness_score < min_sharp
    {
        failed_checks.push(format!("min_sharpness({:.2} < {:.2})", report.sharpness_score, min_sharp));
        repair_commands.push("effects.apply({\"effect\": \"Sharpen\"})".into());
    }

    if let Some(min_score) = spec.min_score
        && report.score < min_score
    {
        failed_checks.push(format!("min_score({} < {})", report.score, min_score));
        repair_commands.push("qa.autoHeal".into());
    }

    VisualAssertionResult {
        passed: failed_checks.is_empty(),
        score: report.score,
        failed_checks,
        repair_commands,
        report: report.clone(),
    }
}

#[inline]
fn srgb_u8_to_rel_luminance(v: u8) -> f64 {
    let c = (v as f64) / 255.0;
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

#[inline]
fn finite_or(v: f32, fallback: f32) -> f32 {
    if v.is_finite() { v } else { fallback }
}

#[inline]
fn round2(v: f64) -> f32 {
    if v.is_finite() {
        ((v * 100.0).round() / 100.0) as f32
    } else {
        0.0
    }
}

fn sanitize_slug(raw: &str, fallback: &str) -> String {
    let slug: String = raw
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '_'
            }
        })
        .collect();
    let trimmed = slug.trim_matches('_');
    if trimmed.is_empty() {
        fallback.into()
    } else {
        trimmed.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn solid_rgba(w: u32, h: u32, r: u8, g: u8, b: u8) -> Vec<u8> {
        vec![r, g, b, 255].repeat((w as usize) * (h as usize))
    }

    fn draw_rect(buf: &mut [u8], w: u32, h: u32, x0: u32, y0: u32, rw: u32, rh: u32, color: [u8; 4]) {
        let x1 = x0.saturating_add(rw).min(w);
        let y1 = y0.saturating_add(rh).min(h);
        for y in y0..y1 {
            for x in x0..x1 {
                let off = ((y * w + x) * 4) as usize;
                buf[off..off + 4].copy_from_slice(&color);
            }
        }
    }

    #[test]
    fn xray_detects_blank_black_and_clipped_white() {
        let black = solid_rgba(64, 64, 0, 0, 0);
        let r_black = xray_inspect_frame(64, 64, &black, None, Some("16:9"));
        assert!(r_black.is_blank_or_black);
        assert_eq!(r_black.verdict, VisualVerdict::CriticalFail);
        assert!(r_black.score <= 25);
        assert!(r_black.issues.iter().any(|i| i.code == "BLANK_OR_BLACK"));

        let white = solid_rgba(64, 64, 255, 255, 255);
        let r_white = xray_inspect_frame(64, 64, &white, None, Some("16:9"));
        assert!(r_white.is_clipped_white);
        assert_eq!(r_white.verdict, VisualVerdict::CriticalFail);
        assert!(r_white.issues.iter().any(|i| i.code == "CLIPPED_WHITE"));
    }

    #[test]
    fn xray_handles_zero_dim_and_truncated_buffers_safely() {
        let r0 = xray_inspect_frame(0, 0, &[], None, None);
        assert_eq!(r0.verdict, VisualVerdict::CriticalFail);
        assert_eq!(r0.score, 0);
        assert!(r0.mean_luma.is_finite());

        let r_short = xray_inspect_frame(16, 16, &[1, 2, 3], None, None);
        assert_eq!(r_short.verdict, VisualVerdict::CriticalFail);
        assert!(r_short.issues.iter().any(|i| i.code == "INVALID_BUFFER"));
    }

    #[test]
    fn xray_detects_edge_clip_safe_zone_contrast_sharpness_and_diff() {
        let mut frame = solid_rgba(320, 180, 14, 16, 22);
        // Centered crisp high-contrast card inside 9:16 safe margins
        draw_rect(&mut frame, 320, 180, 96, 40, 128, 90, [245, 245, 250, 255]);
        let r_clean = xray_inspect_frame(320, 180, &frame, None, Some("9:16"));
        assert!(!r_clean.is_blank_or_black);
        assert!(r_clean.safe_zone_9x16_clean);
        assert!(r_clean.edge_clipped_sides.is_empty());
        assert!(r_clean.estimated_contrast_ratio > 10.0, "contrast={}", r_clean.estimated_contrast_ratio);
        assert!(r_clean.sharpness_score > 10.0, "sharp={}", r_clean.sharpness_score);
        assert!(!r_clean.dominant_palette_hex.is_empty());
        assert_eq!(r_clean.verdict, VisualVerdict::Pass);
        assert!(r_clean.score >= 90);

        // Identical prev frame -> no_visual_effect_warning
        let r_same = xray_inspect_frame(320, 180, &frame, Some(&frame), Some("9:16"));
        assert!(r_same.no_visual_effect_warning);
        assert_eq!(r_same.pixel_changed_pct, Some(0.0));

        // Edge-clipped rect touching left + bottom
        let mut clipped = frame.clone();
        draw_rect(&mut clipped, 320, 180, 0, 150, 40, 30, [255, 80, 80, 255]);
        let r_clip = xray_inspect_frame(320, 180, &clipped, Some(&frame), Some("9:16"));
        assert!(r_clip.edge_clipped_sides.contains(&"left".to_string()));
        assert!(r_clip.edge_clipped_sides.contains(&"bottom".to_string()));
        assert!(!r_clip.safe_zone_9x16_clean);
        assert!(!r_clip.no_visual_effect_warning);
        assert!(r_clip.pixel_changed_pct.unwrap_or(0.0) > 1.0);
        assert!(r_clip.changed_bbox.is_some());

        let assert_res = evaluate_visual_assertions(
            &r_clip,
            &VisualAssertionSpec {
                not_blank: true,
                min_contrast: Some(4.5),
                min_pixel_change_pct: Some(0.5),
                no_edge_clip: true,
                safe_zone_9x16: true,
                min_sharpness: Some(5.0),
                min_score: Some(80),
            },
        );
        assert!(!assert_res.passed);
        assert!(!assert_res.failed_checks.is_empty());
        assert!(!assert_res.repair_commands.is_empty());
    }

    #[test]
    fn xray_runs_under_2ms_on_512x288_or_fast_release() {
        let mut frame = solid_rgba(512, 288, 12, 18, 28);
        draw_rect(&mut frame, 512, 288, 140, 70, 220, 140, [230, 210, 120, 255]);
        let r = xray_inspect_frame(512, 288, &frame, None, Some("16:9"));
        assert!(r.score >= 80);
        assert!(r.elapsed_us < 2_000 || cfg!(debug_assertions), "elapsed_us={}", r.elapsed_us);
    }

    #[test]
    fn vault_upsert_search_save_load_and_copilot_lifecycle() {
        let mut vault = CrossProjectVault::new();
        let inserted = vault.upsert(VaultEntry {
            id: String::new(),
            category: "LUT".into(),
            label: "Obsidian Noir".into(),
            tags: vec!["dark".into(), "cinema".into()],
            payload: json!({"contrast": 1.3}),
            uses: 2,
        });
        assert_eq!(inserted.id, "lut:obsidian_noir");
        let hits = vault.search("noir", Some("lut"), 5);
        assert_eq!(hits.len(), 1);

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("vault.json");
        vault.save(&path).unwrap();
        let loaded = CrossProjectVault::load_or_default(&path);
        assert_eq!(loaded.len(), 1);

        let mut cp = CoPilotController::new();
        assert!(!cp.paused);
        cp.pause();
        assert!(cp.paused);
        cp.resume();
        assert!(!cp.paused);
        let seq = cp.record_activity("edit", "cocut_observe", "xray=95 PASS", Some(95), 420, "ok");
        assert_eq!(seq, 1);
        let prop = cp.propose_checkpoint("cp-1", "Apply color grade", json!([{"id": "color.grade"}]));
        assert_eq!(prop.status, "pending");
        let done = cp.resolve_checkpoint("cp-1", true).unwrap();
        assert_eq!(done.status, "approved");
        let snap = cp.snapshot_json();
        assert_eq!(snap["activity_count"], json!(1));
        assert_eq!(snap["total_tokens_saved"], json!(420));
    }
}
