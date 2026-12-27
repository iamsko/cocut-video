//! **CoCut Storyboard** — Infinite Storyboard, Fountain Script & Shot-List Pre-Production Studio.
//!
//! Modules:
//! - [`canvas`]: Quadtree-culled infinite canvas engine, 5 pre-production item types,
//!   directional connectors, snap guides, delta undo/redo, deterministic JSON & RGBA preview.
//! - [`fountain`]: Pure-Rust Fountain screenplay parser, spoken-word WPM runtime estimator,
//!   and 1-click Fountain-to-Storyboard generator.
//! - [`timeline_bridge`]: 1-click CoCut Edit timeline blueprint compiler (tracks, markers,
//!   captions, SoundForge SFX cues, Motion VFX handoffs).
//! - [`commands`]: JSON command registry (`board.*`) for IPC sidecar, Command Palette, and MCP.
//! - [`ui`]: Minimalist Dark Studio `egui` infinite board, script drawer, inspector & minimap.

#![forbid(unsafe_code)]
#![cfg_attr(
    not(test),
    deny(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::unimplemented,
        clippy::todo,
        clippy::unreachable,
    )
)]

pub mod canvas;
pub mod commands;
pub mod fountain;
pub mod timeline_bridge;
pub mod ui;

pub use canvas::{
    BOARD_SCHEMA_VERSION, BeatKind, BoardError, BoardItem, BoardItemKind, CameraMove, ConnectorArrow,
    ConnectorStyle, DEFAULT_FPS, DEFAULT_WPM, PaletteChipData, Rect2D, ReferenceImageData, SectionColumnData,
    ShotCardData, ShotStatus, SnapGuide, SnapResult, SpatialQuadtree, StickyNoteData, Storyboard, format_mm_ss,
};
pub use commands::{
    BOARD_COMMAND_IDS, execute_board_command, execute_board_json_command, list_board_commands,
};
pub use fountain::{
    FountainDocument, FountainElement, FountainImportSummary, FountainScene, FountainShotDraft,
    RuntimeEstimatorConfig, SAMPLE_FOUNTAIN_SCRIPT, estimate_spoken_duration_sec,
    generate_storyboard_from_fountain, parse_fountain,
};
pub use timeline_bridge::{
    AudioCuePlan, COCUT_TICKS_PER_SECOND, EditTimelinePlan, TIMELINE_BRIDGE_SCHEMA_VERSION,
    TimelineBridgeOptions, TimelineCaptionPlan, TimelineClipPlan, TimelineMarkerPlan, TimelineTrackKind,
    TimelineTrackPlan, VfxHandoffPlan, build_edit_timeline_plan, seconds_to_ticks, timeline_plan_from_json,
    timeline_plan_to_json,
};
pub use ui::{BoardCamera, StoryboardStudioUi, StoryboardUiAction};

/// Render a serialized storyboard JSON document to a Dark Studio RGBA8 overview image.
pub fn render_board_json_rgba(doc: &serde_json::Value, max_width: u32, max_height: u32) -> Option<(u32, u32, Vec<u8>)> {
    let board = Storyboard::from_value(doc).ok()?;
    Some(board.render_overview_rgba(max_width, max_height))
}
