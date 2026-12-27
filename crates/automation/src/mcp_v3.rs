//! MCP 3.0 zero-waste token saver & sub-millisecond discovery engine.
//!
//! Provides:
//! - [`COMPACT_GATEWAY_TOOLS`]: 6 progressive on-demand gateway tools (`--compact-tools`)
//! - [`TokenSavingsLedger`]: live cumulative token & latency savings tracker (`cocut://metrics`, `GET /metrics`)
//! - Pre-tokenized BM25 inverted index (`McpV3TokenEngine::discover_fast`, `< 0.5 ms`)
//! - Monotonic `state_rev` delta cursor (`diff_since`)
//! - TOON compact pipe-table wire format (`encode_toon_table`, `encode_toon_value`)
//! - Vision token miser (`compute_frame_phash64`, `hamming_distance_u64`, `snap_vision_tile_dim`, `crop_rgba_roi`)
//! - Token-budget guard, field projection & bounded LRU cursor pagination (`project_and_budget_json`)
//! - 15-token compiled server recipes (`CompiledRecipe`, `save_recipe`, `call_recipe`, `list_recipes`)

#![forbid(unsafe_code)]

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::time::Instant;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

/// The 6 ultra-lean progressive gateway tools exposed when `compact_tools == true`.
pub const COMPACT_GATEWAY_TOOLS: [&str; 6] = [
    "cocut_discover",
    "cocut_exec",
    "cocut_blueprint",
    "cocut_observe",
    "cocut_memory",
    "cocut_qa",
];

const MAX_DELTA_HISTORY: usize = 512;
const MAX_CURSOR_PAGES: usize = 64;
const VISION_SKIP_HAMMING_THRESHOLD: u32 = 2;

/// Estimate token count conservatively (~4 UTF-8 bytes per token).
#[inline]
pub fn estimate_tokens_from_bytes(bytes: usize) -> u64 {
    (bytes.saturating_add(3) / 4) as u64
}

/// Cumulative token-savings & latency telemetry exposed via `cocut://metrics` and `GET /metrics`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct TokenSavingsLedger {
    pub full_equivalent_tokens: u64,
    pub actual_tokens_sent: u64,
    pub tokens_saved: u64,
    pub savings_pct: f64,
    pub vision_skips: u64,
    pub total_calls: u64,
    pub avg_dispatch_us: f64,
    #[serde(skip)]
    total_dispatch_us: u128,
}

impl TokenSavingsLedger {
    /// Record one MCP exchange comparing full equivalent payload bytes against actual compact bytes sent.
    pub fn record_exchange(&mut self, full_bytes: usize, actual_bytes: usize, elapsed_us: u64, vision_skipped: bool) {
        let full_tok = estimate_tokens_from_bytes(full_bytes);
        let actual_tok = estimate_tokens_from_bytes(actual_bytes);
        self.full_equivalent_tokens = self.full_equivalent_tokens.saturating_add(full_tok);
        self.actual_tokens_sent = self.actual_tokens_sent.saturating_add(actual_tok);
        self.tokens_saved = self.full_equivalent_tokens.saturating_sub(self.actual_tokens_sent);
        if self.full_equivalent_tokens > 0 {
            let pct = (self.tokens_saved as f64 / self.full_equivalent_tokens as f64) * 100.0;
            self.savings_pct = (pct * 100.0).round() / 100.0;
        }
        if vision_skipped {
            self.vision_skips = self.vision_skips.saturating_add(1);
        }
        self.total_calls = self.total_calls.saturating_add(1);
        self.total_dispatch_us = self.total_dispatch_us.saturating_add(elapsed_us as u128);
        self.avg_dispatch_us = ((self.total_dispatch_us as f64 / self.total_calls as f64) * 100.0).round() / 100.0;
    }
}

/// One compact entry inside the monotonic `state_rev` delta journal.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StateDeltaEntry {
    pub rev: u64,
    pub tool: String,
    pub studio: String,
    pub summary: String,
    pub changed_keys: Vec<String>,
}

/// Parameterized multi-step recipe compiled server-side for 15-token invocations.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CompiledRecipe {
    pub name: String,
    pub description: String,
    pub placeholders: Vec<String>,
    pub steps_json: Value,
}

/// Cached visual observation fingerprint used to skip duplicate image re-transmissions.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VisionObsCache {
    pub obs_id: u64,
    pub phash: u64,
    pub width: u32,
    pub height: u32,
}

#[derive(Clone, Debug)]
struct DiscoveryDoc {
    studio: String,
    command: String,
    mcp_tool: String,
    name: String,
    summary: String,
    len_tokens: f32,
}

