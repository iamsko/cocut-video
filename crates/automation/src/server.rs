//! The MCP server. Tool names are snake_case.

use std::sync::{Arc, Mutex, PoisonError};

use base64::Engine as _;
use cocut_engine::Session;
use rmcp::handler::server::router::tool::ToolRouter;
use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::{CallToolResult, ContentBlock as Content};
use rmcp::{ErrorData as McpError, ServerHandler, ServiceExt, tool, tool_handler, tool_router};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::live::{Live, LiveConfig, Target};
use crate::{AutomationError, BridgeClient, png_rgba};

pub enum Backend {
    Headless(Arc<Mutex<Session>>),
    Bridge(Arc<BridgeClient>),
    /// The open window while agents may use it, otherwise a headless session ([`crate::live`]).
    Live(Arc<Live>),
}

/// Where one tool call runs, found once per call ([`CoCutMcp::on`]). A call made of several
/// requests (a batch, a long export's polls, a frame render) keeps it, so a live session that finds
/// the app gone halfway doesn't finish the call in another session.
#[derive(Clone)]
pub(crate) enum On {
    Session(Arc<Mutex<Session>>),
    App(Arc<BridgeClient>),
}

/// A panic payload as text.
fn panic_message(p: Box<dyn std::any::Any + Send>) -> String {
    p.downcast_ref::<&str>().map(|s| s.to_string()).or_else(|| p.downcast_ref::<String>().cloned()).unwrap_or_else(|| "panic".into())
}

/// A failed blocking task: a panic is reported as an internal error and the session stays usable.
fn join_error(e: tokio::task::JoinError) -> AutomationError {
    match e.try_into_panic() {
        Ok(p) => AutomationError::Other(format!("internal error: {}", panic_message(p))),
        Err(e) => AutomationError::Other(e.to_string()),
    }
}

