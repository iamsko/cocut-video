//! JSON Command API for CoCut Storyboard (`board.*`).
//!
//! Exposes all storyboard operations for the standalone `cocut-mod-board` IPC sidecar,
//! embedded CoCut Command Palette, and automation/MCP agents.

use cocut_mods::command_descriptor_json;
use serde_json::{Value, json};

use crate::canvas::{
    BeatKind, CameraMove, ConnectorStyle, DEFAULT_FPS, DEFAULT_WPM, PaletteChipData, Rect2D, ReferenceImageData,
    SectionColumnData, ShotCardData, ShotStatus, StickyNoteData, Storyboard, sanitize_duration_sec, sanitize_f64,
};
use crate::fountain::{RuntimeEstimatorConfig, generate_storyboard_from_fountain};
use crate::timeline_bridge::{TimelineBridgeOptions, build_edit_timeline_plan};

/// Canonical list of registered Storyboard command IDs.
pub const BOARD_COMMAND_IDS: &[&str] = &[
    "board.newBoard",
    "board.addShotCard",
    "board.addNote",
    "board.connect",
    "board.importFountainScript",
    "board.queryViewport",
    "board.buildEditTimelinePlan",
    "board.exportShotListMarkdown",
    "board.addColumn",
    "board.addReferenceImage",
    "board.addPaletteChip",
    "board.moveItem",
    "board.deleteItem",
    "board.undo",
    "board.redo",
];

/// Return the command registry listing compatible with `cocut_mods::filter_command_list_json`.
pub fn list_board_commands() -> Value {
    json!({
        "commands": [
            command_descriptor_json("board.newBoard", "New Storyboard", "{title?, fps?, wpm?, starterTemplate?}", true),
            command_descriptor_json("board.addShotCard", "Add Shot Card", "{x?, y?, width?, height?, shotNumber?, sceneHeading?, title?, durationSec?, cameraMove?, lensMm?, speaker?, dialogueVo?, actionNotes?, vfxCues?, sfxCues?, thumbnailRef?, status?, beatColumnId?, orderIndex?}", true),
            command_descriptor_json("board.addNote", "Add Sticky Note", "{x?, y?, width?, height?, title?, body?, colorHex?, tags?}", true),
            command_descriptor_json("board.connect", "Connect Two Board Items", "{fromId, toId, label?, colorHex?, curved?, dashed?}", true),
            command_descriptor_json("board.importFountainScript", "Import Fountain Screenplay", "{script, wpm?, replaceExisting?}", true),
            command_descriptor_json("board.queryViewport", "Quadtree Viewport Frustum Query", "{x, y, width, height, sorted?}", false),
            command_descriptor_json("board.buildEditTimelinePlan", "Build CoCut Edit Timeline Blueprint", "{sequenceName?, fps?, width?, height?, gapSec?, includeCaptions?, includeSfx?, includeVfx?}", false),
            command_descriptor_json("board.exportShotListMarkdown", "Export Shot List Markdown", "{}", false),
            command_descriptor_json("board.addColumn", "Add Beat-Sheet Section Column", "{x?, y?, width?, height?, title?, beatKind?, colorHex?, columnOrder?}", true),
            command_descriptor_json("board.addReferenceImage", "Add Reference Image Card", "{x?, y?, width?, height?, label?, assetRef?, aspectRatio?, caption?, accentHex?}", true),
            command_descriptor_json("board.addPaletteChip", "Add Color Palette Chip", "{x?, y?, width?, height?, name?, colorsHex?, moodNote?}", true),
            command_descriptor_json("board.moveItem", "Move or Resize Board Item", "{id, x, y, width?, height?}", true),
            command_descriptor_json("board.deleteItem", "Delete Board Item", "{id}", true),
            command_descriptor_json("board.undo", "Undo Storyboard Edit", "{}", true),
            command_descriptor_json("board.redo", "Redo Storyboard Edit", "{}", true),
        ]
    })
}