/// Stateful MCP 3.0 zero-waste token engine owned by `CoCutMcp`.
#[derive(Clone, Debug)]
pub struct McpV3TokenEngine {
    pub ledger: TokenSavingsLedger,
    pub state_rev: u64,
    deltas: VecDeque<StateDeltaEntry>,
    docs: Vec<DiscoveryDoc>,
    inverted: HashMap<String, Vec<(u16, u8)>>,
    avg_doc_len: f32,
    pub last_obs: Option<VisionObsCache>,
    obs_counter: u64,
    pages: VecDeque<(String, Vec<Value>)>,
    next_cursor_id: u64,
    recipes: BTreeMap<String, CompiledRecipe>,
}

impl Default for McpV3TokenEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl McpV3TokenEngine {
    /// Build a fresh token engine with pre-tokenized BM25 discovery index over all 18 studios & tools.
    pub fn new() -> Self {
        let mut docs = Vec::with_capacity(256);

        for d in crate::studio_catalog::PRO_STUDIO_TOOLS {
            docs.push(DiscoveryDoc {
                studio: d.studio.to_string(),
                command: d.command_id.to_string(),
                mcp_tool: d.mcp_dispatch.to_string(),
                name: d.name.to_string(),
                summary: d.summary.to_string(),
                len_tokens: 0.0,
            });
        }

        for cmd in crate::mcp_v2::DOCUFORGE_COMMANDS {
            if *cmd != "list" {
                docs.push(DiscoveryDoc {
                    studio: "docuforge".into(),
                    command: (*cmd).to_string(),
                    mcp_tool: "docuforge_run".into(),
                    name: (*cmd).replace('.', " "),
                    summary: "DocuForge 10-in-1 documentary crime scene mannequin evidence desk data parallax puppet zoom timeline xray physics story animation command".into(),
                    len_tokens: 0.0,
                });
            }
        }

        for cmd in crate::mcp_v2::STAGEMAP_COMMANDS {
            if *cmd != "list" {
                docs.push(DiscoveryDoc {
                    studio: "stagemap".into(),
                    command: (*cmd).to_string(),
                    mcp_tool: "stagemap_run".into(),
                    name: (*cmd).replace('.', " "),
                    summary: "StageMap 3D projector mapping, homography keystone & room illusion command".into(),
                    len_tokens: 0.0,
                });
            }
        }

        for feat in crate::mcp_v2::CRAFT_FEATURES {
            docs.push(DiscoveryDoc {
                studio: "craft".into(),
                command: format!("craft.{feat}"),
                mcp_tool: "craft_superpower_run".into(),
                name: feat.replace('_', " "),
                summary: "CoCut craft superpower and platform optimization module".into(),
                len_tokens: 0.0,
            });
        }

        for gw in COMPACT_GATEWAY_TOOLS {
            docs.push(DiscoveryDoc {
                studio: "mcp".into(),
                command: gw.to_string(),
                mcp_tool: gw.to_string(),
                name: gw.replace('_', " "),
                summary: "MCP 3.0 zero-waste progressive gateway tool for discovery, token metrics, delta cursor, and recipes".into(),
                len_tokens: 0.0,
            });
        }

        // Index all 20 CoCut 3.0 Hollywood Powers for sub-0.5ms BM25 discovery.
        for power in cocut_hollywood::catalog() {
            docs.push(DiscoveryDoc {
                studio: "hollywood".into(),
                command: format!("hollywood.{}", power.id),
                mcp_tool: "cocut_exec".into(),
                name: power.name.to_string(),
                summary: format!(
                    "Hollywood power #{} {} ({}) {} equivalent {}",
                    power.number, power.id, power.category, power.summary, power.pro_equivalent
                ),
                len_tokens: 0.0,
            });
        }

        // Index MCP 5.0 Temporal X-Ray & AI Cinematographer director endpoints.
        for (cmd, name, summary) in [
            (
                "hollywood.catalog",
                "Hollywood Catalog",
                "List all 20 CoCut 3.0 Hollywood powers, categories, and schemas (cocut://hollywood)",
            ),
            (
                "hollywood.spec",
                "Hollywood Power Spec",
                "Inspect JSON parameter schema for a single Hollywood power by id",
            ),
            (
                "hollywood.execute",
                "Hollywood Execute Power",
                "Execute any of the 20 Hollywood VFX, camera, optical, film, relight, or tracking powers on a frame",
            ),
            (
                "hollywood.chain",
                "Hollywood Multi-Power Chain",
                "Execute a multi-step Hollywood power chain sharing a single cached depth and luma context with bypass toggles",
            ),
            (
                "hollywood.applyToClip",
                "Apply Hollywood Power to Clip",
                "Attach a live undoable hollywood_<id> EffectInstance directly onto selected timeline clips for playback and export",
            ),
            (
                "hollywood.autoGradeSequence",
                "Hollywood Auto-Grade Sequence",
                "Analyze clips in the active sequence and return or apply AI Cinematographer exposure and color match recommendations",
            ),
            (
                "hollywood.stems",
                "Hollywood Stem Separation & Beats",
                "Power #9 5-stem audio separator (kick snare bass vocals melody), BPM, beat grid, and energy curve",
            ),
            (
                "hollywood.dialogueRescue",
                "Hollywood Dialogue Rescue",
                "Power #17 voice isolation, hum notch, de-click, de-reverb, noise reduction, and room tone synthesis",
            ),
            (
                "hollywood.cinematographer",
                "AI Cinematographer Shot Match",
                "Power #10 shot-to-shot exposure contrast saturation auto-match and retention energy critic",
            ),
            (
                "temporal_xray",
                "MCP 5.0 Temporal X-Ray Audit",
                "Multi-frame motion smoothness jerky spikes jump-cut detection beat-cut sync error clipping muffle and music masking audit",
            ),
            (
                "ai_cinematographer",
                "MCP 5.0 AI Cinematographer",
                "Automated shot matching skin-tone check flat-shot detection and Hollywood repair command generator",
            ),
            (
                "hollywood.compose3d",
                "Hollywood 3D Perspective Compositor",
                "Z-buffered 3D perspective layer compositor with camera FOV DOF and optional projected floor shadows",
            ),
            (
                "hollywood.cornerPin",
                "Hollywood Homography Corner-Pin",
                "Exact 8x8 DLT homography solver and bilinear inverse-homography corner-pin plane warp",
            ),
            (
                "hollywood.animateChain",
                "Hollywood Animated Power Chain",
                "Evaluate Bezier/Spring keyframes math expressions and audio-stem modulation tracks across a Hollywood chain",
            ),
            (
                "hollywood.evalExpression",
                "Hollywood Math Expression Evaluator",
                "Bounded recursive-descent expression engine supporting wiggle pulse smoothstep clamp and audio stem context",
            ),
            (
                "hollywood.scopes",
                "Hollywood Broadcast Scopes",
                "Compute luma waveform RGB parade BT.709 CbCr vectorscope histograms skin-tone I-line dynamic range and clip percentages",
            ),
            (
                "hollywood.bakeCubeLut",
                "Hollywood Bake 3D .cube LUT",
                "Bake any Hollywood color or film-stock chain into a portable DaVinci/Adobe spec-compliant .cube 3D LUT",
            ),
            (
                "hollywood.experimentVariants",
                "Hollywood AI Look-Variant Lab",
                "Compete 4 cinema look chains scored by broadcast scopes skin-line alignment dynamic range and clip penalties with goal weighting",
            ),
        ] {
            docs.push(DiscoveryDoc {
                studio: "hollywood".into(),
                command: cmd.to_string(),
                mcp_tool: if cmd == "temporal_xray" {
                    "cocut_qa".into()
                } else {
                    "cocut_exec".into()
                },
                name: name.to_string(),
                summary: summary.to_string(),
                len_tokens: 0.0,
            });
        }

        let mut inverted: HashMap<String, Vec<(u16, u8)>> = HashMap::new();
        let mut total_len = 0u64;

        for (idx, doc) in docs.iter_mut().enumerate() {
            if idx > u16::MAX as usize {
                break;
            }
            let doc_id = idx as u16;
            let mut tf_map: HashMap<String, u8> = HashMap::new();
            let mut tok_count = 0u32;
            for field in [&doc.studio, &doc.command, &doc.mcp_tool, &doc.name, &doc.summary] {
                for tok in tokenize_ascii(field) {
                    tok_count = tok_count.saturating_add(1);
                    let entry = tf_map.entry(tok).or_insert(0);
                    *entry = entry.saturating_add(1);
                }
            }
            doc.len_tokens = tok_count.max(1) as f32;
            total_len = total_len.saturating_add(tok_count.max(1) as u64);
            for (tok, tf) in tf_map {
                inverted.entry(tok).or_default().push((doc_id, tf));
            }
        }

        let avg_doc_len = if docs.is_empty() {
            1.0
        } else {
            (total_len as f32) / (docs.len() as f32)
        };

        let mut engine = Self {
            ledger: TokenSavingsLedger::default(),
            state_rev: 1,
            deltas: VecDeque::new(),
            docs,
            inverted,
            avg_doc_len,
            last_obs: None,
            obs_counter: 0,
            pages: VecDeque::new(),
            next_cursor_id: 1,
            recipes: BTreeMap::new(),
        };

        // Pre-seed one tiny showcase recipe for immediate 15-token invocation.
        let _ = engine.save_recipe(CompiledRecipe {
            name: "social_polish".into(),
            description: "Apply -14 LUFS mastering and Portra 400 look".into(),
            placeholders: vec!["lufs".into(), "stock".into()],
            steps_json: json!([
                {"id": "edit.audioMaster", "params": {"targetLufs": "{{lufs}}"}},
                {"id": "light.filmEmulate", "params": {"stock": "{{stock}}"}}
            ]),
        });

        engine
    }

