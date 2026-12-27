//! Creative superpowers: Colab GPU burst specs, Visual DNA cloning,
//! O(1) project multiverse branching, and serializable cross-studio macros.

use crate::{CraftError, RgbaFrame, pixel_luma};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet, HashMap};

/// Default loopback endpoint for the local Colab GPU burst bridge.
pub const DEFAULT_COLAB_ENDPOINT: &str = "http://127.0.0.1:18765";

/// Target remote GPU tier for burst rendering/compute jobs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum GpuTier {
    #[default]
    L4,
    A100,
}

/// Supported remote GPU burst workloads.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum BurstJobKind {
    DenoisePass,
    OpticalFlowSlowMo,
    NeuralUpscale,
    RelightBake,
    StemSeparate,
}

/// JSON HTTP request payload sent to the Colab GPU burst bridge.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BurstJobRequest {
    pub job_id: String,
    pub kind: BurstJobKind,
    pub gpu_tier: GpuTier,
    pub payload_json: String,
    pub timeout_secs: u64,
}

/// Execution state returned by the GPU burst bridge.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum BurstJobStatus {
    Queued,
    Running,
    Completed,
    FallbackLocal,
    Failed,
}

/// JSON HTTP response payload returned by the Colab GPU burst bridge.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BurstJobResponse {
    pub job_id: String,
    pub status: BurstJobStatus,
    pub endpoint_url: String,
    pub result_json: Option<String>,
    pub elapsed_ms: u64,
    pub message: String,
}

/// Lightweight HTTP-JSON specification client for Colab L4/A100 burst jobs with local fallback.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ColabGpuBurstClient {
    pub endpoint: String,
    pub preferred_tier: GpuTier,
    pub local_fallback_enabled: bool,
}

impl Default for ColabGpuBurstClient {
    fn default() -> Self {
        Self::default_local()
    }
}

impl ColabGpuBurstClient {
    /// Create a burst client pointing at `endpoint`.
    pub fn new(endpoint: impl Into<String>, preferred_tier: GpuTier) -> Self {
        let ep = endpoint.into();
        let trimmed = ep.trim_end_matches('/').to_string();
        Self {
            endpoint: trimmed,
            preferred_tier,
            local_fallback_enabled: true,
        }
    }

    /// Client preconfigured for the default local bridge (`http://127.0.0.1:18765`).
    pub fn default_local() -> Self {
        Self::new(DEFAULT_COLAB_ENDPOINT, GpuTier::L4)
    }

    /// Construct the job submission URL.
    pub fn build_submit_url(&self) -> String {
        format!("{}/v1/burst/jobs", self.endpoint)
    }

    /// Construct the job status polling URL.
    pub fn build_status_url(&self, job_id: &str) -> String {
        format!("{}/v1/burst/jobs/{job_id}", self.endpoint)
    }

    /// Serialize a burst request to JSON.
    pub fn serialize_request(&self, request: &BurstJobRequest) -> Result<String, CraftError> {
        serde_json::to_string(request).map_err(|e| CraftError::Json(e.to_string()))
    }

    /// Deserialize a burst response from JSON.
    pub fn parse_response(&self, json: &str) -> Result<BurstJobResponse, CraftError> {
        serde_json::from_str(json).map_err(|e| CraftError::Json(e.to_string()))
    }

    /// Build a deterministic fallback response when the GPU bridge is offline.
    pub fn fallback_response(&self, request: &BurstJobRequest, reason: &str) -> BurstJobResponse {
        let status = if self.local_fallback_enabled {
            BurstJobStatus::FallbackLocal
        } else {
            BurstJobStatus::Failed
        };
        BurstJobResponse {
            job_id: request.job_id.clone(),
            status,
            endpoint_url: self.build_submit_url(),
            result_json: None,
            elapsed_ms: 0,
            message: if self.local_fallback_enabled {
                format!("Remote GPU unavailable ({reason}); continuing with local CPU fallback")
            } else {
                format!("Remote GPU unavailable ({reason}); fallback disabled")
            },
        }
    }
}

/// Weighted dominant color swatch extracted by [`VisualDnaCloner`].
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ColorSwatch {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub weight: f32,
}

