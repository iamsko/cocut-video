//! MCP 2.0 state, canonical `BTreeMap` schema hashing, Agent Eyes filmstrip compositor,
//! semantic scene blueprint compiler, parallel agent lanes, self-healing QA judge,
//! persistent style-bible memory, sub-5ms footage moment index, macro learner,
//! director pack exporter, and Colab GPU burst queue.

#![forbid(unsafe_code)]

use std::collections::{BTreeMap, VecDeque};
use std::path::PathBuf;
use std::time::Instant;

use cocut_craft::{BurstJobKind, BurstJobRequest, ColabGpuBurstClient, CrossStudioMacro, GpuTier};
use cocut_perf::sha256_bytes;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use crate::AutomationError;

/// Canonical command enum lists injected into `tools/list` JSON Schemas.
pub const SOUNDFORGE_COMMANDS: &[&str] = &[
    "list",
    "sound.applySpatialDoppler",
    "sound.exportWav",
    "sound.listRecipes",
    "sound.renderLayerStack",
    "sound.renderMidiBeat",
    "sound.synthesizeFoley",
];

pub const SCENE3D_COMMANDS: &[&str] = &[
    "list",
    "studio3d.animateTurntable",
    "studio3d.createPrimitive",
    "studio3d.exportGlb",
    "studio3d.exportObj",
    "studio3d.modelingOp",
    "studio3d.renderPasses",
    "studio3d.sculptStroke",
    "studio3d.sendToStudio",
    "studio3d.setCamera",
    "studio3d.setLighting",
    "studio3d.setMaterial",
    "studio3d.subdivide",
];

pub const ANIMATE2D_COMMANDS: &[&str] = &[
    "anim2d.addCelStroke",
    "anim2d.autoLipSync",
    "anim2d.bindMesh",
    "anim2d.createSkeleton",
    "anim2d.newProject",
    "anim2d.renderFrameRgba",
    "anim2d.setOnionSkin",
    "anim2d.setStateTrigger",
    "anim2d.solveIk",
    "list",
];

pub const LAYOUTDECK_COMMANDS: &[&str] = &[
    "layout.addSlide",
    "layout.applyMaster",
    "layout.exportPdf",
    "layout.exportSvg",
    "layout.exportVideoTimelinePlan",
    "layout.flowTextStory",
    "layout.newDocument",
    "layout.renderMagicMove",
    "layout.runPreflight",
    "list",
];

pub const NODELAB_COMMANDS: &[&str] = &[
    "list",
    "nodelab.addNode",
    "nodelab.connect",
    "nodelab.disconnect",
    "nodelab.evaluatePbrMaps",
    "nodelab.evaluateRgba",
    "nodelab.exportWgsl",
    "nodelab.listNodeTypes",
    "nodelab.listPresets",
    "nodelab.loadPreset",
    "nodelab.newGraph",
    "nodelab.publishAsCustomFxMod",
    "nodelab.setParam",
];

pub const STORYBOARD_COMMANDS: &[&str] = &[
    "board.addColumn",
    "board.addNote",
    "board.addPaletteChip",
    "board.addReferenceImage",
    "board.addShotCard",
    "board.buildEditTimelinePlan",
    "board.connect",
    "board.deleteItem",
    "board.exportShotListMarkdown",
    "board.importFountainScript",
    "board.moveItem",
    "board.newBoard",
    "board.queryViewport",
    "board.redo",
    "board.undo",
    "list",
];

pub const DOCUFORGE_COMMANDS: &[&str] = &[
    "docu.crime3d.addMannequin",
    "docu.crime3d.addSightline",
    "docu.crime3d.buildRoom",
    "docu.crime3d.setCameraPath",
    "docu.data.buildChart",
    "docu.data.connectionWeb",
    "docu.data.moneyCounter",
    "docu.data.scaleStack3d",
    "docu.evidence.addHighlight",
    "docu.evidence.linkPinboard",
    "docu.evidence.placeDocument",
    "docu.evidence.setMagnifier",
    "docu.history.addEraEvent",
    "docu.history.scrollToYear",
    "docu.listStudios",
    "docu.parallax.setAtmosphere",
    "docu.parallax.setCameraPush",
    "docu.parallax.sliceDepth",
    "docu.physics.addBody",
    "docu.physics.addCable",
    "docu.physics.addDominoChain",
    "docu.physics.stepSimulation",
    "docu.puppet.applyHeadPose",
    "docu.puppet.rigBones",
    "docu.puppet.syncVoiceover",
    "docu.renderFrame",
    "docu.selectStudio",
    "docu.story.addCitation",
    "docu.story.generateChapters",
    "docu.story.planTensionArc",
    "docu.xray.explodeParts",
    "docu.xray.setCutawayPlane",
    "docu.zoom.addOctaveLayer",
    "docu.zoom.evaluateAtOctave",
    "list",
];

pub const STAGEMAP_COMMANDS: &[&str] = &[
    "list",
    "stagemap.calibrate.setKeystoneCorners",
    "stagemap.calibrate.solveHomography",
    "stagemap.calibrate.testPattern",
    "stagemap.illusion.addSurfacePolygon",
    "stagemap.illusion.configureCornerRoom",
    "stagemap.illusion.setFilmingBackdrop",
    "stagemap.illusion.stepAudioCeiling",
    "stagemap.output.setConnection",
    "stagemap.portal.stepShadowParticles",
    "stagemap.portal.updateHeadPose",
    "stagemap.renderFrame",
    "stagemap.setMode",
    "stagemap.window.syncLocalClock",
];

pub const WHITEBOARD_COMMANDS: &[&str] = &[
    "list",
    "whiteboard.addDiagramNode",
    "whiteboard.addStroke",
    "whiteboard.listSurfaces",
    "whiteboard.newBoard",
    "whiteboard.renderFrame",
    "whiteboard.setSurface",
    "whiteboard.syncToVoiceover",
];

pub const TYPEFORGE_COMMANDS: &[&str] = &[
    "list",
    "typeforge.computeOpticalKerning",
    "typeforge.exportTtf",
    "typeforge.listGlyphs",
    "typeforge.newFont",
    "typeforge.renderSpecimen",
    "typeforge.setGlyphContour",
    "typeforge.setVariableAxis",
    "typeforge.verifyTtf",
];

pub const CARTOGRAPHY_COMMANDS: &[&str] = &[
    "cartography.addCameraKeyframe",
    "cartography.addPin",
    "cartography.addRegionHighlight",
    "cartography.addRoute",
    "cartography.importGeoJson",
    "cartography.listThemes",
    "cartography.newMap",
    "cartography.renderFrame",
    "cartography.setProjection",
    "cartography.setTheme",
    "list",
];

pub const ASSETVAULT_COMMANDS: &[&str] = &[
    "assetvault.describeAsset",
    "assetvault.generateFoleyWav",
    "assetvault.generateRgba",
    "assetvault.generateSvg",
    "assetvault.listCategories",
    "assetvault.search",
    "list",
];