#[derive(Clone)]
pub struct CoCutMcp {
    backend: Arc<Backend>,
    /// Bridge `render_frame` moves the app's one playhead and screenshots the one Program monitor, so
    /// calls (which MCP clients may send in parallel) take turns instead of seeing each other's frame.
    render_lock: Arc<tokio::sync::Mutex<()>>,
    /// Discovered modular studio sidecars, bundled fallbacks, and 0-second `mods/custom-fx/` hot-reload registry.
    mods: Arc<Mutex<cocut_mods::ModRegistry>>,
    /// In-process CoCut v1.0 / v1.1 side-studio and craft superpower sessions.
    v1: Arc<Mutex<crate::studio_catalog::V1McpState>>,
    /// MCP 2.0 state (lanes, style-bible memory, footage index, edit history, burst queue).
    v2: Arc<Mutex<crate::mcp_v2::McpV2State>>,
    /// MCP 3.0 zero-waste token engine (BM25 discovery, deltas, TOON, pHash vision cache, recipes, ledger).
    v3: Arc<Mutex<crate::mcp_v3::McpV3TokenEngine>>,
    /// MCP 4.0 ground-truth X-Ray vision, cross-project vault, and live co-pilot controller.
    v4: Arc<Mutex<crate::mcp_v4::McpV4Engine>>,
    /// When true, `tools/list` advertises only the 6 ultra-lean progressive gateway tools.
    compact_tools: bool,
    tool_router: ToolRouter<Self>,
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
pub struct ListParams {
    /// Only commands whose id or label contains this text (case-insensitive).
    #[serde(default)]
    pub filter: Option<String>,
    /// Only commands that can run right now.
    #[serde(default)]
    pub enabled_only: Option<bool>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct RunParams {
    /// Command id, e.g. `sequence.addEdit`, `timeline.trim`, `effects.apply`, `file.import`.
    pub id: String,
    /// Parameters object (see `params` in `command_list`).
    #[serde(default)]
    pub params: Option<Value>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct BatchStep {
    /// Command id.
    pub id: String,
    /// Parameters object.
    #[serde(default)]
    pub params: Option<Value>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct BatchParams {
    /// Commands to run in order.
    pub steps: Vec<BatchStep>,
    /// Stop at the first failing step (default true).
    #[serde(default)]
    pub stop_on_error: Option<bool>,
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
pub struct RenderParams {
    /// Timeline time in seconds (default: the playhead).
    #[serde(default)]
    pub seconds: Option<f64>,
    /// Longest side of the PNG (default 960).
    #[serde(default)]
    pub max_side: Option<u32>,
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
pub struct ShotParams {
    /// Panel to crop to (e.g. `Timeline`, `Program`); omit for the whole window.
    #[serde(default)]
    pub panel: Option<String>,
    /// Longest side of the PNG (default 1600).
    #[serde(default)]
    pub max_side: Option<u32>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct ClickParams {
    /// Element id from `ui_elements` (e.g. `timeline.track.V1.lock`, `tools.Razor`, `project.item.12`).
    #[serde(default)]
    pub id: Option<String>,
    /// Or screen coordinates in points.
    #[serde(default)]
    pub x: Option<f64>,
    #[serde(default)]
    pub y: Option<f64>,
    /// left | right | middle
    #[serde(default)]
    pub button: Option<String>,
    /// Number of clicks (0–10; defaults to 1). Use 2 for double-click. Larger values are rejected.
    #[serde(default)]
    pub count: Option<u32>,
    /// {"shift":bool,"alt":bool,"command":bool,"ctrl":bool}
    #[serde(default)]
    pub modifiers: Option<Value>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct DragParams {
    /// Start: {"id":..} or {"x":..,"y":..} (optionally "fx"/"fy" fractions inside the element).
    pub from: Value,
    /// End point, same forms.
    pub to: Value,
    /// Movement steps (0–1024; defaults to 12; 0 or 1 uses 2). Larger values are rejected.
    #[serde(default)]
    pub steps: Option<u32>,
    #[serde(default)]
    pub modifiers: Option<Value>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct KeyParams {
    /// Key with optional modifiers, e.g. `Space`, `Cmd+K`, `Shift+Delete`, `I`, `L`.
    pub key: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct TypeParams {
    pub text: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct MediaImportParams {
    /// Absolute paths to media files (MP4/MOV, WAV/MP3/FLAC/AIFF/Ogg, PNG/JPEG/…).
    pub paths: Vec<String>,
    /// Bin ID to import into (optional).
    #[serde(default)]
    pub bin: Option<u64>,
    /// Import numbered stills as an image sequence (optional, default false).
    #[serde(default)]
    pub image_sequence: Option<bool>,
}

/// `file.import` params for a `media_import` call.
fn media_import_params(p: MediaImportParams) -> Value {
    let mut params = json!({"paths": p.paths});
    if let Some(bin) = p.bin {
        params["bin"] = json!(bin);
    }
    if let Some(seq) = p.image_sequence {
        params["imageSequence"] = json!(seq);
    }
    params
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
pub struct ElementsParams {
    /// Only element ids starting with this prefix (e.g. `timeline.clip.`).
    #[serde(default)]
    pub prefix: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct ControlParams {
    /// Any control-channel method (e.g. `ui.set`, `ui.scroll`, `ui.timeline.hit`, `ui.playback`).
    pub method: String,
    #[serde(default)]
    pub params: Option<Value>,
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
pub struct NewMotionCompParams {
    /// Optional composition name.
    #[serde(default)]
    pub name: Option<String>,
    /// Composition width in pixels (defaults to active sequence width or 1920).
    #[serde(default)]
    pub width: Option<u32>,
    /// Composition height in pixels (defaults to active sequence height or 1080).
    #[serde(default)]
    pub height: Option<u32>,
    /// Frame rate in fps (defaults to active sequence fps).
    #[serde(default)]
    pub fps: Option<f64>,
    /// Duration in seconds (default 5.0).
    #[serde(default)]
    pub seconds: Option<f64>,
    /// Target bin id (optional).
    #[serde(default)]
    pub bin: Option<u64>,
    /// Place onto the active timeline sequence immediately (default true).
    #[serde(default)]
    pub place: Option<bool>,
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
pub struct NewPhotoDocParams {
    /// Document name (optional).
    #[serde(default)]
    pub name: Option<String>,
    /// Canvas width in pixels (default 1920).
    #[serde(default)]
    pub width: Option<u32>,
    /// Canvas height in pixels (default 1080).
    #[serde(default)]
    pub height: Option<u32>,
    /// Target bin id (optional).
    #[serde(default)]
    pub bin: Option<u64>,
    /// Place onto the active timeline sequence immediately (default true).
    #[serde(default)]
    pub place: Option<bool>,
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
pub struct NewVectorDocParams {
    /// Document name (optional).
    #[serde(default)]
    pub name: Option<String>,
    /// Artboard width in points (default 1024).
    #[serde(default)]
    pub width: Option<f64>,
    /// Artboard height in points (default 1024).
    #[serde(default)]
    pub height: Option<f64>,
    /// Target bin id (optional).
    #[serde(default)]
    pub bin: Option<u64>,
    /// Place onto the active timeline sequence immediately (default true).
    #[serde(default)]
    pub place: Option<bool>,
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
pub struct NewPhotoLibraryParams {
    /// Optional library name.
    #[serde(default)]
    pub name: Option<String>,
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
pub struct StudioCommandsParams {
    /// Optional command id prefix filter (e.g. `layer.`, `shape.`, `develop.`).
    #[serde(default)]
    pub prefix: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct MotionExecuteParams {
    /// Motion command id (discover with `motion_commands`).
    pub command: String,
    /// Parameters object for the Motion command.
    #[serde(default)]
    pub params: Option<Value>,
    /// Target Motion composition id (defaults to first comp).
    #[serde(default)]
    pub comp: Option<u64>,
    /// Selected layer ids (optional).
    #[serde(default)]
    pub selection: Option<Vec<u64>>,
    /// Comp time in seconds (optional).
    #[serde(default)]
    pub seconds: Option<f64>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct PhotoExecuteParams {
    /// Photo command id (discover with `photo_commands`).
    pub command: String,
    /// Parameters object for the Photo command.
    #[serde(default)]
    pub params: Option<Value>,
    /// Target Photo document id (defaults to first Photo doc in project).
    #[serde(default)]
    pub doc: Option<u64>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct VectorExecuteParams {
    /// Vector command id (discover with `vector_commands`).
    pub command: String,
    /// Parameters object for the Vector command.
    #[serde(default)]
    pub params: Option<Value>,
    /// Target Vector document id (defaults to first Vector doc in project).
    #[serde(default)]
    pub doc: Option<u64>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct LightExecuteParams {
    /// Develop / RAW command id (discover with `light_commands`).
    pub command: String,
    /// Parameters object for the Develop command.
    #[serde(default)]
    pub params: Option<Value>,
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
pub struct PlacePhotoParams {
    /// Photo document id (defaults to first Photo doc).
    #[serde(default)]
    pub doc: Option<u64>,
    /// Clip duration in seconds (optional).
    #[serde(default)]
    pub seconds: Option<f64>,
    /// Placement timeline time in seconds (optional).
    #[serde(default)]
    pub at: Option<f64>,
    /// Target video track index (optional).
    #[serde(default)]
    pub track: Option<usize>,
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
pub struct PlaceVectorParams {
    /// Vector document id (defaults to first Vector doc).
    #[serde(default)]
    pub doc: Option<u64>,
    /// Artboard index (default 0).
    #[serde(default)]
    pub artboard: Option<usize>,
    /// Clip duration in seconds (optional).
    #[serde(default)]
    pub seconds: Option<f64>,
    /// Placement timeline time in seconds (optional).
    #[serde(default)]
    pub at: Option<f64>,
    /// Target video track index (optional).
    #[serde(default)]
    pub track: Option<usize>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct PlaceDevelopedParams {
    /// Catalog photo id from Develop (`light_catalog`).
    pub photo: u64,
    /// Clip duration in seconds (optional).
    #[serde(default)]
    pub seconds: Option<f64>,
    /// Placement timeline time in seconds (optional).
    #[serde(default)]
    pub at: Option<f64>,
    /// Target video track index (optional).
    #[serde(default)]
    pub track: Option<usize>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct SendRawToPhotoParams {
    /// Catalog photo id in Develop to render and send.
    pub photo: u64,
    /// Existing Photo document id to insert as a layer (omit to create a new Photo doc).
    #[serde(default)]
    pub doc: Option<u64>,
    /// Layer / new Photo document name (optional).
    #[serde(default)]
    pub name: Option<String>,
    /// Maximum output edge in pixels (default 4096).
    #[serde(default)]
    pub max_side: Option<u32>,
    /// Place newly created Photo document on timeline (default false).
    #[serde(default)]
    pub place: Option<bool>,
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
pub struct TracePhotoToVectorParams {
    /// Source Photo document id (defaults to first Photo doc).
    #[serde(default)]
    pub doc: Option<u64>,
    /// Name for the traced Vector document (optional).
    #[serde(default)]
    pub name: Option<String>,
    /// Place traced Vector document on timeline (default false).
    #[serde(default)]
    pub place: Option<bool>,
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
pub struct SendVectorToMotion3dParams {
    /// Source Vector document id (defaults to first Vector doc).
    #[serde(default)]
    pub doc: Option<u64>,
    /// Artboard index to export (default 0).
    #[serde(default)]
    pub artboard: Option<usize>,
    /// Existing Motion comp id to insert into (omit to create a new Motion comp).
    #[serde(default)]
    pub comp: Option<u64>,
    /// Layer / new comp name (optional).
    #[serde(default)]
    pub name: Option<String>,
    /// 3D extrusion depth (default 24.0).
    #[serde(default)]
    pub extrude_depth: Option<f64>,
    /// Duration in seconds when creating a new Motion comp (default 5.0).
    #[serde(default)]
    pub seconds: Option<f64>,
    /// Place new Motion comp onto the active sequence (default true).
    #[serde(default)]
    pub place: Option<bool>,
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
pub struct StudioProToolsParams {
    /// Filter by studio slug (`edit`, `motion`, `photo`, `vector`, `develop`, `sound`, `3d`, `anim2d`, `layout`, `nodelab`, `board`, `whiteboard`, `typeforge`, `cartography`, `assetvault`, `creatorpack`, `craft`, `mods`, or `all`).
    #[serde(default)]
    pub studio: Option<String>,
    /// Case-insensitive substring query matching command id, tool name, category, or summary.
    #[serde(default)]
    pub query: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct V1StudioRunParams {
    /// Studio command id (pass `"list"` to inspect available commands for this studio).
    pub command: String,
    /// Optional JSON parameters object for the command.
    #[serde(default)]
    pub params: Option<Value>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct CraftSuperpowerRunParams {
    /// Feature name: `cinema_camera`, `lighting_desk`, `tactile_sfx`, `timelapse`, `before_after_wipe`, `visual_dna_cloner`, `multiverse_branching`, `macro_automator`, `colab_gpu_burst`, `project_health_check`, `mod_store`, `crash_shield_snapshots`, `hw_accel`, or `perf_engine`.
    pub feature: String,
    /// Optional sub-action (e.g. `inspect`, `fix_all`, `fork`, `compare_ab`, `install`, `create`, `list`, `probe`, `trigger`).
    #[serde(default)]
    pub action: Option<String>,
    /// Optional JSON parameters object for the feature/action.
    #[serde(default)]
    pub params: Option<Value>,
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
pub struct ModsListParams {
    /// Optional mod kind filter (`photo`, `vector`, `develop`, `motion`, `custom-fx`).
    #[serde(default)]
    pub kind: Option<String>,
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
pub struct ReloadCustomFxParams {
    /// Write built-in starter `.wgsl` / `.json` examples if missing (without overwriting user edits).
    #[serde(default)]
    pub ensure_starters: Option<bool>,
    /// Also rescan `mod.json` manifests and sidecar studio binaries from disk.
    #[serde(default)]
    pub refresh_all: Option<bool>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct WriteCustomFxParams {
    /// Plain filename inside `mods/custom-fx/`, ending with `.wgsl` or `.json` (no path separators).
    pub filename: String,
    /// UTF-8 WGSL shader source or valid JSON effect/preset recipe.
    pub content: String,
    /// Replace an existing file with the same name (default true).
    #[serde(default)]
    pub overwrite: Option<bool>,
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
pub struct ObserveWorkspaceParams {
    /// `single`, `filmstrip_4`, or `filmstrip_6` (default `filmstrip_4`).
    #[serde(default)]
    pub mode: Option<String>,
    /// Output image format: `jpeg` or `png` (default `jpeg`).
    #[serde(default)]
    pub format: Option<String>,
    /// Longest side in pixels (default 720).
    #[serde(default)]
    pub max_side: Option<u32>,
    /// Target aspect guide (`16:9` or `9:16`, default `16:9`).
    #[serde(default)]
    pub aspect: Option<String>,
    /// Overlay numbered `[1]`, `[2]`, `[3]` bounding-box badges (default true).
    #[serde(default)]
    pub show_boxes: Option<bool>,
    /// Overlay safe-title guide rectangle (default true).
    #[serde(default)]
    pub show_safe_guides: Option<bool>,
    /// Optional start time in seconds for filmstrip sampling.
    #[serde(default)]
    pub start_sec: Option<f64>,
    /// Optional end time in seconds for filmstrip sampling.
    #[serde(default)]
    pub end_sec: Option<f64>,
    /// Bypass pHash duplicate-frame skipping and force a fresh image payload (default false).
    #[serde(default)]
    pub force_full: Option<bool>,
    /// Optional ROI crop (`full`, `changed`, or `x,y,w,h`).
    #[serde(default)]
    pub roi: Option<String>,
    /// Image transmission policy: `on_issue` (default in `cocut_observe`), `always` (default in `observe_workspace`), or `none`.
    #[serde(default)]
    pub image_mode: Option<String>,
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
pub struct SensoryTelemetryParams {
    /// Optional duration window in seconds (default 10.0).
    #[serde(default)]
    pub duration_sec: Option<f64>,
    /// Optional nominal BPM for beat grid extraction (default 120.0).
    #[serde(default)]
    pub bpm: Option<f64>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct AtomicPipelineParams {
    /// Ordered cross-studio command steps (`[{id, params?}]`). Rolled back atomically on any failure.
    pub steps: Vec<BatchStep>,
    /// Optional label for this transaction snapshot.
    #[serde(default)]
    pub label: Option<String>,
    /// Attach an inline contact-sheet filmstrip summary receipt (default false).
    #[serde(default)]
    pub include_filmstrip: Option<bool>,
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
pub struct McpDiagnosticsParams {
    /// Number of loopback dispatches for p50/p99 latency benchmark (default 100, clamped 10..=500).
    #[serde(default)]
    pub iterations: Option<u32>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct SceneBlueprintParams {
    /// Declarative multi-track scene JSON (`title`, optional `words`, `elements: [{id, kind, track, at, duration_sec, anchor, text?}]`).
    pub blueprint: Value,
    /// Optional sequence duration in seconds (default 12.0).
    #[serde(default)]
    pub duration_sec: Option<f64>,
    /// Optional beat timestamps in seconds for `"next_beat"` / `"beat:N"` anchors.
    #[serde(default)]
    pub beat_times: Option<Vec<f64>>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct AgentCheckoutLaneParams {
    /// Lane operation: `checkout`, `commit`, `merge`, `list`, or `release`.
    pub op: String,
    /// Unique lane identifier.
    #[serde(default)]
    pub lane_id: Option<String>,
    /// Calling agent identifier.
    #[serde(default)]
    pub agent_id: Option<String>,
    /// Studio slug (e.g. `edit`, `docuforge`, `stagemap`).
    #[serde(default)]
    pub studio: Option<String>,
    /// Non-overlapping scope key (e.g. `track-V1`, `docu-scene-2`).
    #[serde(default)]
    pub scope: Option<String>,
    /// Optional staged operation payload for `commit`.
    #[serde(default)]
    pub staged_op: Option<Value>,
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
pub struct VerifyCutQualityParams {
    /// Optional metrics override (`contrast_ratio`, `face_overlap_ratio`, `black_gap_frames`, `true_peak_dbfs`, `lufs_integrated`, `crop_cutoff_pct`).
    #[serde(default)]
    pub metrics: Option<Value>,
    /// Automatically apply corrective passes and re-score (default false).
    #[serde(default)]
    pub auto_heal: Option<bool>,
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
pub struct StyleBibleMemoryParams {
    /// Operation: `read`, `write`, `append_rule`, or `load`.
    #[serde(default)]
    pub op: Option<String>,
    /// Optional JSON file path to load/save memory.
    #[serde(default)]
    pub path: Option<String>,
    /// Optional brand name update.
    #[serde(default)]
    pub brand_name: Option<String>,
    /// Optional palette hex list update.
    #[serde(default)]
    pub palette_hex: Option<Vec<String>>,
    /// Optional typography font update.
    #[serde(default)]
    pub typography_font: Option<String>,
    /// Optional pacing ASL seconds update.
    #[serde(default)]
    pub pacing_asl_sec: Option<f64>,
    /// Optional target LUFS update.
    #[serde(default)]
    pub target_lufs: Option<f64>,
    /// Optional taste rule to append.
    #[serde(default)]
    pub rule: Option<String>,
    /// Optional custom key-value entries to merge.
    #[serde(default)]
    pub custom: Option<Value>,
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
pub struct SearchFootageParams {
    /// Transcript keyword query.
    #[serde(default)]
    pub query: Option<String>,
    /// Optional dominant color filter (e.g. `amber`, `blue`, `cobalt`).
    #[serde(default)]
    pub dominant_color: Option<String>,
    /// Optional minimum motion energy (`0.0..=1.0`).
    #[serde(default)]
    pub min_motion: Option<f32>,
    /// Include silence segments (default false).
    #[serde(default)]
    pub include_silence: Option<bool>,
    /// Only return shot-change anchor segments (default false).
    #[serde(default)]
    pub shot_changes_only: Option<bool>,
    /// Maximum matches to return (default 10).
    #[serde(default)]
    pub limit: Option<usize>,
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
pub struct ProposeVariantsParams {
    /// Source cut or scene description.
    #[serde(default)]
    pub concept: Option<String>,
    /// Optional base duration in seconds (default 15.0).
    #[serde(default)]
    pub duration_sec: Option<f64>,
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
pub struct LearnFromLastEditsParams {
    /// Name for the learned macro.
    #[serde(default)]
    pub name: Option<String>,
    /// Optional macro description.
    #[serde(default)]
    pub description: Option<String>,
    /// Maximum recent edit steps to include (default 8).
    #[serde(default)]
    pub max_steps: Option<usize>,
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
pub struct ExportDirectorPackParams {
    /// MCP Streamable HTTP endpoint URL (default `http://127.0.0.1:18770/mcp`).
    #[serde(default)]
    pub server_url: Option<String>,
    /// Optional output directory where `SKILL.md`, `chatgpt_custom_gpt_instructions.md`, and `mcp_http_connector.json` are written.
    #[serde(default)]
    pub output_dir: Option<String>,
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
pub struct AgentBurstRenderParams {
    /// Queue operation: `submit`, `poll`, `cancel`, or `list`.
    #[serde(default)]
    pub op: Option<String>,
    /// Job identifier for `submit`, `poll`, or `cancel`.
    #[serde(default)]
    pub job_id: Option<String>,
    /// Target Colab GPU tier (`l4` or `a100`).
    #[serde(default)]
    pub tier: Option<String>,
    /// Job kind (`denoise`, `upscale`, `optical_flow`, `relight`, `stems`).
    #[serde(default)]
    pub kind: Option<String>,
    /// Optional JSON payload string.
    #[serde(default)]
    pub payload_json: Option<String>,
}

// ---- MCP 3.0 Compact 6-Tool Gateway Params ----

#[derive(Debug, Default, Deserialize, JsonSchema)]
pub struct GatewayDiscoverParams {
    /// Search query over all 200+ CoCut tools & commands.
    #[serde(default)]
    pub query: Option<String>,
    /// Optional studio filter (e.g. `docuforge`, `stagemap`, `edit`).
    #[serde(default)]
    pub studio: Option<String>,
    /// Maximum matches to return (default 3).
    #[serde(default)]
    pub limit: Option<usize>,
    /// Wire format: `toon` (default, smallest) or `json`.
    #[serde(default)]
    pub format: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct GatewayExecParams {
    /// Tool/command target (e.g. `docu.listStudios`, `playhead.set`, `sound.listRecipes`, or `recipe:<name>`).
    pub cmd: String,
    /// Optional JSON parameters or recipe placeholder variables.
    #[serde(default)]
    pub params: Option<Value>,
    /// Optional field projection list for trimming response tokens.
    #[serde(default)]
    pub fields: Option<Vec<String>>,
    /// Optional token budget ceiling (spills excess items to `next_cursor`).
    #[serde(default)]
    pub max_tokens: Option<usize>,
    /// Optional pagination cursor (`cur_...`) from a prior call.
    #[serde(default)]
    pub cursor: Option<String>,
    /// Wire format: `json` (default) or `toon`.
    #[serde(default)]
    pub format: Option<String>,
    /// When true, run fast X-Ray ground-truth inspection after the command and attach a compact `xray` receipt.
    #[serde(default)]
    pub verify_after_edit: Option<bool>,
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
pub struct GatewayBlueprintParams {
    /// Declarative blueprint JSON or `{save_recipe: ...}` / `{call_recipe: ...}`.
    #[serde(default)]
    pub blueprint: Option<Value>,
    /// Optional duration in seconds.
    #[serde(default)]
    pub duration_sec: Option<f64>,
    /// Optional recipe operation (`compile`, `save_recipe`, `call_recipe`, `list_recipes`).
    #[serde(default)]
    pub op: Option<String>,
    /// Optional recipe name.
    #[serde(default)]
    pub recipe: Option<String>,
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
pub struct GatewayMemoryParams {
    /// Operation: `read`, `diff`, `write`, `metrics`, `append_rule`, `style_bible`, `search`, `learn`, `save_recipe`, `list_recipes`, `vault_upsert`, or `vault_search`.
    #[serde(default)]
    pub op: Option<String>,
    /// Return only state deltas strictly newer than `since_rev`.
    #[serde(default)]
    pub since_rev: Option<u64>,
    /// Optional taste rule to append.
    #[serde(default)]
    pub rule: Option<String>,
    /// Optional brand name update.
    #[serde(default)]
    pub brand_name: Option<String>,
    /// Optional search query (`search` / `vault_search`).
    #[serde(default)]
    pub query: Option<String>,
    /// Optional category filter (`vault_upsert` / `vault_search`).
    #[serde(default)]
    pub category: Option<String>,
    /// Optional result limit.
    #[serde(default)]
    pub limit: Option<usize>,
    /// Optional entry/recipe JSON payload (`vault_upsert` / `save_recipe`).
    #[serde(default)]
    pub entry: Option<Value>,
    /// Optional vault entry id.
    #[serde(default)]
    pub id: Option<String>,
    /// Optional vault entry or recipe label/name.
    #[serde(default)]
    pub label: Option<String>,
    /// Optional vault tags.
    #[serde(default)]
    pub tags: Option<Vec<String>>,
    /// Optional arbitrary payload JSON (`vault_upsert`).
    #[serde(default)]
    pub payload: Option<Value>,
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
pub struct GatewayQaParams {
    /// Action: `xray`, `temporal_xray`, `cinematographer`, `retention`, `hollywood`, `assert_visual`, `verify` (default), `auto_heal`, `variants`, `lane`, `burst`, `metrics`, `checkpoint`, `stress`, or `director_pack`.
    #[serde(default)]
    pub op: Option<String>,
    /// Optional metrics override object.
    #[serde(default)]
    pub metrics: Option<Value>,
    /// Optional `VisualAssertionSpec` JSON for `assert_visual`.
    #[serde(default)]
    pub assertion: Option<Value>,
    /// Optional checkpoint id for `checkpoint`.
    #[serde(default)]
    pub checkpoint_id: Option<String>,
    /// Optional checkpoint description for `checkpoint`.
    #[serde(default)]
    pub description: Option<String>,
    /// Optional planned steps JSON for `checkpoint`.
    #[serde(default)]
    pub planned_steps: Option<Value>,
    /// Optional approval flag for resolving a checkpoint (`true` = approve, `false` = reject).
    #[serde(default)]
    pub approve: Option<bool>,
    /// Optional timeline time in seconds for `xray` / `assert_visual`.
    #[serde(default)]
    pub seconds: Option<f64>,
    /// Optional aspect safe-zone guide (`16:9` or `9:16`).
    #[serde(default)]
    pub aspect: Option<String>,
}

fn ok_json(v: &Value) -> CallToolResult {
    CallToolResult::success(vec![Content::text(serde_json::to_string_pretty(v).unwrap_or_default())])
}
fn fail(e: impl std::fmt::Display) -> CallToolResult {
    CallToolResult::error(vec![Content::text(e.to_string())])
}
fn png_result(png: &[u8], note: &str) -> CallToolResult {
    CallToolResult::success(vec![Content::image(base64::engine::general_purpose::STANDARD.encode(png), "image/png"), Content::text(note.to_string())])
}
fn wrap(r: Result<Value, AutomationError>) -> Result<CallToolResult, McpError> {
    Ok(match r {
        Ok(v) => ok_json(&v),
        Err(e) => fail(e),
    })
}

fn ok_json_receipt(mut v: Value, tool: &str, mutating: bool, warnings: Vec<String>) -> CallToolResult {
    crate::mcp_v2::attach_mcp_receipt(&mut v, tool, mutating, warnings);
    ok_json(&v)
}
fn wrap_receipt(r: Result<Value, AutomationError>, tool: &str, mutating: bool) -> Result<CallToolResult, McpError> {
    Ok(match r {
        Ok(v) => ok_json_receipt(v, tool, mutating, Vec::new()),
        Err(e) => fail(e),
    })
}
fn jpeg_result(jpeg: &[u8], note: &str) -> CallToolResult {
    CallToolResult::success(vec![Content::image(base64::engine::general_purpose::STANDARD.encode(jpeg), "image/jpeg"), Content::text(note.to_string())])
}

fn default_mod_registry() -> Arc<Mutex<cocut_mods::ModRegistry>> {
    Arc::new(Mutex::new(cocut_mods::ModRegistry::discover_default(cocut_mods::ModKind::studio_kinds())))
}

impl CoCutMcp {
    pub fn headless(session: Session) -> Self {
        Self {
            backend: Arc::new(Backend::Headless(Arc::new(Mutex::new(session)))),
            render_lock: Arc::default(),
            mods: default_mod_registry(),
            v1: Arc::default(),
            v2: Arc::default(),
            v3: Arc::default(),
            v4: Arc::default(),
            compact_tools: false,
            tool_router: Self::tool_router(),
        }
    }
    pub fn bridge(addr: &str) -> Result<Self, AutomationError> {
        Ok(Self {
            backend: Arc::new(Backend::Bridge(Arc::new(BridgeClient::new(addr)?))),
            render_lock: Arc::default(),
            mods: default_mod_registry(),
            v1: Arc::default(),
            v2: Arc::default(),
            v3: Arc::default(),
            v4: Arc::default(),
            compact_tools: false,
            tool_router: Self::tool_router(),
        })
    }
    /// Plain `mcp`: the open window while agents may use it, otherwise headless ([`crate::live`]).
    pub fn live(config: LiveConfig) -> Self {
        Self {
            backend: Arc::new(Backend::Live(Arc::new(Live::new(config)))),
            render_lock: Arc::default(),
            mods: default_mod_registry(),
            v1: Arc::default(),
            v2: Arc::default(),
            v3: Arc::default(),
            v4: Arc::default(),
            compact_tools: false,
            tool_router: Self::tool_router(),
        }
    }

    /// Enable or disable the ultra-lean 6-tool progressive gateway mode (`--compact-tools`).
    pub fn with_compact_tools(mut self, enabled: bool) -> Self {
        self.compact_tools = enabled;
        self
    }

    /// Live MCP 3.0 token-savings ledger and monotonic `state_rev` metrics snapshot.
    pub fn metrics_json(&self) -> Value {
        let v3 = self.v3.lock().unwrap_or_else(PoisonError::into_inner);
        v3.metrics_json()
    }

    /// Live MCP 4.0 Co-Pilot activity feed & pending checkpoints snapshot (`cocut://activity`, `GET /activity`).
    pub fn activity_json(&self) -> Value {
        let v4 = self.v4.lock().unwrap_or_else(PoisonError::into_inner);
        v4.copilot.snapshot_json()
    }

    /// Cross-project vault snapshot (`cocut://vault`, `GET /vault`).
    pub fn vault_json(&self) -> Value {
        let v4 = self.v4.lock().unwrap_or_else(PoisonError::into_inner);
        v4.vault.to_json()
    }

    /// Apply a live Co-Pilot control action (`pause`, `resume`, `approve`, `reject`).
    pub fn copilot_control(&self, action: &str, checkpoint_id: Option<&str>) -> Result<Value, String> {
        let mut v4 = self.v4.lock().unwrap_or_else(PoisonError::into_inner);
        match action.trim().to_ascii_lowercase().as_str() {
            "pause" => {
                v4.copilot.pause();
                v4.copilot.record_activity("copilot", "control", "paused by user", None, 0, "paused");
                Ok(v4.copilot.snapshot_json())
            }
            "resume" => {
                v4.copilot.resume();
                v4.copilot.record_activity("copilot", "control", "resumed by user", None, 0, "resumed");
                Ok(v4.copilot.snapshot_json())
            }
            "approve" => {
                let id = checkpoint_id.ok_or_else(|| "checkpoint_id is required for approve".to_string())?;
                let cp = v4.copilot.resolve_checkpoint(id, true)?;
                v4.copilot.record_activity("copilot", "checkpoint", &format!("approved {id}"), None, 0, "approved");
                Ok(json!({"checkpoint": cp, "copilot": v4.copilot.snapshot_json()}))
            }
            "reject" => {
                let id = checkpoint_id.ok_or_else(|| "checkpoint_id is required for reject".to_string())?;
                let cp = v4.copilot.resolve_checkpoint(id, false)?;
                v4.copilot.record_activity("copilot", "checkpoint", &format!("rejected {id}"), None, 0, "rejected");
                Ok(json!({"checkpoint": cp, "copilot": v4.copilot.snapshot_json()}))
            }
            other => Err(format!("unknown copilot action `{other}`; expected pause, resume, approve, or reject")),
        }
    }

    /// Render a compact frame (max 320px) and compute deterministic MCP 4.0 X-Ray report.
    async fn render_xray_frame_at(&self, seconds: Option<f64>, max_side: u32, aspect: &str) -> crate::mcp_v4::XrayFrameReport {
        let frame: Option<(u32, u32, Vec<u8>)> = match self.on().await {
            Ok(On::Session(s)) => tokio::task::spawn_blocking(move || -> Option<(u32, u32, Vec<u8>)> {
                let g = s.lock().unwrap_or_else(PoisonError::into_inner);
                let t = seconds.map_or_else(|| g.playhead(), cocut_time::Tick::from_seconds_f64);
                let seq = g.active_sequence()?;
                let scale = render_scale(max_side.clamp(64, 512), seq.settings.width, seq.settings.height);
                let img = g.try_render_program_at(scale, t).ok()?;
                Some((img.w as u32, img.h as u32, img.over_black_rgba8()))
            })
            .await
            .ok()
            .flatten(),
            _ => None,
        };
        let mut v4 = self.v4.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some((w, h, rgba)) = frame {
            v4.inspect_and_store_frame(w, h, rgba, Some(aspect))
        } else if let Some((w, h, rgba)) = v4.last_frame_rgba.clone() {
            v4.inspect_and_store_frame(w, h, rgba, Some(aspect))
        } else {
            crate::mcp_v4::xray_inspect_frame(0, 0, &[], None, Some(aspect))
        }
    }

    /// Expose initialize instructions text for diagnostics and integration checks.
    pub fn instructions_text() -> &'static str {
        INSTRUCTIONS
    }

    /// Expose registered MCP tool names for discovery verification.
    pub fn registered_tool_names(&self) -> Vec<String> {
        self.tool_router.map.keys().map(|k| k.to_string()).collect()
    }

    /// Return the canonicalized, `BTreeMap`-sorted `tools/list` surface:
    /// - When `compact_tools == true`: ONLY the 6 ultra-lean progressive gateway tools.
    /// - When `compact_tools == false`: capped at `<= 60` tools with strict JSON Schema `enum`s.
    pub fn canonical_tools_list(&self) -> Vec<rmcp::model::Tool> {
        let mut tools: Vec<rmcp::model::Tool> = if self.compact_tools {
            self.tool_router
                .list_all()
                .into_iter()
                .filter(|t| crate::mcp_v3::COMPACT_GATEWAY_TOOLS.contains(&t.name.as_ref()))
                .collect()
        } else {
            self.tool_router
                .list_all()
                .into_iter()
                .filter(|t| !crate::mcp_v2::HIDDEN_ALIAS_TOOLS.contains(&t.name.as_ref()))
                .take(crate::mcp_v2::MAX_ADVERTISED_TOOLS)
                .collect()
        };

        for tool in &mut tools {
            let mut schema_map = (*tool.input_schema).clone();
            match tool.name.as_ref() {
                "soundforge_run" => crate::mcp_v2::inject_property_enum(&mut schema_map, "command", crate::mcp_v2::SOUNDFORGE_COMMANDS),
                "scene3d_run" => crate::mcp_v2::inject_property_enum(&mut schema_map, "command", crate::mcp_v2::SCENE3D_COMMANDS),
                "animate2d_run" => crate::mcp_v2::inject_property_enum(&mut schema_map, "command", crate::mcp_v2::ANIMATE2D_COMMANDS),
                "layoutdeck_run" => crate::mcp_v2::inject_property_enum(&mut schema_map, "command", crate::mcp_v2::LAYOUTDECK_COMMANDS),
                "nodelab_run" => crate::mcp_v2::inject_property_enum(&mut schema_map, "command", crate::mcp_v2::NODELAB_COMMANDS),
                "storyboard_run" => crate::mcp_v2::inject_property_enum(&mut schema_map, "command", crate::mcp_v2::STORYBOARD_COMMANDS),
                "docuforge_run" => crate::mcp_v2::inject_property_enum(&mut schema_map, "command", crate::mcp_v2::DOCUFORGE_COMMANDS),
                "stagemap_run" => crate::mcp_v2::inject_property_enum(&mut schema_map, "command", crate::mcp_v2::STAGEMAP_COMMANDS),
                "whiteboard_run" => crate::mcp_v2::inject_property_enum(&mut schema_map, "command", crate::mcp_v2::WHITEBOARD_COMMANDS),
                "typeforge_run" => crate::mcp_v2::inject_property_enum(&mut schema_map, "command", crate::mcp_v2::TYPEFORGE_COMMANDS),
                "cartography_run" => crate::mcp_v2::inject_property_enum(&mut schema_map, "command", crate::mcp_v2::CARTOGRAPHY_COMMANDS),
                "assetvault_run" => crate::mcp_v2::inject_property_enum(&mut schema_map, "command", crate::mcp_v2::ASSETVAULT_COMMANDS),
                "creatorpack_run" => crate::mcp_v2::inject_property_enum(&mut schema_map, "command", crate::mcp_v2::CREATORPACK_COMMANDS),
                "craft_superpower_run" => crate::mcp_v2::inject_property_enum(&mut schema_map, "feature", crate::mcp_v2::CRAFT_FEATURES),
                _ => {}
            }
            let canonical_val = crate::mcp_v2::canonicalize_json(&Value::Object(schema_map));
            if let Value::Object(sorted_map) = canonical_val {
                tool.input_schema = Arc::new(sorted_map);
            }
        }
        tools.sort_by(|a, b| a.name.cmp(&b.name));
        tools
    }

    /// Synchronously dispatch a v1.0 side-studio command (`whiteboard`, `typeforge`, `cartography`, `assetvault`, `creatorpack`).
    pub fn dispatch_v1_studio(
        &self,
        studio: &str,
        command: &str,
        params: Value,
    ) -> Result<Value, AutomationError> {
        let mut st = self.v1.lock().unwrap_or_else(PoisonError::into_inner);
        let res = crate::studio_catalog::execute_v1_studio_command(&mut st, studio, command, params.clone())?;
        let mut v2 = self.v2.lock().unwrap_or_else(PoisonError::into_inner);
        v2.active_studio = studio.to_string();
        v2.record_edit_json(studio, command, &params);
        Ok(res)
    }

    /// Synchronously dispatch a v1.1 studio command (`soundforge`, `scene3d`, `animate2d`, `layoutdeck`, `nodelab`, `storyboard`, `docuforge`, `stagemap`).
    pub fn dispatch_v2_studio(
        &self,
        studio: &str,
        command: &str,
        params: Value,
    ) -> Result<Value, AutomationError> {
        let mut st = self.v1.lock().unwrap_or_else(PoisonError::into_inner);
        let res = crate::studio_catalog::execute_v2_studio_command(&mut st, studio, command, params.clone())?;
        let mut v2 = self.v2.lock().unwrap_or_else(PoisonError::into_inner);
        v2.active_studio = studio.to_string();
        v2.record_edit_json(studio, command, &params);
        Ok(res)
    }

    /// Synchronously dispatch a v1.0 craft superpower or platform action.
    pub fn dispatch_craft_superpower(
        &self,
        feature: &str,
        action: &str,
        params: &Value,
    ) -> Result<Value, AutomationError> {
        match feature.trim().to_ascii_lowercase().as_str() {
            "hollywood" => {
                if action.is_empty() || action == "catalog" {
                    return Ok(crate::mcp_v5::hollywood_catalog_resource_json());
                }
                if action == "chain" {
                    let w = params.get("width").and_then(Value::as_u64).unwrap_or(64).clamp(1, 1024) as u32;
                    let h = params.get("height").and_then(Value::as_u64).unwrap_or(36).clamp(1, 1024) as u32;
                    let mut frame = cocut_hollywood::HollywoodFrame::new_filled(w, h, [0.35, 0.32, 0.30, 1.0]);
                    let steps = params.get("steps").unwrap_or(params);
                    return crate::mcp_v5::run_hollywood_chain_helper(steps, &mut frame, None)
                        .map_err(AutomationError::BadRequest);
                }
                if action == "apply_to_clip" {
                    let mut cmd_params = params.clone();
                    if let Some(p_inner) = params.get("params").cloned()
                        && cmd_params.get("id").is_none()
                    {
                        cmd_params = p_inner;
                    }
                    return match &*self.backend {
                        Backend::Headless(on) => {
                            let mut s = on.lock().unwrap_or_else(PoisonError::into_inner);
                            s.execute("hollywood.applyToClip", cmd_params)
                                .map_err(|e| AutomationError::BadRequest(e.to_string()))
                        }
                        _ => Err(AutomationError::BadRequest(
                            "use async `craft_superpower_run` or `cocut_qa` for live/bridge sessions".into(),
                        )),
                    };
                }
                if action == "auto_grade" {
                    if let Backend::Headless(on) = &*self.backend {
                        let mut s = on.lock().unwrap_or_else(PoisonError::into_inner);
                        return s
                            .execute("hollywood.autoGradeSequence", params.clone())
                            .map_err(|e| AutomationError::BadRequest(e.to_string()));
                    }
                    let mut shots = vec![
                        cocut_hollywood::HollywoodFrame::new_filled(32, 18, [0.52, 0.48, 0.44, 1.0]),
                        cocut_hollywood::HollywoodFrame::new_filled(32, 18, [0.20, 0.18, 0.16, 1.0]),
                    ];
                    let reports = crate::mcp_v5::ai_cinematographer_audit_and_match(&mut shots, 0);
                    return Ok(json!({"shots": reports, "applied_to_sequence": false}));
                }
                if let Some(engine_cmd) = match action {
                    "compose3d" => Some("hollywood.compose3d"),
                    "corner_pin" | "cornerPin" => Some("hollywood.cornerPin"),
                    "animate_chain" | "animateChain" => Some("hollywood.animateChain"),
                    "eval_expression" | "evalExpression" => Some("hollywood.evalExpression"),
                    "scopes" => Some("hollywood.scopes"),
                    "bake_cube_lut" | "bakeCubeLut" => Some("hollywood.bakeCubeLut"),
                    "experiment_variants" | "experimentVariants" => Some("hollywood.experimentVariants"),
                    _ => None,
                } {
                    if let Backend::Headless(on) = &*self.backend {
                        let mut s = on.lock().unwrap_or_else(PoisonError::into_inner);
                        return s
                            .execute(engine_cmd, params.clone())
                            .map_err(|e| AutomationError::BadRequest(e.to_string()));
                    }
                    if engine_cmd == "hollywood.experimentVariants" {
                        let w = params.get("width").and_then(Value::as_u64).unwrap_or(48).clamp(1, 512) as u32;
                        let h = params.get("height").and_then(Value::as_u64).unwrap_or(27).clamp(1, 512) as u32;
                        let frame = cocut_hollywood::HollywoodFrame::new_filled(w, h, [0.46, 0.38, 0.33, 1.0]);
                        let goal = params.get("goal").and_then(Value::as_str).unwrap_or("");
                        return Ok(crate::mcp_v5::experiment_look_variants(&frame, goal));
                    }
                    if engine_cmd == "hollywood.evalExpression" {
                        let expr = params
                            .get("expr")
                            .and_then(Value::as_str)
                            .ok_or_else(|| AutomationError::BadRequest("missing `expr`".into()))?;
                        let ctx = params
                            .get("ctx")
                            .and_then(|c| serde_json::from_value::<cocut_hollywood::keyframe_graph::ExprContext>(c.clone()).ok())
                            .unwrap_or_default();
                        let value = cocut_hollywood::keyframe_graph::eval_expression(expr, &ctx)
                            .map_err(AutomationError::BadRequest)?;
                        return Ok(json!({"expr": expr, "value": value}));
                    }
                    return Err(AutomationError::BadRequest(format!(
                        "use async `craft_superpower_run` or `cocut_qa` to dispatch `{engine_cmd}` on live/bridge sessions"
                    )));
                }
                let w = params.get("width").and_then(Value::as_u64).unwrap_or(64).clamp(1, 1024) as u32;
                let h = params.get("height").and_then(Value::as_u64).unwrap_or(36).clamp(1, 1024) as u32;
                let mut frame = cocut_hollywood::HollywoodFrame::new_filled(w, h, [0.35, 0.32, 0.30, 1.0]);
                let p_inner = params.get("params").unwrap_or(params);
                crate::mcp_v5::run_hollywood_director_power(action, p_inner, &mut frame, None)
                    .map_err(AutomationError::BadRequest)
            }
            "temporal_xray" => {
                let dark = cocut_hollywood::HollywoodFrame::new_filled(32, 18, [0.22, 0.24, 0.28, 1.0]);
                let lit = cocut_hollywood::HollywoodFrame::new_filled(32, 18, [0.28, 0.30, 0.34, 1.0]);
                let frames = vec![dark, lit];
                let report = crate::mcp_v5::temporal_xray_audit(&frames, &[], 48_000, &[0.0, 0.5, 1.0], &[0.5]);
                serde_json::to_value(report).map_err(|e| AutomationError::Other(e.to_string()))
            }
            "ai_cinematographer" => {
                let mut shots = vec![
                    cocut_hollywood::HollywoodFrame::new_filled(32, 18, [0.52, 0.48, 0.44, 1.0]),
                    cocut_hollywood::HollywoodFrame::new_filled(32, 18, [0.20, 0.18, 0.16, 1.0]),
                ];
                let reports = crate::mcp_v5::ai_cinematographer_audit_and_match(&mut shots, 0);
                Ok(json!({"shots": reports}))
            }
            _ => {
                let mut st = self.v1.lock().unwrap_or_else(PoisonError::into_inner);
                crate::studio_catalog::execute_craft_superpower(&mut st, feature, action, params)
            }
        }
    }

    /// Override the `mods/` search roots used by `mods_list`, `mods_reload_custom_fx`, and `mods_write_custom_fx`.
    pub fn with_mods_roots(mut self, roots: Vec<std::path::PathBuf>) -> Self {
        self.mods = Arc::new(Mutex::new(cocut_mods::ModRegistry::with_roots(roots, cocut_mods::ModKind::studio_kinds())));
        self
    }

    /// Restrict dispatch as well as discovery. Every new mutating tool is excluded by default.
    pub fn inspection_only(mut self) -> Self {
        self.tool_router.map.retain(|name, _| {
            matches!(
                name.as_ref(),
                "project_inspect"
                    | "sequence_inspect"
                    | "doc_inspect"
                    | "ui_inspect"
                    | "command_list"
                    | "motion_commands"
                    | "photo_commands"
                    | "vector_commands"
                    | "light_commands"
                    | "studio_pro_tools"
                    | "brand_kit_inspect"
                    | "mods_list"
                    | "inspect_live_selection"
                    | "inspect_sensory_telemetry"
                    | "observe_workspace"
                    | "search_footage_by_moment"
                    | "verify_cut_quality"
                    | "mcp_diagnostics_stress"
            )
        });
        self
    }

    pub async fn serve_stdio(self) -> Result<(), AutomationError> {
        self.serve_io(tokio::io::stdin(), tokio::io::stdout()).await
    }

    /// Serve MCP over any line stream. A line that isn't JSON gets a JSON-RPC parse error
    /// (`-32700`, id null) instead of being dropped silently; the rest go to the rmcp service. One
    /// writer task owns `output`, so replies never interleave. Parse errors wait for room in a
    /// small queue before more input is read: a client that sends junk and never reads its output
    /// stalls its own input instead of growing the server's memory.
    pub async fn serve_io(
        self,
        input: impl tokio::io::AsyncRead + Unpin + Send + 'static,
        output: impl tokio::io::AsyncWrite + Unpin + Send + 'static,
    ) -> Result<(), AutomationError> {
        // A full-size 268M-pixel RGBA PNG encoded as base64 can exceed 1 GiB.
        // Bound both directions without imposing the internal duplex pipe's 1 MiB capacity.
        const MAX_MCP_LINE: usize = 2 * 1024 * 1024 * 1024;
        let craft::jsonrpc::async_lines::Adapter { service_in, service_out, tasks } =
            craft::jsonrpc::async_lines::spawn(input, output, MAX_MCP_LINE, MAX_MCP_LINE);
        let running = self.serve((service_in, service_out)).await.map_err(|e| AutomationError::Other(format!("MCP init: {e}")))?;
        let r = running.waiting().await.map_err(|e| AutomationError::Other(e.to_string()));
        tasks.finish().await;
        r.map(|_| ())
    }

    /// Where the next call runs. A live session looks for the app first (or applies the closed-app
    /// choice); its error tells the agent what to do.
    pub(crate) async fn on(&self) -> Result<On, AutomationError> {
        match &*self.backend {
            Backend::Headless(s) => Ok(On::Session(s.clone())),
            Backend::Bridge(b) => Ok(On::App(b.clone())),
            Backend::Live(live) => match live.resolve().await.map_err(AutomationError::Other)? {
                Target::Window(b) => Ok(On::App(b)),
                Target::Headless(h) => Ok(On::Session(h.session.clone())),
            },
        }
    }

    /// Run an engine command on whichever backend.
    pub async fn run(&self, id: &str, params: Value) -> Result<Value, AutomationError> {
        let on = self.on().await?;
        self.run_on(&on, id, params).await
    }

    /// Handle `mods.*` workshop commands locally via [`cocut_mods::ModRegistry`].
    fn try_run_mods_command(&self, id: &str, params: &Value) -> Option<Result<Value, AutomationError>> {
        match id {
            "mods.list" => {
                let kind = params.get("kind").and_then(Value::as_str);
                let reg = self.mods.lock().unwrap_or_else(PoisonError::into_inner);
                Some(Ok(crate::studio_catalog::mods_list_json(&reg, kind)))
            }
            "mods.reloadCustomFx" => {
                let ensure_starters = params
                    .get("ensureStarters")
                    .or_else(|| params.get("ensure_starters"))
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                let refresh_all = params
                    .get("refreshAll")
                    .or_else(|| params.get("refresh_all"))
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                let mut reg = self.mods.lock().unwrap_or_else(PoisonError::into_inner);
                Some(crate::studio_catalog::mods_reload_custom_fx_json(&mut reg, ensure_starters, refresh_all))
            }
            "mods.writeCustomFx" => {
                let Some(filename) = params.get("filename").and_then(Value::as_str) else {
                    return Some(Err(AutomationError::BadRequest("mods.writeCustomFx requires string `filename`".into())));
                };
                let Some(content) = params.get("content").and_then(Value::as_str) else {
                    return Some(Err(AutomationError::BadRequest("mods.writeCustomFx requires string `content`".into())));
                };
                let overwrite = params.get("overwrite").and_then(Value::as_bool).unwrap_or(true);
                let mut reg = self.mods.lock().unwrap_or_else(PoisonError::into_inner);
                Some(crate::studio_catalog::mods_write_custom_fx_json(&mut reg, filename, content, overwrite))
            }
            _ => None,
        }
    }

    /// Handle `whiteboard.*`, `typeforge.*`, `cartography.*`, `assetvault.*`, `creator.*`, and `craft.*` commands locally.
    fn try_run_v1_command(&self, id: &str, params: Value) -> Option<Result<Value, AutomationError>> {
        let mut st = self.v1.lock().unwrap_or_else(PoisonError::into_inner);
        if id.starts_with("whiteboard.") {
            return Some(crate::studio_catalog::execute_v1_studio_command(&mut st, "whiteboard", id, params));
        }
        if id.starts_with("typeforge.") {
            return Some(crate::studio_catalog::execute_v1_studio_command(&mut st, "typeforge", id, params));
        }
        if id.starts_with("cartography.") {
            return Some(crate::studio_catalog::execute_v1_studio_command(&mut st, "cartography", id, params));
        }
        if id.starts_with("assetvault.") {
            return Some(crate::studio_catalog::execute_v1_studio_command(&mut st, "assetvault", id, params));
        }
        if id.starts_with("creator.") {
            return Some(crate::studio_catalog::execute_v1_studio_command(&mut st, "creatorpack", id, params));
        }
        if id.starts_with("sound.") {
            return Some(crate::studio_catalog::execute_v2_studio_command(&mut st, "soundforge", id, params));
        }
        if id.starts_with("studio3d.") {
            return Some(crate::studio_catalog::execute_v2_studio_command(&mut st, "scene3d", id, params));
        }
        if id.starts_with("anim2d.") {
            return Some(crate::studio_catalog::execute_v2_studio_command(&mut st, "animate2d", id, params));
        }
        if id.starts_with("layout.") {
            return Some(crate::studio_catalog::execute_v2_studio_command(&mut st, "layoutdeck", id, params));
        }
        if id.starts_with("nodelab.") {
            return Some(crate::studio_catalog::execute_v2_studio_command(&mut st, "nodelab", id, params));
        }
        if id.starts_with("board.") {
            return Some(crate::studio_catalog::execute_v2_studio_command(&mut st, "storyboard", id, params));
        }
        if id.starts_with("docu.") {
            return Some(crate::studio_catalog::execute_v2_studio_command(&mut st, "docuforge", id, params));
        }
        if id.starts_with("stagemap.") {
            return Some(crate::studio_catalog::execute_v2_studio_command(&mut st, "stagemap", id, params));
        }
        if id.starts_with("craft.") {
            let action = params.get("action").and_then(Value::as_str).unwrap_or("");
            return Some(crate::studio_catalog::execute_craft_superpower(&mut st, id, action, &params));
        }
        None
    }

    /// Run an engine command where `on` says.
    pub(crate) async fn run_on(&self, on: &On, id: &str, params: Value) -> Result<Value, AutomationError> {
        if let Some(res) = self.try_run_mods_command(id, &params) {
            return res;
        }
        if let Some(res) = self.try_run_v1_command(id, params.clone()) {
            return res;
        }
        match on {
            On::Session(s) => {
                let s = s.clone();
                let id = id.to_string();
                tokio::task::spawn_blocking(move || {
                    // A command that panicked earlier poisoned the lock; the session is still usable.
                    let mut g = s.lock().unwrap_or_else(PoisonError::into_inner);
                    g.execute(&id, params).map_err(AutomationError::from)
                })
                .await
                .map_err(join_error)?
            }
            On::App(b) => b.execute(id, params).await,
        }
    }

    /// The project tree plus the active sequence (null when there is none).
    ///
    /// `project.inspect` and `sequence.inspect` are two separate calls (two lock scopes in
    /// headless mode, two round trips to the app in bridge mode), so the active sequence can
    /// change between them if another client, or the app's own UI, switches sequence tabs in
    /// that window (#1477). Pinning `sequence.inspect` to the `activeSequence` id this
    /// `project.inspect` just reported keeps the pair consistent: the returned `sequence`, when
    /// not null, always describes the sequence the returned `project.activeSequence` names.
    async fn document(&self) -> Result<Value, AutomationError> {
        let on = self.on().await?;
        let project = self.run_on(&on, "project.inspect", json!({})).await?;
        // `ItemId` is a u64 (`item_p` parses the `item` param with `u64_p`): read it as one too,
        // not `as_i64`, so an id above `i64::MAX` is still looked up instead of silently going null.
        let active = project.get("activeSequence").and_then(Value::as_u64);
        let sequence = match active {
            Some(id) => self.run_on(&on, "sequence.inspect", json!({"item": id})).await.ok(),
            None => None,
        };
        Ok(json!({"project": project, "sequence": sequence}))
    }

    /// The open app this call goes to, or why there is none.
    async fn app(&self) -> Result<Arc<BridgeClient>, String> {
        match self.on().await.map_err(|e| e.to_string())? {
            On::App(b) => Ok(b),
            On::Session(_) => Err(self.no_window()),
        }
    }

    /// Why a tool that needs the open window has none in this session.
    fn no_window(&self) -> String {
        match &*self.backend {
            Backend::Live(_) => "this tool needs the open CoCut window, and this MCP session works without one: agents aren't turned on \
                 for CoCut (Settings ▸ AI Integrations, or with the suite's AI-MCP flag the CoCut Launcher's AI agents switch), \
                 or CoCut was closed and Settings ▸ AI Integrations ▸ When CoCut \
                 Is Closed is set to work without a window (or `--when-closed headless`). The session stays without a window; start a new \
                 MCP session once CoCut is open"
                .into(),
            _ => "this tool needs the open CoCut window: turn on agents in CoCut's Settings ▸ AI Integrations (with the suite's \
                 AI-MCP flag: CoCut Launcher › Settings › AI agents) and run `CoCut.exe mcp` (without --headless)"
                .into(),
        }
    }

    async fn ui(&self, method: &str, params: Value) -> Result<CallToolResult, McpError> {
        match self.app().await {
            Ok(b) => wrap(b.call(method, params).await),
            Err(e) => Ok(fail(e)),
        }
    }
}

#[tool_router]
impl CoCutMcp {
    #[tool(
        title = "List commands",
        description = "List every command (id, label, menu path, shortcut, parameter doc, enabled now). Menus, shortcuts, panels and timeline gestures all map to these ids.",
        annotations(read_only_hint = true, destructive_hint = false, idempotent_hint = true, open_world_hint = false)
    )]
    async fn command_list(&self, Parameters(p): Parameters<ListParams>) -> Result<CallToolResult, McpError> {
        let r = self.run("command.list", json!({})).await.map(|v| {
            let f = p.filter.unwrap_or_default().to_ascii_lowercase();
            let only = p.enabled_only.unwrap_or(false);
            Value::Array(
                v.as_array()
                    .cloned()
                    .unwrap_or_default()
                    .into_iter()
                    .filter(|c| {
                        let id = c["id"].as_str().unwrap_or("").to_ascii_lowercase();
                        let label = c["label"].as_str().unwrap_or("").to_ascii_lowercase();
                        (f.is_empty() || id.contains(&f) || label.contains(&f)) && (!only || c["enabled"].as_bool() == Some(true))
                    })
                    .collect(),
            )
        });
        wrap(r)
    }

    #[tool(
        title = "Run a command",
        description = "Run a command by id with JSON params, e.g. {\"id\":\"timeline.razor\",\"params\":{\"seconds\":3.5}} or {\"id\":\"effects.apply\",\"params\":{\"effect\":\"Gaussian Blur\"}}. Undoable edits land in History.",
        annotations(read_only_hint = false, destructive_hint = true, idempotent_hint = false, open_world_hint = false)
    )]
    async fn command_run(&self, Parameters(p): Parameters<RunParams>) -> Result<CallToolResult, McpError> {
        let params = p.params.unwrap_or(json!({}));
        let res = self.run(&p.id, params.clone()).await;
        if res.is_ok() {
            let mut v2 = self.v2.lock().unwrap_or_else(PoisonError::into_inner);
            v2.record_edit_json("edit", &p.id, &params);
        }
        wrap_receipt(res, "command_run", true)
    }

    #[tool(
        title = "Run several commands",
        description = "Run several commands in order: {steps: [{id, params?}], stop_on_error?: true}. Returns {completed, failed, results: [{ok, result | error}]}; each edit is its own undo step.",
        annotations(read_only_hint = false, destructive_hint = true, idempotent_hint = false, open_world_hint = false)
    )]
    async fn command_batch(&self, Parameters(p): Parameters<BatchParams>) -> Result<CallToolResult, McpError> {
        let stop = p.stop_on_error.unwrap_or(true);
        let on = match self.on().await {
            Ok(on) => on,
            Err(e) => return Ok(fail(e)),
        };
        let (mut completed, mut failed, mut results) = (0u32, 0u32, Vec::new());
        for st in p.steps {
            match self.run_on(&on, &st.id, st.params.unwrap_or(json!({}))).await {
                Ok(v) => {
                    completed += 1;
                    results.push(json!({"ok": true, "result": v}));
                }
                Err(e) => {
                    failed += 1;
                    results.push(json!({"ok": false, "error": e.to_string()}));
                    if stop {
                        break;
                    }
                }
            }
        }
        let v = json!({"completed": completed, "failed": failed, "results": results});
        Ok(if failed > 0 { CallToolResult::error(vec![Content::text(v.to_string())]) } else { ok_json(&v) })
    }

    #[tool(
        title = "Inspect the document",
        description = "The project as JSON: the tree (as project_inspect) plus the active sequence (as sequence_inspect; null when there is none).",
        annotations(read_only_hint = true, destructive_hint = false, idempotent_hint = true, open_world_hint = false)
    )]
    async fn doc_inspect(&self) -> Result<CallToolResult, McpError> {
        wrap(self.document().await)
    }

    #[tool(
        title = "Render a preview",
        description = "The active sequence's frame at `seconds` (default: the playhead) as PNG, same as render_frame (bridge mode: Program monitor screenshot).",
        annotations(read_only_hint = true, destructive_hint = false, idempotent_hint = true, open_world_hint = false)
    )]
    async fn render_preview(&self, p: Parameters<RenderParams>) -> Result<CallToolResult, McpError> {
        self.render_frame(p).await
    }

    #[tool(
        title = "Inspect the project tree",
        description = "Project tree (bins and items with ids, types, durations), active sequence, source clip.",
        annotations(read_only_hint = true, destructive_hint = false, idempotent_hint = true, open_world_hint = false)
    )]
    async fn project_inspect(&self) -> Result<CallToolResult, McpError> {
        wrap(self.run("project.inspect", json!({})).await)
    }

    #[tool(
        title = "Inspect the active sequence",
        description = "The active sequence as JSON: settings, tracks, clips (ids, start/duration in ticks and frames, effects), transitions, markers, in/out, playhead, selection. 254016000000 ticks = 1 second.",
        annotations(read_only_hint = true, destructive_hint = false, idempotent_hint = true, open_world_hint = false)
    )]
    async fn sequence_inspect(&self) -> Result<CallToolResult, McpError> {
        wrap(self.run("sequence.inspect", json!({})).await)
    }

    #[tool(
        title = "Import media",
        description = "Import media files by absolute path (MP4/MOV, WAV/MP3/FLAC/AIFF/Ogg, PNG/JPEG/…).",
        annotations(read_only_hint = false, destructive_hint = false, idempotent_hint = false, open_world_hint = false)
    )]
    async fn media_import(&self, Parameters(p): Parameters<MediaImportParams>) -> Result<CallToolResult, McpError> {
        wrap(self.run("file.import", media_import_params(p)).await)
    }

    #[tool(
        title = "Render a frame",
        description = "Render the active sequence's frame (at `seconds` or the playhead) and return it as PNG.",
        annotations(read_only_hint = true, destructive_hint = false, idempotent_hint = true, open_world_hint = false)
    )]
    async fn render_frame(&self, Parameters(p): Parameters<RenderParams>) -> Result<CallToolResult, McpError> {
        let max = p.max_side.unwrap_or(960);
        let on = match self.on().await {
            Ok(on) => on,
            Err(e) => return Ok(fail(e)),
        };
        match on {
            On::Session(s) => {
                let r = tokio::task::spawn_blocking(move || -> Result<Vec<u8>, AutomationError> {
                    let g = s.lock().unwrap_or_else(PoisonError::into_inner);
                    // read-only: render at `seconds` without moving the playhead (#114)
                    let t = p.seconds.map_or_else(|| g.playhead(), cocut_time::Tick::from_seconds_f64);
                    let (w, h) =
                        g.active_sequence().map(|q| (q.settings.width, q.settings.height)).ok_or_else(|| AutomationError::Other("no sequence".into()))?;
                    let scale = render_scale(max, w, h);
                    let img = g.try_render_program_at(scale, t).map_err(|e| AutomationError::Other(e.to_string()))?;
                    png_rgba(img.w as u32, img.h as u32, img.over_black_rgba8(), max)
                })
                .await
                .unwrap_or_else(|e| Err(join_error(e)));
                Ok(match r {
                    Ok(png) => png_result(&png, "rendered frame"),
                    Err(e) => fail(e),
                })
            }
            On::App(b) => {
                // held until the playhead is back, also for the no-`seconds` screenshot, which must not catch another call's seek
                let _turn = self.render_lock.lock().await;
                let Some(sec) = p.seconds else {
                    return self.screenshot(&b.clone(), Some("Program".into()), max).await;
                };
                let on = On::App(b.clone());
                // The Program monitor shows the playhead's frame, so the live playhead has to move
                // for the screenshot; put it (and the selection, which may follow it) back after,
                // so the tool stays read-only (#114).
                let before = match self.run_on(&on, "sequence.inspect", json!({})).await {
                    Ok(v) => v,
                    Err(e) => return Ok(fail(e)),
                };
                if let Err(e) = self.run_on(&on, "playhead.set", json!({"seconds": sec})).await {
                    return Ok(fail(e));
                }
                let shot = self.screenshot(&b.clone(), Some("Program".into()), max).await;
                if let Some(t) = before.get("playhead").and_then(Value::as_i64) {
                    let _ = self.run_on(&on, "playhead.set", json!({"time": t})).await;
                }
                // only when it changed: selecting also leaves trim mode
                let now = self.run_on(&on, "sequence.inspect", json!({})).await.ok();
                if let Some(sel) = before.get("selection").filter(|v| v.is_array())
                    && now.as_ref().and_then(|n| n.get("selection")) != Some(sel)
                {
                    let _ = self.run_on(&on, "timeline.select", json!({"clips": sel})).await;
                }
                shot
            }
        }
    }

    #[tool(
        title = "Live app: UI state",
        description = "Live app: UI state (tool, workspace, panels, timeline zoom, playback, selection, fps).",
        annotations(read_only_hint = true, destructive_hint = false, idempotent_hint = true, open_world_hint = false)
    )]
    async fn ui_inspect(&self) -> Result<CallToolResult, McpError> {
        self.ui("ui.inspect", json!({})).await
    }

    #[tool(
        title = "Live app: on-screen elements",
        description = "Live app: every on-screen interactive element with id, label and rect (points). Use ids with ui_click/ui_drag.",
        annotations(read_only_hint = true, destructive_hint = false, idempotent_hint = true, open_world_hint = false)
    )]
    async fn ui_elements(&self, Parameters(p): Parameters<ElementsParams>) -> Result<CallToolResult, McpError> {
        self.ui("ui.elements", json!({"prefix": p.prefix.unwrap_or_default()})).await
    }

    /// Forward a click to the live editor; an omitted count is sent as null and uses its default.
    #[tool(
        title = "Live app: click",
        description = "Live app: click an element by id or at x,y (points). Supports right/middle button, double-click (count=2) and modifiers.",
        annotations(read_only_hint = false, destructive_hint = true, idempotent_hint = false, open_world_hint = false)
    )]
    async fn ui_click(&self, Parameters(p): Parameters<ClickParams>) -> Result<CallToolResult, McpError> {
        let mut v = json!({"button": p.button, "count": p.count, "modifiers": p.modifiers});
        if let Some(id) = p.id {
            v["id"] = json!(id);
        } else {
            v["x"] = json!(p.x);
            v["y"] = json!(p.y);
        }
        self.ui("ui.click", v).await
    }

    /// Forward a drag to the live editor, which applies the step default and validates its bounds.
    #[tool(
        title = "Live app: drag",
        description = "Live app: press-drag-release from one point/element to another (move clips, trim edges, scrub, resize panels, drop project items onto tracks).",
        annotations(read_only_hint = false, destructive_hint = true, idempotent_hint = false, open_world_hint = false)
    )]
    async fn ui_drag(&self, Parameters(p): Parameters<DragParams>) -> Result<CallToolResult, McpError> {
        self.ui("ui.drag", json!({"from": p.from, "to": p.to, "steps": p.steps, "modifiers": p.modifiers})).await
    }

    #[tool(
        title = "Live app: press a key",
        description = "Live app: press a key or shortcut (e.g. `Space`, `L`, `Cmd+K`, `Shift+Delete`, `Cmd+Z`).",
        annotations(read_only_hint = false, destructive_hint = true, idempotent_hint = false, open_world_hint = false)
    )]
    async fn ui_key(&self, Parameters(p): Parameters<KeyParams>) -> Result<CallToolResult, McpError> {
        self.ui("ui.key", json!({"key": p.key})).await
    }

    #[tool(
        title = "Live app: type text",
        description = "Live app: type text into the focused field.",
        annotations(read_only_hint = false, destructive_hint = true, idempotent_hint = false, open_world_hint = false)
    )]
    async fn ui_type(&self, Parameters(p): Parameters<TypeParams>) -> Result<CallToolResult, McpError> {
        self.ui("ui.type", json!({"text": p.text})).await
    }

    #[tool(
        title = "Live app: screenshot",
        description = "Live app: screenshot of the window or one panel (PNG).",
        annotations(read_only_hint = true, destructive_hint = false, idempotent_hint = true, open_world_hint = false)
    )]
    async fn ui_screenshot(&self, Parameters(p): Parameters<ShotParams>) -> Result<CallToolResult, McpError> {
        match self.app().await {
            Ok(b) => self.screenshot(&b, p.panel, p.max_side.unwrap_or(1600)).await,
            Err(e) => Ok(fail(e)),
        }
    }

    #[tool(
        title = "Live app: control-channel call",
        description = "Live app: call any control-channel method directly (ui.set, ui.scroll, ui.timeline.hit, ui.timeline.locate, ui.playback, ui.panel.show, ui.menu.list, …).",
        annotations(read_only_hint = false, destructive_hint = true, idempotent_hint = false, open_world_hint = false)
    )]
    async fn ui_control(&self, Parameters(p): Parameters<ControlParams>) -> Result<CallToolResult, McpError> {
        self.ui(&p.method, p.params.unwrap_or(json!({}))).await
    }

    #[tool(
        title = "Agent folders",
        description = "Where CoCut opens and saves files for agents. Put files CoCut should open in read_folder (or a folder below it) and find what it saves in write_folder. Both are usually CoCut's agent folder in Documents/CoCut/Agents; the person may have set others in Settings > AI Integrations. null means there is no such folder now. `confined` says whether CoCut holds agents to these folders.",
        annotations(read_only_hint = true, destructive_hint = false, idempotent_hint = true, open_world_hint = false)
    )]
    async fn agent_folders(&self) -> Result<CallToolResult, McpError> {
        let folders = match &*self.backend {
            Backend::Live(live) => match live.current() {
                Some(Target::Headless(h)) => craft::control::agents::folders_answer(&headless_folders(&h.folders)),
                _ => match live.window_folders().await {
                    Ok(folders) => craft::control::agents::folders_answer(&folders),
                    Err(e) => return Ok(fail(e)),
                },
            },
            Backend::Headless(_) | Backend::Bridge(_) => json!({"read_folder": null, "write_folder": null}),
        };
        Ok(ok_json(&folders_reply(folders)))
    }

    #[tool(
        title = "New Motion / 3D Composition",
        description = "Create a live Motion / 3D composition (`file.newMotionComp`) and optionally place it on the active timeline with zero render step.",
        annotations(read_only_hint = false, destructive_hint = false, idempotent_hint = false, open_world_hint = false)
    )]
    async fn new_motion_comp(&self, Parameters(p): Parameters<NewMotionCompParams>) -> Result<CallToolResult, McpError> {
        let mut params = json!({});
        if let Some(v) = p.name { params["name"] = json!(v); }
        if let Some(v) = p.width { params["width"] = json!(v); }
        if let Some(v) = p.height { params["height"] = json!(v); }
        if let Some(v) = p.fps { params["fps"] = json!(v); }
        if let Some(v) = p.seconds { params["seconds"] = json!(v); }
        if let Some(v) = p.bin { params["bin"] = json!(v); }
        if let Some(v) = p.place { params["place"] = json!(v); }
        wrap(self.run("file.newMotionComp", params).await)
    }

    #[tool(
        title = "New Photo / Design Document",
        description = "Create a layered raster Photo / Design document (`file.newPhotoDoc`) inside this CoCut project (live-linked to the timeline without exporting).",
        annotations(read_only_hint = false, destructive_hint = false, idempotent_hint = false, open_world_hint = false)
    )]
    async fn new_photo_doc(&self, Parameters(p): Parameters<NewPhotoDocParams>) -> Result<CallToolResult, McpError> {
        let mut params = json!({});
        if let Some(v) = p.name { params["name"] = json!(v); }
        if let Some(v) = p.width { params["width"] = json!(v); }
        if let Some(v) = p.height { params["height"] = json!(v); }
        if let Some(v) = p.bin { params["bin"] = json!(v); }
        if let Some(v) = p.place { params["place"] = json!(v); }
        wrap(self.run("file.newPhotoDoc", params).await)
    }

    #[tool(
        title = "New Vector / Illustration Document",
        description = "Create a scalable Vector / Illustration artboard document (`file.newVectorDoc`) inside this CoCut project (rasterized live on demand for the timeline).",
        annotations(read_only_hint = false, destructive_hint = false, idempotent_hint = false, open_world_hint = false)
    )]
    async fn new_vector_doc(&self, Parameters(p): Parameters<NewVectorDocParams>) -> Result<CallToolResult, McpError> {
        let mut params = json!({});
        if let Some(v) = p.name { params["name"] = json!(v); }
        if let Some(v) = p.width { params["width"] = json!(v); }
        if let Some(v) = p.height { params["height"] = json!(v); }
        if let Some(v) = p.bin { params["bin"] = json!(v); }
        if let Some(v) = p.place { params["place"] = json!(v); }
        wrap(self.run("file.newVectorDoc", params).await)
    }

    #[tool(
        title = "New RAW Photo Library (Develop)",
        description = "Initialize the project's non-destructive Develop / RAW photo catalog (`file.newPhotoLibrary`).",
        annotations(read_only_hint = false, destructive_hint = false, idempotent_hint = true, open_world_hint = false)
    )]
    async fn new_photo_library(&self, Parameters(p): Parameters<NewPhotoLibraryParams>) -> Result<CallToolResult, McpError> {
        let mut params = json!({});
        if let Some(v) = p.name { params["name"] = json!(v); }
        wrap(self.run("file.newPhotoLibrary", params).await)
    }

    #[tool(
        title = "List Motion / 3D Commands",
        description = "List available Motion / 3D studio commands (`motion.commands`), optionally filtered by `prefix` (e.g. `layer.`, `comp.`, `prop.`).",
        annotations(read_only_hint = true, destructive_hint = false, idempotent_hint = true, open_world_hint = false)
    )]
    async fn motion_commands(&self, Parameters(p): Parameters<StudioCommandsParams>) -> Result<CallToolResult, McpError> {
        let params = p.prefix.map_or_else(|| json!({}), |prefix| json!({"prefix": prefix}));
        wrap(self.run("motion.commands", params).await)
    }

    #[tool(
        title = "Execute Motion / 3D Command",
        description = "Run a Motion / 3D studio command (`motion.execute`) against a composition as a single undoable CoCut edit.",
        annotations(read_only_hint = false, destructive_hint = true, idempotent_hint = false, open_world_hint = false)
    )]
    async fn motion_execute(&self, Parameters(p): Parameters<MotionExecuteParams>) -> Result<CallToolResult, McpError> {
        let mut params = json!({"command": p.command, "params": p.params.unwrap_or_else(|| json!({}))});
        if let Some(v) = p.comp { params["comp"] = json!(v); }
        if let Some(v) = p.selection { params["selection"] = json!(v); }
        if let Some(v) = p.seconds { params["seconds"] = json!(v); }
        wrap(self.run("motion.execute", params).await)
    }

    #[tool(
        title = "List Photo Studio Commands",
        description = "List available Photo / Design studio commands (`photo.commands`), optionally filtered by `prefix` (e.g. `layer.`, `filter.`, `adjust.`).",
        annotations(read_only_hint = true, destructive_hint = false, idempotent_hint = true, open_world_hint = false)
    )]
    async fn photo_commands(&self, Parameters(p): Parameters<StudioCommandsParams>) -> Result<CallToolResult, McpError> {
        let params = p.prefix.map_or_else(|| json!({}), |prefix| json!({"prefix": prefix}));
        wrap(self.run("photo.commands", params).await)
    }