/// Compact style fingerprint capturing tone, palette, texture, glow, and pacing.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VisualDnaProfile {
    /// 8-bin luminance tone curve anchors normalized to `0.0..=1.0`.
    pub luma_curve: [f32; 8],
    /// Five dominant color swatches sorted descending by weight.
    pub palette: [ColorSwatch; 5],
    /// Estimated high-frequency grain variance in `0.0..=1.0`.
    pub grain_variance: f32,
    /// Estimated highlight bleed / halation intensity in `0.0..=1.0`.
    pub halation_strength: f32,
    /// Median interval between beat/cut timestamps in seconds.
    pub median_cut_secs: f32,
    /// Derived cut cadence in cuts per minute.
    pub cuts_per_minute: f32,
}

/// Extracts and transfers visual style DNA between RGBA frames.
#[derive(Debug, Clone, Copy, Default)]
pub struct VisualDnaCloner;

impl VisualDnaCloner {
    /// Extract a [`VisualDnaProfile`] from a reference RGBA frame and optional beat timestamps.
    pub fn extract(
        reference: &RgbaFrame,
        beat_times_secs: &[f32],
    ) -> Result<VisualDnaProfile, CraftError> {
        let _ = RgbaFrame::expected_byte_len(reference.width, reference.height)?;
        let luma_curve = compute_luma_curve(reference);
        let palette = extract_palette_5(reference);
        let grain_variance = estimate_grain_variance(reference);
        let halation_strength = estimate_halation(reference);
        let (median_cut_secs, cuts_per_minute) = compute_cut_cadence(beat_times_secs);
        Ok(VisualDnaProfile {
            luma_curve,
            palette,
            grain_variance,
            halation_strength,
            median_cut_secs,
            cuts_per_minute,
        })
    }

    /// Apply a [`VisualDnaProfile`] onto a target RGBA frame with blend `strength` in `0.0..=1.0`.
    pub fn apply(
        target: &RgbaFrame,
        dna: &VisualDnaProfile,
        strength: f32,
    ) -> Result<RgbaFrame, CraftError> {
        let _ = RgbaFrame::expected_byte_len(target.width, target.height)?;
        let s = if strength.is_finite() {
            strength.clamp(0.0, 1.0)
        } else {
            0.0
        };
        let mut out = target.pixels.clone();
        let px_count = (target.width as usize) * (target.height as usize);
        let grain_amp = (dna.grain_variance * 22.0 * s).clamp(0.0, 18.0);
        let halo = (dna.halation_strength * 0.25 * s).clamp(0.0, 0.25);

        for idx in 0..px_count {
            let b = idx * 4;
            let rgba = [out[b], out[b + 1], out[b + 2], out[b + 3]];
            let luma = pixel_luma(rgba);
            let mapped = sample_luma_curve(&dna.luma_curve, luma);
            let delta = (mapped - luma) * 255.0 * s;
            let swatch = nearest_swatch(&dna.palette, rgba);
            let tint_w = 0.22 * s;
            let grain = deterministic_grain(idx as u64) * grain_amp;
            let bloom = if luma > 0.78 { (luma - 0.78) * 255.0 * halo } else { 0.0 };

            let r = f32::from(rgba[0]) + delta + (f32::from(swatch.r) - f32::from(rgba[0])) * tint_w + grain + bloom;
            let g = f32::from(rgba[1]) + delta + (f32::from(swatch.g) - f32::from(rgba[1])) * tint_w + grain + bloom * 0.65;
            let bl = f32::from(rgba[2]) + delta + (f32::from(swatch.b) - f32::from(rgba[2])) * tint_w + grain + bloom * 0.4;
            out[b] = r.round().clamp(0.0, 255.0) as u8;
            out[b + 1] = g.round().clamp(0.0, 255.0) as u8;
            out[b + 2] = bl.round().clamp(0.0, 255.0) as u8;
        }
        RgbaFrame::from_raw(target.width, target.height, out)
    }
}

/// Snapshot node stored in a [`MultiverseTree`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BranchNode {
    pub id: u64,
    pub name: String,
    pub parent_id: Option<u64>,
    pub state_hash: u64,
    pub state_json: String,
    pub created_at_ms: u64,
    pub notes: String,
}

/// Top-level comparison summary between two multiverse branches.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BranchComparison {
    pub left_id: u64,
    pub right_id: u64,
    pub left_name: String,
    pub right_name: String,
    pub identical: bool,
    pub changed_keys: Vec<String>,
}