/// Execute a Storyboard JSON command directly against a mutable [`Storyboard`].
pub fn execute_board_command(board: &mut Storyboard, command: &str, params: Value) -> Result<Value, String> {
    match command {
        "board.newBoard" => cmd_new_board(board, &params),
        "board.addShotCard" => cmd_add_shot_card(board, &params),
        "board.addNote" => cmd_add_note(board, &params),
        "board.connect" => cmd_connect(board, &params),
        "board.importFountainScript" => cmd_import_fountain(board, &params),
        "board.queryViewport" => cmd_query_viewport(board, &params),
        "board.buildEditTimelinePlan" => cmd_build_timeline_plan(board, &params),
        "board.exportShotListMarkdown" => cmd_export_markdown(board),
        "board.addColumn" => cmd_add_column(board, &params),
        "board.addReferenceImage" => cmd_add_reference_image(board, &params),
        "board.addPaletteChip" => cmd_add_palette_chip(board, &params),
        "board.moveItem" => cmd_move_item(board, &params),
        "board.deleteItem" => cmd_delete_item(board, &params),
        "board.undo" => Ok(json!({ "undone": board.undo(), "revision": board.revision })),
        "board.redo" => Ok(json!({ "redone": board.redo(), "revision": board.revision })),
        other => Err(format!("unknown storyboard command `{other}`")),
    }
}

/// Execute a Storyboard JSON command against a serialized board JSON document,
/// returning `(next_board_json, command_result_json)`.
pub fn execute_board_json_command(doc: &Value, command: &str, params: Value) -> Result<(Value, Value), String> {
    let mut board = if command == "board.newBoard" || doc.is_null() {
        Storyboard::default()
    } else {
        Storyboard::from_value(doc).map_err(|e| e.to_string())?
    };
    let result = execute_board_command(&mut board, command, params)?;
    let next_doc = board.to_value().map_err(|e| e.to_string())?;
    Ok((next_doc, result))
}

fn cmd_new_board(board: &mut Storyboard, params: &Value) -> Result<Value, String> {
    let title = str_opt(params, "title").unwrap_or("Untitled Storyboard");
    let starter = params.get("starterTemplate").and_then(Value::as_bool).unwrap_or(false);
    let mut fresh = if starter {
        Storyboard::starter_template(title)
    } else {
        Storyboard::new(title)
    };
    if let Some(fps) = f64_opt(params, "fps") {
        fresh.fps = sanitize_f64(fps, DEFAULT_FPS).clamp(1.0, 240.0);
    }
    if let Some(wpm) = f64_opt(params, "wpm") {
        fresh.wpm = sanitize_f64(wpm, DEFAULT_WPM).clamp(60.0, 300.0);
    }
    *board = fresh;
    Ok(json!({
        "boardId": board.board_id,
        "title": board.title,
        "fps": board.fps,
        "wpm": board.wpm,
        "itemCount": board.items.len(),
        "shotCount": board.shot_count(),
    }))
}

fn cmd_add_shot_card(board: &mut Storyboard, params: &Value) -> Result<Value, String> {
    let rect = rect_from_params(params, 280.0, 196.0);
    let order_index = params
        .get("orderIndex")
        .and_then(Value::as_u64)
        .map_or(board.shot_count() as u32, |v| v.min(u64::from(u32::MAX)) as u32);
    let default_shot_num = format!("{:02}A", board.shot_count() + 1);
    let data = ShotCardData {
        shot_number: str_opt(params, "shotNumber").unwrap_or(&default_shot_num).to_owned(),
        scene_heading: str_opt(params, "sceneHeading").unwrap_or("INT. SCENE - DAY").to_owned(),
        title: str_opt(params, "title").unwrap_or("New Shot").to_owned(),
        duration_sec: sanitize_duration_sec(f64_opt(params, "durationSec").unwrap_or(3.0)),
        camera_move: str_opt(params, "cameraMove").map_or(CameraMove::Static, CameraMove::from_str_loose),
        lens_mm: params.get("lensMm").and_then(Value::as_u64).map_or(35, |v| v.clamp(8, 600) as u16),
        speaker: str_opt(params, "speaker").unwrap_or("").to_owned(),
        dialogue_vo: str_opt(params, "dialogueVo").unwrap_or("").to_owned(),
        action_notes: str_opt(params, "actionNotes").unwrap_or("").to_owned(),
        vfx_cues: string_vec_opt(params, "vfxCues"),
        sfx_cues: string_vec_opt(params, "sfxCues"),
        thumbnail_ref: str_opt(params, "thumbnailRef").unwrap_or("").to_owned(),
        status: str_opt(params, "status").map_or(ShotStatus::Draft, ShotStatus::from_str_loose),
        beat_column_id: params.get("beatColumnId").and_then(Value::as_u64),
        order_index,
    };
    let id = board.add_shot_card(rect, data);
    Ok(json!({
        "id": id,
        "shotCount": board.shot_count(),
        "totalRuntimeSec": board.total_runtime_sec(),
    }))
}