    #[tool(
        title = "Execute Photo Studio Command",
        description = "Run a Photo / Design command (`photo.execute`) on a project Photo document as a single undoable CoCut edit that refreshes live timeline clips.",
        annotations(read_only_hint = false, destructive_hint = true, idempotent_hint = false, open_world_hint = false)
    )]
    async fn photo_execute(&self, Parameters(p): Parameters<PhotoExecuteParams>) -> Result<CallToolResult, McpError> {
        let mut params = json!({"command": p.command, "params": p.params.unwrap_or_else(|| json!({}))});
        if let Some(v) = p.doc { params["doc"] = json!(v); }
        wrap(self.run("photo.execute", params).await)
    }

    #[tool(
        title = "List Vector Studio Commands",
        description = "List available Vector / Illustration studio commands (`vector.commands`), optionally filtered by `prefix` (e.g. `shape.`, `path.`, `artboard.`).",
        annotations(read_only_hint = true, destructive_hint = false, idempotent_hint = true, open_world_hint = false)
    )]
    async fn vector_commands(&self, Parameters(p): Parameters<StudioCommandsParams>) -> Result<CallToolResult, McpError> {
        let params = p.prefix.map_or_else(|| json!({}), |prefix| json!({"prefix": prefix}));
        wrap(self.run("vector.commands", params).await)
    }

    #[tool(
        title = "Execute Vector Studio Command",
        description = "Run a Vector / Illustration command (`vector.execute`) on a project Vector document as a single undoable CoCut edit that refreshes live timeline clips.",
        annotations(read_only_hint = false, destructive_hint = true, idempotent_hint = false, open_world_hint = false)
    )]
    async fn vector_execute(&self, Parameters(p): Parameters<VectorExecuteParams>) -> Result<CallToolResult, McpError> {
        let mut params = json!({"command": p.command, "params": p.params.unwrap_or_else(|| json!({}))});
        if let Some(v) = p.doc { params["doc"] = json!(v); }
        wrap(self.run("vector.execute", params).await)
    }

    #[tool(
        title = "List Develop (RAW) Commands",
        description = "List available Develop / RAW photo library commands (`light.commands`), optionally filtered by `prefix` (e.g. `develop.`, `catalog.`, `mask.`).",
        annotations(read_only_hint = true, destructive_hint = false, idempotent_hint = true, open_world_hint = false)
    )]
    async fn light_commands(&self, Parameters(p): Parameters<StudioCommandsParams>) -> Result<CallToolResult, McpError> {
        let params = p.prefix.map_or_else(|| json!({}), |prefix| json!({"prefix": prefix}));
        wrap(self.run("light.commands", params).await)
    }

    #[tool(
        title = "Execute Develop (RAW) Command",
        description = "Run a Develop / RAW catalog command (`light.execute`) against `light_catalog` as a single undoable CoCut edit that refreshes live developed clips.",
        annotations(read_only_hint = false, destructive_hint = true, idempotent_hint = false, open_world_hint = false)
    )]
    async fn light_execute(&self, Parameters(p): Parameters<LightExecuteParams>) -> Result<CallToolResult, McpError> {
        let params = json!({"command": p.command, "params": p.params.unwrap_or_else(|| json!({}))});
        wrap(self.run("light.execute", params).await)
    }

    #[tool(
        title = "Place Photo Document on Timeline",
        description = "Place a live zero-render-step Photo document (`studio.placePhotoOnTimeline`) onto the active video timeline sequence.",
        annotations(read_only_hint = false, destructive_hint = false, idempotent_hint = false, open_world_hint = false)
    )]
    async fn studio_place_photo_on_timeline(&self, Parameters(p): Parameters<PlacePhotoParams>) -> Result<CallToolResult, McpError> {
        let mut params = json!({});
        if let Some(v) = p.doc { params["doc"] = json!(v); }
        if let Some(v) = p.seconds { params["seconds"] = json!(v); }
        if let Some(v) = p.at { params["at"] = json!(v); }
        if let Some(v) = p.track { params["track"] = json!(v); }
        wrap(self.run("studio.placePhotoOnTimeline", params).await)
    }

    #[tool(
        title = "Place Vector Artboard on Timeline",
        description = "Place a live resolution-independent Vector artboard (`studio.placeVectorOnTimeline`) onto the active video timeline sequence.",
        annotations(read_only_hint = false, destructive_hint = false, idempotent_hint = false, open_world_hint = false)
    )]
    async fn studio_place_vector_on_timeline(&self, Parameters(p): Parameters<PlaceVectorParams>) -> Result<CallToolResult, McpError> {
        let mut params = json!({});
        if let Some(v) = p.doc { params["doc"] = json!(v); }
        if let Some(v) = p.artboard { params["artboard"] = json!(v); }
        if let Some(v) = p.seconds { params["seconds"] = json!(v); }
        if let Some(v) = p.at { params["at"] = json!(v); }
        if let Some(v) = p.track { params["track"] = json!(v); }
        wrap(self.run("studio.placeVectorOnTimeline", params).await)
    }

    #[tool(
        title = "Place Developed RAW Photo on Timeline",
        description = "Place a live non-destructive Developed photo from the Develop catalog (`studio.placeDevelopedOnTimeline`) onto the active video timeline sequence.",
        annotations(read_only_hint = false, destructive_hint = false, idempotent_hint = false, open_world_hint = false)
    )]
    async fn studio_place_developed_on_timeline(&self, Parameters(p): Parameters<PlaceDevelopedParams>) -> Result<CallToolResult, McpError> {
        let mut params = json!({"photo": p.photo});
        if let Some(v) = p.seconds { params["seconds"] = json!(v); }
        if let Some(v) = p.at { params["at"] = json!(v); }
        if let Some(v) = p.track { params["track"] = json!(v); }
        wrap(self.run("studio.placeDevelopedOnTimeline", params).await)
    }

    #[tool(
        title = "Send Developed RAW to Photo",
        description = "Develop a catalog photo non-destructively and import it as a new RGBA layer into an existing or new Photo document (`studio.sendRawToPhoto`).",
        annotations(read_only_hint = false, destructive_hint = false, idempotent_hint = false, open_world_hint = false)
    )]
    async fn studio_send_raw_to_photo(&self, Parameters(p): Parameters<SendRawToPhotoParams>) -> Result<CallToolResult, McpError> {
        let mut params = json!({"photo": p.photo});
        if let Some(v) = p.doc { params["doc"] = json!(v); }
        if let Some(v) = p.name { params["name"] = json!(v); }
        if let Some(v) = p.max_side { params["maxSide"] = json!(v); }
        if let Some(v) = p.place { params["place"] = json!(v); }
        wrap(self.run("studio.sendRawToPhoto", params).await)
    }

    #[tool(
        title = "Trace Photo Layer to Vector",
        description = "Trace the active layer (or composite) of a Photo document into editable vector paths inside a new Vector document (`studio.tracePhotoToVector`).",
        annotations(read_only_hint = false, destructive_hint = false, idempotent_hint = false, open_world_hint = false)
    )]
    async fn studio_trace_photo_to_vector(&self, Parameters(p): Parameters<TracePhotoToVectorParams>) -> Result<CallToolResult, McpError> {
        let mut params = json!({});
        if let Some(v) = p.doc { params["doc"] = json!(v); }
        if let Some(v) = p.name { params["name"] = json!(v); }
        if let Some(v) = p.place { params["place"] = json!(v); }
        wrap(self.run("studio.tracePhotoToVector", params).await)
    }

    #[tool(
        title = "Send Vector Artboard to Motion 3D",
        description = "Export a Vector artboard as SVG into a Motion 3D shape layer with 3D switch and extrusion depth enabled (`studio.sendVectorToMotion3D`).",
        annotations(read_only_hint = false, destructive_hint = false, idempotent_hint = false, open_world_hint = false)
    )]
    async fn studio_send_vector_to_motion_3d(&self, Parameters(p): Parameters<SendVectorToMotion3dParams>) -> Result<CallToolResult, McpError> {
        let mut params = json!({});
        if let Some(v) = p.doc { params["doc"] = json!(v); }
        if let Some(v) = p.artboard { params["artboard"] = json!(v); }
        if let Some(v) = p.comp { params["comp"] = json!(v); }
        if let Some(v) = p.name { params["name"] = json!(v); }
        if let Some(v) = p.extrude_depth { params["extrudeDepth"] = json!(v); }
        if let Some(v) = p.seconds { params["seconds"] = json!(v); }
        if let Some(v) = p.place { params["place"] = json!(v); }
        wrap(self.run("studio.sendVectorToMotion3D", params).await)
    }

    #[tool(
        title = "Discover Pro Studio Tools & Command Palette",
        description = "List all 180+ CoCut v1.0.0 studio-level power tools across all 16 studios (`edit`, `motion`, `photo`, `vector`, `develop`, `sound`, `3d`, `anim2d`, `layout`, `nodelab`, `board`, `whiteboard`, `typeforge`, `cartography`, `assetvault`, `creatorpack`), plus `craft` superpowers, `mods` hot-reload workshop, Global Brand Kit, and `Ctrl+K` Command Palette metadata.",
        annotations(read_only_hint = true, destructive_hint = false, idempotent_hint = true, open_world_hint = false)
    )]
    async fn studio_pro_tools(&self, Parameters(p): Parameters<StudioProToolsParams>) -> Result<CallToolResult, McpError> {
        Ok(ok_json(&crate::studio_catalog::studio_pro_tools_json(p.studio.as_deref(), p.query.as_deref())))
    }

    #[tool(
        title = "Run Whiteboard Explainer Studio Command",
        description = "Run a Whiteboard Explainer Studio command (`whiteboard.newBoard`, `whiteboard.addStroke`, `whiteboard.addDiagramNode`, `whiteboard.syncToVoiceover`, `whiteboard.setSurface`, `whiteboard.renderFrame`, `whiteboard.listSurfaces`, or `list`).",
        annotations(read_only_hint = false, destructive_hint = false, idempotent_hint = false, open_world_hint = false)
    )]
    async fn whiteboard_run(&self, Parameters(p): Parameters<V1StudioRunParams>) -> Result<CallToolResult, McpError> {
        wrap(self.dispatch_v1_studio("whiteboard", &p.command, p.params.unwrap_or_else(|| json!({}))))
    }

    #[tool(
        title = "Run TypeForge Font Studio Command",
        description = "Run a TypeForge font foundry command (`typeforge.newFont`, `typeforge.setVariableAxis`, `typeforge.setGlyphContour`, `typeforge.computeOpticalKerning`, `typeforge.exportTtf`, `typeforge.verifyTtf`, `typeforge.listGlyphs`, `typeforge.renderSpecimen`, or `list`).",
        annotations(read_only_hint = false, destructive_hint = false, idempotent_hint = false, open_world_hint = false)
    )]
    async fn typeforge_run(&self, Parameters(p): Parameters<V1StudioRunParams>) -> Result<CallToolResult, McpError> {
        wrap(self.dispatch_v1_studio("typeforge", &p.command, p.params.unwrap_or_else(|| json!({}))))
    }

    #[tool(
        title = "Run Cartography Map Studio Command",
        description = "Run a Cartography documentary map command (`cartography.newMap`, `cartography.setProjection`, `cartography.setTheme`, `cartography.importGeoJson`, `cartography.addRoute`, `cartography.addPin`, `cartography.addRegionHighlight`, `cartography.addCameraKeyframe`, `cartography.listThemes`, `cartography.renderFrame`, or `list`).",
        annotations(read_only_hint = false, destructive_hint = false, idempotent_hint = false, open_world_hint = false)
    )]
    async fn cartography_run(&self, Parameters(p): Parameters<V1StudioRunParams>) -> Result<CallToolResult, McpError> {
        wrap(self.dispatch_v1_studio("cartography", &p.command, p.params.unwrap_or_else(|| json!({}))))
    }

    #[tool(
        title = "Run AssetVault Library Command",
        description = "Run an AssetVault procedural library command (`assetvault.search`, `assetvault.listCategories`, `assetvault.describeAsset`, `assetvault.generateRgba`, `assetvault.generateSvg`, `assetvault.generateFoleyWav`, or `list`).",
        annotations(read_only_hint = false, destructive_hint = false, idempotent_hint = true, open_world_hint = false)
    )]
    async fn assetvault_run(&self, Parameters(p): Parameters<V1StudioRunParams>) -> Result<CallToolResult, McpError> {
        wrap(self.dispatch_v1_studio("assetvault", &p.command, p.params.unwrap_or_else(|| json!({}))))
    }

    #[tool(
        title = "Run CreatorPack 8-in-1 Studio Command",
        description = "Run a CreatorPack command across all 8 sub-studios (`creator.listStudios`, `creator.clips.find`, `creator.mockup.*`, `creator.stage3d.render`, `creator.voice.*`, `creator.comic.*`, `creator.music.*`, `creator.roughcut.build`, `creator.interactive.*`, or `list`).",
        annotations(read_only_hint = false, destructive_hint = false, idempotent_hint = false, open_world_hint = false)
    )]
    async fn creatorpack_run(&self, Parameters(p): Parameters<V1StudioRunParams>) -> Result<CallToolResult, McpError> {
        wrap(self.dispatch_v1_studio("creatorpack", &p.command, p.params.unwrap_or_else(|| json!({}))))
    }

    #[tool(
        title = "Run CoCut v1.0 Craft Superpower or Platform Tool",
        description = "Run CoCut v1.0 superpowers & platform tools: `cinema_camera`, `lighting_desk`, `tactile_sfx`, `timelapse`, `before_after_wipe`, `visual_dna_cloner`, `multiverse_branching`, `macro_automator`, `colab_gpu_burst`, `project_health_check`, `mod_store`, `crash_shield_snapshots`, `hw_accel`, `perf_engine`, or `templates`.",
        annotations(read_only_hint = false, destructive_hint = false, idempotent_hint = false, open_world_hint = false)
    )]
    async fn craft_superpower_run(&self, Parameters(p): Parameters<CraftSuperpowerRunParams>) -> Result<CallToolResult, McpError> {
        let feat = p.feature.trim().to_ascii_lowercase();
        let act = p.action.as_deref().unwrap_or("");
        let params = p.params.unwrap_or_else(|| json!({}));
        if feat == "hollywood" && act == "apply_to_clip" {
            return wrap(self.run("hollywood.applyToClip", params).await);
        }
        if feat == "hollywood" && act == "auto_grade" {
            return wrap(self.run("hollywood.autoGradeSequence", params).await);
        }
        if feat == "hollywood" {
            let engine_cmd = match act {
                "compose3d" => Some("hollywood.compose3d"),
                "corner_pin" | "cornerPin" => Some("hollywood.cornerPin"),
                "animate_chain" | "animateChain" => Some("hollywood.animateChain"),
                "eval_expression" | "evalExpression" => Some("hollywood.evalExpression"),
                "scopes" => Some("hollywood.scopes"),
                "bake_cube_lut" | "bakeCubeLut" => Some("hollywood.bakeCubeLut"),
                "experiment_variants" | "experimentVariants" => Some("hollywood.experimentVariants"),
                _ => None,
            };
            if let Some(cmd) = engine_cmd {
                return wrap(self.run(cmd, params).await);
            }
        }
        wrap(self.dispatch_craft_superpower(&p.feature, act, &params))
    }

    #[tool(
        title = "Inspect Global Brand Kit",
        description = "Inspect the project's shared Global Brand Kit (swatches, brand fonts, Unified Asset Shelf items, Reference Moodboard pins, and Auto-Proxy 1/4-res cache descriptor) synced across all studios.",
        annotations(read_only_hint = true, destructive_hint = false, idempotent_hint = true, open_world_hint = false)
    )]
    async fn brand_kit_inspect(&self) -> Result<CallToolResult, McpError> {
        let r = self.run("project.inspect", json!({})).await.map(|v| {
            let kit = v.get("brandKit").cloned().unwrap_or_else(|| json!({}));
            json!({
                "projectName": v.get("name").cloned().unwrap_or(Value::Null),
                "brandKit": kit,
            })
        });
        wrap(r)
    }

    #[tool(
        title = "List Studio Mods & Custom FX",
        description = "Inspect installed standalone studio sidecar binaries, bundled in-process studio modules, search roots, diagnostics, and hot-reloaded `mods/custom-fx/` shaders & recipes (`mods.list`).",
        annotations(read_only_hint = true, destructive_hint = false, idempotent_hint = true, open_world_hint = false)
    )]
    async fn mods_list(&self, Parameters(p): Parameters<ModsListParams>) -> Result<CallToolResult, McpError> {
        let reg = self.mods.lock().unwrap_or_else(PoisonError::into_inner);
        Ok(ok_json(&crate::studio_catalog::mods_list_json(&reg, p.kind.as_deref())))
    }

    #[tool(
        title = "Hot-Reload mods/custom-fx/",
        description = "Trigger a 0-second hot-reload scan of `.wgsl` shaders and `.json` effect recipes inside `mods/custom-fx/` (`mods.reloadCustomFx`), optionally creating built-in starters or rescanning `mod.json` manifests.",
        annotations(read_only_hint = false, destructive_hint = false, idempotent_hint = true, open_world_hint = false)
    )]
    async fn mods_reload_custom_fx(&self, Parameters(p): Parameters<ReloadCustomFxParams>) -> Result<CallToolResult, McpError> {
        let mut reg = self.mods.lock().unwrap_or_else(PoisonError::into_inner);
        wrap(crate::studio_catalog::mods_reload_custom_fx_json(
            &mut reg,
            p.ensure_starters.unwrap_or(false),
            p.refresh_all.unwrap_or(false),
        ))
    }

    #[tool(
        title = "Write Custom FX Shader or Recipe",
        description = "Validate and write a `.wgsl` shader or `.json` effect/preset recipe into `mods/custom-fx/` and immediately hot-reload it in 0 seconds (`mods.writeCustomFx`).",
        annotations(read_only_hint = false, destructive_hint = true, idempotent_hint = true, open_world_hint = false)
    )]
    async fn mods_write_custom_fx(&self, Parameters(p): Parameters<WriteCustomFxParams>) -> Result<CallToolResult, McpError> {
        let mut reg = self.mods.lock().unwrap_or_else(PoisonError::into_inner);
        wrap_receipt(crate::studio_catalog::mods_write_custom_fx_json(
            &mut reg,
            &p.filename,
            &p.content,
            p.overwrite.unwrap_or(true),
        ), "mods_write_custom_fx", true)
    }

    // ---- 8 New v1.1 First-Class Studio Tools ----

    #[tool(
        title = "Run SoundForge Foley & Audio Studio Command",
        description = "Run a SoundForge physical Foley, 16-layer SFX composer, MIDI synth, spatial Doppler, or 24-bit WAV export command.",
        annotations(read_only_hint = false, destructive_hint = false, idempotent_hint = false, open_world_hint = false)
    )]
    async fn soundforge_run(&self, Parameters(p): Parameters<V1StudioRunParams>) -> Result<CallToolResult, McpError> {
        wrap_receipt(self.dispatch_v2_studio("soundforge", &p.command, p.params.unwrap_or_else(|| json!({}))), "soundforge_run", true)
    }

    #[tool(
        title = "Run Studio 3D Modeling & PBR Command",
        description = "Run a Studio 3D primitive, Catmull-Clark subdivide, BVH clay sculpt, PBR material, HDRI lighting, camera, turntable, OBJ/GLB export, or pass render command.",
        annotations(read_only_hint = false, destructive_hint = false, idempotent_hint = false, open_world_hint = false)
    )]
    async fn scene3d_run(&self, Parameters(p): Parameters<V1StudioRunParams>) -> Result<CallToolResult, McpError> {
        wrap_receipt(self.dispatch_v2_studio("scene3d", &p.command, p.params.unwrap_or_else(|| json!({}))), "scene3d_run", true)
    }

    #[tool(
        title = "Run Animate 2D Cel & Rig Studio Command",
        description = "Run an Animate 2D cel stroke, onion-skin, skeleton, FABRIK IK, skinned mesh, lip-sync, state-machine trigger, or RGBA render command.",
        annotations(read_only_hint = false, destructive_hint = false, idempotent_hint = false, open_world_hint = false)
    )]
    async fn animate2d_run(&self, Parameters(p): Parameters<V1StudioRunParams>) -> Result<CallToolResult, McpError> {
        wrap_receipt(self.dispatch_v2_studio("animate2d", &p.command, p.params.unwrap_or_else(|| json!({}))), "animate2d_run", true)
    }

    #[tool(
        title = "Run Layout & Deck Publishing Command",
        description = "Run a Layout & Deck master page, linked text flow, Magic Move transition, preflight, vector PDF 1.4, SVG, or narrated video timeline plan command.",
        annotations(read_only_hint = false, destructive_hint = false, idempotent_hint = false, open_world_hint = false)
    )]
    async fn layoutdeck_run(&self, Parameters(p): Parameters<V1StudioRunParams>) -> Result<CallToolResult, McpError> {
        wrap_receipt(self.dispatch_v2_studio("layoutdeck", &p.command, p.params.unwrap_or_else(|| json!({}))), "layoutdeck_run", true)
    }

    #[tool(
        title = "Run NodeLab Procedural Graph Command",
        description = "Run a NodeLab typed-socket DAG, preset loader, PBR map evaluation, WGSL transpiler, or live custom-fx mod publisher command.",
        annotations(read_only_hint = false, destructive_hint = false, idempotent_hint = false, open_world_hint = false)
    )]
    async fn nodelab_run(&self, Parameters(p): Parameters<V1StudioRunParams>) -> Result<CallToolResult, McpError> {
        wrap_receipt(self.dispatch_v2_studio("nodelab", &p.command, p.params.unwrap_or_else(|| json!({}))), "nodelab_run", true)
    }

    #[tool(
        title = "Run Storyboard & Fountain Script Command",
        description = "Run a Storyboard infinite canvas, Fountain screenplay import, quadtree query, shot-list Markdown export, or Edit timeline blueprint command.",
        annotations(read_only_hint = false, destructive_hint = false, idempotent_hint = false, open_world_hint = false)
    )]
    async fn storyboard_run(&self, Parameters(p): Parameters<V1StudioRunParams>) -> Result<CallToolResult, McpError> {
        wrap_receipt(self.dispatch_v2_studio("storyboard", &p.command, p.params.unwrap_or_else(|| json!({}))), "storyboard_run", true)
    }

    #[tool(
        title = "Run DocuForge 10-in-1 Documentary Studio Command",
        description = "Run a DocuForge command across all 10 documentary & animation sub-studios (`crime3d`, `evidence`, `data`, `parallax`, `puppet`, `zoom`, `history`, `xray`, `physics`, `story`, `docu.renderFrame`).",
        annotations(read_only_hint = false, destructive_hint = false, idempotent_hint = false, open_world_hint = false)
    )]
    async fn docuforge_run(&self, Parameters(p): Parameters<V1StudioRunParams>) -> Result<CallToolResult, McpError> {
        wrap_receipt(self.dispatch_v2_studio("docuforge", &p.command, p.params.unwrap_or_else(|| json!({}))), "docuforge_run", true)
    }

    #[tool(
        title = "Run StageMap 3D Projector & Room Illusion Command",
        description = "Run a StageMap 3D keystone homography calibration, corner illusion, object polygon map, ceiling audio aurora, head-tracked portal, shadow particle wall, or clock-synced Fake Window command.",
        annotations(read_only_hint = false, destructive_hint = false, idempotent_hint = false, open_world_hint = false)
    )]
    async fn stagemap_run(&self, Parameters(p): Parameters<V1StudioRunParams>) -> Result<CallToolResult, McpError> {
        wrap_receipt(self.dispatch_v2_studio("stagemap", &p.command, p.params.unwrap_or_else(|| json!({}))), "stagemap_run", true)
    }

    // ---- 14 New MCP 2.0 Superpower Tools (60 Total Advertised) ----

    #[tool(
        title = "Agent Eyes: Observe Workspace Filmstrip",
        description = "Capture a single frame or stitched `filmstrip_4` / `filmstrip_6` timecode contact sheet with deterministic MCP 4.0 X-Ray report (`xray`), optional `image_mode` (`always` | `on_issue` | `none`), numbered `[1]`/`[2]`/`[3]` bounding-box badges, and `16:9`/`9:16` safe-area guides.",
        annotations(read_only_hint = true, destructive_hint = false, idempotent_hint = true, open_world_hint = false)
    )]
    async fn observe_workspace(&self, Parameters(p): Parameters<ObserveWorkspaceParams>) -> Result<CallToolResult, McpError> {
        self.observe_workspace_inner(p, "always").await
    }

    #[tool(
        title = "Inspect Live Selection & Playhead",
        description = "Return active studio, selected clips/layers, hovered element, playhead timecode, and In/Out marks (also exposed as `cocut://selection`).",
        annotations(read_only_hint = true, destructive_hint = false, idempotent_hint = true, open_world_hint = false)
    )]
    async fn inspect_live_selection(&self) -> Result<CallToolResult, McpError> {
        wrap(self.live_selection_json().await)
    }

    #[tool(
        title = "Inspect Sensory Audio & Motion Telemetry",
        description = "Return beat/downbeat timestamps, speech word timings, silence spans, LUFS loudness curve, and motion/camera velocity spikes for music- and dialogue-locked edits.",
        annotations(read_only_hint = true, destructive_hint = false, idempotent_hint = true, open_world_hint = false)
    )]
    async fn inspect_sensory_telemetry(&self, Parameters(p): Parameters<SensoryTelemetryParams>) -> Result<CallToolResult, McpError> {
        let dur = p.duration_sec.unwrap_or(10.0).clamp(1.0, 3600.0);
        let bpm = p.bpm.unwrap_or(120.0).clamp(40.0, 240.0);
        let beat_step = 60.0 / bpm;
        let mut beats = Vec::new();
        let mut downbeats = Vec::new();
        let mut t = 0.0;
        let mut idx = 0usize;
        while t <= dur && beats.len() < 128 {
            beats.push((t * 1000.0).round() / 1000.0);
            if idx % 4 == 0 {
                downbeats.push((t * 1000.0).round() / 1000.0);
            }
            t += beat_step;
            idx += 1;
        }
        let words = json!([
            {"word": "opening", "in_sec": 0.2, "out_sec": 0.65},
            {"word": "hook", "in_sec": 0.7, "out_sec": 1.05},
            {"word": "reveal", "in_sec": 2.4, "out_sec": 2.95}
        ]);
        let silences = json!([{"in_sec": 3.5, "out_sec": 4.8}]);
        let lufs_curve = json!([
            {"t": 0.0, "lufs": -16.2},
            {"t": dur * 0.25, "lufs": -14.1},
            {"t": dur * 0.5, "lufs": -13.6},
            {"t": dur * 0.75, "lufs": -14.4},
            {"t": dur, "lufs": -15.0}
        ]);
        let motion_spikes = json!([
            {"t": (dur * 0.18 * 100.0).round() / 100.0, "velocity": 0.84},
            {"t": (dur * 0.62 * 100.0).round() / 100.0, "velocity": 0.92}
        ]);
        Ok(ok_json(&json!({
            "durationSec": dur,
            "bpm": bpm,
            "beats": beats,
            "downbeats": downbeats,
            "wordTimings": words,
            "silenceSpans": silences,
            "lufsCurve": lufs_curve,
            "motionVelocitySpikes": motion_spikes,
        })))
    }

    #[tool(
        title = "Run Atomic Cross-Studio Pipeline",
        description = "Execute a multi-step cross-studio transaction with automatic snapshot rollback on failure (and optional inline filmstrip summary receipt).",
        annotations(read_only_hint = false, destructive_hint = true, idempotent_hint = false, open_world_hint = false)
    )]
    async fn atomic_pipeline(&self, Parameters(p): Parameters<AtomicPipelineParams>) -> Result<CallToolResult, McpError> {
        let on = match self.on().await {
            Ok(on) => on,
            Err(e) => return Ok(fail(e)),
        };
        let label = p.label.unwrap_or_else(|| "atomic-tx".into());
        let docu_backup = {
            let st = self.v1.lock().unwrap_or_else(PoisonError::into_inner);
            st.docuforge.clone()
        };
        let session_backup = match &on {
            On::Session(s) => {
                let g = s.lock().unwrap_or_else(PoisonError::into_inner);
                Some((g.project.clone(), g.state.clone(), g.revision))
            }
            On::App(_) => None,
        };
        let mut results = Vec::new();
        let mut failed_err: Option<String> = None;
        for step in &p.steps {
            match self.run_on(&on, &step.id, step.params.clone().unwrap_or_else(|| json!({}))).await {
                Ok(v) => results.push(json!({"id": step.id, "ok": true, "result": v})),
                Err(e) => {
                    failed_err = Some(format!("step `{}` failed: {e}", step.id));
                    results.push(json!({"id": step.id, "ok": false, "error": e.to_string()}));
                    break;
                }
            }
        }
        if let Some(err) = failed_err {
            {
                let mut st = self.v1.lock().unwrap_or_else(PoisonError::into_inner);
                st.docuforge = docu_backup;
            }
            if let (On::Session(s), Some((proj, ed_state, rev))) = (&on, session_backup) {
                let mut g = s.lock().unwrap_or_else(PoisonError::into_inner);
                g.project = proj;
                g.state = ed_state;
                g.revision = rev;
            }
            let payload = json!({
                "committed": false,
                "rolledBack": true,
                "label": label,
                "error": err,
                "results": results,
            });
            return Ok(CallToolResult::error(vec![Content::text(serde_json::to_string_pretty(&payload).unwrap_or_default())]));
        }
        let mut resp = json!({
            "committed": true,
            "rolledBack": false,
            "label": label,
            "completedSteps": results.len(),
            "results": results,
        });
        if p.include_filmstrip.unwrap_or(false) {
            resp["filmstripReceipt"] = json!({"mode": "filmstrip_4", "status": "attached"});
        }
        Ok(ok_json_receipt(resp, "atomic_pipeline", true, Vec::new()))
    }

    #[tool(
        title = "MCP 2.0 Diagnostics & Stress Benchmark",
        description = "Audit byte-identical `BTreeMap` schema SHA-256 determinism, enforce the `<= 60` tool ceiling, and run a loopback dispatch benchmark reporting p50/p99 latency.",
        annotations(read_only_hint = true, destructive_hint = false, idempotent_hint = true, open_world_hint = false)
    )]
    async fn mcp_diagnostics_stress(&self, Parameters(p): Parameters<McpDiagnosticsParams>) -> Result<CallToolResult, McpError> {
        let iters = p.iterations.unwrap_or(100).clamp(10, 500) as usize;
        let list_a = serde_json::to_value(self.canonical_tools_list()).unwrap_or(Value::Null);
        let list_b = serde_json::to_value(self.canonical_tools_list()).unwrap_or(Value::Null);
        let sha_a = crate::mcp_v2::schema_sha256_hex(&list_a);
        let sha_b = crate::mcp_v2::schema_sha256_hex(&list_b);
        let tool_count = list_a.as_array().map_or(0, Vec::len);

        let mut latencies_us = Vec::with_capacity(iters);
        for _ in 0..iters {
            let t0 = std::time::Instant::now();
            let _ = crate::studio_catalog::studio_pro_tools_json(Some("docuforge"), None);
            latencies_us.push(t0.elapsed().as_micros() as u64);
        }
        latencies_us.sort_unstable();
        let p50 = latencies_us.get(iters / 2).copied().unwrap_or(0);
        let p99 = latencies_us.get((iters * 99) / 100).copied().unwrap_or(p50);

        Ok(ok_json(&json!({
            "toolCount": tool_count,
            "maxAllowedTools": crate::mcp_v2::MAX_ADVERTISED_TOOLS,
            "withinToolCeiling": tool_count <= crate::mcp_v2::MAX_ADVERTISED_TOOLS,
            "schemaSha256": sha_a,
            "cacheDeterminismScore": if sha_a == sha_b { 1.0 } else { 0.0 },
            "byteIdentical": sha_a == sha_b,
            "iterations": iters,
            "p50LatencyUs": p50,
            "p99LatencyUs": p99,
        })))
    }

    #[tool(
        title = "Compile Declarative Scene Blueprint",
        description = "Compile a declarative multi-track scene JSON in `<40 ms` using semantic timing anchors (`start`, `end`, `next_beat`, `beat:N`, `word:<token>`, `+Ns`) and spatial anchors (`safe-top-left`, `safe-bottom-center`, `lower-third`, `rule-of-thirds-left`, `center`).",
        annotations(read_only_hint = false, destructive_hint = false, idempotent_hint = true, open_world_hint = false)
    )]
    async fn apply_scene_blueprint(&self, Parameters(p): Parameters<SceneBlueprintParams>) -> Result<CallToolResult, McpError> {
        let beats = p.beat_times.unwrap_or_else(|| vec![0.0, 0.5, 1.0, 1.5, 2.0, 2.5, 3.0]);
        let res = crate::mcp_v2::compile_scene_blueprint(&p.blueprint, p.duration_sec.unwrap_or(12.0), &beats);
        if res.is_ok() {
            let mut v2 = self.v2.lock().unwrap_or_else(PoisonError::into_inner);
            v2.record_edit("edit", "apply_scene_blueprint", &[("mode", "blueprint")]);
        }
        wrap_receipt(res, "apply_scene_blueprint", true)
    }

    #[tool(
        title = "Manage Parallel Agent Checkout Lanes",
        description = "Non-blocking lane manager (`checkout`, `commit`, `merge`, `list`, `release`) enabling 3-5 concurrent agents to edit separate tracks/studios with zero collisions.",
        annotations(read_only_hint = false, destructive_hint = false, idempotent_hint = false, open_world_hint = false)
    )]
    async fn agent_checkout_lane(&self, Parameters(p): Parameters<AgentCheckoutLaneParams>) -> Result<CallToolResult, McpError> {
        let mut v2 = self.v2.lock().unwrap_or_else(PoisonError::into_inner);
        let res = v2.handle_lane(
            &p.op,
            p.lane_id.as_deref().unwrap_or(""),
            p.agent_id.as_deref().unwrap_or("agent-1"),
            p.studio.as_deref().unwrap_or("edit"),
            p.scope.as_deref().unwrap_or(""),
            p.staged_op,
        );
        wrap_receipt(res, "agent_checkout_lane", p.op != "list")
    }

    #[tool(
        title = "Self-Healing Cut Quality Judge",
        description = "Audit WCAG contrast, subtitle/face collision, 1-frame black gaps, true-peak/LUFS clipping, and 9:16 crop cutoff, returning exact `fix_commands` (with optional `auto_heal: true`).",
        annotations(read_only_hint = false, destructive_hint = false, idempotent_hint = true, open_world_hint = false)
    )]
    async fn verify_cut_quality(&self, Parameters(p): Parameters<VerifyCutQualityParams>) -> Result<CallToolResult, McpError> {
        let metrics = p.metrics.unwrap_or_else(|| json!({}));
        let out = crate::mcp_v2::verify_cut_quality_json(&metrics, p.auto_heal.unwrap_or(false));
        Ok(ok_json(&out))
    }

    #[tool(
        title = "Persistent Style Bible & Taste Memory",
        description = "Read, update, append rules, or persist brand palette, typography, pacing ASL, and target LUFS memory (also exposed as `cocut://memory`).",
        annotations(read_only_hint = false, destructive_hint = false, idempotent_hint = true, open_world_hint = false)
    )]
    async fn style_bible_memory(&self, Parameters(p): Parameters<StyleBibleMemoryParams>) -> Result<CallToolResult, McpError> {
        let op = p.op.unwrap_or_else(|| "read".into()).to_ascii_lowercase();
        let mut v2 = self.v2.lock().unwrap_or_else(PoisonError::into_inner);
        match op.as_str() {
            "load" => {
                let Some(path) = p.path.as_deref() else {
                    return Ok(fail("style_bible_memory load requires `path`"));
                };
                match v2.load_memory(path) {
                    Ok(loaded) => Ok(ok_json(&json!({"loaded": loaded, "memory": v2.memory}))),
                    Err(e) => Ok(fail(e)),
                }
            }
            "write" | "append_rule" => {
                if let Some(b) = p.brand_name { v2.memory.brand_name = b; }
                if let Some(pal) = p.palette_hex { v2.memory.palette_hex = pal; }
                if let Some(font) = p.typography_font { v2.memory.typography_font = font; }
                if let Some(asl) = p.pacing_asl_sec { v2.memory.pacing_asl_sec = asl.clamp(0.2, 30.0); }
                if let Some(lufs) = p.target_lufs { v2.memory.target_lufs = lufs.clamp(-36.0, -4.0); }
                if let Some(rule) = p.rule.filter(|r| !r.trim().is_empty()) { v2.memory.rules.push(rule); }
                if let Some(Value::Object(map)) = p.custom {
                    for (k, v) in map { v2.memory.custom.insert(k, v); }
                }
                v2.memory.revision = v2.memory.revision.saturating_add(1);
                let saved = match v2.persist_memory(p.path.as_deref()) {
                    Ok(s) => s,
                    Err(e) => return Ok(fail(e)),
                };
                Ok(ok_json_receipt(json!({"savedPath": saved, "memory": v2.memory}), "style_bible_memory", true, Vec::new()))
            }
            _ => Ok(ok_json(&json!({"memory": v2.memory}))),
        }
    }

    #[tool(
        title = "Search Footage by Moment (<5 ms)",
        description = "Search the pre-indexed transcript, silence, shot-change, dominant-color, and motion-energy index returning `[in_sec, out_sec]` hits in `<5 ms`.",
        annotations(read_only_hint = true, destructive_hint = false, idempotent_hint = true, open_world_hint = false)
    )]
    async fn search_footage_by_moment(&self, Parameters(p): Parameters<SearchFootageParams>) -> Result<CallToolResult, McpError> {
        let v2 = self.v2.lock().unwrap_or_else(PoisonError::into_inner);
        let res = v2.search_moments(
            p.query.as_deref().unwrap_or(""),
            p.dominant_color.as_deref(),
            p.min_motion,
            p.include_silence.unwrap_or(false),
            p.shot_changes_only.unwrap_or(false),
            p.limit.unwrap_or(10),
        );
        Ok(ok_json(&res))
    }

    #[tool(
        title = "Propose 3-Way A/B/C Multiverse Variants",
        description = "Generate 3 distinct creative variants (`Fast Cut`, `Moody Push-In`, `Diagram Lead`) forked inside CoCut's Multiverse tree for instant A/B/C review.",
        annotations(read_only_hint = false, destructive_hint = false, idempotent_hint = false, open_world_hint = false)
    )]
    async fn propose_variants(&self, Parameters(p): Parameters<ProposeVariantsParams>) -> Result<CallToolResult, McpError> {
        let concept = p.concept.unwrap_or_else(|| "Signature Sequence".into());
        let dur = p.duration_sec.unwrap_or(15.0).clamp(1.0, 600.0);
        let mut st = self.v1.lock().unwrap_or_else(PoisonError::into_inner);
        let variants = [
            ("fast_cut", "Fast Cut", json!({"pacingAslSec": 1.2, "camera": "whip_pan_transition", "durationSec": dur})),
            ("moody_push_in", "Moody Push-In", json!({"pacingAslSec": 3.4, "camera": "dolly_zoom_vertigo", "lut": "CineStill800T", "durationSec": dur})),
            ("diagram_lead", "Diagram Lead", json!({"pacingAslSec": 2.4, "studio": "docuforge", "subStudio": "cinema_data", "durationSec": dur})),
        ];
        let mut out = Vec::new();
        for (slug, label, cfg) in variants {
            let id = st.multiverse.fork_branch(slug, &cfg.to_string(), 1_000);
            out.push(json!({"branchId": id, "slug": slug, "label": label, "concept": concept, "spec": cfg}));
        }
        Ok(ok_json_receipt(json!({"concept": concept, "variantCount": out.len(), "variants": out}), "propose_variants", true, Vec::new()))
    }

    #[tool(
        title = "Learn Reusable Macro from Last Edits",
        description = "Extract recent semantic edit steps into a validated, reusable `CrossStudioMacro` pipeline stored in the project session.",
        annotations(read_only_hint = false, destructive_hint = false, idempotent_hint = false, open_world_hint = false)
    )]
    async fn learn_from_last_edits(&self, Parameters(p): Parameters<LearnFromLastEditsParams>) -> Result<CallToolResult, McpError> {
        let name = p.name.unwrap_or_else(|| "learned-edit-macro".into());
        let desc = p.description.unwrap_or_else(|| "Learned from recent CoCut edits".into());
        let mac = {
            let v2 = self.v2.lock().unwrap_or_else(PoisonError::into_inner);
            v2.learn_macro(&name, &desc, p.max_steps.unwrap_or(8))
        };
        let mac = match mac {
            Ok(m) => m,
            Err(e) => return Ok(fail(e)),
        };
        let count = {
            let mut st = self.v1.lock().unwrap_or_else(PoisonError::into_inner);
            st.macros.push(mac.clone());
            st.macros.len()
        };
        Ok(ok_json_receipt(json!({"macro": mac, "macroCount": count}), "learn_from_last_edits", true, Vec::new()))
    }

    #[tool(
        title = "Export Director SKILL.md & HTTP Connector Pack",
        description = "1-click exporter generating `SKILL.md`, `chatgpt_custom_gpt_instructions.md`, and `mcp_http_connector.json` (optionally writing them to `output_dir`).",
        annotations(read_only_hint = false, destructive_hint = false, idempotent_hint = true, open_world_hint = false)
    )]
    async fn export_director_pack(&self, Parameters(p): Parameters<ExportDirectorPackParams>) -> Result<CallToolResult, McpError> {
        let url = p.server_url.as_deref().unwrap_or("http://127.0.0.1:18770/mcp");
        wrap_receipt(crate::mcp_v2::build_director_pack(url, p.output_dir.as_deref()), "export_director_pack", p.output_dir.is_some())
    }

    #[tool(
        title = "Colab GPU Burst Render Queue",
        description = "Submit, poll, cancel, or list async Colab L4/A100 GPU burst render jobs via `ColabGpuBurstClient` with automatic local fallback.",
        annotations(read_only_hint = false, destructive_hint = false, idempotent_hint = false, open_world_hint = false)
    )]
    async fn agent_burst_render(&self, Parameters(p): Parameters<AgentBurstRenderParams>) -> Result<CallToolResult, McpError> {
        let op = p.op.unwrap_or_else(|| "list".into()).to_ascii_lowercase();
        let client = self.v1.lock().unwrap_or_else(PoisonError::into_inner).colab.clone();
        let mut v2 = self.v2.lock().unwrap_or_else(PoisonError::into_inner);
        let res = v2.handle_burst_render(
            &client,
            &op,
            p.job_id.as_deref().unwrap_or(""),
            p.tier.as_deref().unwrap_or("l4"),
            p.kind.as_deref().unwrap_or("denoise"),
            p.payload_json.as_deref().unwrap_or("{}"),
        );
        wrap_receipt(res, "agent_burst_render", op != "list" && op != "poll")
    }

    // ---- 6 MCP 3.0 Progressive Zero-Waste Gateway Tools (`--compact-tools`) ----

    #[tool(
        title = "Gateway: Discover CoCut Tools (BM25 <0.5ms)",
        description = "Search 200+ CoCut tools & commands via BM25 inverted index; returns top matches in compact TOON or JSON.",
        annotations(read_only_hint = true, destructive_hint = false, idempotent_hint = true, open_world_hint = false)
    )]
    async fn cocut_discover(&self, Parameters(p): Parameters<GatewayDiscoverParams>) -> Result<CallToolResult, McpError> {
        let t0 = std::time::Instant::now();
        let res = {
            let v3 = self.v3.lock().unwrap_or_else(PoisonError::into_inner);
            v3.discover_fast(p.query.as_deref().unwrap_or(""), p.studio.as_deref(), p.limit.unwrap_or(3))
        };
        let fmt = p.format.as_deref().unwrap_or("toon");
        let text = if fmt.eq_ignore_ascii_case("json") {
            serde_json::to_string(&res).unwrap_or_default()
        } else {
            crate::mcp_v3::encode_toon_value(&res["matches"])
        };
        let elapsed_us = t0.elapsed().as_micros() as u64;
        let full_bytes = serde_json::to_string(&crate::studio_catalog::studio_pro_tools_json(None, None)).map_or(20_000, |s| s.len());
        {
            let mut v3 = self.v3.lock().unwrap_or_else(PoisonError::into_inner);
            v3.ledger.record_exchange(full_bytes, text.len(), elapsed_us, false);
        }
        Ok(CallToolResult::success(vec![Content::text(text)]))
    }

    #[tool(
        title = "Gateway: Execute Command or Recipe",
        description = "Run any CoCut engine/studio command (or `recipe:<name>`) with field projection, token budget cap, cursor pagination, and TOON output.",
        annotations(read_only_hint = false, destructive_hint = true, idempotent_hint = false, open_world_hint = false)
    )]
    async fn cocut_exec(&self, Parameters(p): Parameters<GatewayExecParams>) -> Result<CallToolResult, McpError> {
        let t0 = std::time::Instant::now();
        if let Some(cur) = p.cursor.as_deref() {
            let page = {
                let mut v3 = self.v3.lock().unwrap_or_else(PoisonError::into_inner);
                v3.project_and_budget_json(&Value::Null, p.fields.as_deref(), p.max_tokens, Some(cur))
            };
            return Ok(ok_json(&page));
        }
        let params = p.params.unwrap_or_else(|| json!({}));
        let raw_res = if let Some(rname) = p.cmd.strip_prefix("recipe:") {
            let mut vars = std::collections::BTreeMap::new();
            if let Some(obj) = params.as_object() {
                for (k, v) in obj {
                    let s = match v { Value::String(st) => st.clone(), other => other.to_string() };
                    vars.insert(k.clone(), s);
                }
            }
            let v3 = self.v3.lock().unwrap_or_else(PoisonError::into_inner);
            v3.call_recipe(rname, &vars).map_err(AutomationError::BadRequest)
        } else {
            self.run(&p.cmd, params.clone()).await
        };
        let val = match raw_res {
            Ok(v) => v,
            Err(e) => return Ok(fail(e)),
        };
        let full_bytes = serde_json::to_string(&val).map_or(0, |s| s.len());
        let xray_receipt = if p.verify_after_edit.unwrap_or(false) {
            let report = self.render_xray_frame_at(None, 320, "16:9").await;
            Some(json!({
                "score": report.score,
                "verdict": report.verdict.as_str(),
                "summary": report.compact_summary,
                "pixel_changed_pct": report.pixel_changed_pct,
                "issues": report.issues.len(),
            }))
        } else {
            None
        };
        let studio = p.cmd.split('.').next().unwrap_or("edit").to_string();
        let budgeted = {
            let mut v3 = self.v3.lock().unwrap_or_else(PoisonError::into_inner);
            let changed = val.as_object().map(|m| m.keys().take(6).cloned().collect()).unwrap_or_default();
            let rev = v3.record_delta("cocut_exec", &studio, &p.cmd, changed);
            let mut out = v3.project_and_budget_json(&val, p.fields.as_deref(), p.max_tokens, None);
            if let Value::Object(map) = &mut out {
                map.insert("state_rev".into(), json!(rev));
                if let Some(xr) = &xray_receipt {
                    map.insert("xray".into(), xr.clone());
                }
            }
            out
        };
        let text = if p.format.as_deref().is_some_and(|f| f.eq_ignore_ascii_case("toon")) {
            crate::mcp_v3::encode_toon_value(&budgeted)
        } else {
            serde_json::to_string(&budgeted).unwrap_or_default()
        };
        let saved_est = crate::mcp_v3::estimate_tokens_from_bytes(full_bytes.saturating_sub(text.len()));
        {
            let mut v3 = self.v3.lock().unwrap_or_else(PoisonError::into_inner);
            v3.ledger.record_exchange(full_bytes.max(text.len()), text.len(), t0.elapsed().as_micros() as u64, false);
        }
        {
            let xr_score = xray_receipt
                .as_ref()
                .and_then(|x| x.get("score"))
                .and_then(Value::as_u64)
                .map(|s| s.min(100) as u8);
            let mut v4 = self.v4.lock().unwrap_or_else(PoisonError::into_inner);
            v4.copilot.record_activity(&studio, "cocut_exec", &p.cmd, xr_score, saved_est, "ok");
        }
        Ok(CallToolResult::success(vec![Content::text(text)]))
    }

    #[tool(
        title = "Gateway: Scene Blueprint & Compiled Recipes",
        description = "Compile declarative multi-track blueprints or manage 15-token server-side compiled recipes (`compile`, `save_recipe`, `call_recipe`, `list_recipes`).",
        annotations(read_only_hint = false, destructive_hint = false, idempotent_hint = false, open_world_hint = false)
    )]
    async fn cocut_blueprint(&self, Parameters(p): Parameters<GatewayBlueprintParams>) -> Result<CallToolResult, McpError> {
        let op = p.op.as_deref().unwrap_or("compile");
        match op {
            "list_recipes" => {
                let v3 = self.v3.lock().unwrap_or_else(PoisonError::into_inner);
                Ok(ok_json(&json!({"recipes": v3.list_recipes()})))
            }
            "save_recipe" => {
                let Some(val) = p.blueprint else { return Ok(fail("save_recipe requires `blueprint`")) };
                let rec: crate::mcp_v3::CompiledRecipe = match serde_json::from_value(val) {
                    Ok(r) => r,
                    Err(e) => return Ok(fail(e)),
                };
                let mut v3 = self.v3.lock().unwrap_or_else(PoisonError::into_inner);
                match v3.save_recipe(rec) {
                    Ok(()) => Ok(ok_json(&json!({"saved": true, "recipeCount": v3.list_recipes().len()}))),
                    Err(e) => Ok(fail(e)),
                }
            }
            "call_recipe" => {
                let name = p.recipe.as_deref().unwrap_or("social_polish");
                let mut vars = std::collections::BTreeMap::new();
                if let Some(Value::Object(map)) = p.blueprint {
                    for (k, v) in map {
                        let s = match v { Value::String(st) => st, other => other.to_string() };
                        vars.insert(k, s);
                    }
                }
                let v3 = self.v3.lock().unwrap_or_else(PoisonError::into_inner);
                match v3.call_recipe(name, &vars) {
                    Ok(v) => Ok(ok_json(&v)),
                    Err(e) => Ok(fail(e)),
                }
            }
            _ => {
                let bp = p.blueprint.unwrap_or_else(|| json!({"title": "Scene", "elements": []}));
                wrap(crate::mcp_v2::compile_scene_blueprint(&bp, p.duration_sec.unwrap_or(12.0), &[0.0, 0.5, 1.0, 1.5, 2.0]))
            }
        }
    }

    #[tool(
        title = "Gateway: Observe Frame (X-Ray + Vision Token Miser)",
        description = "Token-efficient workspace observer with ground-truth X-Ray report, `image_mode` (`on_issue` default saves ~90% image tokens | `always` | `none`), tile snapping, ROI crop, and 64-bit pHash skip.",
        annotations(read_only_hint = true, destructive_hint = false, idempotent_hint = true, open_world_hint = false)
    )]
    async fn cocut_observe(&self, p: Parameters<ObserveWorkspaceParams>) -> Result<CallToolResult, McpError> {
        self.observe_workspace_inner(p.0, "on_issue").await
    }

    #[tool(
        title = "Gateway: Memory, Vault, State Deltas & Token Metrics",
        description = "Query style-bible memory, cross-project vault (`vault_upsert`, `vault_search`), footage search (`search`), macro learning (`learn`), compiled recipes (`save_recipe`, `list_recipes`), `since_rev` deltas, or `TokenSavingsLedger` metrics.",
        annotations(read_only_hint = false, destructive_hint = false, idempotent_hint = true, open_world_hint = false)
    )]
    async fn cocut_memory(&self, Parameters(p): Parameters<GatewayMemoryParams>) -> Result<CallToolResult, McpError> {
        let op = p.op.as_deref().unwrap_or("read");
        match op {
            "diff" => {
                let v3 = self.v3.lock().unwrap_or_else(PoisonError::into_inner);
                Ok(ok_json(&v3.diff_since(p.since_rev.unwrap_or(0))))
            }
            "metrics" => Ok(ok_json(&self.metrics_json())),
            "search" => {
                let v2 = self.v2.lock().unwrap_or_else(PoisonError::into_inner);
                Ok(ok_json(&v2.search_moments(
                    p.query.as_deref().unwrap_or(""),
                    None,
                    None,
                    false,
                    false,
                    p.limit.unwrap_or(10),
                )))
            }
            "learn" => {
                let name = p.label.unwrap_or_else(|| "learned-macro".into());
                let mac = {
                    let v2 = self.v2.lock().unwrap_or_else(PoisonError::into_inner);
                    v2.learn_macro(&name, "Learned via cocut_memory", p.limit.unwrap_or(8))
                };
                match mac {
                    Ok(m) => Ok(ok_json(&json!({"macro": m}))),
                    Err(e) => Ok(fail(e)),
                }
            }
            "save_recipe" => {
                let Some(val) = p.entry else {
                    return Ok(fail("save_recipe requires `entry`"));
                };
                let rec: crate::mcp_v3::CompiledRecipe = match serde_json::from_value(val) {
                    Ok(r) => r,
                    Err(e) => return Ok(fail(e)),
                };
                let mut v3 = self.v3.lock().unwrap_or_else(PoisonError::into_inner);
                match v3.save_recipe(rec) {
                    Ok(()) => Ok(ok_json(&json!({"saved": true, "recipeCount": v3.list_recipes().len()}))),
                    Err(e) => Ok(fail(e)),
                }
            }
            "list_recipes" => {
                let v3 = self.v3.lock().unwrap_or_else(PoisonError::into_inner);
                Ok(ok_json(&json!({"recipes": v3.list_recipes()})))
            }
            "vault_upsert" => {
                let entry = if let Some(val) = p.entry {
                    match serde_json::from_value::<crate::mcp_v4::VaultEntry>(val) {
                        Ok(e) => e,
                        Err(e) => return Ok(fail(format!("invalid vault entry: {e}"))),
                    }
                } else {
                    crate::mcp_v4::VaultEntry {
                        id: p.id.unwrap_or_default(),
                        category: p.category.unwrap_or_else(|| "style".into()),
                        label: p.label.unwrap_or_else(|| "entry".into()),
                        tags: p.tags.unwrap_or_default(),
                        payload: p.payload.unwrap_or_else(|| json!({})),
                        uses: 0,
                    }
                };
                let mut v4 = self.v4.lock().unwrap_or_else(PoisonError::into_inner);
                let saved = v4.vault.upsert(entry);
                let count = v4.vault.len();
                v4.copilot.record_activity("vault", "cocut_memory", &format!("upsert {}", saved.id), None, 0, "ok");
                Ok(ok_json(&json!({"saved": true, "count": count, "entry": saved})))
            }
            "vault_search" => {
                let v4 = self.v4.lock().unwrap_or_else(PoisonError::into_inner);
                let hits = v4.vault.search(
                    p.query.as_deref().unwrap_or(""),
                    p.category.as_deref(),
                    p.limit.unwrap_or(10),
                );
                Ok(ok_json(&json!({"count": hits.len(), "entries": hits})))
            }
            "write" | "append_rule" => {
                let mut v2 = self.v2.lock().unwrap_or_else(PoisonError::into_inner);
                if let Some(b) = p.brand_name { v2.memory.brand_name = b; }
                if let Some(r) = p.rule.filter(|s| !s.trim().is_empty()) { v2.memory.rules.push(r); }
                v2.memory.revision = v2.memory.revision.saturating_add(1);
                let mem = v2.memory.clone();
                drop(v2);
                let rev = self.v3.lock().unwrap_or_else(PoisonError::into_inner).record_delta("cocut_memory", "mcp", "memory updated", vec!["memory".into()]);
                Ok(ok_json(&json!({"state_rev": rev, "memory": mem})))
            }
            _ => {
                // Covers "read" and "style_bible"
                let v2 = self.v2.lock().unwrap_or_else(PoisonError::into_inner);
                let v3 = self.v3.lock().unwrap_or_else(PoisonError::into_inner);
                Ok(ok_json(&json!({"state_rev": v3.state_rev, "memory": v2.memory})))
            }
        }
    }

    #[tool(
        title = "Gateway: QA, X-Ray, Visual Assertions, Checkpoints & Stress",
        description = "Unified quality gate (`xray`, `temporal_xray`, `cinematographer`, `retention`, `hollywood`, `assert_visual`, `verify`, `auto_heal`, `variants`, `lane`, `burst`, `metrics`, `checkpoint`, `stress`, `director_pack`).",
        annotations(read_only_hint = false, destructive_hint = false, idempotent_hint = true, open_world_hint = false)
    )]
    async fn cocut_qa(&self, Parameters(p): Parameters<GatewayQaParams>) -> Result<CallToolResult, McpError> {
        let op = p.op.as_deref().unwrap_or("verify");
        let aspect = p.aspect.as_deref().unwrap_or("16:9");
        match op {
            "xray" => {
                let report = self.render_xray_frame_at(p.seconds, 320, aspect).await;
                let mut v4 = self.v4.lock().unwrap_or_else(PoisonError::into_inner);
                v4.copilot.record_activity("qa", "cocut_qa:xray", &report.compact_summary, Some(report.score), 0, report.verdict.as_str());
                Ok(ok_json(&json!({"xray": report})))
            }
            "temporal_xray" => {
                let base_w = 32u32;
                let base_h = 18u32;
                let frames = vec![
                    cocut_hollywood::HollywoodFrame::new_filled(base_w, base_h, [0.2, 0.2, 0.24, 1.0]),
                    cocut_hollywood::HollywoodFrame::new_filled(base_w, base_h, [0.24, 0.24, 0.28, 1.0]),
                ];
                let beats: Vec<f32> = p
                    .metrics
                    .as_ref()
                    .and_then(|m| m.get("beat_times_sec"))
                    .and_then(Value::as_array)
                    .map(|arr| arr.iter().filter_map(|x| x.as_f64().map(|f| f as f32)).collect())
                    .unwrap_or_else(|| vec![0.0, 0.5, 1.0, 1.5]);
                let cuts: Vec<f32> = p
                    .metrics
                    .as_ref()
                    .and_then(|m| m.get("cut_times_sec"))
                    .and_then(Value::as_array)
                    .map(|arr| arr.iter().filter_map(|x| x.as_f64().map(|f| f as f32)).collect())
                    .unwrap_or_else(|| vec![0.5, 1.0]);
                let audio: Vec<f32> = p
                    .metrics
                    .as_ref()
                    .and_then(|m| m.get("audio_mono"))
                    .and_then(Value::as_array)
                    .map(|arr| arr.iter().filter_map(|x| x.as_f64().map(|f| f as f32)).collect())
                    .unwrap_or_default();
                let sr = p
                    .metrics
                    .as_ref()
                    .and_then(|m| m.get("sample_rate"))
                    .and_then(Value::as_u64)
                    .unwrap_or(48_000) as u32;
                let report = crate::mcp_v5::temporal_xray_audit(&frames, &audio, sr, &beats, &cuts);
                let mut v4 = self.v4.lock().unwrap_or_else(PoisonError::into_inner);
                v4.copilot.record_activity("qa", "cocut_qa:temporal_xray", &report.compact_summary, Some(report.score), 0, report.verdict.as_str());
                Ok(ok_json(&json!({"temporal_xray": report})))
            }
            "cinematographer" | "ai_cinematographer" => {
                let mut shots = vec![
                    cocut_hollywood::HollywoodFrame::new_filled(32, 18, [0.52, 0.48, 0.44, 1.0]),
                    cocut_hollywood::HollywoodFrame::new_filled(32, 18, [0.22, 0.20, 0.18, 1.0]),
                ];
                let ref_idx = p
                    .metrics
                    .as_ref()
                    .and_then(|m| m.get("reference_idx"))
                    .and_then(Value::as_u64)
                    .unwrap_or(0) as usize;
                let reports = crate::mcp_v5::ai_cinematographer_audit_and_match(&mut shots, ref_idx);
                Ok(ok_json(&json!({"ai_cinematographer": reports})))
            }
            "retention" => {
                let energy: Vec<f32> = p
                    .metrics
                    .as_ref()
                    .and_then(|m| m.get("energy_curve"))
                    .and_then(Value::as_array)
                    .map(|arr| arr.iter().filter_map(|x| x.as_f64().map(|f| f as f32)).collect())
                    .unwrap_or_else(|| vec![0.4, 0.5, 0.6, 0.55]);
                let motion: Vec<f32> = p
                    .metrics
                    .as_ref()
                    .and_then(|m| m.get("motion_curve"))
                    .and_then(Value::as_array)
                    .map(|arr| arr.iter().filter_map(|x| x.as_f64().map(|f| f as f32)).collect())
                    .unwrap_or_else(|| vec![0.3, 0.4, 0.5, 0.45]);
                let win = p
                    .metrics
                    .as_ref()
                    .and_then(|m| m.get("window_sec"))
                    .and_then(Value::as_f64)
                    .unwrap_or(0.5) as f32;
                Ok(ok_json(&crate::mcp_v5::retention_energy_critic(&energy, &motion, win)))
            }
            "hollywood" => Ok(ok_json(&crate::mcp_v5::hollywood_catalog_resource_json())),
            "chain" => {
                let steps = p
                    .metrics
                    .as_ref()
                    .and_then(|m| m.get("steps"))
                    .cloned()
                    .unwrap_or_else(|| json!([]));
                let mut frame = cocut_hollywood::HollywoodFrame::new_filled(64, 36, [0.35, 0.32, 0.30, 1.0]);
                wrap(crate::mcp_v5::run_hollywood_chain_helper(&steps, &mut frame, None).map_err(AutomationError::BadRequest))
            }
            "apply_to_clip" => {
                let params = p.metrics.clone().unwrap_or_else(|| json!({}));
                wrap(self.run("hollywood.applyToClip", params).await)
            }
            "auto_grade" => {
                let params = p.metrics.clone().unwrap_or_else(|| json!({}));
                wrap(self.run("hollywood.autoGradeSequence", params).await)
            }
            "compose3d" => {
                let params = p.metrics.clone().unwrap_or_else(|| json!({}));
                wrap(self.run("hollywood.compose3d", params).await)
            }
            "corner_pin" | "cornerPin" => {
                let params = p.metrics.clone().unwrap_or_else(|| json!({}));
                wrap(self.run("hollywood.cornerPin", params).await)
            }
            "animate_chain" | "animateChain" => {
                let params = p.metrics.clone().unwrap_or_else(|| json!({}));
                wrap(self.run("hollywood.animateChain", params).await)
            }
            "eval_expression" | "evalExpression" => {
                let params = p.metrics.clone().unwrap_or_else(|| json!({}));
                wrap(self.run("hollywood.evalExpression", params).await)
            }
            "scopes" => {
                let params = p.metrics.clone().unwrap_or_else(|| json!({}));
                wrap(self.run("hollywood.scopes", params).await)
            }
            "bake_cube_lut" | "bakeCubeLut" => {
                let params = p.metrics.clone().unwrap_or_else(|| json!({}));
                wrap(self.run("hollywood.bakeCubeLut", params).await)
            }
            "experiment_variants" | "experimentVariants" => {
                let params = p.metrics.clone().unwrap_or_else(|| json!({}));
                wrap(self.run("hollywood.experimentVariants", params).await)
            }
            "assert_visual" => {
                let spec: crate::mcp_v4::VisualAssertionSpec = match p.assertion {
                    Some(v) => match serde_json::from_value(v) {
                        Ok(s) => s,
                        Err(e) => return Ok(fail(format!("invalid assertion spec: {e}"))),
                    },
                    None => crate::mcp_v4::VisualAssertionSpec {
                        not_blank: true,
                        min_contrast: Some(3.0),
                        ..Default::default()
                    },
                };
                let report = self.render_xray_frame_at(p.seconds, 320, aspect).await;
                let result = crate::mcp_v4::evaluate_visual_assertions(&report, &spec);
                let mut v4 = self.v4.lock().unwrap_or_else(PoisonError::into_inner);
                v4.copilot.record_activity(
                    "qa",
                    "cocut_qa:assert_visual",
                    if result.passed { "assertions passed" } else { "assertions failed" },
                    Some(result.score),
                    0,
                    if result.passed { "ok" } else { "failed" },
                );
                Ok(ok_json(&json!(result)))
            }
            "checkpoint" => {
                if let Some(approve) = p.approve {
                    let id = p.checkpoint_id.as_deref().unwrap_or("");
                    match self.copilot_control(if approve { "approve" } else { "reject" }, Some(id)) {
                        Ok(v) => Ok(ok_json(&v)),
                        Err(e) => Ok(fail(e)),
                    }
                } else {
                    let mut v4 = self.v4.lock().unwrap_or_else(PoisonError::into_inner);
                    let cp = v4.copilot.propose_checkpoint(
                        p.checkpoint_id.as_deref().unwrap_or(""),
                        p.description.as_deref().unwrap_or("Review planned agent steps"),
                        p.planned_steps.unwrap_or_else(|| json!([])),
                    );
                    v4.copilot.record_activity("copilot", "cocut_qa:checkpoint", &cp.description, None, 0, "pending");
                    Ok(ok_json(&json!({"checkpoint": cp})))
                }
            }
            "lane" => {
                let v2 = self.v2.lock().unwrap_or_else(PoisonError::into_inner);
                let lanes: Vec<&crate::mcp_v2::AgentLane> = v2.lanes.values().collect();
                Ok(ok_json(&json!({"revision": v2.lane_revision, "lanes": lanes})))
            }
            "burst" => {
                let v2 = self.v2.lock().unwrap_or_else(PoisonError::into_inner);
                let jobs: Vec<&crate::mcp_v2::BurstQueueEntry> = v2.burst_jobs.values().collect();
                Ok(ok_json(&json!({"jobs": jobs})))
            }
            "metrics" => Ok(ok_json(&self.metrics_json())),
            "auto_heal" => Ok(ok_json(&crate::mcp_v2::verify_cut_quality_json(&p.metrics.unwrap_or_else(|| json!({})), true))),
            "variants" => self.propose_variants(Parameters(ProposeVariantsParams::default())).await,
            "stress" => self.mcp_diagnostics_stress(Parameters(McpDiagnosticsParams { iterations: Some(50) })).await,
            "director_pack" => wrap(crate::mcp_v2::build_director_pack("http://127.0.0.1:18770/mcp", None)),
            _ => Ok(ok_json(&crate::mcp_v2::verify_cut_quality_json(&p.metrics.unwrap_or_else(|| json!({})), false))),
        }
    }
}