/// O(1) project state branching store supporting fork, switch, A/B compare, and merge.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MultiverseTree {
    branches: HashMap<u64, BranchNode>,
    order: Vec<u64>,
    active_id: u64,
    next_id: u64,
}

impl MultiverseTree {
    /// Initialize a multiverse tree with its root branch.
    pub fn new(root_name: impl Into<String>, root_state_json: impl Into<String>, created_at_ms: u64) -> Self {
        let state = root_state_json.into();
        let node = BranchNode {
            id: 1,
            name: root_name.into(),
            parent_id: None,
            state_hash: fnv1a_64(state.as_bytes()),
            state_json: state,
            created_at_ms,
            notes: String::new(),
        };
        let mut branches = HashMap::new();
        branches.insert(1, node);
        Self {
            branches,
            order: vec![1],
            active_id: 1,
            next_id: 2,
        }
    }

    /// Identifier of the currently active branch.
    pub fn active_id(&self) -> u64 {
        self.active_id
    }

    /// Borrow the currently active branch node.
    pub fn active(&self) -> Option<&BranchNode> {
        self.branches.get(&self.active_id)
    }

    /// Lookup a branch by id in O(1).
    pub fn get(&self, branch_id: u64) -> Option<&BranchNode> {
        self.branches.get(&branch_id)
    }

    /// List all branches in creation order.
    pub fn list(&self) -> Vec<&BranchNode> {
        self.order.iter().filter_map(|id| self.branches.get(id)).collect()
    }

    /// Fork a new branch from the current active branch in O(1).
    pub fn fork_branch(
        &mut self,
        name: impl Into<String>,
        state_json: impl Into<String>,
        created_at_ms: u64,
    ) -> u64 {
        let id = self.next_id;
        self.next_id = self.next_id.saturating_add(1);
        let state = state_json.into();
        let node = BranchNode {
            id,
            name: name.into(),
            parent_id: Some(self.active_id),
            state_hash: fnv1a_64(state.as_bytes()),
            state_json: state,
            created_at_ms,
            notes: String::new(),
        };
        self.branches.insert(id, node);
        self.order.push(id);
        id
    }

    /// Switch the active branch pointer in O(1).
    pub fn switch_branch(&mut self, branch_id: u64) -> Result<&BranchNode, CraftError> {
        if !self.branches.contains_key(&branch_id) {
            return Err(CraftError::BranchNotFound(branch_id));
        }
        self.active_id = branch_id;
        self.branches
            .get(&branch_id)
            .ok_or(CraftError::BranchNotFound(branch_id))
    }

    /// Replace the active branch JSON state and refresh its hash in O(1).
    pub fn update_active_state(&mut self, state_json: impl Into<String>) -> Result<u64, CraftError> {
        let state = state_json.into();
        let hash = fnv1a_64(state.as_bytes());
        let node = self
            .branches
            .get_mut(&self.active_id)
            .ok_or(CraftError::BranchNotFound(self.active_id))?;
        node.state_hash = hash;
        node.state_json = state;
        Ok(hash)
    }

    /// Compare two branches side by side, reporting differing top-level JSON keys.
    pub fn compare_ab(&self, left_id: u64, right_id: u64) -> Result<BranchComparison, CraftError> {
        let left = self
            .branches
            .get(&left_id)
            .ok_or(CraftError::BranchNotFound(left_id))?;
        let right = self
            .branches
            .get(&right_id)
            .ok_or(CraftError::BranchNotFound(right_id))?;
        let exact = left.state_hash == right.state_hash && left.state_json == right.state_json;
        let changed_keys = if exact {
            Vec::new()
        } else {
            diff_json_keys(&left.state_json, &right.state_json)
        };
        let identical = exact || changed_keys.is_empty();
        Ok(BranchComparison {
            left_id,
            right_id,
            left_name: left.name.clone(),
            right_name: right.name.clone(),
            identical,
            changed_keys,
        })
    }