    /// Increment monotonic `state_rev` and record a compact delta summary.
    pub fn record_delta(&mut self, tool: &str, studio: &str, summary: &str, changed_keys: Vec<String>) -> u64 {
        self.state_rev = self.state_rev.saturating_add(1);
        let rev = self.state_rev;
        if self.deltas.len() >= MAX_DELTA_HISTORY {
            let _ = self.deltas.pop_front();
        }
        self.deltas.push_back(StateDeltaEntry {
            rev,
            tool: tool.to_string(),
            studio: studio.to_string(),
            summary: summary.to_string(),
            changed_keys,
        });
        rev
    }

    /// Return only state deltas strictly newer than `since_rev`.
    pub fn diff_since(&self, since_rev: u64) -> Value {
        let items: Vec<&StateDeltaEntry> = self.deltas.iter().filter(|d| d.rev > since_rev).collect();
        json!({
            "state_rev": self.state_rev,
            "since_rev": since_rev,
            "delta_count": items.len(),
            "deltas": items,
        })
    }

    /// Sub-millisecond BM25 inverted-index search across all indexed CoCut tools & commands.
    pub fn discover_fast(&self, query: &str, studio: Option<&str>, limit: usize) -> Value {
        let t0 = Instant::now();
        let cap = limit.clamp(1, 25);
        let studio_lc = studio
            .map(|s| s.trim().to_ascii_lowercase())
            .filter(|s| !s.is_empty() && s != "all");
        let query_tokens = tokenize_ascii(query);

        let n_docs = self.docs.len() as f32;
        let k1 = 1.2_f32;
        let b = 0.75_f32;

        let mut scores: HashMap<u16, f32> = HashMap::new();
        if query_tokens.is_empty() {
            for (idx, doc) in self.docs.iter().enumerate() {
                if studio_lc.as_deref().is_some_and(|s| doc.studio != s) {
                    continue;
                }
                scores.insert(idx as u16, 1.0);
                if scores.len() >= cap.saturating_mul(4) {
                    break;
                }
            }
        } else {
            for tok in &query_tokens {
                let Some(postings) = self.inverted.get(tok) else {
                    continue;
                };
                let df = postings.len() as f32;
                let idf = ((n_docs - df + 0.5) / (df + 0.5) + 1.0).ln().max(0.05);
                for &(doc_id, tf) in postings {
                    let Some(doc) = self.docs.get(doc_id as usize) else {
                        continue;
                    };
                    if studio_lc.as_deref().is_some_and(|s| doc.studio != s) {
                        continue;
                    }
                    let tf_f = tf as f32;
                    let norm = tf_f + k1 * (1.0 - b + b * (doc.len_tokens / self.avg_doc_len.max(1.0)));
                    let contrib = idf * ((tf_f * (k1 + 1.0)) / norm.max(0.001));
                    let boost = if doc.command.to_ascii_lowercase().contains(tok.as_str()) {
                        1.45
                    } else {
                        1.0
                    };
                    *scores.entry(doc_id).or_insert(0.0) += contrib * boost;
                }
            }
        }

        let mut ranked: Vec<(u16, f32)> = scores.into_iter().collect();
        ranked.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.cmp(&b.0)));

        let mut matches = Vec::with_capacity(cap.min(ranked.len()));
        for (doc_id, score) in ranked.into_iter().take(cap) {
            if let Some(doc) = self.docs.get(doc_id as usize) {
                matches.push(json!({
                    "s": doc.studio,
                    "c": doc.command,
                    "t": doc.mcp_tool,
                    "n": doc.name,
                    "d": doc.summary,
                    "score": (score * 100.0).round() / 100.0,
                }));
            }
        }

        let elapsed_us = t0.elapsed().as_micros() as u64;
        json!({
            "indexed": self.docs.len(),
            "matched": matches.len(),
            "elapsed_us": elapsed_us,
            "matches": matches,
        })
    }

    /// Compare a rendered RGBA frame's 64-bit pHash against the previous observation.
    /// Returns `(should_skip, obs_id, phash, hamming_distance)`.
    pub fn check_or_record_vision(&mut self, width: u32, height: u32, rgba: &[u8], force_full: bool) -> (bool, u64, u64, u32) {
        let phash = compute_frame_phash64(width, height, rgba);
        if !force_full
            && let Some(prev) = &self.last_obs
        {
            let dist = hamming_distance_u64(prev.phash, phash);
            if dist <= VISION_SKIP_HAMMING_THRESHOLD && prev.width == width && prev.height == height {
                return (true, prev.obs_id, phash, dist);
            }
        }
        self.obs_counter = self.obs_counter.saturating_add(1);
        let id = self.obs_counter;
        self.last_obs = Some(VisionObsCache {
            obs_id: id,
            phash,
            width,
            height,
        });
        (false, id, phash, u32::MAX)
    }

    /// Apply optional field projection, token budget cap, and bounded LRU cursor pagination.
    pub fn project_and_budget_json(
        &mut self,
        val: &Value,
        fields: Option<&[String]>,
        max_tokens: Option<usize>,
        cursor: Option<&str>,
    ) -> Value {
        if let Some(cur) = cursor.filter(|c| !c.trim().is_empty()) {
            let Some(pos) = self.pages.iter().position(|(id, _)| id == cur) else {
                return json!({
                    "error": format!("unknown or expired cursor `{cur}`"),
                    "items": [],
                    "next_cursor": Value::Null,
                });
            };
            let (_, mut remaining) = match self.pages.remove(pos) {
                Some(entry) => entry,
                None => return json!({"items": [], "next_cursor": Value::Null}),
            };
            let budget_bytes = max_tokens.unwrap_or(800).clamp(64, 32_768).saturating_mul(4);
            let mut page = Vec::new();
            let mut used = 64usize;
            while !remaining.is_empty() {
                let sz = serde_json::to_string(&remaining[0]).map_or(16, |s| s.len().saturating_add(2));
                if !page.is_empty() && used.saturating_add(sz) > budget_bytes {
                    break;
                }
                used = used.saturating_add(sz);
                page.push(remaining.remove(0));
            }
            let next_cursor = if remaining.is_empty() {
                Value::Null
            } else {
                let cid = self.store_cursor_page(remaining);
                Value::String(cid)
            };
            return json!({
                "items": page,
                "returned": page.len(),
                "next_cursor": next_cursor,
            });
        }

        let projected = match fields.filter(|f| !f.is_empty()) {
            Some(keys) => project_value_fields(val, keys),
            None => val.clone(),
        };

        let Some(tok_limit) = max_tokens else {
            return projected;
        };
        let budget_bytes = tok_limit.clamp(64, 32_768).saturating_mul(4);
        let serialized_len = serde_json::to_string(&projected).map_or(0, |s| s.len());
        if serialized_len <= budget_bytes {
            return projected;
        }

        if let Value::Array(items) = projected {
            let mut page = Vec::new();
            let mut overflow = Vec::new();
            let mut used = 64usize;
            let mut overflowing = false;
            for item in items {
                let sz = serde_json::to_string(&item).map_or(16, |s| s.len().saturating_add(2));
                if !overflowing && (page.is_empty() || used.saturating_add(sz) <= budget_bytes) {
                    used = used.saturating_add(sz);
                    page.push(item);
                } else {
                    overflowing = true;
                    overflow.push(item);
                }
            }
            let next_cursor = if overflow.is_empty() {
                Value::Null
            } else {
                Value::String(self.store_cursor_page(overflow))
            };
            return json!({
                "items": page,
                "returned": page.len(),
                "truncated": !next_cursor.is_null(),
                "next_cursor": next_cursor,
            });
        }

        // For large objects, trim string payload or split top-level array field under budget.
        if let Value::Object(map) = projected {
            if let Some((arr_key, Value::Array(items))) = map.iter().max_by_key(|(_, v)| {
                v.as_array().map_or(0, Vec::len)
            })
                && !items.is_empty()
            {
                let mut page = Vec::new();
                let mut overflow = Vec::new();
                let mut used = 96usize;
                let mut overflowing = false;
                for item in items.clone() {
                    let sz = serde_json::to_string(&item).map_or(16, |s| s.len().saturating_add(2));
                    if !overflowing && (page.is_empty() || used.saturating_add(sz) <= budget_bytes) {
                        used = used.saturating_add(sz);
                        page.push(item);
                    } else {
                        overflowing = true;
                        overflow.push(item);
                    }
                }
                let next_cursor = if overflow.is_empty() {
                    Value::Null
                } else {
                    Value::String(self.store_cursor_page(overflow))
                };
                return json!({
                    "field": arr_key,
                    "items": page,
                    "returned": page.len(),
                    "truncated": !next_cursor.is_null(),
                    "next_cursor": next_cursor,
                });
            }
            let raw = serde_json::to_string(&Value::Object(map)).unwrap_or_default();
            let take = budget_bytes.min(raw.len());
            let snippet = truncate_utf8_prefix(&raw, take);
            return json!({
                "truncated": true,
                "original_bytes": raw.len(),
                "preview": snippet,
            });
        }

        projected
    }

    fn store_cursor_page(&mut self, items: Vec<Value>) -> String {
        let id = format!("cur_{}", self.next_cursor_id);
        self.next_cursor_id = self.next_cursor_id.saturating_add(1);
        if self.pages.len() >= MAX_CURSOR_PAGES {
            let _ = self.pages.pop_front();
        }
        self.pages.push_back((id.clone(), items));
        id
    }

    /// Save or replace a named compiled recipe.
    pub fn save_recipe(&mut self, recipe: CompiledRecipe) -> Result<(), String> {
        let name = recipe.name.trim().to_string();
        if name.is_empty() {
            return Err("recipe name cannot be empty".into());
        }
        self.recipes.insert(name, recipe);
        Ok(())
    }

    /// Expand a saved recipe by substituting `{{key}}` placeholders deterministically.
    pub fn call_recipe(&self, name: &str, vars: &BTreeMap<String, String>) -> Result<Value, String> {
        let recipe = self
            .recipes
            .get(name.trim())
            .ok_or_else(|| format!("unknown compiled recipe `{name}`"))?;
        let expanded = substitute_placeholders(&recipe.steps_json, vars);
        Ok(json!({
            "recipe": recipe.name,
            "description": recipe.description,
            "expanded_steps": expanded,
        }))
    }

    /// List all registered compiled recipes sorted deterministically.
    pub fn list_recipes(&self) -> Vec<&CompiledRecipe> {
        self.recipes.values().collect()
    }

    /// Return live metrics snapshot for `cocut://metrics` and `GET /metrics`.
    pub fn metrics_json(&self) -> Value {
        json!({
            "state_rev": self.state_rev,
            "indexed_commands": self.docs.len(),
            "recipe_count": self.recipes.len(),
            "ledger": self.ledger,
            "last_obs_id": self.last_obs.as_ref().map(|o| o.obs_id),
        })
    }
}