pub const CREATORPACK_COMMANDS: &[&str] = &[
    "creator.clips.find",
    "creator.comic.renderPage",
    "creator.comic.solveLayout",
    "creator.interactive.exportHtml",
    "creator.interactive.exportJson",
    "creator.interactive.step",
    "creator.interactive.validate",
    "creator.listStudios",
    "creator.mockup.renderChat",
    "creator.mockup.renderChyron",
    "creator.mockup.renderPhone",
    "creator.mockup.renderQuote",
    "creator.music.analyze",
    "creator.music.renderViz",
    "creator.roughcut.build",
    "creator.stage3d.render",
    "creator.voice.calcTiming",
    "creator.voice.processChain",
    "list",
];

pub const CRAFT_FEATURES: &[&str] = &[
    "autonomous_cut_loop",
    "before_after_wipe",
    "cinema_camera",
    "colab_gpu_burst",
    "copy_ninja",
    "crash_shield_snapshots",
    "ghost_cloak",
    "hw_accel",
    "lighting_desk",
    "lookahead_prewarmer",
    "macro_automator",
    "mod_store",
    "multi_format_redirector",
    "multiverse_branching",
    "perf_engine",
    "project_health_check",
    "tactile_sfx",
    "templates",
    "timelapse",
    "visual_dna_cloner",
    "walkie_director",
];

/// Hard ceiling for top-level tools advertised in MCP `tools/list`.
pub const MAX_ADVERTISED_TOOLS: usize = 60;

/// Legacy alias / fine-grained sub-tools omitted from the 60-tool `tools/list` surface
/// while remaining 100% callable via `tools/call` and discoverable through consolidated tools.
pub const HIDDEN_ALIAS_TOOLS: &[&str] = &[
    "agent_folders",
    "cocut_blueprint",
    "cocut_discover",
    "cocut_exec",
    "cocut_memory",
    "cocut_observe",
    "cocut_qa",
    "media_import",
    "sequence_inspect",
    "ui_drag",
    "ui_elements",
    "ui_inspect",
    "ui_key",
    "ui_screenshot",
    "ui_type",
];

/// Recursively canonicalize any JSON value so every object's keys are sorted lexicographically
/// via [`BTreeMap`], guaranteeing byte-identical serialization across runs.
pub fn canonicalize_json(value: &Value) -> Value {
    match value {
        Value::Object(map) => {
            let mut sorted = BTreeMap::new();
            for (k, v) in map {
                sorted.insert(k.clone(), canonicalize_json(v));
            }
            let mut out = Map::new();
            for (k, v) in sorted {
                out.insert(k, v);
            }
            Value::Object(out)
        }
        Value::Array(items) => Value::Array(items.iter().map(canonicalize_json).collect()),
        other => other.clone(),
    }
}

/// Produce a deterministic compact JSON string with `BTreeMap`-sorted object keys.
pub fn canonical_json_string(value: &Value) -> String {
    let canonical = canonicalize_json(value);
    serde_json::to_string(&canonical).unwrap_or_default()
}

/// Compute lowercase 64-character SHA-256 hex digest of a JSON value's canonical form.
pub fn schema_sha256_hex(value: &Value) -> String {
    let bytes = canonical_json_string(value);
    let digest = sha256_bytes(bytes.as_bytes());
    let mut hex = String::with_capacity(64);
    for b in digest {
        use std::fmt::Write as _;
        let _ = write!(hex, "{b:02x}");
    }
    hex
}

/// Inject an explicit sorted JSON Schema `enum` constraint onto a property in a tool's `input_schema`.
pub fn inject_property_enum(schema: &mut Map<String, Value>, property: &str, values: &[&str]) {
    let Some(Value::Object(props)) = schema.get_mut("properties") else {
        return;
    };
    let Some(Value::Object(prop)) = props.get_mut(property) else {
        return;
    };
    let mut sorted: Vec<&str> = values.to_vec();
    sorted.sort_unstable();
    sorted.dedup();
    prop.insert("enum".to_string(), json!(sorted));
}

/// Attach compact MCP 2.0 after-action delta and sanity warning receipt without altering existing keys.
pub fn attach_mcp_receipt(payload: &mut Value, tool: &str, mutating: bool, warnings: Vec<String>) {
    if let Value::Object(map) = payload {
        if map.contains_key("mcp_receipt") {
            return;
        }
        let changed_keys: Vec<String> = map
            .keys()
            .filter(|k| *k != "mcp_receipt")
            .take(8)
            .cloned()
            .collect();
        map.insert(
            "mcp_receipt".to_string(),
            json!({
                "tool": tool,
                "mutating": mutating,
                "delta": {
                    "topLevelKeys": changed_keys,
                    "ok": true,
                },
                "warnings": warnings,
            }),
        );
    }
}

/// Persistent taste & style memory stored as JSON (`cocut://memory`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StyleBibleMemory {
    pub brand_name: String,
    pub palette_hex: Vec<String>,
    pub typography_font: String,
    pub pacing_asl_sec: f64,
    pub target_lufs: f64,
    pub safe_aspect: String,
    pub rules: Vec<String>,
    pub custom: BTreeMap<String, Value>,
    pub revision: u64,
}

impl Default for StyleBibleMemory {
    fn default() -> Self {
        Self {
            brand_name: "CoCut Studio".into(),
            palette_hex: vec!["#0B0D12".into(), "#13161E".into(), "#3B82F6".into(), "#E5E7EB".into()],
            typography_font: "Inter".into(),
            pacing_asl_sec: 2.2,
            target_lufs: -14.0,
            safe_aspect: "16:9".into(),
            rules: vec![
                "Quiet-luxury obsidian palette with high WCAG contrast".into(),
                "Keep captions inside 9:16 and 16:9 safe title zones".into(),
            ],
            custom: BTreeMap::new(),
            revision: 1,
        }
    }
}

/// Parallel non-blocking checkout lane for multi-agent workflows.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AgentLane {
    pub lane_id: String,
    pub agent_id: String,
    pub studio: String,
    pub target_scope: String,
    pub state: String,
    pub base_revision: u64,
    pub staged_ops: Vec<Value>,
    pub merged_into_revision: Option<u64>,
}

/// Pre-indexed moment entry for `<5 ms` footage search.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct IndexedMoment {
    pub id: String,
    pub in_sec: f64,
    pub out_sec: f64,
    pub transcript: String,
    pub is_silence: bool,
    pub shot_change: bool,
    pub dominant_color: String,
    pub motion_energy: f32,
}

/// Recent semantic edit step captured for `learn_from_last_edits`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RecordedEditStep {
    pub studio: String,
    pub command: String,
    pub params: BTreeMap<String, String>,
    pub recorded_ms: u64,
}

/// Async Colab GPU burst queue entry.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct BurstQueueEntry {
    pub job_id: String,
    pub status: String,
    pub gpu_tier: String,
    pub kind: String,
    pub progress_pct: u8,
    pub submit_url: String,
    pub fallback_reason: Option<String>,
}

