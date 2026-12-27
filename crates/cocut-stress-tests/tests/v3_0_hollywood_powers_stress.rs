//! CoCut v3.0.0 Hollywood Powers, Audio Stems, Dialogue Rescue, MCP 5.0 Temporal X-Ray,
//! AI Cinematographer, BM25 Discovery & Tool-Ceiling Stress Suite.

#![forbid(unsafe_code)]

use std::path::Path;

use cocut_audio_dsp::hollywood_audio::{
    DialogueRescueConfig, rescue_dialogue, separate_stems_and_beats, synthesize_room_tone,
};
use cocut_automation::CoCutMcp;
use cocut_automation::mcp_v3::{COMPACT_GATEWAY_TOOLS, McpV3TokenEngine};
use cocut_automation::mcp_v5::{
    ai_cinematographer_audit_and_match, hollywood_catalog_resource_json, retention_energy_critic,
    temporal_xray_audit,
};
use cocut_engine::Session;
use cocut_hollywood::{HollywoodChainStep, HollywoodFrame, catalog, execute_chain, execute_power, power_spec};
use serde_json::json;

const EXPECTED_IDS: [&str; 20] = [
    "depth_relight",
    "hyper_track",
    "camera_physics",
    "optical_film",
    "atmosphere",
    "spiderverse",
    "match_morph",
    "kinetic_type",
    "stem_energy",
    "ai_cinematographer",
    "clean_plate",
    "camera_solver",
    "restore_upscale",
    "film_stocks",
    "particles_3d",
    "mesh_warp",
    "dialogue_rescue",
    "sky_relight",
    "aces_look_dna",
    "mocap_rig",
];

fn synthetic_scene(w: u32, h: u32, shift: f32) -> HollywoodFrame {
    let mut frame = HollywoodFrame::new_filled(w, h, [0.0, 0.0, 0.0, 1.0]);
    for y in 0..h {
        for x in 0..w {
            let fx = x as f32 / w.max(1) as f32;
            let fy = y as f32 / h.max(1) as f32;
            let dx = fx - (0.5 + shift);
            let dy = fy - 0.55;
            let in_subject = dx * dx + dy * dy < 0.05;
            let is_sky = fy < 0.35;
            let px = if in_subject {
                [0.72, 0.54, 0.42, 1.0]
            } else if is_sky {
                [0.28 + 0.18 * fx, 0.46 + 0.12 * fy, 0.82, 1.0]
            } else {
                [0.14 + 0.15 * fx, 0.16 + 0.12 * fy, 0.18, 1.0]
            };
            frame.set_pixel(x, y, px);
        }
    }
    frame
}

fn synthetic_beat_audio(sample_rate: u32, duration_sec: f32, bpm: f32) -> Vec<f32> {
    let total = (sample_rate as f32 * duration_sec).round() as usize;
    let beat_period = (60.0 / bpm.max(1.0)) * sample_rate as f32;
    let mut out = vec![0.0_f32; total];
    for (i, slot) in out.iter_mut().enumerate() {
        let t = i as f32 / sample_rate.max(1) as f32;
        let phase = (i as f32) % beat_period.max(1.0);
        let kick_env = (-phase / (sample_rate as f32 * 0.04)).exp();
        let kick = (t * core::f32::consts::TAU * 65.0).sin() * kick_env * 0.75;
        let voice = (t * core::f32::consts::TAU * 440.0).sin() * 0.12;
        *slot = (kick + voice).clamp(-0.98, 0.98);
    }
    out
}

fn assert_finite_frame(frame: &HollywoodFrame, label: &str) {
    assert!(!frame.rgba.is_empty(), "{label}: frame rgba empty");
    assert!(
        frame.rgba.iter().all(|v| v.is_finite()),
        "{label}: frame contains NaN or Inf"
    );
}

fn run_single_power(id: &str, params: serde_json::Value, with_prev: bool) {
    let mut frame = synthetic_scene(48, 32, 0.0);
    let prev = with_prev.then(|| synthetic_scene(48, 32, -0.04));
    let res = execute_power(id, &params, &mut frame, prev.as_ref());
    assert!(res.is_ok(), "{id} failed: {:?}", res.err());
    if let Ok(report) = res {
        assert_eq!(report.power_id, id);
        assert!(report.width > 0 && report.height > 0);
    }
    assert_finite_frame(&frame, id);
}

#[test]
fn stress_01_workspace_version_3_0_and_featherweight_hollywood() {
    let manifest_path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../Cargo.toml");
    let cargo_toml = std::fs::read_to_string(&manifest_path).unwrap_or_default();
    assert!(!cargo_toml.is_empty(), "failed to read root Cargo.toml");
    assert!(cargo_toml.contains("version = \"3.0.0\""), "workspace version must be 3.0.0");
    assert!(
        cargo_toml.contains("cocut-hollywood = { path = \"crates/cocut-hollywood\" }"),
        "root Cargo.toml missing cocut-hollywood workspace dep"
    );
    assert!(
        cargo_toml.contains("[profile.featherweight.package.cocut-hollywood]"),
        "featherweight profile missing cocut-hollywood opt-level = 3 override"
    );
}

#[test]
fn stress_02_catalog_contains_all_20_powers_sorted() {
    let powers = catalog();
    assert_eq!(powers.len(), 20);
    for (idx, expected_id) in EXPECTED_IDS.iter().enumerate() {
        let p = &powers[idx];
        assert_eq!(p.number, (idx + 1) as u8);
        assert_eq!(p.id, *expected_id);
        assert!(!p.name.is_empty());
        assert!(!p.summary.is_empty());
        assert!(!p.pro_equivalent.is_empty());
    }
}