    /// Merge `source_id` state into `target_id` (shallow object merge when both parse as JSON objects).
    pub fn merge_branch(&mut self, source_id: u64, target_id: u64) -> Result<&BranchNode, CraftError> {
        let source_state = self
            .branches
            .get(&source_id)
            .ok_or(CraftError::BranchNotFound(source_id))?
            .state_json
            .clone();
        let target = self
            .branches
            .get_mut(&target_id)
            .ok_or(CraftError::BranchNotFound(target_id))?;
        let merged = merge_json_states(&target.state_json, &source_state)?;
        target.state_hash = fnv1a_64(merged.as_bytes());
        target.state_json = merged;
        Ok(target)
    }
}

/// Parameter declaration exposed by a [`CrossStudioMacro`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MacroParam {
    pub name: String,
    pub default_value: String,
    pub description: String,
}

/// Individual step recorded inside a [`CrossStudioMacro`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MacroStep {
    pub id: u32,
    pub studio: String,
    pub action: String,
    pub params: BTreeMap<String, String>,
}

/// Execution audit entry produced by [`CrossStudioMacro::execute_with`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MacroExecutionLog {
    pub step_id: u32,
    pub studio: String,
    pub action: String,
    pub resolved_params: BTreeMap<String, String>,
    pub status: String,
}

/// Serializable `.json` multi-studio macro definition, validator, binder, and executor.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CrossStudioMacro {
    pub schema_version: u32,
    pub name: String,
    pub description: String,
    pub parameters: Vec<MacroParam>,
    pub steps: Vec<MacroStep>,
}

impl CrossStudioMacro {
    /// Create a new empty macro targeting schema version 1.
    pub fn new(name: impl Into<String>, description: impl Into<String>) -> Self {
        Self {
            schema_version: 1,
            name: name.into(),
            description: description.into(),
            parameters: Vec::new(),
            steps: Vec::new(),
        }
    }

    /// Record a new step at the end of the macro pipeline.
    pub fn record_step(
        &mut self,
        studio: impl Into<String>,
        action: impl Into<String>,
        params: BTreeMap<String, String>,
    ) -> u32 {
        let id = (self.steps.len() as u32).saturating_add(1);
        self.steps.push(MacroStep {
            id,
            studio: studio.into(),
            action: action.into(),
            params,
        });
        id
    }

    /// Validate macro metadata, parameter uniqueness, step integrity, and placeholders.
    pub fn validate(&self) -> Result<(), CraftError> {
        if self.name.trim().is_empty() {
            return Err(CraftError::MacroValidation("macro name must not be empty".into()));
        }
        if self.steps.is_empty() {
            return Err(CraftError::MacroValidation("macro must contain at least one step".into()));
        }
        let mut declared = BTreeSet::new();
        for p in &self.parameters {
            let key = p.name.trim();
            if key.is_empty() || !declared.insert(key.to_string()) {
                return Err(CraftError::MacroValidation(format!(
                    "invalid or duplicate parameter '{key}'"
                )));
            }
        }
        for step in &self.steps {
            validate_step(step, &declared)?;
        }
        Ok(())
    }

    /// Resolve `{{param}}` placeholders across all steps using defaults plus `overrides`.
    pub fn bind_params(
        &self,
        overrides: &BTreeMap<String, String>,
    ) -> Result<Vec<MacroStep>, CraftError> {
        self.validate()?;
        let mut values = BTreeMap::new();
        for p in &self.parameters {
            values.insert(p.name.clone(), p.default_value.clone());
        }
        for (k, v) in overrides {
            values.insert(k.clone(), v.clone());
        }
        let mut bound = Vec::with_capacity(self.steps.len());
        for step in &self.steps {
            let mut resolved = BTreeMap::new();
            for (k, v) in &step.params {
                resolved.insert(k.clone(), replace_placeholders(v, &values));
            }
            bound.push(MacroStep {
                id: step.id,
                studio: step.studio.clone(),
                action: step.action.clone(),
                params: resolved,
            });
        }
        Ok(bound)
    }

    /// Serialize the macro to pretty-printed `.json`.
    pub fn to_json(&self) -> Result<String, CraftError> {
        self.validate()?;
        serde_json::to_string_pretty(self).map_err(|e| CraftError::Json(e.to_string()))
    }

    /// Parse and validate a macro loaded from `.json`.
    pub fn from_json(json: &str) -> Result<Self, CraftError> {
        let parsed: Self = serde_json::from_str(json).map_err(|e| CraftError::Json(e.to_string()))?;
        parsed.validate()?;
        Ok(parsed)
    }