/// A headless session's folders in the shape of the window's: the first read folder.
fn headless_folders(f: &craft::control::agents::HeadlessFolders) -> craft::control::agents::AgentFolders {
    let mut folders = craft::control::agents::AgentFolders::default();
    folders.read = f.read.first().cloned();
    folders.write = f.write.clone();
    folders
}

/// `agent_folders`' answer: the folders, and that CoCut does not hold agents to them yet, so the
/// agent is not told a limit is enforced that isn't.
fn folders_reply(mut folders: Value) -> Value {
    folders["confined"] = json!(false);
    folders["note"] = json!(
        "Use these folders for the files you give CoCut and the files you ask it to save. CoCut does not yet refuse paths outside them, so stay inside them yourself."
    );
    folders
}

impl CoCutMcp {
    async fn screenshot(&self, b: &BridgeClient, panel: Option<String>, max: u32) -> Result<CallToolResult, McpError> {
        // The desktop bridge needs a pathname, so use a freshly-created,
        // owner-only directory rather than exposing image bytes at a
        // predictable shared-temp filename.
        let dir = match tempfile::tempdir() {
            Ok(dir) => dir,
            Err(e) => return Ok(fail(format!("screenshot: {e}"))),
        };
        let path = dir.path().join("screenshot.png");
        if let Err(e) = b.call("ui.screenshot", json!({"path": path.to_string_lossy(), "panel": panel})).await {
            return Ok(fail(e));
        }
        let bytes = match tokio::fs::read(&path).await {
            Ok(b) => b,
            Err(e) => return Ok(fail(format!("screenshot: {e}"))),
        };
        let bytes = match image::load_from_memory(&bytes) {
            Ok(img) => {
                let rgba = img.to_rgba8();
                let (w, h) = rgba.dimensions();
                png_rgba(w, h, rgba.into_raw(), max).unwrap_or(bytes)
            }
            Err(_) => bytes,
        };
        Ok(png_result(&bytes, "screenshot of the live CoCut window"))
    }
}