#[test]
fn stress_03_power_spec_lookup_and_unknown_rejection() {
    for id in EXPECTED_IDS {
        assert!(power_spec(id).is_some(), "missing spec for {id}");
    }
    assert!(power_spec("nonexistent_hollywood_power").is_none());
    let mut frame = synthetic_scene(16, 16, 0.0);
    assert!(execute_power("nonexistent_hollywood_power", &json!({}), &mut frame, None).is_err());
}

#[test]
fn stress_04_power_01_depth_relight_executes_finite() {
    run_single_power("depth_relight", json!({"key_intensity": 0.7, "rim_intensity": 0.4}), false);
}

#[test]
fn stress_05_power_02_hyper_track_executes_with_prev() {
    run_single_power("hyper_track", json!({"outline": true, "speed_lines": true}), true);
}

#[test]
fn stress_06_power_03_camera_physics_executes_finite() {
    run_single_power("camera_physics", json!({"mode": "handheld", "intensity": 0.5}), false);
}

#[test]
fn stress_07_power_04_optical_film_executes_finite() {
    run_single_power("optical_film", json!({"flare": 0.6, "halation": 0.5}), false);
}

#[test]
fn stress_08_power_05_atmosphere_executes_finite() {
    run_single_power("atmosphere", json!({"god_rays": 0.5, "dust": 0.4}), false);
}

#[test]
fn stress_09_power_06_spiderverse_executes_with_prev() {
    run_single_power("spiderverse", json!({"echo_strength": 0.5, "stepped_fps": 12}), true);
}

#[test]
fn stress_10_power_07_match_morph_executes_with_prev() {
    run_single_power("match_morph", json!({"blend": 0.4}), true);
}

#[test]
fn stress_11_power_08_kinetic_type_executes_finite() {
    run_single_power("kinetic_type", json!({"text": "COCUT", "bass_pulse": 0.6}), false);
}

#[test]
fn stress_12_power_09_stem_energy_audio_and_registry() {
    run_single_power("stem_energy", json!({}), false);
    let audio = synthetic_beat_audio(16_000, 3.0, 120.0);
    let res = separate_stems_and_beats(&audio, 16_000);
    assert_eq!(res.kick.len(), audio.len());
    assert_eq!(res.snare.len(), audio.len());
    assert_eq!(res.bass.len(), audio.len());
    assert_eq!(res.vocals.len(), audio.len());
    assert_eq!(res.melody.len(), audio.len());
    assert!(res.bpm_estimate.is_finite());
    assert!((60.0..=190.0).contains(&res.bpm_estimate));
    assert!(!res.energy_curve.is_empty());
}

#[test]
fn stress_13_power_10_ai_cinematographer_shot_match_and_registry() {
    run_single_power("ai_cinematographer", json!({"target_luma": 0.5}), false);
    let mut shots = vec![
        HollywoodFrame::new_filled(24, 16, [0.60, 0.52, 0.46, 1.0]),
        HollywoodFrame::new_filled(24, 16, [0.18, 0.16, 0.14, 1.0]),
    ];
    let reports = ai_cinematographer_audit_and_match(&mut shots, 0);
    assert_eq!(reports.len(), 2);
    assert!(reports[0].is_reference);
    assert!(reports[1].exposure_luma_after > reports[1].exposure_luma_before);
    assert!(!reports[1].repair_commands.is_empty());
    let critic = retention_energy_critic(&[0.05, 0.04, 0.05, 0.03, 0.8, 0.7, 0.9, 0.8], &[0.02; 8], 0.5);
    assert!(critic["flagged_count"].as_u64().unwrap_or(0) >= 1);
}

#[test]
fn stress_14_power_11_clean_plate_executes_finite() {
    run_single_power("clean_plate", json!({}), true);
}

#[test]
fn stress_15_power_12_camera_solver_executes_with_prev() {
    run_single_power("camera_solver", json!({}), true);
}

#[test]
fn stress_16_power_13_restore_upscale_executes_finite() {
    run_single_power("restore_upscale", json!({"scale": 2}), true);
}

#[test]
fn stress_17_power_14_film_stocks_executes_finite() {
    run_single_power("film_stocks", json!({"stock": "kodak_2383"}), false);
}

#[test]
fn stress_18_power_15_particles_3d_executes_finite() {
    run_single_power("particles_3d", json!({"mode": "sparks"}), false);
}

#[test]
fn stress_19_power_16_mesh_warp_executes_with_prev() {
    run_single_power("mesh_warp", json!({}), true);
}

#[test]
fn stress_20_power_17_dialogue_rescue_and_room_tone() {
    run_single_power("dialogue_rescue", json!({}), false);
    let sr = 16_000u32;
    let mut noisy = Vec::with_capacity(sr as usize);
    for i in 0..sr as usize {
        let t = i as f32 / sr as f32;
        let speech = (t * core::f32::consts::TAU * 600.0).sin() * 0.35;
        let hum = (t * core::f32::consts::TAU * 60.0).sin() * 0.12;
        let click = if i == 4000 || i == 9000 { 0.9 } else { 0.0 };
        noisy.push((speech + hum + click).clamp(-1.0, 1.0));
    }
    let cfg = DialogueRescueConfig {
        noise_reduction: 0.5,
        de_reverb: 0.3,
        hum_hz: 60.0,
        de_click: 0.8,
        voice_isolation: 0.6,
        room_tone_match: 0.2,
    };
    let report = rescue_dialogue(&noisy, sr, &cfg);
    assert_eq!(report.cleaned.len(), noisy.len());
    assert!(report.cleaned.iter().all(|v| v.is_finite()));
    assert!(report.snr_gain_db.is_finite());

    let rt_a = synthesize_room_tone(&noisy[..256], 512, 7);
    let rt_b = synthesize_room_tone(&noisy[..256], 512, 7);
    assert_eq!(rt_a.len(), 512);
    assert_eq!(rt_a, rt_b, "room tone synthesis must be deterministic for same seed");
}