fn cmd_add_note(board: &mut Storyboard, params: &Value) -> Result<Value, String> {
    let rect = rect_from_params(params, 240.0, 140.0);
    let data = StickyNoteData {
        title: str_opt(params, "title").unwrap_or("Note").to_owned(),
        body: str_opt(params, "body").unwrap_or("").to_owned(),
        color_hex: str_opt(params, "colorHex").unwrap_or("#3B3424").to_owned(),
        tags: string_vec_opt(params, "tags"),
    };
    let id = board.add_sticky_note(rect, data);
    Ok(json!({ "id": id, "itemCount": board.items.len() }))
}

fn cmd_add_column(board: &mut Storyboard, params: &Value) -> Result<Value, String> {
    let rect = rect_from_params(params, 336.0, 560.0);
    let beat_kind = str_opt(params, "beatKind").map_or(BeatKind::ActI, BeatKind::from_str_loose);
    let title = str_opt(params, "title").unwrap_or(beat_kind.label()).to_owned();
    let color_hex = str_opt(params, "colorHex").unwrap_or(beat_kind.default_hex()).to_owned();
    let column_order = params
        .get("columnOrder")
        .and_then(Value::as_u64)
        .map_or(board.ordered_columns().len() as u32, |v| v.min(u64::from(u32::MAX)) as u32);
    let id = board.add_section_column(
        rect,
        SectionColumnData { title, beat_kind, color_hex, column_order, collapsed: false },
    );
    Ok(json!({ "id": id, "itemCount": board.items.len() }))
}

fn cmd_add_reference_image(board: &mut Storyboard, params: &Value) -> Result<Value, String> {
    let rect = rect_from_params(params, 260.0, 164.0);
    let data = ReferenceImageData {
        label: str_opt(params, "label").unwrap_or("Reference Image").to_owned(),
        asset_ref: str_opt(params, "assetRef").unwrap_or("").to_owned(),
        aspect_ratio: f64_opt(params, "aspectRatio").unwrap_or(16.0 / 9.0),
        caption: str_opt(params, "caption").unwrap_or("").to_owned(),
        accent_hex: str_opt(params, "accentHex").unwrap_or("#394B63").to_owned(),
    };
    let id = board.add_reference_image(rect, data);
    Ok(json!({ "id": id, "itemCount": board.items.len() }))
}

fn cmd_add_palette_chip(board: &mut Storyboard, params: &Value) -> Result<Value, String> {
    let rect = rect_from_params(params, 260.0, 118.0);
    let mut colors = string_vec_opt(params, "colorsHex");
    if colors.is_empty() {
        colors = PaletteChipData::default().colors_hex;
    }
    let data = PaletteChipData {
        name: str_opt(params, "name").unwrap_or("Color Look").to_owned(),
        colors_hex: colors,
        mood_note: str_opt(params, "moodNote").unwrap_or("").to_owned(),
    };
    let id = board.add_palette_chip(rect, data);
    Ok(json!({ "id": id, "itemCount": board.items.len() }))
}

fn cmd_connect(board: &mut Storyboard, params: &Value) -> Result<Value, String> {
    let from_id = params.get("fromId").and_then(Value::as_u64).ok_or_else(|| "missing `fromId`".to_owned())?;
    let to_id = params.get("toId").and_then(Value::as_u64).ok_or_else(|| "missing `toId`".to_owned())?;
    let style = ConnectorStyle {
        label: str_opt(params, "label").unwrap_or("").to_owned(),
        color_hex: str_opt(params, "colorHex").unwrap_or("#6B8CAE").to_owned(),
        curved: params.get("curved").and_then(Value::as_bool).unwrap_or(true),
        dashed: params.get("dashed").and_then(Value::as_bool).unwrap_or(false),
    };
    let id = board.add_connector_styled(from_id, to_id, style).map_err(|e| e.to_string())?;
    Ok(json!({ "id": id, "fromId": from_id, "toId": to_id, "connectorCount": board.connectors.len() }))
}

fn cmd_import_fountain(board: &mut Storyboard, params: &Value) -> Result<Value, String> {
    let script = str_opt(params, "script").ok_or_else(|| "missing `script` string".to_owned())?;
    let wpm = f64_opt(params, "wpm").unwrap_or(board.wpm);
    let replace = params.get("replaceExisting").and_then(Value::as_bool).unwrap_or(true);
    let cfg = RuntimeEstimatorConfig::with_wpm(wpm);
    let summary = generate_storyboard_from_fountain(board, script, &cfg, replace);
    serde_json::to_value(summary).map_err(|e| e.to_string())
}