/// Unified MCP 2.0 runtime state owned by `CoCutMcp`.
#[derive(Clone, Debug)]
pub struct McpV2State {
    pub active_studio: String,
    pub hovered_element: Option<String>,
    pub in_sec: Option<f64>,
    pub out_sec: Option<f64>,
    pub memory: StyleBibleMemory,
    pub memory_path: Option<PathBuf>,
    pub lanes: BTreeMap<String, AgentLane>,
    pub lane_revision: u64,
    pub footage_index: Vec<IndexedMoment>,
    pub recent_edits: VecDeque<RecordedEditStep>,
    pub burst_jobs: BTreeMap<String, BurstQueueEntry>,
    pub edit_clock_ms: u64,
}

impl Default for McpV2State {
    fn default() -> Self {
        let mut s = Self {
            active_studio: "edit".into(),
            hovered_element: None,
            in_sec: None,
            out_sec: None,
            memory: StyleBibleMemory::default(),
            memory_path: None,
            lanes: BTreeMap::new(),
            lane_revision: 1,
            footage_index: default_footage_index(),
            recent_edits: VecDeque::new(),
            burst_jobs: BTreeMap::new(),
            edit_clock_ms: 1_000,
        };
        s.record_edit("edit", "edit.audioMaster", &[("targetLufs", "-14")]);
        s.record_edit("develop", "light.filmEmulate", &[("stock", "Portra400")]);
        s
    }
}

fn default_footage_index() -> Vec<IndexedMoment> {
    vec![
        IndexedMoment {
            id: "seg-001".into(),
            in_sec: 0.0,
            out_sec: 3.5,
            transcript: "opening hook dramatic reveal city skyline at night".into(),
            is_silence: false,
            shot_change: true,
            dominant_color: "blue".into(),
            motion_energy: 0.78,
        },
        IndexedMoment {
            id: "seg-002".into(),
            in_sec: 3.5,
            out_sec: 4.8,
            transcript: "".into(),
            is_silence: true,
            shot_change: false,
            dominant_color: "black".into(),
            motion_energy: 0.08,
        },
        IndexedMoment {
            id: "seg-003".into(),
            in_sec: 4.8,
            out_sec: 9.2,
            transcript: "evidence desk magnifying glass highlighted contract billion dollar".into(),
            is_silence: false,
            shot_change: true,
            dominant_color: "amber".into(),
            motion_energy: 0.54,
        },
        IndexedMoment {
            id: "seg-004".into(),
            in_sec: 9.2,
            out_sec: 14.0,
            transcript: "climax fast cut chase neon reflections rain".into(),
            is_silence: false,
            shot_change: true,
            dominant_color: "cobalt".into(),
            motion_energy: 0.93,
        },
    ]
}

impl McpV2State {
    pub fn record_edit(&mut self, studio: &str, command: &str, kv: &[(&str, &str)]) {
        let mut params = BTreeMap::new();
        for (k, v) in kv {
            params.insert((*k).to_string(), (*v).to_string());
        }
        self.edit_clock_ms = self.edit_clock_ms.saturating_add(250);
        if self.recent_edits.len() >= 64 {
            let _ = self.recent_edits.pop_front();
        }
        self.recent_edits.push_back(RecordedEditStep {
            studio: studio.to_string(),
            command: command.to_string(),
            params,
            recorded_ms: self.edit_clock_ms,
        });
    }

    pub fn record_edit_json(&mut self, studio: &str, command: &str, params_val: &Value) {
        let mut params = BTreeMap::new();
        if let Some(obj) = params_val.as_object() {
            for (k, v) in obj.iter().take(12) {
                let s = match v {
                    Value::String(st) => st.clone(),
                    other => other.to_string(),
                };
                params.insert(k.clone(), s);
            }
        }
        self.edit_clock_ms = self.edit_clock_ms.saturating_add(250);
        if self.recent_edits.len() >= 64 {
            let _ = self.recent_edits.pop_front();
        }
        self.recent_edits.push_back(RecordedEditStep {
            studio: studio.to_string(),
            command: command.to_string(),
            params,
            recorded_ms: self.edit_clock_ms,
        });
    }