    /// Execute bound steps sequentially using the provided studio action runner.
    pub fn execute_with<F>(
        &self,
        overrides: &BTreeMap<String, String>,
        mut runner: F,
    ) -> Result<Vec<MacroExecutionLog>, CraftError>
    where
        F: FnMut(&MacroStep) -> Result<String, CraftError>,
    {
        let steps = self.bind_params(overrides)?;
        let mut logs = Vec::with_capacity(steps.len());
        for step in &steps {
            let status = runner(step)?;
            logs.push(MacroExecutionLog {
                step_id: step.id,
                studio: step.studio.clone(),
                action: step.action.clone(),
                resolved_params: step.params.clone(),
                status,
            });
        }
        Ok(logs)
    }
}

fn validate_step(step: &MacroStep, declared: &BTreeSet<String>) -> Result<(), CraftError> {
    if step.studio.trim().is_empty() || step.action.trim().is_empty() {
        return Err(CraftError::MacroValidation(format!(
            "step {} requires non-empty studio and action",
            step.id
        )));
    }
    for value in step.params.values() {
        for placeholder in extract_placeholders(value) {
            if !declared.contains(placeholder) {
                return Err(CraftError::MacroValidation(format!(
                    "step {} references undeclared parameter '{{{{{placeholder}}}}}'",
                    step.id
                )));
            }
        }
    }
    Ok(())
}

fn extract_placeholders(input: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut rest = input;
    while let Some(start) = rest.find("{{") {
        let after = &rest[start + 2..];
        let Some(end) = after.find("}}") else { break };
        let token = after[..end].trim();
        if !token.is_empty() {
            out.push(token);
        }
        rest = &after[end + 2..];
    }
    out
}

fn replace_placeholders(input: &str, values: &BTreeMap<String, String>) -> String {
    let mut out = input.to_string();
    for (k, v) in values {
        let needle = format!("{{{{{k}}}}}");
        out = out.replace(&needle, v);
    }
    out
}

fn compute_luma_curve(frame: &RgbaFrame) -> [f32; 8] {
    let mut bins = [0u64; 8];
    let total = (frame.width as usize) * (frame.height as usize);
    for idx in 0..total {
        let b = idx * 4;
        let luma = pixel_luma([
            frame.pixels[b],
            frame.pixels[b + 1],
            frame.pixels[b + 2],
            frame.pixels[b + 3],
        ]);
        let bin = ((luma * 8.0).floor() as usize).min(7);
        bins[bin] += 1;
    }
    let denom = total.max(1) as f32;
    let mut curve = [0.0_f32; 8];
    let mut cum = 0u64;
    for (i, &count) in bins.iter().enumerate() {
        cum += count;
        curve[i] = (cum as f32 / denom).clamp(0.0, 1.0);
    }
    curve
}

fn sample_luma_curve(curve: &[f32; 8], luma: f32) -> f32 {
    let pos = luma.clamp(0.0, 1.0) * 7.0;
    let i0 = (pos.floor() as usize).min(6);
    let t = pos - i0 as f32;
    curve[i0] * (1.0 - t) + curve[i0 + 1] * t
}

fn extract_palette_5(frame: &RgbaFrame) -> [ColorSwatch; 5] {
    let mut buckets: HashMap<u16, (u64, u64, u64, u64)> = HashMap::new();
    let total = (frame.width as usize) * (frame.height as usize);
    for idx in 0..total {
        let b = idx * 4;
        let r = frame.pixels[b];
        let g = frame.pixels[b + 1];
        let bl = frame.pixels[b + 2];
        let key = (u16::from(r >> 5) << 6) | (u16::from(g >> 5) << 3) | u16::from(bl >> 5);
        let entry = buckets.entry(key).or_insert((0, 0, 0, 0));
        entry.0 += 1;
        entry.1 += u64::from(r);
        entry.2 += u64::from(g);
        entry.3 += u64::from(bl);
    }
    let mut ranked: Vec<(u64, u64, u64, u64)> = buckets.into_values().collect();
    ranked.sort_by(|a, b| b.0.cmp(&a.0));
    let denom = total.max(1) as f32;
    let default_swatch = ColorSwatch {
        r: 128,
        g: 128,
        b: 128,
        weight: 0.0,
    };
    let mut out = [default_swatch; 5];
    for (slot, entry) in out.iter_mut().zip(ranked.into_iter().take(5)) {
        let cnt = entry.0.max(1);
        *slot = ColorSwatch {
            r: (entry.1 / cnt) as u8,
            g: (entry.2 / cnt) as u8,
            b: (entry.3 / cnt) as u8,
            weight: entry.0 as f32 / denom,
        };
    }
    out
}