#[test]
fn stress_21_power_18_sky_relight_executes_finite() {
    run_single_power("sky_relight", json!({"preset": "sunset"}), false);
}

#[test]
fn stress_22_power_19_aces_look_dna_and_20_mocap_rig() {
    run_single_power("aces_look_dna", json!({"input_space": "slog3"}), true);
    run_single_power("mocap_rig", json!({"hud_overlay": true}), false);
}

#[test]
fn stress_23_temporal_xray_motion_beats_audio_audit() {
    let a = HollywoodFrame::new_filled(24, 16, [0.1, 0.1, 0.12, 1.0]);
    let b = HollywoodFrame::new_filled(24, 16, [0.85, 0.82, 0.8, 1.0]);
    let frames = vec![a.clone(), b, a.clone(), a];
    let audio = vec![1.0_f32, -1.0, 0.2, -0.2, 0.1];
    let report = temporal_xray_audit(&frames, &audio, 48_000, &[0.0, 0.5, 1.0], &[0.22, 1.4]);
    assert_eq!(report.frame_count, 4);
    assert!(!report.jerky_spike_frames.is_empty());
    assert!(!report.beat_cut_misaligned_indices.is_empty());
    assert_eq!(report.audio_clipping_samples, 2);
    assert!(report.score < 100);
    assert!(!report.repair_commands.is_empty());
}

#[test]
fn stress_24_bm25_discovery_finds_all_20_powers_and_mcp5() {
    let engine = McpV3TokenEngine::new();
    for id in EXPECTED_IDS {
        let query = id.replace('_', " ");
        let res = engine.discover_fast(&query, Some("hollywood"), 5);
        let hits = res["matches"].as_array().cloned().unwrap_or_default();
        assert!(
            hits.iter().any(|h| h["c"].as_str().is_some_and(|c| c.contains(id))),
            "BM25 failed to discover Hollywood power `{id}`: {res}"
        );
    }
    let tx = engine.discover_fast("temporal xray", Some("hollywood"), 5);
    assert!(tx["matches"].as_array().is_some_and(|m| !m.is_empty()));
    let cine = engine.discover_fast("ai cinematographer", Some("hollywood"), 5);
    assert!(cine["matches"].as_array().is_some_and(|m| !m.is_empty()));
}

#[test]
fn stress_25_mcp_tool_ceilings_60_default_6_compact_and_engine_commands() {
    let default_mcp = CoCutMcp::headless(Session::default());
    let default_tools = default_mcp.canonical_tools_list();
    assert_eq!(default_tools.len(), 60, "default MCP tools/list must stay exact 60");

    let compact_mcp = CoCutMcp::headless(Session::default()).with_compact_tools(true);
    let compact_tools = compact_mcp.canonical_tools_list();
    assert_eq!(compact_tools.len(), COMPACT_GATEWAY_TOOLS.len());
    assert_eq!(compact_tools.len(), 6, "compact gateway mode must stay exact 6");

    let instr = CoCutMcp::instructions_text();
    assert!(instr.contains("CoCut 3.0.0"));
    assert!(instr.contains("MCP 5.0"));
    assert!(instr.contains("cocut://hollywood"));

    let cat_res = hollywood_catalog_resource_json();
    assert_eq!(cat_res["power_count"], 20);

    let mut session = Session::default();
    let cat = session.execute("hollywood.catalog", json!({}));
    assert!(cat.is_ok(), "hollywood.catalog failed: {:?}", cat.err());
    if let Ok(v) = cat {
        assert_eq!(v["power_count"], 20);
    }
    assert!(session.execute("hollywood.spec", json!({"id": "depth_relight"})).is_ok());
    assert!(session.execute("hollywood.execute", json!({"id": "optical_film", "width": 32, "height": 18})).is_ok());
    assert!(session.execute("hollywood.stems", json!({"sample_rate": 16_000})).is_ok());
    assert!(session.execute("hollywood.dialogueRescue", json!({"sample_rate": 16_000})).is_ok());
    assert!(session.execute("hollywood.cinematographer", json!({})).is_ok());
}

#[test]
fn stress_26_all_20_normalized_params_schemas_valid() {
    let valid_types = ["number", "integer", "boolean", "string", "array", "object"];
    let powers = catalog();
    assert_eq!(powers.len(), 20);
    for spec in powers {
        let schema = &spec.params_schema;
        assert_eq!(
            schema.get("type").and_then(|v| v.as_str()),
            Some("object"),
            "{}: params_schema.type must be \"object\"",
            spec.id
        );
        let props = schema
            .get("properties")
            .and_then(|v| v.as_object())
            .unwrap_or_else(|| panic!("{}: params_schema.properties must be an object", spec.id));
        for (key, prop) in props {
            assert!(
                prop.get("min").is_none() && prop.get("max").is_none(),
                "{}.{key}: must use JSON Schema minimum/maximum, not min/max",
                spec.id
            );
            let ty = prop
                .get("type")
                .and_then(|v| v.as_str())
                .unwrap_or_default();
            assert!(
                valid_types.contains(&ty),
                "{}.{key}: unexpected JSON Schema type `{ty}`",
                spec.id
            );
            if let (Some(lo), Some(hi)) = (
                prop.get("minimum").and_then(|v| v.as_f64()),
                prop.get("maximum").and_then(|v| v.as_f64()),
            ) {
                assert!(
                    lo <= hi,
                    "{}.{key}: minimum ({lo}) must be <= maximum ({hi})",
                    spec.id
                );
            }
        }
    }
}