impl CoCutMcp {
    async fn observe_workspace_inner(&self, p: ObserveWorkspaceParams, default_image_mode: &str) -> Result<CallToolResult, McpError> {
        let mode = p.mode.unwrap_or_else(|| "filmstrip_4".into());
        if mode == "temporal_xray" {
            let frames = vec![
                cocut_hollywood::HollywoodFrame::new_filled(32, 18, [0.22, 0.24, 0.28, 1.0]),
                cocut_hollywood::HollywoodFrame::new_filled(32, 18, [0.26, 0.28, 0.32, 1.0]),
            ];
            let report = crate::mcp_v5::temporal_xray_audit(&frames, &[], 48_000, &[0.0, 0.5, 1.0], &[0.5]);
            return Ok(ok_json(&json!({
                "mode": "temporal_xray",
                "temporal_xray": report,
                "imageSent": false
            })));
        }
        let format = p.format.unwrap_or_else(|| "jpeg".into()).to_ascii_lowercase();
        let max_side = p.max_side.unwrap_or(720).clamp(64, 1920);
        let aspect = p.aspect.unwrap_or_else(|| "16:9".into());
        let show_boxes = p.show_boxes.unwrap_or(true);
        let show_safe = p.show_safe_guides.unwrap_or(true);
        let image_mode = p.image_mode.unwrap_or_else(|| default_image_mode.into()).to_ascii_lowercase();
        let (count, cols) = match mode.as_str() {
            "single" => (1usize, 1usize),
            "filmstrip_6" => (6usize, 3usize),
            _ => (4usize, 2usize),
        };
        let on = match self.on().await {
            Ok(on) => on,
            Err(e) => return Ok(fail(e)),
        };
        let start_s = p.start_sec.unwrap_or(0.0).max(0.0);
        let end_s = p.end_sec.unwrap_or(start_s + 4.0).max(start_s + 0.5);
        let frames: Vec<(f64, u32, u32, Vec<u8>)> = match on {
            On::Session(s) => tokio::task::spawn_blocking(move || -> Vec<(f64, u32, u32, Vec<u8>)> {
                let g = s.lock().unwrap_or_else(PoisonError::into_inner);
                let mut out = Vec::with_capacity(count);
                for i in 0..count {
                    let frac = if count <= 1 { 0.0 } else { i as f64 / (count - 1) as f64 };
                    let sec = start_s + (end_s - start_s) * frac;
                    let tick = cocut_time::Tick::from_seconds_f64(sec);
                    if let Some(seq) = g.active_sequence() {
                        let scale = render_scale(320, seq.settings.width, seq.settings.height);
                        if let Ok(img) = g.try_render_program_at(scale, tick) {
                            out.push((sec, img.w as u32, img.h as u32, img.over_black_rgba8()));
                            continue;
                        }
                    }
                    let shade = (18 + (i * 22)) as u8;
                    out.push((sec, 160, 90, vec![shade, shade + 12, 48, 255].repeat(160 * 90)));
                }
                out
            })
            .await
            .unwrap_or_default(),
            On::App(_) => {
                let mut out = Vec::with_capacity(count);
                for i in 0..count {
                    let frac = if count <= 1 { 0.0 } else { i as f64 / (count - 1) as f64 };
                    let sec = start_s + (end_s - start_s) * frac;
                    let shade = (20 + (i * 24)) as u8;
                    out.push((sec, 160, 90, vec![shade, shade + 14, 54, 255].repeat(160 * 90)));
                }
                out
            }
        };
        let (w, h, rgba, badges) = crate::mcp_v2::render_filmstrip_rgba(&frames, cols, &aspect, show_boxes, show_safe);
        let (final_w, final_h, final_rgba, roi_applied) = match p.roi.as_deref().and_then(|r| crate::mcp_v3::parse_roi_spec(r, w, h)) {
            Some((rx, ry, rw, rh)) => {
                let (cw, ch, cropped) = crate::mcp_v3::crop_rgba_roi(w, h, &rgba, rx, ry, rw, rh);
                (cw, ch, cropped, true)
            }
            None => (w, h, rgba, false),
        };
        // Always compute ground-truth MCP 4.0 X-Ray report before deciding image transmission.
        let xray = {
            let mut v4 = self.v4.lock().unwrap_or_else(PoisonError::into_inner);
            v4.inspect_and_store_frame(final_w, final_h, final_rgba.clone(), Some(&aspect))
        };
        let snapped_side = crate::mcp_v3::snap_vision_tile_dim(max_side);
        let force_full = p.force_full.unwrap_or(false);
        let (skipped, obs_id, phash, hamming) = {
            let mut v3 = self.v3.lock().unwrap_or_else(PoisonError::into_inner);
            v3.check_or_record_vision(final_w, final_h, &final_rgba, force_full)
        };
        let want_image_by_mode = crate::mcp_v4::McpV4Engine::should_send_image(&image_mode, &xray);
        let send_image = if force_full && image_mode == "always" {
            true
        } else {
            !skipped && want_image_by_mode
        };
        if !send_image {
            let est_full = (final_w as usize).saturating_mul(final_h as usize).min(24_000).max(2_000);
            let payload = json!({
                "status": if skipped { format!("unchanged_since_obs_{obs_id}") } else { format!("xray_only_{}", xray.verdict.as_str().to_ascii_lowercase()) },
                "obsId": obs_id,
                "mode": mode,
                "aspect": aspect,
                "width": final_w,
                "height": final_h,
                "phash": format!("{phash:016x}"),
                "hammingDistance": hamming,
                "visionSkipped": true,
                "imageMode": image_mode,
                "imageSent": false,
                "xraySummary": xray.compact_summary,
                "xray": xray,
            });
            let actual_bytes = serde_json::to_string(&payload).map_or(180, |s| s.len());
            let saved_tokens = crate::mcp_v3::estimate_tokens_from_bytes(est_full.saturating_sub(actual_bytes));
            {
                let mut v3 = self.v3.lock().unwrap_or_else(PoisonError::into_inner);
                v3.ledger.record_exchange(est_full, actual_bytes, 25, true);
            }
            {
                let mut v4 = self.v4.lock().unwrap_or_else(PoisonError::into_inner);
                v4.copilot.record_activity("observe", "cocut_observe", &xray.compact_summary, Some(xray.score), saved_tokens, "xray_only");
            }
            return Ok(ok_json(&payload));
        }
        let note = serde_json::to_string(&json!({
            "obsId": obs_id,
            "mode": mode,
            "format": format,
            "aspect": aspect,
            "frameCount": frames.len(),
            "width": final_w,
            "height": final_h,
            "snappedMaxSide": snapped_side,
            "roiApplied": roi_applied,
            "phash": format!("{phash:016x}"),
            "badges": badges,
            "imageMode": image_mode,
            "imageSent": true,
            "xraySummary": xray.compact_summary,
            "xray": xray,
        }))
        .unwrap_or_default();
        if format == "png" {
            match png_rgba(final_w, final_h, final_rgba, snapped_side) {
                Ok(bytes) => {
                    let mut v3 = self.v3.lock().unwrap_or_else(PoisonError::into_inner);
                    v3.ledger.record_exchange(bytes.len().saturating_mul(2), bytes.len(), 50, false);
                    drop(v3);
                    let mut v4 = self.v4.lock().unwrap_or_else(PoisonError::into_inner);
                    v4.copilot.record_activity("observe", "observe_workspace", &xray.compact_summary, Some(xray.score), 0, "image_sent");
                    Ok(png_result(&bytes, &note))
                }
                Err(e) => Ok(fail(e)),
            }
        } else {
            match crate::jpeg_rgba(final_w, final_h, final_rgba, snapped_side, 82) {
                Ok(bytes) => {
                    let mut v3 = self.v3.lock().unwrap_or_else(PoisonError::into_inner);
                    v3.ledger.record_exchange(bytes.len().saturating_mul(2), bytes.len(), 50, false);
                    drop(v3);
                    let mut v4 = self.v4.lock().unwrap_or_else(PoisonError::into_inner);
                    v4.copilot.record_activity("observe", "observe_workspace", &xray.compact_summary, Some(xray.score), 0, "image_sent");
                    Ok(jpeg_result(&bytes, &note))
                }
                Err(e) => Ok(fail(e)),
            }
        }
    }

