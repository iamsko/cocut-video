//! Comprehensive unit & stress tests for CoCut Storyboard:
//! - 10,000-card quadtree viewport culling (< 2ms query budget, exact match vs brute force)
//! - All 5 item types, directional connectors, snap alignment guides, delta undo/redo, deterministic JSON
//! - Pure-Rust Fountain screenplay parsing, WPM runtime math, and 1-click board generation
//! - CoCut Edit timeline bridge compilation & JSON round-trip
//! - Full `board.*` JSON Command API coverage and NaN/Inf/0x0 edge-case hardening

#![forbid(unsafe_code)]

use std::collections::BTreeSet;
use std::time::{Duration, Instant};

use cocut_mods::filter_command_list_json;
use cocut_storyboard::{
    BOARD_COMMAND_IDS, BeatKind, BoardCamera, BoardItemKind, COCUT_TICKS_PER_SECOND, CameraMove,
    FountainElement, PaletteChipData, Rect2D, ReferenceImageData, RuntimeEstimatorConfig,
    SAMPLE_FOUNTAIN_SCRIPT, SectionColumnData, ShotCardData, ShotStatus, SnapGuide, StickyNoteData,
    Storyboard, TimelineBridgeOptions, build_edit_timeline_plan, estimate_spoken_duration_sec,
    execute_board_command, execute_board_json_command, generate_storyboard_from_fountain,
    list_board_commands, parse_fountain, render_board_json_rgba, seconds_to_ticks,
    timeline_plan_from_json, timeline_plan_to_json,
};
use serde_json::{Value, json};

#[test]
fn stress_10000_card_quadtree_viewport_query_under_2ms() {
    let mut board = Storyboard::new("Stress 10k Board");
    let mut batch = Vec::with_capacity(10_000);

    for row in 0..100u32 {
        for col in 0..100u32 {
            let idx = row * 100 + col;
            let rect = Rect2D::new(f64::from(col) * 320.0, f64::from(row) * 240.0, 260.0, 180.0);
            let card = ShotCardData {
                shot_number: format!("{:04}A", idx + 1),
                title: format!("Shot #{idx}"),
                duration_sec: 2.5,
                order_index: idx,
                ..ShotCardData::default()
            };
            batch.push((rect, 10, BoardItemKind::ShotCard(card)));
        }
    }

    let inserted = board.bulk_insert_items_unchecked(batch);
    assert_eq!(inserted.len(), 10_000);
    assert_eq!(board.items.len(), 10_000);
    board.rebuild_spatial_index();

    let viewport = Rect2D::new(12_000.0, 9_000.0, 1920.0, 1080.0);
    let expected: BTreeSet<u64> = board
        .items
        .iter()
        .filter_map(|(&id, item)| item.rect.intersects(viewport).then_some(id))
        .collect();
    assert!(!expected.is_empty());
    assert!(expected.len() < 120, "expected culled subset, got {}", expected.len());

    let mut out = Vec::with_capacity(128);
    // Warm up once, then measure 25 queries to avoid single-sample jitter.
    board.query_viewport_into(viewport, &mut out);
    let unique_count = out.iter().copied().collect::<BTreeSet<u64>>().len();
    assert_eq!(unique_count, out.len(), "quadtree must never emit duplicate IDs");
    assert_eq!(out.iter().copied().collect::<BTreeSet<u64>>(), expected);

    let runs = 25u32;
    let start = Instant::now();
    for _ in 0..runs {
        board.query_viewport_into(viewport, &mut out);
        assert_eq!(out.len(), expected.len());
    }
    let avg = start.elapsed() / runs;
    assert!(
        avg < Duration::from_millis(2),
        "10,000-card quadtree viewport query took {avg:?} (budget < 2ms)"
    );
}