fn cmd_query_viewport(board: &mut Storyboard, params: &Value) -> Result<Value, String> {
    let viewport = Rect2D::new(
        f64_opt(params, "x").unwrap_or(0.0),
        f64_opt(params, "y").unwrap_or(0.0),
        f64_opt(params, "width").unwrap_or(1920.0),
        f64_opt(params, "height").unwrap_or(1080.0),
    );
    let sorted = params.get("sorted").and_then(Value::as_bool).unwrap_or(true);
    let visible_ids = if sorted {
        board.query_viewport_sorted(viewport)
    } else {
        board.query_viewport(viewport)
    };
    let visible_connectors = board.visible_connectors(&visible_ids, viewport);
    Ok(json!({
        "viewport": viewport,
        "visibleCount": visible_ids.len(),
        "totalItems": board.items.len(),
        "visibleItemIds": visible_ids,
        "visibleConnectorIds": visible_connectors,
    }))
}

fn cmd_build_timeline_plan(board: &Storyboard, params: &Value) -> Result<Value, String> {
    let opts = TimelineBridgeOptions {
        sequence_name: str_opt(params, "sequenceName").map(str::to_owned),
        fps: f64_opt(params, "fps").unwrap_or(board.fps),
        width: params.get("width").and_then(Value::as_u64).map_or(1920, |v| v.clamp(64, 7680) as u32),
        height: params.get("height").and_then(Value::as_u64).map_or(1080, |v| v.clamp(64, 4320) as u32),
        gap_sec: f64_opt(params, "gapSec").unwrap_or(0.0),
        include_captions: params.get("includeCaptions").and_then(Value::as_bool).unwrap_or(true),
        include_sfx: params.get("includeSfx").and_then(Value::as_bool).unwrap_or(true),
        include_vfx: params.get("includeVfx").and_then(Value::as_bool).unwrap_or(true),
    };
    let plan = build_edit_timeline_plan(board, &opts);
    serde_json::to_value(plan).map_err(|e| e.to_string())
}

fn cmd_export_markdown(board: &Storyboard) -> Result<Value, String> {
    let markdown = board.export_shot_list_markdown();
    Ok(json!({
        "title": board.title,
        "shotCount": board.shot_count(),
        "totalRuntimeSec": board.total_runtime_sec(),
        "markdown": markdown,
    }))
}

fn cmd_move_item(board: &mut Storyboard, params: &Value) -> Result<Value, String> {
    let id = params.get("id").and_then(Value::as_u64).ok_or_else(|| "missing `id`".to_owned())?;
    let existing = board.items.get(&id).ok_or_else(|| format!("item {id} not found"))?;
    let new_rect = Rect2D::new(
        f64_opt(params, "x").unwrap_or(existing.rect.x),
        f64_opt(params, "y").unwrap_or(existing.rect.y),
        f64_opt(params, "width").unwrap_or(existing.rect.width),
        f64_opt(params, "height").unwrap_or(existing.rect.height),
    );
    board.move_item(id, new_rect).map_err(|e| e.to_string())?;
    Ok(json!({ "id": id, "rect": new_rect }))
}

fn cmd_delete_item(board: &mut Storyboard, params: &Value) -> Result<Value, String> {
    let id = params.get("id").and_then(Value::as_u64).ok_or_else(|| "missing `id`".to_owned())?;
    board.remove_item(id).map_err(|e| e.to_string())?;
    Ok(json!({ "deletedId": id, "itemCount": board.items.len() }))
}

fn rect_from_params(params: &Value, default_w: f64, default_h: f64) -> Rect2D {
    Rect2D::new(
        f64_opt(params, "x").unwrap_or(0.0),
        f64_opt(params, "y").unwrap_or(0.0),
        f64_opt(params, "width").unwrap_or(default_w),
        f64_opt(params, "height").unwrap_or(default_h),
    )
}

fn str_opt<'a>(params: &'a Value, key: &str) -> Option<&'a str> {
    params.get(key).and_then(Value::as_str)
}

fn f64_opt(params: &Value, key: &str) -> Option<f64> {
    params.get(key).and_then(Value::as_f64)
}

fn string_vec_opt(params: &Value, key: &str) -> Vec<String> {
    params
        .get(key)
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default()
}
