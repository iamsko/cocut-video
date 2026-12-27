use cocut_docuforge::commands::{
    DocuForgeSession, DocuSubStudio, execute_studio_command, list_studio_commands,
    render_preview_rgba,
};
use cocut_docuforge::crime_scene_3d::{evaluate_camera_hermite, fresnel_rim_intensity};
use cocut_docuforge::evidence_desk::{solve_catenary_points, spotlight_falloff};
use cocut_docuforge::cinema_data::format_money_counter;
use cocut_docuforge::history_timeline::{compute_odometer_digits, ink_stamp_impact, typewriter_reveal_count};
use cocut_docuforge::photo_parallax::slice_rgba_depth_planes;
use cocut_docuforge::puppet_rig_2d::{audio_pcm_to_visemes, solve_two_bone_ik};
use cocut_docuforge::story_director::tension_audio_envelope;
use cocut_docuforge::xray_exploded::layout_leader_labels;
use cocut_docuforge::{Vec2, Vec3};
use serde_json::json;

#[test]
fn all_34_commands_are_listed_and_executable() {
    let list = list_studio_commands();
    let cmds = list.get("commands").and_then(|v| v.as_array()).unwrap();
    assert_eq!(cmds.len(), 34);

    let mut session = DocuForgeSession::default();
    let calls = [
        ("docu.listStudios", json!({})),
        ("docu.selectStudio", json!({ "studio": "evidence_desk" })),
        ("docu.crime3d.buildRoom", json!({ "kind": "cabin", "width_m": 6.0, "depth_m": 8.0 })),
        ("docu.crime3d.addMannequin", json!({ "id": "m1", "position": [0.0, 0.0, 0.0] })),
        ("docu.crime3d.addSightline", json!({ "origin": [0.0, 1.5, 0.0], "target": [3.0, 1.5, 4.0] })),
        ("docu.crime3d.setCameraPath", json!({ "keyframes": [{ "time_s": 0.0, "position": { "x": 0.0, "y": 2.0, "z": 6.0 }, "tangent": { "x": 0.0, "y": 0.0, "z": 0.0 }, "target": { "x": 0.0, "y": 1.0, "z": 0.0 }, "fov_deg": 40.0 }], "time_s": 0.5 })),
        ("docu.evidence.placeDocument", json!({ "id": "doc_1", "title": "Memo", "center": [-0.3, 0.0] })),
        ("docu.evidence.addHighlight", json!({ "doc_id": "doc_1", "start": [-0.2, 0.0], "end": [0.2, 0.0] })),
        ("docu.evidence.setMagnifier", json!({ "enabled": true, "center": [0.1, 0.1], "zoom": 3.0 })),
        ("docu.evidence.linkPinboard", json!({ "from_doc": "doc_1", "to_doc": "doc_2", "sag": 0.15 })),
        ("docu.data.buildChart", json!({ "kind": "crash", "values": [100.0, 80.0, 25.0] })),
        ("docu.data.moneyCounter", json!({ "target": 4_250_000_000.0, "progress": 1.0 })),
        ("docu.data.scaleStack3d", json!({ "items": [{ "label": "A", "value": 100.0 }, { "label": "B", "value": 900.0 }], "unit_value": 10.0 })),
        ("docu.data.connectionWeb", json!({ "nodes": [{ "id": "n1", "label": "A", "position": { "x": -0.2, "y": 0.0 }, "cue_time_s": 0.0, "weight": 1.0 }, { "id": "n2", "label": "B", "position": { "x": 0.2, "y": 0.0 }, "cue_time_s": 0.5, "weight": 1.0 }], "edges": [{ "from_id": "n1", "to_id": "n2", "strength": 1.0 }] })),
        ("docu.parallax.sliceDepth", json!({ "width": 8, "height": 8, "plane_count": 4 })),
        ("docu.parallax.setAtmosphere", json!({ "kind": "rain", "density": 0.6, "time_s": 1.5 })),
        ("docu.parallax.setCameraPush", json!({ "dolly": 0.3, "pan_x": 0.1, "pan_y": -0.05 })),
        ("docu.puppet.rigBones", json!({ "target": [0.35, 0.1] })),
        ("docu.puppet.syncVoiceover", json!({ "samples": [0.0, 0.4, -0.4, 0.2, -0.2, 0.0], "sample_rate_hz": 16000, "hop_ms": 10 })),
        ("docu.puppet.applyHeadPose", json!({ "yaw_deg": 18.0, "pitch_deg": -5.0, "roll_deg": 4.0, "blink": 0.2, "mouth_open": 0.7 })),
        ("docu.zoom.addOctaveLayer", json!({ "id": "city", "octave": 4.0 })),
        ("docu.zoom.evaluateAtOctave", json!({ "octave": 64.0 })),
        ("docu.history.addEraEvent", json!({ "year": 1912.0, "title": "Titanic" })),
        ("docu.history.scrollToYear", json!({ "year": 2026.0, "progress": 0.5 })),
        ("docu.xray.setCutawayPlane", json!({ "enabled": true, "offset": 0.2, "rim_glow": 1.0 })),
        ("docu.xray.explodeParts", json!({ "explode_t": 0.75, "parts": [{ "id": "p1", "label": "Shell", "rest_pos": { "x": 0.0, "y": 0.0, "z": 0.0 }, "explode_dir": { "x": 1.0, "y": 0.0, "z": 0.0 }, "explode_distance": 1.5, "current_pos": { "x": 0.0, "y": 0.0, "z": 0.0 } }] })),
        ("docu.physics.addBody", json!({ "id": "ball", "position": [0.0, 3.0, 0.0] })),
        ("docu.physics.addCable", json!({ "id": "wire", "segments": 8 })),
        ("docu.physics.addDominoChain", json!({ "id": "chain", "count": 6 })),
        ("docu.physics.stepSimulation", json!({ "duration_s": 0.5 })),
        ("docu.story.planTensionArc", json!({ "title": "The Vault", "total_duration_s": 300.0 })),
        ("docu.story.generateChapters", json!({})),
        ("docu.story.addCitation", json!({ "source_name": "SEC Filing 10-K" })),
        ("docu.renderFrame", json!({ "width": 160, "height": 90 })),
    ];

    for (cmd, params) in calls {
        let res = execute_studio_command(&mut session, cmd, params);
        assert!(res.is_ok(), "command `{cmd}` failed: {:?}", res.err());
    }
    assert_eq!(session.crime3d.camera_path.len(), 1);
    assert!(!session.last_frame.is_empty());
    assert!(!session.parallax.cached_planes.is_empty());
    session.trim_caches();
    assert!(session.last_frame.is_empty());
    assert!(session.parallax.cached_planes.is_empty());
}