#[test]
fn five_item_types_connectors_undo_redo_and_deterministic_json() -> Result<(), String> {
    let mut board = Storyboard::new("Pre-Production Master");
    let col_id = board.add_section_column(
        Rect2D::new(0.0, 0.0, 340.0, 600.0),
        SectionColumnData {
            title: "Act I".to_owned(),
            beat_kind: BeatKind::ActI,
            column_order: 0,
            ..SectionColumnData::default()
        },
    );
    let shot_id = board.add_shot_card(
        Rect2D::new(24.0, 72.0, 280.0, 196.0),
        ShotCardData {
            shot_number: "01A".to_owned(),
            scene_heading: "INT. LAB - NIGHT".to_owned(),
            title: "Hero Enters".to_owned(),
            duration_sec: 4.0,
            camera_move: CameraMove::DollyIn,
            lens_mm: 50,
            speaker: "ALEX".to_owned(),
            dialogue_vo: "Powering up the array.".to_owned(),
            vfx_cues: vec!["Volumetric glow".to_owned()],
            sfx_cues: vec!["Sub power hum".to_owned()],
            status: ShotStatus::Approved,
            beat_column_id: Some(col_id),
            order_index: 0,
            ..ShotCardData::default()
        },
    );
    let note_id = board.add_sticky_note(Rect2D::new(380.0, 72.0, 220.0, 130.0), StickyNoteData::default());
    let ref_id = board.add_reference_image(Rect2D::new(380.0, 220.0, 240.0, 150.0), ReferenceImageData::default());
    let pal_id = board.add_palette_chip(Rect2D::new(380.0, 390.0, 240.0, 118.0), PaletteChipData::default());

    assert_eq!(board.items.len(), 5);
    assert!(board.add_connector(shot_id, shot_id, "bad").is_err());
    assert!(board.add_connector(shot_id, 99_999, "missing").is_err());

    let conn_id = board.add_connector(shot_id, note_id, "Continuity").map_err(|e| e.to_string())?;
    assert_eq!(board.connectors.len(), 1);
    assert!(board.items.contains_key(&ref_id));
    assert!(board.items.contains_key(&pal_id));

    // Move + undo + redo
    board.move_item(note_id, Rect2D::new(500.0, 100.0, 220.0, 130.0)).map_err(|e| e.to_string())?;
    let moved_x = board.items.get(&note_id).map(|i| i.rect.x);
    assert_eq!(moved_x, Some(500.0));
    assert!(board.undo());
    assert_eq!(board.items.get(&note_id).map(|i| i.rect.x), Some(380.0));
    assert!(board.redo());
    assert_eq!(board.items.get(&note_id).map(|i| i.rect.x), Some(500.0));

    // Delete cascades attached connector; undo restores both item and connector.
    board.remove_item(note_id).map_err(|e| e.to_string())?;
    assert!(!board.items.contains_key(&note_id));
    assert!(!board.connectors.contains_key(&conn_id));
    assert!(board.undo());
    assert!(board.items.contains_key(&note_id));
    assert!(board.connectors.contains_key(&conn_id));

    // Collab-ready deterministic JSON serialization round-trip
    let json_a = board.to_deterministic_json().map_err(|e| e.to_string())?;
    let restored = Storyboard::from_json(&json_a).map_err(|e| e.to_string())?;
    let json_b = restored.to_deterministic_json().map_err(|e| e.to_string())?;
    assert_eq!(board, restored);
    assert_eq!(json_a, json_b);
    Ok(())
}

#[test]
fn snap_alignment_guides_and_layered_hit_testing() {
    let mut board = Storyboard::new("Snap Test");
    let col_id = board.add_section_column(Rect2D::new(0.0, 0.0, 400.0, 500.0), SectionColumnData::default());
    let card_a = board.add_shot_card(Rect2D::new(50.0, 80.0, 200.0, 140.0), ShotCardData::default());
    let card_b = board.add_shot_card(Rect2D::new(320.0, 260.0, 200.0, 140.0), ShotCardData::default());

    // Hit test inside both column and shot card picks higher z_index (ShotCard).
    assert_eq!(board.hit_test(100.0, 120.0), Some(card_a));
    // Hit test inside column only picks SectionColumn.
    assert_eq!(board.hit_test(10.0, 10.0), Some(col_id));

    // Drag card_b close to card_a's left edge (x=50) and top edge (y=80).
    let snap = board.compute_snap_guides(card_b, Rect2D::new(55.0, 76.0, 200.0, 140.0), 8.0);
    assert!((snap.snapped_rect.x - 50.0).abs() < 1e-6);
    assert!((snap.snapped_rect.y - 80.0).abs() < 1e-6);
    assert!(snap.guides.iter().any(|g| matches!(g, SnapGuide::Vertical { .. })));
    assert!(snap.guides.iter().any(|g| matches!(g, SnapGuide::Horizontal { .. })));
}