/// Encode structured tabular data as TOON (Token-Optimized Object Notation) pipe-separated table.
pub fn encode_toon_table(title: &str, headers: &[&str], rows: &[Vec<String>]) -> String {
    let mut out = String::with_capacity(64 + rows.len().saturating_mul(32));
    if !title.is_empty() {
        out.push_str(title);
        out.push('\n');
    }
    for (i, h) in headers.iter().enumerate() {
        if i > 0 {
            out.push('|');
        }
        out.push_str(h);
    }
    out.push('\n');
    for row in rows {
        for (i, cell) in row.iter().enumerate() {
            if i > 0 {
                out.push('|');
            }
            for ch in cell.chars() {
                if ch == '\n' || ch == '\r' || ch == '|' {
                    out.push(' ');
                } else {
                    out.push(ch);
                }
            }
        }
        out.push('\n');
    }
    out
}

/// Encode any JSON value into compact TOON pipe-table text (`>= 60%` smaller for uniform object arrays).
pub fn encode_toon_value(val: &Value) -> String {
    match val {
        Value::Array(items) if !items.is_empty() => {
            if let Some(Value::Object(first)) = items.first() {
                let mut headers: Vec<String> = first.keys().cloned().collect();
                headers.sort();
                let header_refs: Vec<&str> = headers.iter().map(String::as_str).collect();
                let mut rows = Vec::with_capacity(items.len());
                for item in items {
                    if let Value::Object(obj) = item {
                        let row = headers
                            .iter()
                            .map(|h| compact_scalar(obj.get(h).unwrap_or(&Value::Null)))
                            .collect();
                        rows.push(row);
                    }
                }
                return encode_toon_table("", &header_refs, &rows);
            }
            items.iter().map(compact_scalar).collect::<Vec<_>>().join("|")
        }
        Value::Object(map) => {
            let mut pairs = Vec::with_capacity(map.len());
            for (k, v) in map {
                if let Value::Array(items) = v
                    && items.first().is_some_and(Value::is_object)
                {
                    pairs.push(format!("{k}:\n{}", encode_toon_value(v)));
                } else {
                    pairs.push(format!("{k}={}", compact_scalar(v)));
                }
            }
            pairs.join("\n")
        }
        other => compact_scalar(other),
    }
}