fn nearest_swatch(palette: &[ColorSwatch; 5], rgba: [u8; 4]) -> ColorSwatch {
    let mut best = palette[0];
    let mut best_dist = i32::MAX;
    for &sw in palette {
        let dr = i32::from(sw.r) - i32::from(rgba[0]);
        let dg = i32::from(sw.g) - i32::from(rgba[1]);
        let db = i32::from(sw.b) - i32::from(rgba[2]);
        let dist = dr * dr + dg * dg + db * db;
        if dist < best_dist {
            best_dist = dist;
            best = sw;
        }
    }
    best
}

fn estimate_grain_variance(frame: &RgbaFrame) -> f32 {
    let w = frame.width;
    let h = frame.height;
    if w < 2 || h < 2 {
        return 0.0;
    }
    let mut sum_sq = 0.0_f32;
    let mut count = 0u64;
    for y in 0..h {
        for x in 1..w {
            let cur = frame.pixel(x, y).map(pixel_luma).unwrap_or(0.0);
            let prev = frame.pixel(x - 1, y).map(pixel_luma).unwrap_or(0.0);
            let d = cur - prev;
            sum_sq += d * d;
            count += 1;
        }
    }
    (sum_sq / count.max(1) as f32).sqrt().clamp(0.0, 1.0)
}

fn estimate_halation(frame: &RgbaFrame) -> f32 {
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
        if luma >= 0.85 {
            bright += 1;
        }
    }
    (bright as f32 / total.max(1) as f32).clamp(0.0, 1.0)
}

fn compute_cut_cadence(beat_times_secs: &[f32]) -> (f32, f32) {
    if beat_times_secs.len() < 2 {
        return (0.0, 0.0);
    }
    let mut sorted: Vec<f32> = beat_times_secs
        .iter()
        .copied()
        .filter(|v| v.is_finite() && *v >= 0.0)
        .collect();
    sorted.sort_by(|a, b| a.total_cmp(b));
    let mut gaps = Vec::with_capacity(sorted.len().saturating_sub(1));
    for pair in sorted.windows(2) {
        let gap = pair[1] - pair[0];
        if gap > 1e-4 {
            gaps.push(gap);
        }
    }
    if gaps.is_empty() {
        return (0.0, 0.0);
    }
    gaps.sort_by(|a, b| a.total_cmp(b));
    let mid = gaps.len() / 2;
    let median = if gaps.len() % 2 == 0 {
        (gaps[mid - 1] + gaps[mid]) * 0.5
    } else {
        gaps[mid]
    };
    let cpm = 60.0 / median.max(0.01);
    (median, cpm)
}

#[inline]
fn deterministic_grain(index: u64) -> f32 {
    let mut x = index.wrapping_add(0x9E37_79B9_7F4A_7C15);
    x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    x ^= x >> 31;
    let u = ((x >> 40) as f32) / ((1u32 << 24) as f32);
    u * 2.0 - 1.0
}

fn fnv1a_64(bytes: &[u8]) -> u64 {
    let mut hash = 0xCBF2_9CE4_8422_2325_u64;
    for &b in bytes {
        hash ^= u64::from(b);
        hash = hash.wrapping_mul(0x0100_0000_01B3);
    }
    hash
}

fn diff_json_keys(left_json: &str, right_json: &str) -> Vec<String> {
    let Ok(Value::Object(lmap)) = serde_json::from_str::<Value>(left_json) else {
        return vec!["<root>".into()];
    };
    let Ok(Value::Object(rmap)) = serde_json::from_str::<Value>(right_json) else {
        return vec!["<root>".into()];
    };
    let mut keys = BTreeSet::new();
    for k in lmap.keys().chain(rmap.keys()) {
        if lmap.get(k) != rmap.get(k) {
            keys.insert(k.clone());
        }
    }
    keys.into_iter().collect()
}