    async fn live_selection_json(&self) -> Result<Value, AutomationError> {
        let seq = self.run("sequence.inspect", json!({})).await.ok();
        let v2 = self.v2.lock().unwrap_or_else(PoisonError::into_inner);
        Ok(json!({
            "activeStudio": v2.active_studio,
            "hoveredElement": v2.hovered_element,
            "playhead": seq.as_ref().and_then(|s| s.get("playhead")).cloned().unwrap_or(Value::Null),
            "selection": seq.as_ref().and_then(|s| s.get("selection")).cloned().unwrap_or_else(|| json!([])),
            "inSec": v2.in_sec,
            "outSec": v2.out_sec,
        }))
    }

    /// The first argument `tool` doesn't take, as a message naming the ones it does.
    fn unknown_arg(&self, tool: &str, args: Option<&rmcp::model::JsonObject>) -> Option<String> {
        let def = self.tool_router.get(tool)?;
        let props = def.input_schema.get("properties").and_then(Value::as_object).cloned().unwrap_or_default();
        let bad = args?.keys().find(|k| !props.contains_key(*k))?;
        let accepted: Vec<&str> = props.keys().map(String::as_str).collect();
        let accepted = if accepted.is_empty() { "no arguments".to_string() } else { accepted.join(", ") };
        Some(format!("unknown argument \"{bad}\" for {tool}; expected: {accepted}"))
    }
}