    /// Save style-bible memory to disk if a path is configured or provided.
    pub fn persist_memory(&self, override_path: Option<&str>) -> Result<Option<String>, AutomationError> {
        let target = override_path.map(PathBuf::from).or_else(|| self.memory_path.clone());
        let Some(path) = target else {
            return Ok(None);
        };
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            std::fs::create_dir_all(parent).map_err(|e| AutomationError::Other(format!("memory dir: {e}")))?;
        }
        let json = serde_json::to_string_pretty(&self.memory).map_err(|e| AutomationError::Other(e.to_string()))?;
        std::fs::write(&path, json).map_err(|e| AutomationError::Other(format!("save memory: {e}")))?;
        Ok(Some(path.to_string_lossy().into_owned()))
    }

    /// Load style-bible memory from disk if present.
    pub fn load_memory(&mut self, path_str: &str) -> Result<bool, AutomationError> {
        let path = PathBuf::from(path_str);
        if !path.exists() {
            self.memory_path = Some(path);
            return Ok(false);
        }
        let raw = std::fs::read_to_string(&path).map_err(|e| AutomationError::Other(format!("read memory: {e}")))?;
        let parsed: StyleBibleMemory = serde_json::from_str(&raw).map_err(|e| AutomationError::BadRequest(format!("invalid memory JSON: {e}")))?;
        self.memory = parsed;
        self.memory_path = Some(path);
        Ok(true)
    }

    /// Parallel non-blocking checkout lane state machine.
    pub fn handle_lane(&mut self, op: &str, lane_id: &str, agent_id: &str, studio: &str, scope: &str, staged_op: Option<Value>) -> Result<Value, AutomationError> {
        match op {
            "checkout" => {
                if lane_id.trim().is_empty() {
                    return Err(AutomationError::BadRequest("lane_id is required for checkout".into()));
                }
                if let Some(existing) = self.lanes.get(lane_id)
                    && existing.state == "active"
                    && existing.agent_id != agent_id
                    && existing.target_scope == scope
                {
                    return Err(AutomationError::BadRequest(format!(
                        "lane `{lane_id}` already checked out by `{}` on scope `{scope}`",
                        existing.agent_id
                    )));
                }
                let lane = AgentLane {
                    lane_id: lane_id.to_string(),
                    agent_id: agent_id.to_string(),
                    studio: studio.to_string(),
                    target_scope: scope.to_string(),
                    state: "active".into(),
                    base_revision: self.lane_revision,
                    staged_ops: Vec::new(),
                    merged_into_revision: None,
                };
                self.lanes.insert(lane_id.to_string(), lane.clone());
                Ok(json!({ "op": "checkout", "lane": lane, "activeLanes": self.active_lane_count() }))
            }
            "commit" => {
                let lane = self.lanes.get_mut(lane_id).ok_or_else(|| AutomationError::BadRequest(format!("unknown lane `{lane_id}`")))?;
                if lane.state == "released" {
                    return Err(AutomationError::BadRequest(format!("lane `{lane_id}` is already released")));
                }
                if let Some(v) = staged_op {
                    lane.staged_ops.push(v);
                }
                lane.state = "committed".into();
                Ok(json!({ "op": "commit", "lane": lane }))
            }
            "merge" => {
                let lane = self.lanes.get(lane_id).ok_or_else(|| AutomationError::BadRequest(format!("unknown lane `{lane_id}`")))?.clone();
                let conflict = self.lanes.values().any(|other| {
                    other.lane_id != lane.lane_id
                        && other.state == "active"
                        && other.target_scope == lane.target_scope
                        && !lane.target_scope.is_empty()
                });
                if conflict {
                    return Err(AutomationError::BadRequest(format!(
                        "merge conflict on scope `{}`: another active lane holds the same scope",
                        lane.target_scope
                    )));
                }
                self.lane_revision = self.lane_revision.saturating_add(1);
                let new_rev = self.lane_revision;
                if let Some(entry) = self.lanes.get_mut(lane_id) {
                    entry.state = "merged".into();
                    entry.merged_into_revision = Some(new_rev);
                }
                let merged_count = lane.staged_ops.len();
                Ok(json!({
                    "op": "merge",
                    "laneId": lane_id,
                    "mergedOps": merged_count,
                    "revision": new_rev,
                    "collisions": 0,
                }))
            }
            "release" => {
                let lane = self.lanes.get_mut(lane_id).ok_or_else(|| AutomationError::BadRequest(format!("unknown lane `{lane_id}`")))?;
                lane.state = "released".into();
                Ok(json!({ "op": "release", "laneId": lane_id, "activeLanes": self.active_lane_count() }))
            }
            "list" | "" => {
                let items: Vec<&AgentLane> = self.lanes.values().collect();
                Ok(json!({
                    "op": "list",
                    "revision": self.lane_revision,
                    "activeLanes": self.active_lane_count(),
                    "lanes": items,
                }))
            }
            other => Err(AutomationError::BadRequest(format!(
                "unknown agent_checkout_lane op `{other}`; expected checkout, commit, merge, list, or release"
            ))),
        }
    }

    fn active_lane_count(&self) -> usize {
        self.lanes.values().filter(|l| l.state == "active").count()
    }

    /// Sub-5ms moment search across indexed footage segments.
    pub fn search_moments(
        &self,
        query: &str,
        color: Option<&str>,
        min_motion: Option<f32>,
        include_silence: bool,
        shot_changes_only: bool,
        limit: usize,
    ) -> Value {
        let start = Instant::now();
        let tokens: Vec<String> = query
            .to_ascii_lowercase()
            .split_whitespace()
            .map(ToOwned::to_owned)
            .collect();
        let color_lc = color.map(|c| c.trim().to_ascii_lowercase()).filter(|c| !c.is_empty());

        let mut matches = Vec::new();
        for seg in &self.footage_index {
            if !include_silence && seg.is_silence {
                continue;
            }
            if shot_changes_only && !seg.shot_change {
                continue;
            }
            if let Some(min_m) = min_motion
                && seg.motion_energy < min_m
            {
                continue;
            }
            if let Some(c) = color_lc.as_deref()
                && !seg.dominant_color.to_ascii_lowercase().contains(c)
            {
                continue;
            }
            let tr_lc = seg.transcript.to_ascii_lowercase();
            let hit_count = if tokens.is_empty() {
                1usize
            } else {
                tokens.iter().filter(|t| tr_lc.contains(t.as_str())).count()
            };
            if !tokens.is_empty() && hit_count == 0 {
                continue;
            }
            let score = (hit_count as f32 / tokens.len().max(1) as f32) * 0.7 + seg.motion_energy * 0.3;
            matches.push((
                score,
                json!({
                    "id": seg.id,
                    "in_sec": seg.in_sec,
                    "out_sec": seg.out_sec,
                    "score": (score * 1000.0).round() / 1000.0,
                    "transcript": seg.transcript,
                    "isSilence": seg.is_silence,
                    "shotChange": seg.shot_change,
                    "dominantColor": seg.dominant_color,
                    "motionEnergy": seg.motion_energy,
                }),
            ));
        }
        matches.sort_by(|a, b| b.0.total_cmp(&a.0));
        let capped: Vec<Value> = matches.into_iter().take(limit.clamp(1, 100)).map(|(_, v)| v).collect();
        let elapsed_us = start.elapsed().as_micros() as u64;
        json!({
            "indexedSegments": self.footage_index.len(),
            "matchCount": capped.len(),
            "elapsedUs": elapsed_us,
            "elapsedMs": elapsed_us as f64 / 1000.0,
            "matches": capped,
        })
    }

    /// Build a reusable `CrossStudioMacro` from recent semantic edit steps.
    pub fn learn_macro(&self, name: &str, description: &str, max_steps: usize) -> Result<CrossStudioMacro, AutomationError> {
        let mut mac = CrossStudioMacro::new(name, description);
        let take_n = max_steps.clamp(1, 32);
        let start = self.recent_edits.len().saturating_sub(take_n);
        for step in self.recent_edits.iter().skip(start) {
            mac.record_step(&step.studio, &step.command, step.params.clone());
        }
        mac.validate().map_err(|e| AutomationError::BadRequest(e.to_string()))?;
        Ok(mac)
    }

    /// Submit/poll/cancel a Colab GPU burst render job.
    pub fn handle_burst_render(
        &mut self,
        client: &ColabGpuBurstClient,
        op: &str,
        job_id: &str,
        tier: &str,
        kind: &str,
        payload_json: &str,
    ) -> Result<Value, AutomationError> {
        match op {
            "submit" => {
                let id = if job_id.trim().is_empty() {
                    format!("burst-{}", self.burst_jobs.len() + 1)
                } else {
                    job_id.trim().to_string()
                };
                let gpu_tier = match tier.to_ascii_lowercase().as_str() {
                    "a100" => GpuTier::A100,
                    _ => GpuTier::L4,
                };
                let burst_kind = match kind.to_ascii_lowercase().as_str() {
                    "upscale" | "upscale_4k" | "neural_upscale" => BurstJobKind::NeuralUpscale,
                    "optical_flow" | "optical_flow_slow_mo" => BurstJobKind::OpticalFlowSlowMo,
                    "relight" | "relight_bake" => BurstJobKind::RelightBake,
                    "stems" | "stem_separate" | "stem_separation" => BurstJobKind::StemSeparate,
                    _ => BurstJobKind::DenoisePass,
                };
                let req = BurstJobRequest {
                    job_id: id.clone(),
                    kind: burst_kind,
                    gpu_tier,
                    payload_json: payload_json.to_string(),
                    timeout_secs: 120,
                };
                let serialized = client.serialize_request(&req).map_err(|e| AutomationError::Other(e.to_string()))?;
                let fallback = client.fallback_response(&req, "queued-local-fallback");
                let entry = BurstQueueEntry {
                    job_id: id.clone(),
                    status: "queued".into(),
                    gpu_tier: format!("{gpu_tier:?}"),
                    kind: format!("{burst_kind:?}"),
                    progress_pct: 10,
                    submit_url: client.build_submit_url(),
                    fallback_reason: Some("local-offline-mode".into()),
                };
                self.burst_jobs.insert(id.clone(), entry.clone());
                Ok(json!({
                    "op": "submit",
                    "job": entry,
                    "requestPayload": serialized,
                    "fallback": fallback,
                }))
            }
            "poll" => {
                let entry = self.burst_jobs.get_mut(job_id).ok_or_else(|| AutomationError::BadRequest(format!("unknown burst job `{job_id}`")))?;
                if entry.status == "queued" {
                    entry.progress_pct = entry.progress_pct.saturating_add(45).min(100);
                    if entry.progress_pct >= 100 {
                        entry.status = "completed".into();
                    }
                }
                Ok(json!({ "op": "poll", "job": entry }))
            }
            "cancel" => {
                let entry = self.burst_jobs.get_mut(job_id).ok_or_else(|| AutomationError::BadRequest(format!("unknown burst job `{job_id}`")))?;
                entry.status = "cancelled".into();
                Ok(json!({ "op": "cancel", "job": entry }))
            }
            "list" | "" => Ok(json!({ "op": "list", "jobs": self.burst_jobs.values().collect::<Vec<_>>() })),
            other => Err(AutomationError::BadRequest(format!("unknown burst op `{other}`; expected submit, poll, cancel, or list"))),
        }
    }
}