fn merge_json_states(target_json: &str, source_json: &str) -> Result<String, CraftError> {
    let Ok(Value::Object(mut tmap)) = serde_json::from_str::<Value>(target_json) else {
        return Ok(source_json.to_string());
    };
    let Ok(Value::Object(smap)) = serde_json::from_str::<Value>(source_json) else {
        return Ok(source_json.to_string());
    };
    for (k, v) in smap {
        tmap.insert(k, v);
    }
    serde_json::to_string(&Value::Object(tmap)).map_err(|e| CraftError::Json(e.to_string()))
}

#[cfg(test)]
mod tests {
    use crate::RgbaFrame;
    use crate::superpowers::{
        BurstJobKind, BurstJobRequest, BurstJobStatus, ColabGpuBurstClient, CrossStudioMacro,
        GpuTier, MacroParam, MultiverseTree, VisualDnaCloner,
    };
    use std::collections::BTreeMap;

    #[test]
    fn colab_burst_client_serializes_and_falls_back() {
        let client = ColabGpuBurstClient::default_local();
        let req = BurstJobRequest {
            job_id: "job-7".into(),
            kind: BurstJobKind::DenoisePass,
            gpu_tier: GpuTier::L4,
            payload_json: "{\"sigma\":0.2}".into(),
            timeout_secs: 60,
        };
        assert!(client.serialize_request(&req).is_ok());
        assert!(client.build_status_url("job-7").ends_with("/job-7"));
        let fb = client.fallback_response(&req, "timeout");
        assert_eq!(fb.status, BurstJobStatus::FallbackLocal);
    }

    #[test]
    fn visual_dna_extracts_and_applies() {
        let src = RgbaFrame::filled(16, 16, [220, 120, 60, 255]);
        let dst = RgbaFrame::filled(16, 16, [80, 90, 100, 255]);
        if let (Ok(s), Ok(d)) = (src, dst) {
            let dna = VisualDnaCloner::extract(&s, &[0.0, 0.5, 1.0, 1.5]);
            assert!(dna.is_ok());
            if let Ok(profile) = dna {
                assert!((profile.median_cut_secs - 0.5).abs() < 1e-3);
                assert!((profile.cuts_per_minute - 120.0).abs() < 1e-1);
                let applied = VisualDnaCloner::apply(&d, &profile, 0.8);
                assert!(applied.is_ok());
            }
        }
    }

    #[test]
    fn multiverse_forks_compares_and_merges() {
        let mut tree = MultiverseTree::new("Main", r#"{"grade":"neutral","fps":24}"#, 1);
        let alt = tree.fork_branch("Warm Cut", r#"{"grade":"warm","fps":24}"#, 2);
        let cmp = tree.compare_ab(1, alt);
        assert!(cmp.is_ok());
        if let Ok(diff) = cmp {
            assert!(!diff.identical);
            assert_eq!(diff.changed_keys, vec!["grade"]);
        }
        assert!(tree.switch_branch(alt).is_ok());
        assert_eq!(tree.active_id(), alt);
        assert!(tree.merge_branch(alt, 1).is_ok());
        let after = tree.compare_ab(1, alt);
        assert!(after.is_ok_and(|c| c.identical));
    }

    #[test]
    fn cross_studio_macro_roundtrips_and_executes() {
        let mut m = CrossStudioMacro::new("Grade & Export", "Apply warm look then render");
        m.parameters.push(MacroParam {
            name: "preset".into(),
            default_value: "cinema-neutral".into(),
            description: "Look preset name".into(),
        });
        let mut params = BTreeMap::new();
        params.insert("look".into(), "{{preset}}".into());
        m.record_step("color", "apply_look", params);

        let json = m.to_json();
        assert!(json.is_ok());
        if let Ok(text) = json {
            let loaded = CrossStudioMacro::from_json(&text);
            assert!(loaded.is_ok());
            if let Ok(mac) = loaded {
                let mut overrides = BTreeMap::new();
                overrides.insert("preset".into(), "cobalt-noir".into());
                let logs = mac.execute_with(&overrides, |step| {
                    Ok(step.params.get("look").cloned().unwrap_or_default())
                });
                assert!(logs.is_ok());
                if let Ok(entries) = logs {
                    assert_eq!(entries.len(), 1);
                    assert_eq!(entries[0].status, "cobalt-noir");
                }
            }
        }
    }
}