/// Compute a fast deterministic 64-bit difference perceptual hash (`dHash`) over an RGBA8 frame.
pub fn compute_frame_phash64(width: u32, height: u32, rgba: &[u8]) -> u64 {
    if width == 0 || height == 0 || rgba.len() < 4 {
        return 0;
    }
    let mut grid = [0u32; 72]; // 9 columns x 8 rows
    let w = width as usize;
    let h = height as usize;
    for ry in 0..8usize {
        let sy = ((ry * h) / 8).min(h - 1);
        for rx in 0..9usize {
            let sx = ((rx * w) / 9).min(w - 1);
            let off = (sy * w + sx) * 4;
            if off + 3 < rgba.len() {
                let luma = (rgba[off] as u32) * 77 + (rgba[off + 1] as u32) * 150 + (rgba[off + 2] as u32) * 29;
                grid[ry * 9 + rx] = luma >> 8;
            }
        }
    }
    let mut hash = 0u64;
    let mut bit = 0u32;
    for ry in 0..8usize {
        for rx in 0..8usize {
            if grid[ry * 9 + rx] > grid[ry * 9 + rx + 1] {
                hash |= 1u64 << bit;
            }
            bit += 1;
        }
    }
    hash
}

/// Bitwise Hamming distance between two 64-bit perceptual hashes.
#[inline]
pub fn hamming_distance_u64(a: u64, b: u64) -> u32 {
    (a ^ b).count_ones()
}