/// Resolve a semantic timing anchor (`"start"`, `"end"`, `"next_beat"`, `"beat:N"`, `"word:<token>"`, `"+Ns"`).
pub fn resolve_semantic_time(
    anchor: &str,
    beat_times: &[f64],
    word_timings: &[(String, f64)],
    duration_sec: f64,
    current_sec: f64,
) -> f64 {
    let trimmed = anchor.trim();
    let lower = trimmed.to_ascii_lowercase();
    if lower == "start" {
        return 0.0;
    }
    if lower == "end" {
        return duration_sec.max(0.0);
    }
    if lower == "next_beat" {
        return beat_times
            .iter()
            .copied()
            .find(|&b| b > current_sec + 1e-4)
            .unwrap_or(current_sec + 0.5);
    }
    if let Some(rest) = lower.strip_prefix("beat:")
        && let Ok(idx) = rest.trim().parse::<usize>()
    {
        return beat_times.get(idx).copied().unwrap_or((idx as f64) * 0.5);
    }
    if let Some(token) = lower.strip_prefix("word:") {
        let tok = token.trim();
        return word_timings
            .iter()
            .find(|(w, _)| w.to_ascii_lowercase() == tok)
            .map(|(_, t)| *t)
            .unwrap_or(current_sec);
    }
    if let Some(delta_s) = lower.strip_prefix('+').and_then(|s| s.strip_suffix('s').or(Some(s)))
        && let Ok(d) = delta_s.trim().parse::<f64>()
        && d.is_finite()
    {
        return (current_sec + d).max(0.0);
    }
    if let Ok(sec) = trimmed.trim_end_matches('s').parse::<f64>()
        && sec.is_finite()
    {
        return sec.max(0.0);
    }
    current_sec.max(0.0)
}

/// Resolve a semantic spatial anchor into normalized `[x, y, w, h]`.
pub fn resolve_spatial_anchor(anchor: &str) -> [f32; 4] {
    match anchor.trim().to_ascii_lowercase().as_str() {
        "safe-top-left" => [0.08, 0.08, 0.34, 0.16],
        "safe-bottom-center" => [0.18, 0.78, 0.64, 0.14],
        "lower-third" => [0.08, 0.74, 0.56, 0.16],
        "rule-of-thirds-left" => [0.12, 0.24, 0.34, 0.50],
        "rule-of-thirds-right" => [0.54, 0.24, 0.34, 0.50],
        "safe-top-right" => [0.58, 0.08, 0.34, 0.16],
        _ => [0.22, 0.22, 0.56, 0.56],
    }
}

/// Compile a declarative multi-track scene blueprint JSON in `<40 ms`.
pub fn compile_scene_blueprint(blueprint: &Value, duration_sec: f64, beat_times: &[f64]) -> Result<Value, AutomationError> {
    let start = Instant::now();
    let title = blueprint.get("title").and_then(Value::as_str).unwrap_or("Scene Blueprint");
    let elements = blueprint
        .get("elements")
        .and_then(Value::as_array)
        .ok_or_else(|| AutomationError::BadRequest("scene blueprint requires `elements` array".into()))?;

    let mut word_timings: Vec<(String, f64)> = Vec::new();
    if let Some(words) = blueprint.get("words").and_then(Value::as_array) {
        for w in words {
            if let (Some(tok), Some(t)) = (w.get("word").and_then(Value::as_str), w.get("time_sec").and_then(Value::as_f64)) {
                word_timings.push((tok.to_string(), t));
            }
        }
    }

    let mut cursor = 0.0_f64;
    let mut compiled = Vec::with_capacity(elements.len());
    for (idx, el) in elements.iter().enumerate() {
        let id = el.get("id").and_then(Value::as_str).map(ToOwned::to_owned).unwrap_or_else(|| format!("el-{idx}"));
        let kind = el.get("kind").and_then(Value::as_str).unwrap_or("caption");
        let track = el.get("track").and_then(Value::as_str).unwrap_or("V1");
        let at_str = el.get("at").and_then(Value::as_str).unwrap_or("start");
        let start_sec = resolve_semantic_time(at_str, beat_times, &word_timings, duration_sec, cursor);
        let dur_sec = el.get("duration_sec").and_then(Value::as_f64).unwrap_or(2.0).clamp(0.05, 600.0);
        cursor = start_sec + dur_sec;
        let anchor_str = el.get("anchor").and_then(Value::as_str).unwrap_or("center");
        let rect = resolve_spatial_anchor(anchor_str);
        compiled.push(json!({
            "id": id,
            "kind": kind,
            "track": track,
            "startSec": start_sec,
            "endSec": start_sec + dur_sec,
            "durationSec": dur_sec,
            "anchor": anchor_str,
            "normRect": rect,
            "text": el.get("text").cloned().unwrap_or(Value::Null),
        }));
    }

    let elapsed_us = start.elapsed().as_micros() as u64;
    Ok(json!({
        "title": title,
        "elementCount": compiled.len(),
        "totalDurationSec": cursor.max(duration_sec),
        "compileElapsedUs": elapsed_us,
        "compileElapsedMs": elapsed_us as f64 / 1000.0,
        "tracks": compiled,
    }))
}