#[test]
fn fountain_parser_elements_wpm_math_and_board_generation() {
    let script = r#"Title: Orbital Drift
Author: Studio Writer

/*
Hidden deleted scene that must never appear in parsed elements.
INT. DELETED ROOM - DAY
*/

# Act I

= Opening discovery beat

INT./EXT. HANGAR BAY - DAWN #10A#

WIDE DRONE tracks across frost-covered wings. [[VFX: Cold breath vapor]] [[SFX: Wind howl]]

@Dr. Vance (V.O.)
(quietly)
One two three four five six seven eight nine ten.

CUT TO:

.LATER ON THE RUNWAY

CLOSE ON the ignition switch. [[Director note: shoot 120fps slow-mo]]

> FADE OUT.
"#;

    let doc_120 = parse_fountain(script, &RuntimeEstimatorConfig::with_wpm(120.0));
    let doc_240 = parse_fountain(script, &RuntimeEstimatorConfig::with_wpm(240.0));

    assert_eq!(doc_120.title_page.get("title").map(String::as_str), Some("Orbital Drift"));
    assert_eq!(doc_120.scenes.len(), 2);
    assert_eq!(doc_120.scenes[0].scene_number.as_deref(), Some("10A"));
    assert_eq!(doc_120.dialogue_word_count, 10);
    assert!(!doc_120.elements.iter().any(|e| matches!(e, FountainElement::SceneHeading { text, .. } if text.contains("DELETED"))));
    assert!(doc_120.elements.iter().any(|e| matches!(e, FountainElement::Parenthetical { .. })));
    assert!(doc_120.elements.iter().any(|e| matches!(e, FountainElement::Transition { text } if text == "CUT TO:")));
    assert!(doc_120.elements.iter().any(|e| matches!(e, FountainElement::Transition { text } if text == "FADE OUT.")));

    // Exact spoken-word WPM math: 10 words at 120 WPM = 5.0s, at 240 WPM = 2.5s
    let t_120 = estimate_spoken_duration_sec("one two three four five six seven eight nine ten", 120.0);
    let t_240 = estimate_spoken_duration_sec("one two three four five six seven eight nine ten", 240.0);
    assert!((t_120 - 5.0).abs() < 1e-6);
    assert!((t_240 - 2.5).abs() < 1e-6);
    assert!(doc_120.estimated_runtime_sec > doc_240.estimated_runtime_sec);

    // 1-click board generation + single undo revert
    let mut board = Storyboard::new("Before");
    let summary = generate_storyboard_from_fountain(&mut board, script, &RuntimeEstimatorConfig::with_wpm(150.0), true);
    assert_eq!(summary.title, "Orbital Drift");
    assert_eq!(summary.scenes_count, 2);
    assert!(summary.columns_created >= 1);
    assert!(summary.shots_created >= 2);
    assert_eq!(summary.notes_created, 1);
    assert_eq!(summary.connectors_created, summary.shots_created.saturating_sub(1));

    let shots = board.ordered_shots();
    let has_vfx_and_sfx = shots.iter().any(|it| match &it.kind {
        BoardItemKind::ShotCard(s) => !s.vfx_cues.is_empty() && !s.sfx_cues.is_empty(),
        _ => false,
    });
    assert!(has_vfx_and_sfx);
    assert!(board.undo());
    assert!(board.items.is_empty());
}

#[test]
fn edit_timeline_bridge_round_trip_and_ticks_accuracy() -> Result<(), String> {
    let mut board = Storyboard::new("Signal");
    let summary = generate_storyboard_from_fountain(
        &mut board,
        SAMPLE_FOUNTAIN_SCRIPT,
        &RuntimeEstimatorConfig::with_wpm(150.0),
        true,
    );
    assert!(summary.shots_created >= 3);

    let opts = TimelineBridgeOptions {
        sequence_name: Some("Midnight Signal Cut".to_owned()),
        fps: 24.0,
        width: 1920,
        height: 1080,
        gap_sec: 0.0,
        include_captions: true,
        include_sfx: true,
        include_vfx: true,
    };
    let plan = build_edit_timeline_plan(&board, &opts);

    assert_eq!(plan.sequence_name, "Midnight Signal Cut");
    assert_eq!(plan.ticks_per_second, COCUT_TICKS_PER_SECOND);
    assert_eq!(plan.tracks.len(), 4);
    assert_eq!(plan.shot_count, summary.shots_created);
    assert_eq!(plan.tracks[0].clips.len(), summary.shots_created);
    assert!(!plan.markers.is_empty());
    assert!(!plan.captions.is_empty());
    assert!(!plan.audio_cues.is_empty());
    assert!(!plan.vfx_handoffs.is_empty());

    // Verify monotonic non-overlapping clip timings and exact ticks math
    let mut expected_start = 0.0;
    for clip in &plan.tracks[0].clips {
        assert!((clip.start_sec - expected_start).abs() < 1e-6);
        assert_eq!(clip.start_ticks, seconds_to_ticks(clip.start_sec));
        assert_eq!(clip.duration_ticks, seconds_to_ticks(clip.duration_sec));
        expected_start += clip.duration_sec;
    }
    assert!((plan.total_duration_sec - expected_start).abs() < 1e-6);

    // JSON round-trip
    let json_text = timeline_plan_to_json(&plan).map_err(|e| e.to_string())?;
    let decoded = timeline_plan_from_json(&json_text).map_err(|e| e.to_string())?;
    assert_eq!(plan, decoded);
    Ok(())
}