#[test]
fn render_preview_rgba_works_for_all_10_studios_and_zero_dims() {
    let mut session = DocuForgeSession::default();
    for studio in DocuSubStudio::ALL {
        session.active_studio = studio;
        let (w, h, px) = render_preview_rgba(&session, 128, 72);
        assert_eq!(w, 128);
        assert_eq!(h, 72);
        assert_eq!(px.len(), 128 * 72 * 4);
    }
    let (zw, zh, zpx) = render_preview_rgba(&session, 0, 0);
    assert!(zw >= 32 && zh >= 32);
    assert_eq!(zpx.len(), (zw * zh * 4) as usize);
}

#[test]
fn edge_cases_and_nan_clamping_are_finite() {
    let origin = Vec2::default();

    let (val, text) = format_money_counter(f64::NAN, f64::INFINITY, "$");
    assert!(val.is_finite());
    assert!(!text.is_empty());

    let digits = compute_odometer_digits(f64::NAN);
    assert_eq!(digits.len(), 4);
    let (sc, op) = ink_stamp_impact(f64::NEG_INFINITY);
    assert!(sc.is_finite() && op.is_finite());
    assert_eq!(typewriter_reveal_count("hello", 0.6), 3);

    let empty_planes = slice_rgba_depth_planes(&[], 0, 0, 4);
    assert!(empty_planes.is_empty());
    assert!(audio_pcm_to_visemes(&[], 16_000, 40).is_empty());

    let (tension, db, gain) = tension_audio_envelope(&[], f64::NAN);
    assert!(tension.is_finite() && db.is_finite() && gain.is_finite());

    let cat = solve_catenary_points(origin, origin, f64::NAN, 0);
    assert!(cat.len() >= 2);
    assert!(spotlight_falloff(origin, origin, 0.0).is_finite());

    let (pos, tgt, fov) = evaluate_camera_hermite(&[], f64::NAN);
    assert!(pos.x.is_finite() && tgt.y.is_finite() && fov.is_finite());
    assert!(fresnel_rim_intensity(pos, tgt, f64::NAN).is_finite());

    let (_, elbow, wrist) = solve_two_bone_ik(origin, origin, 0.0, f64::NAN);
    assert!(elbow.x.is_finite() && wrist.y.is_finite());

    let lbls = layout_leader_labels(&[], 0.1);
    assert!(lbls.is_empty());
    let _ = Vec3::default();
}