#[test]
fn stress_27_execute_chain_shares_depth_cache_and_skips_bypassed() {
    let mut frame = synthetic_scene(48, 32, 0.0);
    let steps = vec![
        HollywoodChainStep {
            id: "depth_relight".to_owned(),
            params: json!({"key_intensity": 0.7, "rim_intensity": 0.35}),
            bypassed: false,
        },
        HollywoodChainStep {
            id: "film_stocks".to_owned(),
            params: json!({"stock": "cinestill_800t"}),
            bypassed: true,
        },
        HollywoodChainStep {
            id: "atmosphere".to_owned(),
            params: json!({"god_rays": 0.45, "dust": 0.3}),
            bypassed: false,
        },
    ];
    let report = execute_chain(&steps, &mut frame, None).expect("execute_chain succeeds");
    assert_eq!(report.steps_applied, 2);
    assert_eq!(report.steps_skipped, 1);
    assert!(report.depth_cache_reused, "depth_relight + atmosphere should share cached depth");
    assert_finite_frame(&frame, "execute_chain");
}

#[test]
fn stress_28_film_stocks_cinestill_800t_renders_halation() {
    let mut frame = synthetic_scene(48, 32, 0.0);
    // Inject a bright specular highlight to trigger CineStill 800T tungsten red halation.
    frame.set_pixel(24, 16, [1.0, 0.98, 0.95, 1.0]);
    frame.set_pixel(25, 16, [1.0, 0.98, 0.95, 1.0]);
    let before = frame.rgba.clone();
    let report = execute_power(
        "film_stocks",
        &json!({"stock": "cinestill_800t", "halation": 0.85}),
        &mut frame,
        None,
    )
    .expect("cinestill_800t executes cleanly");
    assert_eq!(report.power_id, "film_stocks");
    assert!(report.applied);
    assert_finite_frame(&frame, "cinestill_800t");
    assert_ne!(frame.rgba, before, "cinestill_800t should alter frame pixels");
}

#[test]
fn stress_29_render_effects_apply_hollywood_depth_relight_and_film_stocks() {
    use cocut_engine::project::{EffectInstance, Param, ParamValue};
    use cocut_engine::render::{Image, effects};
    use cocut_engine::time::Tick;
    use std::collections::BTreeMap;

    let mut img = Image::filled(32, 24, [0.32, 0.28, 0.24, 1.0]);
    // Bright subject center to ensure non-flat response.
    for y in 8..16 {
        for x in 12..20 {
            let off = (y * img.w + x) * 4;
            img.px[off] = 0.82;
            img.px[off + 1] = 0.64;
            img.px[off + 2] = 0.50;
            img.px[off + 3] = 1.0;
        }
    }
    let baseline = img.px.clone();

    let cx = effects::FxCtx {
        t: Tick::ZERO,
        px_scale: 1.0,
        mask_scale: 1.0,
        seconds: 0.0,
        timecode: "00:00:00:00",
        clip_name: "stress_clip",
        project: None,
        env: None,
        frame_rate: 24.0,
        working: Default::default(),
    };

    let mut relight_params = BTreeMap::new();
    relight_params.insert("key_intensity".to_owned(), Param::new(ParamValue::Float(0.8)));
    relight_params.insert("rim_intensity".to_owned(), Param::new(ParamValue::Float(0.45)));
    let relight_fx = EffectInstance {
        effect: "hollywood_depth_relight".to_owned(),
        enabled: true,
        params: relight_params,
        masks: Vec::new(),
        post_fader: false,
        essential: false,
        layer: None,
        analysis: None,
    };
    effects::apply(&mut img, &relight_fx, &cx);
    assert!(img.px.iter().all(|v| v.is_finite()), "hollywood_depth_relight produced non-finite pixel");
    assert_ne!(img.px, baseline, "hollywood_depth_relight must modify live cocut_render::Image");

    let after_relight = img.px.clone();
    let mut stock_params = BTreeMap::new();
    stock_params.insert(
        "params_json".to_owned(),
        Param::new(ParamValue::Text("{\"stock\":\"cinestill_800t\",\"halation\":0.8}".to_owned())),
    );
    let stock_fx = EffectInstance {
        effect: "hollywood_film_stocks".to_owned(),
        enabled: true,
        params: stock_params,
        masks: Vec::new(),
        post_fader: false,
        essential: false,
        layer: None,
        analysis: None,
    };
    effects::apply(&mut img, &stock_fx, &cx);
    assert!(img.px.iter().all(|v| v.is_finite()), "hollywood_film_stocks produced non-finite pixel");
    assert_ne!(img.px, after_relight, "hollywood_film_stocks must modify live cocut_render::Image");
}

#[test]
fn stress_30_engine_hollywood_chain_command() {
    let mut session = Session::default();
    let res = session
        .execute(
            "hollywood.chain",
            json!({
                "width": 40,
                "height": 24,
                "steps": [
                    {"id": "depth_relight", "params": {"key_intensity": 0.65}},
                    {"id": "film_stocks", "params": {"stock": "cinestill_800t"}, "bypassed": true},
                    {"id": "atmosphere", "params": {"god_rays": 0.4}}
                ]
            }),
        )
        .expect("hollywood.chain command succeeds");
    assert_eq!(res["report"]["steps_applied"], 2);
    assert_eq!(res["report"]["steps_skipped"], 1);
    assert_eq!(res["report"]["depth_cache_reused"], true);
}