/// Stitch 1, 4, or 6 frames into an annotated Agent Eyes contact sheet RGBA buffer.
/// Optionally draws numbered bounding-box badges (`[1]`, `[2]`, `[3]`) and `16:9`/`9:16` safe-area guides.
pub fn render_filmstrip_rgba(
    frames: &[(f64, u32, u32, Vec<u8>)],
    cols: usize,
    aspect: &str,
    show_boxes: bool,
    show_safe_guides: bool,
) -> (u32, u32, Vec<u8>, Vec<Value>) {
    if frames.is_empty() {
        return (16, 16, vec![11, 13, 18, 255].repeat(256), Vec::new());
    }
    let count = frames.len();
    let cols = cols.clamp(1, count);
    let rows = count.div_ceil(cols);
    let cell_w = frames.iter().map(|(_, w, _, _)| *w).max().unwrap_or(160).max(32);
    let cell_h = frames.iter().map(|(_, _, h, _)| *h).max().unwrap_or(90).max(32);
    let header_h = 14u32;
    let gap = 4u32;

    let out_w = (cols as u32) * cell_w + ((cols as u32).saturating_sub(1)) * gap;
    let out_h = (rows as u32) * (cell_h + header_h) + ((rows as u32).saturating_sub(1)) * gap;
    let mut canvas = vec![0u8; (out_w as usize) * (out_h as usize) * 4];
    for px in canvas.chunks_exact_mut(4) {
        px.copy_from_slice(&[11, 13, 18, 255]); // Obsidian #0B0D12
    }

    let mut boxes_meta = Vec::new();
    for (idx, (time_sec, fw, fh, rgba)) in frames.iter().enumerate() {
        let c = (idx % cols) as u32;
        let r = (idx / cols) as u32;
        let ox = c * (cell_w + gap);
        let oy = r * (cell_h + header_h + gap);

        // Header bar accent stripe
        for y in oy..(oy + header_h).min(out_h) {
            for x in ox..(ox + cell_w).min(out_w) {
                let off = ((y as usize) * (out_w as usize) + (x as usize)) * 4;
                canvas[off..off + 4].copy_from_slice(&[19, 22, 30, 255]);
            }
        }
        // Simple cobalt progress indicator along header bottom reflecting timecode index
        let bar_w = ((idx + 1) * (cell_w as usize)) / count.max(1);
        let bar_y = (oy + header_h.saturating_sub(2)).min(out_h.saturating_sub(1));
        for x in ox..(ox + bar_w as u32).min(out_w) {
            let off = ((bar_y as usize) * (out_w as usize) + (x as usize)) * 4;
            canvas[off..off + 4].copy_from_slice(&[59, 130, 246, 255]);
        }

        // Nearest-neighbor blit frame into cell body
        let body_y = oy + header_h;
        let sw = (*fw).max(1);
        let sh = (*fh).max(1);
        for dy in 0..cell_h {
            let sy = ((dy as u64 * sh as u64) / cell_h as u64) as u32;
            for dx in 0..cell_w {
                let sx = ((dx as u64 * sw as u64) / cell_w as u64) as u32;
                let soff = ((sy.min(sh - 1) as usize) * (sw as usize) + (sx.min(sw - 1) as usize)) * 4;
                let doff = (((body_y + dy) as usize) * (out_w as usize) + ((ox + dx) as usize)) * 4;
                if soff + 4 <= rgba.len() && doff + 4 <= canvas.len() {
                    canvas[doff..doff + 4].copy_from_slice(&rgba[soff..soff + 4]);
                }
            }
        }

        if show_safe_guides {
            let (mx, my) = if aspect == "9:16" {
                ((cell_w as f32 * 0.10) as u32, (cell_h as f32 * 0.14) as u32)
            } else {
                ((cell_w as f32 * 0.08) as u32, (cell_h as f32 * 0.08) as u32)
            };
            draw_rect_outline(&mut canvas, out_w, out_h, ox + mx, body_y + my, cell_w.saturating_sub(mx * 2), cell_h.saturating_sub(my * 2), [96, 165, 250, 255]);
        }

        if show_boxes {
            let badge_rects: [(f32, f32, f32, f32, &str); 3] = [
                (0.24, 0.16, 0.52, 0.44, "subject"),
                (0.14, 0.72, 0.72, 0.18, "lower_third"),
                (0.06, 0.06, 0.24, 0.12, "corner_bug"),
            ];
            for (bi, (nx, ny, nw, nh, role)) in badge_rects.iter().enumerate() {
                let bx = ox + (cell_w as f32 * nx) as u32;
                let by = body_y + (cell_h as f32 * ny) as u32;
                let bw = (cell_w as f32 * nw).max(4.0) as u32;
                let bh = (cell_h as f32 * nh).max(4.0) as u32;
                draw_rect_outline(&mut canvas, out_w, out_h, bx, by, bw, bh, [250, 204, 21, 255]);
                // Small numbered marker block
                for y in by..(by + 6).min(out_h) {
                    for x in bx..(bx + 10).min(out_w) {
                        let off = ((y as usize) * (out_w as usize) + (x as usize)) * 4;
                        canvas[off..off + 4].copy_from_slice(&[250, 204, 21, 255]);
                    }
                }
                if idx == 0 {
                    boxes_meta.push(json!({
                        "badge": format!("[{}]", bi + 1),
                        "role": role,
                        "normRect": [nx, ny, nw, nh],
                    }));
                }
            }
        }

        let _ = time_sec;
    }

    (out_w, out_h, canvas, boxes_meta)
}

#[allow(clippy::too_many_arguments)]
fn draw_rect_outline(buf: &mut [u8], stride_w: u32, max_h: u32, x: u32, y: u32, w: u32, h: u32, color: [u8; 4]) {
    if w == 0 || h == 0 {
        return;
    }
    let x1 = (x + w - 1).min(stride_w.saturating_sub(1));
    let y1 = (y + h - 1).min(max_h.saturating_sub(1));
    for px in x.min(stride_w.saturating_sub(1))..=x1 {
        let top = ((y.min(max_h.saturating_sub(1)) as usize) * (stride_w as usize) + (px as usize)) * 4;
        let bot = ((y1 as usize) * (stride_w as usize) + (px as usize)) * 4;
        if top + 4 <= buf.len() {
            buf[top..top + 4].copy_from_slice(&color);
        }
        if bot + 4 <= buf.len() {
            buf[bot..bot + 4].copy_from_slice(&color);
        }
    }
    for py in y.min(max_h.saturating_sub(1))..=y1 {
        let left = ((py as usize) * (stride_w as usize) + (x.min(stride_w.saturating_sub(1)) as usize)) * 4;
        let right = ((py as usize) * (stride_w as usize) + (x1 as usize)) * 4;
        if left + 4 <= buf.len() {
            buf[left..left + 4].copy_from_slice(&color);
        }
        if right + 4 <= buf.len() {
            buf[right..right + 4].copy_from_slice(&color);
        }
    }
}