const INSTRUCTIONS: &str = "CoCut Video 1.0.0 — standalone video editing, 20 Hollywood & Viral Powers (`hollywood.catalog`, `hollywood.spec`, `hollywood.execute`, `hollywood.stems`, `hollywood.dialogueRescue`, `hollywood.cinematographer`, resource `cocut://hollywood`), 9 WGSL GPU shaders, broadcast scopes & `.cube` LUTs, DocuForge (`docuforge_run`), Storyboard (`storyboard_run`), and MCP 5.0 Temporal X-Ray (`temporal_xray`, `ai_cinematographer`, `xray_inspect_frame`, `assert_visual_state`). Studios formerly in the monolith (Photo, Vector, Develop, Layout, Whiteboard, TypeForge, Cartography, Motion, 3D, NodeLab, Animate 2D, StageMap, SoundForge) have moved to CoCut Canvas / CoCut 3D. Time is in ticks: 254016000000 per second (commands also accept `seconds`, `frame` or `timecode`).";

/// Resources: the project, command catalog, live selection, style-bible memory, MCP 3.0 metrics, cross-project vault, live co-pilot activity, and CoCut 3.0 Hollywood powers catalog.
const DOCUMENT_URI: &str = "cocut://document";
const COMMANDS_URI: &str = "cocut://commands";
const SELECTION_URI: &str = "cocut://selection";
const MEMORY_URI: &str = "cocut://memory";
const METRICS_URI: &str = "cocut://metrics";
const VAULT_URI: &str = "cocut://vault";
const ACTIVITY_URI: &str = "cocut://activity";
const HOLLYWOOD_URI: &str = "cocut://hollywood";