#[test]
fn stress_31_engine_hollywood_apply_to_clip_and_undo() {
    use cocut_engine::project::TrackKind;

    let mut session = Session::default();
    session
        .execute("file.openDemoProject", json!({"force": true}))
        .expect("openDemoProject succeeds");

    let target_clip = session
        .active_sequence()
        .and_then(|q| {
            q.all_tracks()
                .filter(|t| t.kind != TrackKind::Audio)
                .flat_map(|t| t.items.iter())
                .next()
                .map(|it| (it.id, it.effects.len()))
        })
        .expect("demo project has at least one video clip");

    let (clip_id, before_count) = target_clip;
    let applied = session
        .execute(
            "hollywood.applyToClip",
            json!({
                "clip": clip_id.0,
                "id": "depth_relight",
                "params": {"key_intensity": 0.75, "rim_intensity": 0.35}
            }),
        )
        .expect("hollywood.applyToClip succeeds");
    assert_eq!(applied["effect"], "hollywood_depth_relight");

    let after_apply = session
        .active_sequence()
        .and_then(|q| q.find_item(clip_id))
        .map(|(_, it)| it.effects.clone())
        .expect("clip still present");
    assert_eq!(after_apply.len(), before_count + 1);
    assert!(after_apply.iter().any(|e| e.effect == "hollywood_depth_relight"));

    let undone = session.undo();
    assert!(undone.is_some(), "hollywood.applyToClip must push an undo step");

    let after_undo = session
        .active_sequence()
        .and_then(|q| q.find_item(clip_id))
        .map(|(_, it)| it.effects.len())
        .expect("clip still present after undo");
    assert_eq!(after_undo, before_count, "undo must cleanly remove attached Hollywood effect");
}

#[test]
fn stress_32_temporal_xray_detects_exposure_flicker_and_skin_tone_drift() {
    let dim = HollywoodFrame::new_filled(24, 16, [0.20, 0.20, 0.22, 1.0]);
    let bright = HollywoodFrame::new_filled(24, 16, [0.46, 0.46, 0.48, 1.0]);
    let flicker_report = temporal_xray_audit(&[dim.clone(), bright.clone(), dim.clone(), bright], &[], 48_000, &[], &[]);
    assert!(!flicker_report.exposure_flicker_frames.is_empty());
    assert!(flicker_report.exposure_flicker_score > 0.0);
    assert!(flicker_report.repair_commands.iter().any(|r| {
        r["params"]["id"].as_str() == Some("restore_upscale")
    }));

    let healthy_skin = HollywoodFrame::new_filled(24, 16, [0.78, 0.58, 0.46, 1.0]);
    let drifted_skin = HollywoodFrame::new_filled(24, 16, [0.70, 0.64, 0.42, 1.0]);
    let skin_report = temporal_xray_audit(&[healthy_skin.clone(), healthy_skin, drifted_skin], &[], 48_000, &[], &[]);
    assert_eq!(skin_report.skin_tone_drift_shots, vec![2]);
    assert!(skin_report.skin_tone_max_shift_deg > 10.0);
    assert!(skin_report.repair_commands.iter().any(|r| {
        r["command"].as_str() == Some("hollywood.cinematographer")
    }));
}

#[test]
fn stress_33_bezier_ease_accuracy_and_monotonicity() {
    use cocut_hollywood::keyframe_graph::eval_bezier_ease;

    assert!((eval_bezier_ease(0.0, 0.25, 0.1, 0.25, 1.0)).abs() < 1e-6);
    assert!((eval_bezier_ease(1.0, 0.25, 0.1, 0.25, 1.0) - 1.0).abs() < 1e-6);
    let mut prev = -1e-6_f64;
    for i in 0..=40 {
        let u = i as f64 / 40.0;
        let y = eval_bezier_ease(u, 0.42, 0.0, 0.58, 1.0);
        assert!(y.is_finite(), "bezier output must be finite at u={u}");
        assert!(y + 1e-6 >= prev, "ease-in-out bezier must be monotonic at u={u}: {y} < {prev}");
        prev = y;
    }
    let mid = eval_bezier_ease(0.5, 0.42, 0.0, 0.58, 1.0);
    assert!((mid - 0.5).abs() < 1e-4, "symmetric bezier midpoint must be ~0.5, got {mid}");
}

#[test]
fn stress_34_spring_progress_underdamped_critical_and_overdamped() {
    use cocut_hollywood::keyframe_graph::eval_spring_progress;

    let mut max_under = 0.0_f64;
    for i in 0..=100 {
        let u = i as f64 / 100.0;
        let v = eval_spring_progress(u, 220.0, 8.0, 1.0);
        assert!(v.is_finite(), "underdamped spring must remain finite at u={u}");
        if v > max_under {
            max_under = v;
        }
    }
    assert!(max_under > 1.02, "underdamped spring should overshoot >1.0, got {max_under}");

    // Critical damping: c = 2 * sqrt(k * m)
    let k = 100.0;
    let m = 1.0;
    let crit_c = 2.0 * (k * m).sqrt();
    let crit_end = eval_spring_progress(1.0, k, crit_c, m);
    assert!(crit_end.is_finite() && (crit_end - 1.0).abs() < 0.05, "critical spring end {crit_end}");

    // Overdamped converges smoothly without overshoot
    let over_end = eval_spring_progress(1.0, 100.0, 45.0, 1.0);
    assert!(over_end.is_finite() && over_end > 0.6 && over_end <= 1.001, "overdamped spring end {over_end}");
}