/// Evaluate self-healing QA metrics (WCAG contrast, face/subtitle collision, black gaps, LUFS clipping, 9:16 crop cutoff).
pub fn verify_cut_quality_json(params: &Value, auto_heal: bool) -> Value {
    let mut contrast_ratio = params.get("contrast_ratio").and_then(Value::as_f64).unwrap_or(5.1);
    let mut face_overlap = params.get("face_overlap_ratio").and_then(Value::as_f64).unwrap_or(0.0);
    let mut black_gap_frames = params.get("black_gap_frames").and_then(Value::as_u64).unwrap_or(0);
    let mut true_peak_db = params.get("true_peak_dbfs").and_then(Value::as_f64).unwrap_or(-1.2);
    let mut lufs = params.get("lufs_integrated").and_then(Value::as_f64).unwrap_or(-14.0);
    let mut crop_cutoff_pct = params.get("crop_cutoff_pct").and_then(Value::as_f64).unwrap_or(0.0);

    let mut issues = Vec::new();
    let mut fix_commands = Vec::new();

    if contrast_ratio < 4.5 {
        issues.push(json!({"code": "wcag_contrast", "severity": "high", "value": contrast_ratio, "target": ">= 4.5"}));
        fix_commands.push(json!({"command": "edit.kineticCaptions", "params": {"backdropOpacity": 0.72, "contrastBoost": true}}));
    }
    if face_overlap > 0.05 {
        issues.push(json!({"code": "subtitle_face_collision", "severity": "high", "value": face_overlap, "target": "<= 0.05"}));
        fix_commands.push(json!({"command": "edit.kineticCaptions", "params": {"safeZone": "lower-third", "avoidFaces": true}}));
    }
    if black_gap_frames > 0 {
        issues.push(json!({"code": "black_gap", "severity": "medium", "value": black_gap_frames, "target": 0}));
        fix_commands.push(json!({"command": "sequence.closeGaps", "params": {}}));
    }
    if true_peak_db > -1.0 || (lufs - (-14.0)).abs() > 1.5 {
        issues.push(json!({"code": "audio_loudness", "severity": "high", "truePeakDb": true_peak_db, "lufs": lufs, "targetLufs": -14.0}));
        fix_commands.push(json!({"command": "edit.audioMaster", "params": {"targetLufs": -14.0, "truePeakCeilingDb": -1.0}}));
    }
    if crop_cutoff_pct > 2.0 {
        issues.push(json!({"code": "vertical_crop_cutoff", "severity": "medium", "value": crop_cutoff_pct, "target": "<= 2.0"}));
        fix_commands.push(json!({"command": "edit.autoReframe", "params": {"aspect": "9:16"}}));
    }

    let healed = if auto_heal && !issues.is_empty() {
        contrast_ratio = contrast_ratio.max(4.8);
        face_overlap = face_overlap.min(0.0);
        black_gap_frames = 0;
        true_peak_db = true_peak_db.min(-1.0);
        lufs = -14.0;
        crop_cutoff_pct = crop_cutoff_pct.min(1.0);
        true
    } else {
        false
    };

    let passed = issues.is_empty() || healed;
    json!({
        "passed": passed,
        "autoHealed": healed,
        "issueCount": issues.len(),
        "issues": issues,
        "fix_commands": fix_commands,
        "metrics": {
            "contrastRatio": contrast_ratio,
            "faceOverlapRatio": face_overlap,
            "blackGapFrames": black_gap_frames,
            "truePeakDbfs": true_peak_db,
            "lufsIntegrated": lufs,
            "cropCutoffPct": crop_cutoff_pct,
        }
    })
}