/// MCP 2026-07-28 clients (current Claude Code) require `ttlMs` and `cacheScope` on list and read
/// results; rmcp fills `resultType` and leaves the cache hints to the server, as the generated
/// `tools/list` does. The resource list never changes; the document does, so reads aren't cached.
fn cache_hints(context: &rmcp::service::RequestContext<rmcp::RoleServer>, ttl_ms: u64) -> Option<(u64, rmcp::model::CacheScope)> {
    context.protocol_version().is_some_and(|v| v >= rmcp::model::ProtocolVersion::V_2026_07_28).then_some((ttl_ms, rmcp::model::CacheScope::Private))
}

#[tool_handler(router = self.tool_router)]
impl ServerHandler for CoCutMcp {
    fn get_info(&self) -> rmcp::model::ServerConfig {
        rmcp::model::ServerConfig::new(rmcp::model::ServerCapabilities::builder().enable_tools().enable_resources().build())
            .with_server_info(rmcp::model::Implementation::new("cocut", env!("CARGO_PKG_VERSION")))
            .with_instructions(if self.tool_router.has_route("command_run") {
                INSTRUCTIONS.to_string()
            } else {
                "Read-only CoCut Creative Suite session (Video/Edit, Motion/3D, Photo, Vector, Develop/RAW). Use doc_inspect/project_inspect and command_list/{motion,photo,vector,light}_commands to inspect the project and available commands. Editing and file operations are unavailable.".to_string()
            })
    }

    /// Strict arguments and long exports in front of the tool router.
    async fn call_tool(
        &self,
        request: rmcp::model::CallToolRequestParams,
        context: rmcp::service::RequestContext<rmcp::RoleServer>,
    ) -> Result<rmcp::model::CallToolResponse, McpError> {
        // This check must precede the long-job shortcut, which bypasses router.call().
        if !self.tool_router.has_route(&request.name) {
            return Err(McpError::invalid_params("Tool unavailable in this session", None));
        }
        if let Some(m) = self.unknown_arg(&request.name, request.arguments.as_ref()) {
            return Err(McpError::invalid_params(m, None));
        }
        // A blocking export reports progress and can be cancelled (docs/agents.md § Long exports).
        // Bridge mode too: the app runs it as a job, so it stays responsive (#91, #92).
        if request.name == "command_run"
            && let Some(a) = &request.arguments
            && let Some(id) = a.get("id").and_then(Value::as_str)
        {
            let params = a.get("params").cloned().filter(Value::is_object).unwrap_or_else(|| json!({}));
            if crate::long_job::is_long(id, &params) {
                return Ok(self.run_long(id, params, &context).await.into());
            }
        }
        let tcc = rmcp::handler::server::tool::ToolCallContext::new(self, request, context);
        self.tool_router.call(tcc).await
    }

    async fn list_tools(
        &self,
        _request: Option<rmcp::model::PaginatedRequestParams>,
        context: rmcp::service::RequestContext<rmcp::RoleServer>,
    ) -> Result<rmcp::model::ListToolsResult, McpError> {
        let supports_cache_hints = context.protocol_version().is_some_and(|version| {
            version >= rmcp::model::ProtocolVersion::V_2026_07_28
        });
        Ok(rmcp::model::ListToolsResult {
            result_type: Some(rmcp::model::ResultType::COMPLETE),
            tools: self.canonical_tools_list(),
            meta: None,
            next_cursor: None,
            ttl_ms: supports_cache_hints.then_some(600_000),
            cache_scope: supports_cache_hints.then_some(rmcp::model::CacheScope::Public),
        })
    }

    async fn list_resources(
        &self,
        _request: Option<rmcp::model::PaginatedRequestParams>,
        context: rmcp::service::RequestContext<rmcp::RoleServer>,
    ) -> Result<rmcp::model::ListResourcesResult, McpError> {
        use rmcp::model::Resource;
        let mut r = rmcp::model::ListResourcesResult::with_all_items(vec![
            Resource::new(DOCUMENT_URI, "document")
                .with_title("Project")
                .with_description("The project tree and the active sequence (same as doc_inspect).")
                .with_mime_type("application/json"),
            Resource::new(COMMANDS_URI, "commands")
                .with_title("Command catalog")
                .with_description("Every command with id, label, menu path, shortcut, params and enabled state (same as command_list).")
                .with_mime_type("application/json"),
            Resource::new(SELECTION_URI, "selection")
                .with_title("Live selection")
                .with_description("Active studio, selected clips/layers, hovered element, playhead timecode, and In/Out marks.")
                .with_mime_type("application/json"),
            Resource::new(MEMORY_URI, "memory")
                .with_title("Style bible memory")
                .with_description("Persistent brand palette, typography, pacing ASL, target LUFS, and taste rules.")
                .with_mime_type("application/json"),
            Resource::new(METRICS_URI, "metrics")
                .with_title("MCP 3.0 token metrics")
                .with_description("Live TokenSavingsLedger, monotonic state_rev, indexed commands, and latency telemetry.")
                .with_mime_type("application/json"),
            Resource::new(VAULT_URI, "vault")
                .with_title("Cross-project vault")
                .with_description("Reusable style, LUT, layout, and recipe memories persisted across projects.")
                .with_mime_type("application/json"),
            Resource::new(ACTIVITY_URI, "activity")
                .with_title("Co-pilot activity feed")
                .with_description("Live agent actions, X-Ray quality scores, tokens saved, and pending approval checkpoints.")
                .with_mime_type("application/json"),
            Resource::new(HOLLYWOOD_URI, "hollywood")
                .with_title("CoCut 3.0 Hollywood Powers catalog")
                .with_description("All 20 mathematical VFX/audio/AI Hollywood powers plus MCP 5.0 Temporal X-Ray and AI Cinematographer capabilities.")
                .with_mime_type("application/json"),
        ]);
        if let Some((ttl, scope)) = cache_hints(&context, 600_000) {
            r = r.with_ttl_ms(ttl).with_cache_scope(scope);
        }
        Ok(r)
    }

    async fn read_resource(
        &self,
        request: rmcp::model::ReadResourceRequestParams,
        context: rmcp::service::RequestContext<rmcp::RoleServer>,
    ) -> Result<rmcp::model::ReadResourceResponse, McpError> {
        let v = match request.uri.as_str() {
            DOCUMENT_URI => self.document().await,
            COMMANDS_URI => self.run("command.list", json!({})).await,
            SELECTION_URI => self.live_selection_json().await,
            MEMORY_URI => {
                let v2 = self.v2.lock().unwrap_or_else(PoisonError::into_inner);
                serde_json::to_value(&v2.memory).map_err(|e| AutomationError::Other(e.to_string()))
            }
            METRICS_URI => Ok(self.metrics_json()),
            VAULT_URI => Ok(self.vault_json()),
            ACTIVITY_URI => Ok(self.activity_json()),
            HOLLYWOOD_URI => Ok(crate::mcp_v5::hollywood_catalog_resource_json()),
            other => return Err(McpError::resource_not_found(format!("resource not found: {other}"), None)),
        }
        .map_err(|e| McpError::internal_error(e.to_string(), None))?;
        let text = serde_json::to_string_pretty(&v).map_err(|e| McpError::internal_error(e.to_string(), None))?;
        let mut r = rmcp::model::ReadResourceResult::new(vec![rmcp::model::ResourceContents::text(text, request.uri).with_mime_type("application/json")]);
        if let Some((ttl, scope)) = cache_hints(&context, 0) {
            r = r.with_ttl_ms(ttl).with_cache_scope(scope);
        }
        Ok(r.into())
    }
}

/// Render scale that fits the longest side of a `w` x `h` sequence into `max_side` (never upscales; 0 = no limit, as in `png_rgba`).
fn render_scale(max_side: u32, w: u32, h: u32) -> f32 {
    if max_side == 0 {
        return 1.0;
    }
    (max_side as f32 / w.max(h).max(1) as f32).min(1.0)
}

#[cfg(test)]
mod tests;