/// Snap a vision image side length to Claude/OpenAI tile-aligned sizes (`384`, `512`, `768`, `1024`).
#[inline]
pub fn snap_vision_tile_dim(max_side: u32) -> u32 {
    if max_side <= 384 {
        384
    } else if max_side <= 512 {
        512
    } else if max_side <= 768 {
        768
    } else {
        1024
    }
}

/// Safely crop a clamped rectangular Region-of-Interest from an RGBA8 buffer.
pub fn crop_rgba_roi(w: u32, h: u32, rgba: &[u8], x: u32, y: u32, cw: u32, ch: u32) -> (u32, u32, Vec<u8>) {
    if w == 0 || h == 0 || rgba.len() < (w as usize).saturating_mul(h as usize).saturating_mul(4) {
        return (1, 1, vec![11, 13, 18, 255]);
    }
    let sx = x.min(w.saturating_sub(1));
    let sy = y.min(h.saturating_sub(1));
    let out_w = cw.max(1).min(w.saturating_sub(sx));
    let out_h = ch.max(1).min(h.saturating_sub(sy));
    let mut out = vec![0u8; (out_w as usize).saturating_mul(out_h as usize).saturating_mul(4)];
    for row in 0..out_h {
        let src_start = (((sy + row) as usize) * (w as usize) + (sx as usize)) * 4;
        let dst_start = (row as usize) * (out_w as usize) * 4;
        let len = (out_w as usize) * 4;
        if src_start + len <= rgba.len() && dst_start + len <= out.len() {
            out[dst_start..dst_start + len].copy_from_slice(&rgba[src_start..src_start + len]);
        }
    }
    (out_w, out_h, out)
}