#[test]
fn command_api_all_required_commands_and_markdown_export() -> Result<(), String> {
    let listing = list_board_commands();
    let (count, cmds) = filter_command_list_json(listing, Some("board."));
    assert_eq!(count, BOARD_COMMAND_IDS.len());
    for required in [
        "board.newBoard",
        "board.addShotCard",
        "board.addNote",
        "board.connect",
        "board.importFountainScript",
        "board.queryViewport",
        "board.buildEditTimelinePlan",
        "board.exportShotListMarkdown",
    ] {
        assert!(
            cmds.iter().any(|c| c.get("id").and_then(Value::as_str) == Some(required)),
            "missing command descriptor `{required}`"
        );
    }

    let (doc, new_res) = execute_board_json_command(
        &Value::Null,
        "board.newBoard",
        json!({"title": "Launch Trailer", "fps": 24.0, "wpm": 150.0}),
    )?;
    assert_eq!(new_res.get("title").and_then(Value::as_str), Some("Launch Trailer"));

    let mut board = Storyboard::from_value(&doc).map_err(|e| e.to_string())?;
    let col_res = execute_board_command(&mut board, "board.addColumn", json!({"title": "Hook", "beatKind": "hook"}))?;
    let col_id = col_res.get("id").and_then(Value::as_u64).ok_or("missing column id")?;

    let s1 = execute_board_command(
        &mut board,
        "board.addShotCard",
        json!({
            "x": 20.0, "y": 80.0, "shotNumber": "01A", "title": "City Aerial",
            "durationSec": 4.0, "cameraMove": "drone", "lensMm": 24,
            "speaker": "VO", "dialogueVo": "Opening hook line.",
            "vfxCues": ["Rain glow"], "sfxCues": ["Thunder boom"],
            "beatColumnId": col_id
        }),
    )?;
    let s1_id = s1.get("id").and_then(Value::as_u64).ok_or("missing s1 id")?;

    let note = execute_board_command(
        &mut board,
        "board.addNote",
        json!({"x": 360.0, "y": 80.0, "title": "Color Note", "body": "Keep shadows cool"}),
    )?;
    let note_id = note.get("id").and_then(Value::as_u64).ok_or("missing note id")?;

    let _ = execute_board_command(&mut board, "board.addReferenceImage", json!({"x": 360.0, "y": 240.0, "label": "Dusk Ref"}))?;
    let _ = execute_board_command(&mut board, "board.addPaletteChip", json!({"x": 360.0, "y": 420.0, "name": "Nocturne"}))?;
    let conn = execute_board_command(&mut board, "board.connect", json!({"fromId": s1_id, "toId": note_id, "label": "Look"}))?;
    assert_eq!(conn.get("connectorCount").and_then(Value::as_u64), Some(1));

    let vp = execute_board_command(
        &mut board,
        "board.queryViewport",
        json!({"x": 0.0, "y": 0.0, "width": 1000.0, "height": 800.0}),
    )?;
    assert_eq!(vp.get("visibleCount").and_then(Value::as_u64), Some(5));

    let plan_val = execute_board_command(&mut board, "board.buildEditTimelinePlan", json!({"fps": 24.0}))?;
    assert_eq!(plan_val.get("shot_count").and_then(Value::as_u64), Some(1));

    let md_val = execute_board_command(&mut board, "board.exportShotListMarkdown", json!({}))?;
    let md_text = md_val.get("markdown").and_then(Value::as_str).unwrap_or("");
    assert!(md_text.contains("| 01A |"));
    assert!(md_text.contains("City Aerial"));

    // Import Fountain via JSON command
    let import_res = execute_board_command(
        &mut board,
        "board.importFountainScript",
        json!({"script": SAMPLE_FOUNTAIN_SCRIPT, "wpm": 160.0, "replaceExisting": true}),
    )?;
    assert!(import_res.get("shots_created").and_then(Value::as_u64).unwrap_or(0) >= 3);

    // Move, delete, undo, redo
    let first_id = board.items.keys().next().copied().ok_or("no items after import")?;
    let _ = execute_board_command(&mut board, "board.moveItem", json!({"id": first_id, "x": 120.0, "y": 90.0}))?;
    let _ = execute_board_command(&mut board, "board.deleteItem", json!({"id": first_id}))?;
    let _ = execute_board_command(&mut board, "board.undo", json!({}))?;
    assert!(board.items.contains_key(&first_id));
    let _ = execute_board_command(&mut board, "board.redo", json!({}))?;
    assert!(!board.items.contains_key(&first_id));
    Ok(())
}