#[test]
fn stress_35_eval_expression_math_wiggle_pulse_and_guards() {
    use cocut_hollywood::keyframe_graph::{ExprContext, eval_expression};

    let mut ctx = ExprContext::new(0.25, 24.0, 4.0, 2.0);
    ctx.bass = 0.5;
    let v1 = eval_expression("2 + 3 * 4 ^ 2", &ctx).expect("precedence ok");
    assert!((v1 - 50.0).abs() < 1e-6);
    let v2 = eval_expression("clamp(lerp(0, 10, 0.25) + smoothstep(0, 1, 0.5) * bass, 0, 5)", &ctx).expect("funcs ok");
    assert!((v2 - 2.75).abs() < 1e-6);
    let w1 = eval_expression("wiggle(3.0, 0.4)", &ctx).expect("wiggle ok");
    let w2 = eval_expression("wiggle(3.0, 0.4)", &ctx).expect("wiggle deterministic");
    assert!((w1 - w2).abs() < 1e-9 && w1.abs() <= 0.41);
    let p = eval_expression("pulse(2.0, 0.5)", &ctx).expect("pulse ok");
    assert!(p == 0.0 || p == 1.0);
    assert!(eval_expression("1 + (", &ctx).is_err(), "unbalanced parens must error");
    assert!(eval_expression("unknown_fn(1)", &ctx).is_err(), "unknown fn must error");
}

#[test]
fn stress_36_eval_track_and_evaluate_animated_params() {
    use cocut_hollywood::keyframe_graph::{
        AudioModBinding, CurveTrack, ExprContext, InterpMode, Keyframe, eval_track,
        evaluate_animated_params,
    };
    use std::collections::BTreeMap;

    let track = CurveTrack {
        param: "key_intensity".to_owned(),
        keyframes: vec![
            Keyframe { time: 0.0, value: 0.2, interp: InterpMode::Linear },
            Keyframe { time: 1.0, value: 0.6, interp: InterpMode::Linear },
        ],
        expression: Some("value + 0.05".to_owned()),
        audio_mod: Some(AudioModBinding {
            stem: "bass".to_owned(),
            gain: 0.2,
            bias: 0.0,
            attack_smooth: 0.0,
            min: Some(0.0),
            max: Some(1.0),
        }),
    };
    let mut ctx = ExprContext::new(0.5, 24.0, 1.0, 0.0);
    ctx.bass = 0.5;
    let env = vec![0.5_f64; 10];
    let val = eval_track(&track, &ctx, Some(&env), 0.1).expect("eval_track ok");
    assert!((val - 0.55).abs() < 1e-4, "expected 0.4 + 0.05 + 0.1 = 0.55, got {val}");

    let mut envelopes = BTreeMap::new();
    envelopes.insert("bass".to_owned(), env);
    let out = evaluate_animated_params(&json!({"key_intensity": 0.1, "rim_intensity": 0.35}), &[track], &ctx, &envelopes)
        .expect("evaluate_animated_params ok");
    assert!((out["key_intensity"].as_f64().unwrap_or(0.0) - 0.55).abs() < 1e-4);
    assert!((out["rim_intensity"].as_f64().unwrap_or(0.0) - 0.35).abs() < 1e-6);
}

#[test]
fn stress_37_homography_dlt_trapezoid_roundtrip_and_singular() {
    use cocut_hollywood::scene_3d_graph::{
        invert_homography_3x3, project_homography, solve_homography_dlt,
    };

    let src = [[0.0, 0.0], [100.0, 0.0], [100.0, 60.0], [0.0, 60.0]];
    let dst = [[12.0, 8.0], [92.0, 4.0], [98.0, 56.0], [4.0, 58.0]];
    let h = solve_homography_dlt(src, dst).expect("trapezoid homography solvable");
    let h_inv = invert_homography_3x3(h).expect("trapezoid homography invertible");
    for (s, d) in src.iter().zip(dst.iter()) {
        let (px, py) = project_homography(h, s[0], s[1]).expect("forward projection ok");
        assert!((px - d[0]).abs() < 1e-4 && (py - d[1]).abs() < 1e-4);
        let (rx, ry) = project_homography(h_inv, px, py).expect("inverse projection ok");
        assert!((rx - s[0]).abs() < 1e-4 && (ry - s[1]).abs() < 1e-4);
    }
    let singular = [[0.0, 0.0], [10.0, 0.0], [20.0, 0.0], [30.0, 0.0]];
    assert!(solve_homography_dlt(src, singular).is_err(), "collinear quad must error");
}

#[test]
fn stress_38_warp_corner_pin_dimensions_and_pixel_placement() {
    use cocut_hollywood::scene_3d_graph::warp_corner_pin;

    let src = HollywoodFrame::new_filled(32, 24, [0.9, 0.25, 0.15, 1.0]);
    let dst = [[8.0, 6.0], [40.0, 6.0], [42.0, 30.0], [6.0, 30.0]];
    let warped = warp_corner_pin(&src, dst, 48, 36).expect("warp_corner_pin ok");
    assert_eq!(warped.width, 48);
    assert_eq!(warped.height, 36);
    assert_finite_frame(&warped, "warp_corner_pin");
    let center = warped.pixel(24, 18);
    assert!(center[0] > 0.7 && center[3] > 0.9, "center inside pinned quad should be filled");
    let corner = warped.pixel(0, 0);
    assert!(corner[3] < 0.05, "outside pinned quad should remain transparent");
}