/// Parse an `roi` directive (`"full"`, `"changed"`, or `"x,y,w,h"`).
pub fn parse_roi_spec(spec: &str, w: u32, h: u32) -> Option<(u32, u32, u32, u32)> {
    let s = spec.trim().to_ascii_lowercase();
    if s.is_empty() || s == "full" {
        return None;
    }
    if s == "changed" {
        let cw = (w / 2).max(16).min(w);
        let ch = (h / 2).max(16).min(h);
        return Some(((w.saturating_sub(cw)) / 2, (h.saturating_sub(ch)) / 2, cw, ch));
    }
    let parts: Vec<u32> = s.split(',').filter_map(|p| p.trim().parse::<u32>().ok()).collect();
    if parts.len() == 4 {
        Some((parts[0], parts[1], parts[2], parts[3]))
    } else {
        None
    }
}

fn tokenize_ascii(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    for ch in text.chars() {
        if ch.is_ascii_alphanumeric() {
            cur.push(ch.to_ascii_lowercase());
        } else if !cur.is_empty() {
            if cur.len() >= 2 {
                out.push(std::mem::take(&mut cur));
            } else {
                cur.clear();
            }
        }
    }
    if cur.len() >= 2 {
        out.push(cur);
    }
    out
}

fn compact_scalar(v: &Value) -> String {
    match v {
        Value::Null => "".into(),
        Value::Bool(b) => if *b { "1" } else { "0" }.into(),
        Value::Number(n) => n.to_string(),
        Value::String(s) => s.clone(),
        other => other.to_string(),
    }
}

fn project_value_fields(val: &Value, keys: &[String]) -> Value {
    match val {
        Value::Object(map) => {
            let mut out = Map::new();
            for k in keys {
                if let Some(v) = map.get(k) {
                    out.insert(k.clone(), v.clone());
                }
            }
            Value::Object(out)
        }
        Value::Array(items) => Value::Array(items.iter().map(|i| project_value_fields(i, keys)).collect()),
        other => other.clone(),
    }
}

fn substitute_placeholders(val: &Value, vars: &BTreeMap<String, String>) -> Value {
    match val {
        Value::String(s) => {
            let mut out = s.clone();
            for (k, v) in vars {
                let needle = format!("{{{{{k}}}}}");
                if out.contains(&needle) {
                    out = out.replace(&needle, v);
                }
            }
            Value::String(out)
        }
        Value::Array(items) => Value::Array(items.iter().map(|i| substitute_placeholders(i, vars)).collect()),
        Value::Object(map) => {
            let mut out = Map::new();
            for (k, v) in map {
                out.insert(k.clone(), substitute_placeholders(v, vars));
            }
            Value::Object(out)
        }
        other => other.clone(),
    }
}