#[test]
fn edge_cases_nan_inf_zero_dimensions_and_rgba_overview() -> Result<(), String> {
    let mut board = Storyboard::new("");
    let bad_rect = Rect2D::new(f64::NAN, f64::INFINITY, -50.0, f64::NEG_INFINITY);
    assert!(bad_rect.x.is_finite() && bad_rect.y.is_finite());
    assert_eq!(bad_rect.width, 0.0);
    assert_eq!(bad_rect.height, 0.0);

    let id = board.add_shot_card(
        bad_rect,
        ShotCardData { duration_sec: f64::NAN, lens_mm: 0, ..ShotCardData::default() },
    );
    let item = board.items.get(&id).ok_or("shot missing")?;
    assert!(item.rect.width >= 24.0 && item.rect.height >= 24.0);
    assert!(board.total_runtime_sec().is_finite() && board.total_runtime_sec() >= 0.1);

    // Unclosed Fountain omissions & notes must terminate cleanly
    let malformed = "INT. ROOM - DAY\n\nSome action [[unclosed note\n/* unclosed comment forever";
    let parsed = parse_fountain(malformed, &RuntimeEstimatorConfig::with_wpm(f64::NAN));
    assert_eq!(parsed.scenes.len(), 1);
    assert!(parsed.estimated_runtime_sec.is_finite());

    // 0x0 and huge RGBA overview render bounds are safely clamped
    let (w0, h0, px0) = board.render_overview_rgba(0, 0);
    assert_eq!(px0.len(), (w0 as usize) * (h0 as usize) * 4);
    let doc_val = board.to_value().map_err(|e| e.to_string())?;
    let rendered = render_board_json_rgba(&doc_val, 320, 180).ok_or("rgba render failed")?;
    assert_eq!((rendered.0, rendered.1), (320, 180));
    assert_eq!(rendered.2.len(), 320 * 180 * 4);
    Ok(())
}

#[test]
fn camera_world_screen_round_trip_and_zoom_anchor() {
    let mut cam = BoardCamera { pan_x: 120.0, pan_y: -45.0, zoom: 1.25 };
    let origin = egui::pos2(100.0, 60.0);
    let screen = cam.world_to_screen(origin, 420.0, 310.0);
    let (wx, wy) = cam.screen_to_world(origin, screen);
    assert!((wx - 420.0).abs() < 1e-3);
    assert!((wy - 310.0).abs() < 1e-3);

    // Cursor-centered zoom keeps world point under cursor anchored
    let pivot = egui::pos2(540.0, 320.0);
    let (before_x, before_y) = cam.screen_to_world(origin, pivot);
    cam.zoom_at(origin, pivot, 1.5);
    let (after_x, after_y) = cam.screen_to_world(origin, pivot);
    assert!((before_x - after_x).abs() < 1e-3);
    assert!((before_y - after_y).abs() < 1e-3);

    cam.fit_bounds(Rect2D::new(0.0, 0.0, 1600.0, 900.0), egui::vec2(1280.0, 720.0));
    assert!(cam.zoom >= BoardCamera::MIN_ZOOM && cam.zoom <= BoardCamera::MAX_ZOOM);
}