#[test]
fn stress_39_composite_3d_scene_occlusion_and_floor_shadow() {
    use cocut_hollywood::scene_3d_graph::{Camera3D, Layer3D, composite_3d_scene};

    let bg = HollywoodFrame::new_filled(48, 36, [0.55, 0.55, 0.55, 1.0]);
    let cam = Camera3D::default();
    let far_blue = Layer3D {
        id: "far".to_owned(),
        width: 8,
        height: 8,
        rgba: vec![0.05, 0.15, 0.95, 1.0].repeat(64),
        pos: [0.0, 0.0, 1.5],
        rot_deg: [0.0, 0.0, 0.0],
        scale: [1.6, 1.2],
        opacity: 1.0,
        cast_shadow: false,
        corner_pin: None,
    };
    let near_red = Layer3D {
        id: "near".to_owned(),
        width: 8,
        height: 8,
        rgba: vec![0.95, 0.12, 0.12, 1.0].repeat(64),
        pos: [0.0, 0.0, 0.2],
        rot_deg: [0.0, 0.0, 0.0],
        scale: [1.0, 0.8],
        opacity: 1.0,
        cast_shadow: true,
        corner_pin: None,
    };
    // Put near layer first intentionally to verify Z-buffer occlusion independent of slice order.
    let composed = composite_3d_scene(&bg, &cam, &[near_red, far_blue], [0.2, 0.9, -0.2], Some(-0.65))
        .expect("composite_3d_scene ok");
    assert_finite_frame(&composed, "composite_3d_scene");
    let mid = composed.pixel(24, 18);
    assert!(mid[0] > mid[2], "near red layer must occlude far blue layer, got {mid:?}");
    let any_shadow = (24..36).any(|y| composed.pixel(24, y)[0] < 0.52);
    assert!(any_shadow || composed.rgba != bg.rgba, "scene must darken/composite over bg");
}

#[test]
fn stress_40_compute_broadcast_scopes_metrics() {
    use cocut_hollywood::scopes_lut::compute_broadcast_scopes;

    let mut frame = HollywoodFrame::new_filled(40, 24, [0.01, 0.01, 0.01, 1.0]);
    for y in 0..24 {
        for x in 10..30 {
            frame.set_pixel(x, y, [0.78, 0.57, 0.45, 1.0]);
        }
        for x in 34..40 {
            frame.set_pixel(x, y, [1.0, 1.0, 1.0, 1.0]);
        }
    }
    let sc = compute_broadcast_scopes(&frame);
    assert_eq!(sc.waveform_bins.len(), 64 * 32);
    assert_eq!(sc.parade_r.len(), 64 * 32);
    assert_eq!(sc.vectorscope_grid.len(), sc.vectorscope_size * sc.vectorscope_size);
    assert!(sc.highlight_clip_pct > 5.0, "expected white strip highlight clip");
    assert!(sc.shadow_crush_pct > 5.0, "expected black strip shadow crush");
    assert!(sc.skin_line_alignment_pct > 25.0, "expected skin-tone I-line alignment");
    assert!(sc.dynamic_range_stops > 1.0);
}

#[test]
fn stress_41_cube_lut_parse_export_and_tetrahedral_identity() {
    use cocut_hollywood::scopes_lut::{
        CubeLut3D, apply_cube_lut_tetrahedral, export_cube_lut, parse_cube_lut,
    };

    let size = 3usize;
    let mut data = Vec::with_capacity(size * size * size);
    for b in 0..size {
        for g in 0..size {
            for r in 0..size {
                data.push([r as f32 / (size - 1) as f32, g as f32 / (size - 1) as f32, b as f32 / (size - 1) as f32]);
            }
        }
    }
    let lut = CubeLut3D {
        title: "Identity3".to_owned(),
        size,
        domain_min: [0.0, 0.0, 0.0],
        domain_max: [1.0, 1.0, 1.0],
        data,
    };
    let text = export_cube_lut(&lut).expect("export_cube_lut ok");
    let reparsed = parse_cube_lut(&text).expect("parse_cube_lut round-trip ok");
    assert_eq!(reparsed.size, size);
    assert_eq!(reparsed.data.len(), 27);

    let frame = synthetic_scene(24, 16, 0.0);
    let graded = apply_cube_lut_tetrahedral(&frame, &reparsed, 1.0).expect("tetrahedral apply ok");
    for (a, b) in frame.rgba.iter().zip(graded.rgba.iter()) {
        assert!((a - b).abs() < 1e-3, "identity LUT must preserve pixels: {a} vs {b}");
    }
}

#[test]
fn stress_42_bake_chain_to_cube_lut_produces_valid_cube() {
    use cocut_hollywood::scopes_lut::{bake_chain_to_cube_lut, export_cube_lut, parse_cube_lut};

    let steps = vec![HollywoodChainStep {
        id: "film_stocks".to_owned(),
        params: json!({"stock": "cinestill_800t", "halation": 0.5}),
        bypassed: false,
    }];
    let lut = bake_chain_to_cube_lut(&steps, 5, "CineStill Bake").expect("bake ok");
    assert_eq!(lut.size, 5);
    assert_eq!(lut.data.len(), 125);
    let text = export_cube_lut(&lut).expect("export ok");
    assert!(text.contains("LUT_3D_SIZE 5"));
    let parsed = parse_cube_lut(&text).expect("reparse baked cube ok");
    assert_eq!(parsed.data.len(), 125);
}