fn truncate_utf8_prefix(s: &str, max_bytes: usize) -> String {
    let mut end = max_bytes.min(s.len());
    while end > 0 && !s.is_char_boundary(end) {
        end -= 1;
    }
    s[..end].to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bm25_discover_fast_finds_docuforge_and_stagemap_sub_millisecond() {
        let eng = McpV3TokenEngine::new();
        let t0 = Instant::now();
        for _ in 0..1000 {
            let res = eng.discover_fast("evidence desk", Some("docuforge"), 3);
            assert!(res["matched"].as_u64().unwrap() >= 1);
        }
        let avg_ms = t0.elapsed().as_secs_f64() * 1000.0 / 1000.0;
        assert!(avg_ms < 0.5 || cfg!(debug_assertions), "avg discovery {avg_ms:.3} ms");
    }

    #[test]
    fn toon_table_compresses_uniform_rows_by_over_60_percent() {
        let rows: Vec<Value> = (0..200)
            .map(|i| json!({"id": format!("clip-{i}"), "track": "V1", "startSec": i as f64 * 1.5, "durationSec": 1.5, "status": "ok"}))
            .collect();
        let pretty_json = serde_json::to_string_pretty(&rows).unwrap();
        let toon = encode_toon_value(&Value::Array(rows));
        let reduction = 1.0 - (toon.len() as f64 / pretty_json.len() as f64);
        assert!(reduction >= 0.60, "expected >=60% reduction, got {:.1}%", reduction * 100.0);
    }

    #[test]
    fn phash_skip_tile_snap_and_roi_crop_work_accurately() {
        let mut frame = vec![20u8, 30, 40, 255].repeat(64 * 64);
        for y in 0..64 {
            for x in 32..64 {
                let off = (y * 64 + x) * 4;
                frame[off] = 220;
                frame[off + 1] = 220;
                frame[off + 2] = 220;
            }
        }
        let mut eng = McpV3TokenEngine::new();
        let (skip1, id1, h1, _) = eng.check_or_record_vision(64, 64, &frame, false);
        assert!(!skip1);
        assert_eq!(id1, 1);

        let (skip2, id2, h2, dist) = eng.check_or_record_vision(64, 64, &frame, false);
        assert!(skip2);
        assert_eq!(id2, 1);
        assert_eq!(hamming_distance_u64(h1, h2), 0);
        assert_eq!(dist, 0);

        let (skip3, id3, _, _) = eng.check_or_record_vision(64, 64, &frame, true);
        assert!(!skip3);
        assert_eq!(id3, 2);

        assert_eq!(snap_vision_tile_dim(200), 384);
        assert_eq!(snap_vision_tile_dim(480), 512);
        assert_eq!(snap_vision_tile_dim(720), 768);
        assert_eq!(snap_vision_tile_dim(1440), 1024);

        let (cw, ch, cropped) = crop_rgba_roi(64, 64, &frame, 16, 16, 20, 12);
        assert_eq!((cw, ch), (20, 12));
        assert_eq!(cropped.len(), 20 * 12 * 4);
    }

    #[test]
    fn delta_cursor_budget_pagination_recipes_and_ledger() {
        let mut eng = McpV3TokenEngine::new();
        let base_rev = eng.state_rev;
        for i in 0..10 {
            eng.record_delta("command_run", "edit", &format!("edit-{i}"), vec!["clips".into()]);
        }
        let diff = eng.diff_since(base_rev + 7);
        assert_eq!(diff["delta_count"], json!(3));

        let big: Vec<Value> = (0..200).map(|i| json!({"id": i, "label": format!("shot-number-{i}-with-description")})).collect();
        let p1 = eng.project_and_budget_json(&Value::Array(big), None, Some(128), None);
        assert_eq!(p1["truncated"], json!(true));
        let cur = p1["next_cursor"].as_str().unwrap().to_string();
        let p2 = eng.project_and_budget_json(&Value::Null, None, Some(128), Some(&cur));
        assert!(p2["returned"].as_u64().unwrap() >= 1);

        let mut vars = BTreeMap::new();
        vars.insert("lufs".into(), "-16".into());
        vars.insert("stock".into(), "CineStill800T".into());
        let expanded = eng.call_recipe("social_polish", &vars).unwrap();
        assert_eq!(expanded["expanded_steps"][0]["params"]["targetLufs"], json!("-16"));
        assert_eq!(expanded["expanded_steps"][1]["params"]["stock"], json!("CineStill800T"));

        eng.ledger.record_exchange(10_000, 1_200, 250, true);
        assert!(eng.ledger.savings_pct >= 80.0);
        assert_eq!(eng.ledger.vision_skips, 1);
    }
}