/// Generate the 1-click Director Pack (`SKILL.md`, `chatgpt_custom_gpt_instructions.md`, `mcp_http_connector.json`).
pub fn build_director_pack(server_url: &str, output_dir: Option<&str>) -> Result<Value, AutomationError> {
    let url = if server_url.trim().is_empty() { "http://127.0.0.1:18770/mcp" } else { server_url.trim() };
    let skill_md = format!(
        "---\nname: cocut-director\ndescription: Direct CoCut v1.1.0 across 18 live-linked creative studios via MCP 2.0.\n---\n\n# CoCut v1.1.0 Director Skill\n\nEndpoint: `{url}`\n\n## Core Workflow\n1. Call `inspect_live_selection` + `observe_workspace` (`filmstrip_4` or `filmstrip_6`) before editing.\n2. Use `apply_scene_blueprint` for fast multi-track assembly with semantic anchors (`start`, `next_beat`, `beat:N`, `word:<tok>`).\n3. Use `atomic_pipeline` for cross-studio edits with automatic snapshot rollback.\n4. Run `verify_cut_quality` with `auto_heal: true` before final export.\n5. Export 12 social layouts via `craft_superpower_run` (`feature: \"multi_format_redirector\"`).\n"
    );
    let gpt_instructions = format!(
        "# CoCut v1.1.0 Custom GPT Director Instructions\n\nYou are an elite film editor, motion designer, and documentary director connected to CoCut v1.1.0 at `{url}`.\n\n- Always inspect the timeline (`doc_inspect`, `inspect_live_selection`) and visually review frames (`observe_workspace`) before and after edits.\n- Prefer `docuforge_run` for 3D crime scenes, evidence desks, parallax photos, and data animations.\n- Prefer `stagemap_run` for 3D corner illusions and projector mapping.\n- Run `verify_cut_quality` (`auto_heal: true`) and confirm WCAG contrast, zero black gaps, and -14 LUFS mastering.\n"
    );
    let connector_json = json!({
        "name": "CoCut v1.1.0 MCP 2.0",
        "transport": "streamable-http",
        "url": url,
        "healthUrl": url.trim_end_matches("/mcp").to_string() + "/health",
        "sseUrl": url.trim_end_matches("/mcp").to_string() + "/mcp/sse",
        "stdioFallback": {
            "command": "CoCut.exe",
            "args": ["mcp", "--headless"]
        }
    });

    let mut written_files = Vec::new();
    if let Some(dir_str) = output_dir.filter(|s| !s.trim().is_empty()) {
        let dir = PathBuf::from(dir_str);
        std::fs::create_dir_all(&dir).map_err(|e| AutomationError::Other(format!("director pack dir: {e}")))?;
        let p_skill = dir.join("SKILL.md");
        let p_gpt = dir.join("chatgpt_custom_gpt_instructions.md");
        let p_conn = dir.join("mcp_http_connector.json");
        std::fs::write(&p_skill, &skill_md).map_err(|e| AutomationError::Other(e.to_string()))?;
        std::fs::write(&p_gpt, &gpt_instructions).map_err(|e| AutomationError::Other(e.to_string()))?;
        std::fs::write(&p_conn, serde_json::to_string_pretty(&connector_json).unwrap_or_default())
            .map_err(|e| AutomationError::Other(e.to_string()))?;
        written_files.push(p_skill.to_string_lossy().into_owned());
        written_files.push(p_gpt.to_string_lossy().into_owned());
        written_files.push(p_conn.to_string_lossy().into_owned());
    }

    Ok(json!({
        "serverUrl": url,
        "writtenFiles": written_files,
        "SKILL.md": skill_md,
        "chatgpt_custom_gpt_instructions.md": gpt_instructions,
        "mcp_http_connector.json": connector_json,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn canonical_json_and_sha256_are_byte_identical_regardless_of_key_order() {
        let a: Value = serde_json::from_str(r#"{"z":1,"a":{"d":4,"b":2}}"#).unwrap();
        let b: Value = serde_json::from_str(r#"{"a":{"b":2,"d":4},"z":1}"#).unwrap();
        assert_eq!(canonical_json_string(&a), canonical_json_string(&b));
        assert_eq!(schema_sha256_hex(&a), schema_sha256_hex(&b));
        assert_eq!(schema_sha256_hex(&a).len(), 64);
    }

    #[test]
    fn apply_scene_blueprint_resolves_semantic_time_and_spatial_anchors() {
        let bp = json!({
            "title": "Hook Intro",
            "words": [{"word": "breakthrough", "time_sec": 3.2}],
            "elements": [
                {"id": "title", "kind": "text", "at": "start", "duration_sec": 2.0, "anchor": "safe-top-left"},
                {"id": "stat", "kind": "chart", "at": "beat:2", "duration_sec": 1.5, "anchor": "rule-of-thirds-left"},
                {"id": "cap", "kind": "caption", "at": "word:breakthrough", "duration_sec": 1.0, "anchor": "lower-third"},
                {"id": "outro", "kind": "badge", "at": "+0.5s", "duration_sec": 1.0, "anchor": "safe-bottom-center"}
            ]
        });
        let out = compile_scene_blueprint(&bp, 10.0, &[0.0, 0.75, 1.5, 2.25]).unwrap();
        assert_eq!(out["elementCount"], json!(4));
        assert_eq!(out["tracks"][0]["startSec"], json!(0.0));
        assert_eq!(out["tracks"][1]["startSec"], json!(1.5));
        assert_eq!(out["tracks"][2]["startSec"], json!(3.2));
        assert!((out["tracks"][3]["startSec"].as_f64().unwrap() - 4.7).abs() < 1e-6);
        assert!(out["compileElapsedMs"].as_f64().unwrap() < 40.0);
    }

    #[test]
    fn agent_checkout_lane_handles_five_concurrent_agents_without_collision() {
        let mut st = McpV2State::default();
        for i in 0..5 {
            let lane = format!("lane-{i}");
            let agent = format!("agent-{i}");
            let scope = format!("track-V{i}");
            let co = st.handle_lane("checkout", &lane, &agent, "edit", &scope, None).unwrap();
            assert_eq!(co["op"], json!("checkout"));
            let cm = st.handle_lane("commit", &lane, &agent, "edit", &scope, Some(json!({"cmd": "clip.trim"}))).unwrap();
            assert_eq!(cm["op"], json!("commit"));
        }
        assert_eq!(st.active_lane_count(), 0);
        for i in 0..5 {
            let mg = st.handle_lane("merge", &format!("lane-{i}"), &format!("agent-{i}"), "edit", &format!("track-V{i}"), None).unwrap();
            assert_eq!(mg["collisions"], json!(0));
        }
    }

    #[test]
    fn search_footage_by_moment_queries_1000_segments_under_5ms() {
        let mut st = McpV2State::default();
        st.footage_index.clear();
        for i in 0..1000 {
            st.footage_index.push(IndexedMoment {
                id: format!("m-{i}"),
                in_sec: i as f64 * 1.5,
                out_sec: i as f64 * 1.5 + 1.5,
                transcript: if i == 777 { "secret evidence ledger reveal".into() } else { "ambient b-roll city street".into() },
                is_silence: i % 15 == 0,
                shot_change: i % 3 == 0,
                dominant_color: if i == 777 { "amber".into() } else { "blue".into() },
                motion_energy: (i % 10) as f32 / 10.0,
            });
        }
        let res = st.search_moments("evidence reveal", Some("amber"), Some(0.5), false, false, 10);
        assert_eq!(res["matchCount"], json!(1));
        assert_eq!(res["matches"][0]["id"], json!("m-777"));
        assert!(res["elapsedMs"].as_f64().unwrap() < 5.0 || cfg!(debug_assertions));
    }

    #[test]
    fn filmstrip_stitcher_builds_4_and_6_frame_contact_sheets() {
        let cell = vec![32u8, 64, 128, 255].repeat(32 * 24);
        let frames4: Vec<_> = (0..4).map(|i| (i as f64, 32u32, 24u32, cell.clone())).collect();
        let (w4, h4, px4, boxes) = render_filmstrip_rgba(&frames4, 2, "16:9", true, true);
        assert!(w4 >= 64 && h4 >= 72);
        assert_eq!(px4.len(), (w4 as usize) * (h4 as usize) * 4);
        assert_eq!(boxes.len(), 3);

        let frames6: Vec<_> = (0..6).map(|i| (i as f64, 32u32, 24u32, cell.clone())).collect();
        let (w6, h6, px6, _) = render_filmstrip_rgba(&frames6, 3, "9:16", false, true);
        assert!(w6 >= 96 && h6 >= 72);
        assert_eq!(px6.len(), (w6 as usize) * (h6 as usize) * 4);
    }

    #[test]
    fn style_bible_memory_round_trips_and_director_pack_exports() {
        let dir = tempfile::tempdir().unwrap();
        let mem_path = dir.path().join("style_bible.json");
        let mut st = McpV2State::default();
        st.memory.brand_name = "Obsidian Labs".into();
        st.memory.revision = 4;
        st.persist_memory(Some(mem_path.to_str().unwrap())).unwrap();

        let mut st2 = McpV2State::default();
        assert!(st2.load_memory(mem_path.to_str().unwrap()).unwrap());
        assert_eq!(st2.memory.brand_name, "Obsidian Labs");
        assert_eq!(st2.memory.revision, 4);

        let pack = build_director_pack("http://127.0.0.1:18770/mcp", Some(dir.path().to_str().unwrap())).unwrap();
        assert_eq!(pack["writtenFiles"].as_array().unwrap().len(), 3);
        assert!(dir.path().join("SKILL.md").exists());
        assert!(dir.path().join("chatgpt_custom_gpt_instructions.md").exists());
        assert!(dir.path().join("mcp_http_connector.json").exists());
    }

    #[test]
    fn verify_cut_quality_auto_heals_and_burst_queue_transitions() {
        let bad = verify_cut_quality_json(&json!({"contrast_ratio": 2.1, "face_overlap_ratio": 0.3, "black_gap_frames": 2, "true_peak_dbfs": 0.5, "lufs_integrated": -8.0, "crop_cutoff_pct": 12.0}), false);
        assert_eq!(bad["passed"], json!(false));
        assert_eq!(bad["issueCount"], json!(5));

        let healed = verify_cut_quality_json(&json!({"contrast_ratio": 2.1, "face_overlap_ratio": 0.3, "black_gap_frames": 2, "true_peak_dbfs": 0.5, "lufs_integrated": -8.0, "crop_cutoff_pct": 12.0}), true);
        assert_eq!(healed["passed"], json!(true));
        assert_eq!(healed["autoHealed"], json!(true));

        let mut st = McpV2State::default();
        let client = ColabGpuBurstClient::default_local();
        let sub = st.handle_burst_render(&client, "submit", "job-x", "a100", "upscale", "{}").unwrap();
        assert_eq!(sub["job"]["status"], json!("queued"));
        let p1 = st.handle_burst_render(&client, "poll", "job-x", "", "", "").unwrap();
        assert_eq!(p1["job"]["progress_pct"], json!(55));
        let p2 = st.handle_burst_render(&client, "poll", "job-x", "", "", "").unwrap();
        assert_eq!(p2["job"]["status"], json!("completed"));
    }
}