#[test]
fn stress_43_engine_compose3d_corner_pin_and_eval_expression() {
    let mut session = Session::default();
    let comp = session
        .execute(
            "hollywood.compose3d",
            json!({
                "width": 32,
                "height": 24,
                "floor_y": -0.7,
                "layers": [{
                    "id": "card",
                    "width": 4,
                    "height": 4,
                    "rgba": [0.9, 0.3, 0.2, 1.0, 0.9, 0.3, 0.2, 1.0, 0.9, 0.3, 0.2, 1.0, 0.9, 0.3, 0.2, 1.0,
                             0.9, 0.3, 0.2, 1.0, 0.9, 0.3, 0.2, 1.0, 0.9, 0.3, 0.2, 1.0, 0.9, 0.3, 0.2, 1.0,
                             0.9, 0.3, 0.2, 1.0, 0.9, 0.3, 0.2, 1.0, 0.9, 0.3, 0.2, 1.0, 0.9, 0.3, 0.2, 1.0,
                             0.9, 0.3, 0.2, 1.0, 0.9, 0.3, 0.2, 1.0, 0.9, 0.3, 0.2, 1.0, 0.9, 0.3, 0.2, 1.0],
                    "pos": [0.0, 0.0, 0.2],
                    "rot_deg": [0.0, 10.0, 0.0],
                    "scale": [1.0, 0.8],
                    "opacity": 1.0,
                    "cast_shadow": true
                }]
            }),
        )
        .expect("hollywood.compose3d succeeds");
    assert_eq!(comp["width"], 32);
    assert_eq!(comp["layer_count"], 1);

    let pin = session
        .execute(
            "hollywood.cornerPin",
            json!({
                "width": 32,
                "height": 24,
                "corners": [[4.0, 2.0], [28.0, 4.0], [30.0, 22.0], [2.0, 20.0]]
            }),
        )
        .expect("hollywood.cornerPin succeeds");
    assert_eq!(pin["width"], 32);
    assert_eq!(pin["homography"].as_array().map(Vec::len), Some(9));

    let expr = session
        .execute(
            "hollywood.evalExpression",
            json!({"expr": "clamp(value + bass * 0.5, 0, 1)", "ctx": {"value": 0.4, "bass": 0.8}}),
        )
        .expect("hollywood.evalExpression succeeds");
    assert!((expr["value"].as_f64().unwrap_or(0.0) - 0.8).abs() < 1e-6);
}

#[test]
fn stress_44_engine_animate_chain_scopes_and_bake_cube_lut() {
    let mut session = Session::default();
    let anim = session
        .execute(
            "hollywood.animateChain",
            json!({
                "width": 32,
                "height": 18,
                "t": 0.5,
                "fps": 24.0,
                "duration": 1.0,
                "steps": [{"id": "depth_relight", "params": {"key_intensity": 0.2}}],
                "tracks": [{
                    "param": "key_intensity",
                    "keyframes": [
                        {"time": 0.0, "value": 0.2, "interp": "Linear"},
                        {"time": 1.0, "value": 0.8, "interp": "Linear"}
                    ]
                }]
            }),
        )
        .expect("hollywood.animateChain succeeds");
    let animated_val = anim["animated_params"][0]["params"]["key_intensity"].as_f64().unwrap_or(0.0);
    assert!((animated_val - 0.5).abs() < 1e-4, "expected animated key_intensity ~0.5, got {animated_val}");

    let scopes = session.execute("hollywood.scopes", json!({})).expect("hollywood.scopes succeeds");
    assert_eq!(scopes["waveform_bins"].as_array().map(Vec::len), Some(64 * 32));
    assert!(scopes["skin_line_alignment_pct"].as_f64().is_some());

    let lut = session
        .execute(
            "hollywood.bakeCubeLut",
            json!({"title": "Engine Bake", "size": 5, "steps": [{"id": "film_stocks", "params": {"stock": "kodak_2383"}}]}),
        )
        .expect("hollywood.bakeCubeLut succeeds");
    assert_eq!(lut["size"], 5);
    assert_eq!(lut["entry_count"], 125);
    assert!(lut["cube_text"].as_str().is_some_and(|s| s.contains("LUT_3D_SIZE 5")));
}

#[test]
fn stress_45_experiment_variants_and_mcp_tool_ceiling_preserved() {
    use cocut_automation::mcp_v5::experiment_look_variants;

    let frame = synthetic_scene(48, 28, 0.0);
    let mcp_res = experiment_look_variants(&frame, "warm golden");
    assert_eq!(mcp_res["variant_count"], 4);
    assert_eq!(mcp_res["variants"].as_array().map(Vec::len), Some(4));
    assert_eq!(mcp_res["variants"][0]["rank"], 1);
    assert_eq!(mcp_res["winner"]["name"], mcp_res["variants"][0]["name"]);

    let mut session = Session::default();
    let eng_res = session
        .execute("hollywood.experimentVariants", json!({"goal": "noir", "width": 40, "height": 24}))
        .expect("hollywood.experimentVariants succeeds");
    assert_eq!(eng_res["variant_count"], 4);
    assert_eq!(eng_res["variants"][0]["rank"], 1);

    let default_mcp = CoCutMcp::headless(Session::default());
    assert_eq!(default_mcp.canonical_tools_list().len(), 60, "default MCP tool ceiling must stay 60");
    let compact_mcp = CoCutMcp::headless(Session::default()).with_compact_tools(true);
    assert_eq!(compact_mcp.canonical_tools_list().len(), 6, "compact MCP gateway must stay 6");
}
