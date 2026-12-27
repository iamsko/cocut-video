//! CoCut v2.0.0 End-to-End Redesign, Multi-Studio Split View, Live Updater,
//! 5 New WGSL GPU Compute Shaders, Hardware Export Dispatch & Project Featherweight
//! Stress Suite (`crates/cocut-stress-tests/tests/v2_0_redesign_gpu_feather_stress.rs`).

#![forbid(unsafe_code)]

use std::path::Path;

use cocut_engine::Session;
use cocut_export::hw_accel::{
    EncodeSpeedProfile, HwAccelBackend, HwDeviceCapabilities, build_hw_dispatch_plan,
    probe_ffmpeg_hw_encoders,
};
use cocut_render::Image;
use cocut_render::gpufx::{FxOp, GPU_EFFECTS};
use cocut_ui_egui::EditorApp;
use cocut_ui_egui::panels::v1_workspace::{
    StudioId, V1WorkspaceState, close_studio_tab, load_state, open_studio,
    open_studio_in_split, swap_split_studios, toggle_split_view,
};
use cocut_ui_egui::updates_ui::{
    UpdateUiPhase, UpdateUiSnapshot, has_available_update, live_snapshot, request_download,
    request_restart, set_live_snapshot, take_download_request, take_restart_request,
};

fn caps_for(backend: HwAccelBackend) -> HwDeviceCapabilities {
    let mut available_backends = vec![backend];
    if backend != HwAccelBackend::SoftwareSimdFallback {
        available_backends.push(HwAccelBackend::SoftwareSimdFallback);
    }
    HwDeviceCapabilities {
        available_backends,
        recommended: backend,
        logical_cpus: 8,
        platform: "stress-x86_64".into(),
        notes: Vec::new(),
    }
}

fn highlight_scene(w: usize, h: usize) -> Image {
    let mut img = Image::filled(w, h, [0.05, 0.05, 0.05, 1.0]);
    let cx = w / 2;
    let cy = h / 2;
    for y in cy.saturating_sub(2)..(cy + 2).min(h) {
        for x in cx.saturating_sub(2)..(cx + 2).min(w) {
            let i = (y * w + x) * 4;
            img.px[i..i + 4].copy_from_slice(&[1.6, 1.6, 1.6, 1.0]);
        }
    }
    img
}

fn gradient_scene(w: usize, h: usize) -> Image {
    let mut img = Image::new(w, h);
    for y in 0..h {
        for x in 0..w {
            let fx = x as f32 / w.max(1) as f32;
            let fy = y as f32 / h.max(1) as f32;
            let l = if x > w / 3 && x < (w * 2) / 3 && y > h / 4 && y < (h * 3) / 4 {
                0.75
            } else {
                0.15 + 0.25 * fx
            };
            let i = (y * w + x) * 4;
            img.px[i] = l;
            img.px[i + 1] = l * (0.85 + 0.15 * fy);
            img.px[i + 2] = l * (0.75 + 0.25 * fx);
            img.px[i + 3] = 1.0;
        }
    }
    img
}

fn mean_luma_diff(a: &Image, b: &Image) -> f32 {
    if a.px.is_empty() || a.px.len() != b.px.len() {
        return 0.0;
    }
    let mut sum = 0.0f32;
    let mut count = 0usize;
    for (pa, pb) in a.px.as_chunks::<4>().0.iter().zip(b.px.as_chunks::<4>().0.iter()) {
        sum += (pa[0] - pb[0]).abs() + (pa[1] - pb[1]).abs() + (pa[2] - pb[2]).abs();
        count += 3;
    }
    if count == 0 { 0.0 } else { sum / count as f32 }
}

// 1. Project Featherweight Cargo.toml contract
#[test]
fn stress_01_featherweight_workspace_version_and_profile_contract() {
    let manifest_path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../Cargo.toml");
    let cargo_toml = std::fs::read_to_string(&manifest_path).unwrap_or_default();
    assert!(!cargo_toml.is_empty(), "failed to read root Cargo.toml at {manifest_path:?}");
    assert!(
        cargo_toml.contains("version = \"1.0.0\"") || cargo_toml.contains("version = \"2.0.0\"") || cargo_toml.contains("version = \"3.0.0\""),
        "workspace version must be 1.0.0, 2.0.0, or 3.0.0"
    );
    assert!(cargo_toml.contains("[profile.featherweight]"), "missing [profile.featherweight]");
    assert!(cargo_toml.contains("opt-level = \"z\""), "featherweight must use opt-level = \"z\"");
    assert!(cargo_toml.contains("strip = \"symbols\""), "featherweight must strip symbols");
    assert!(cargo_toml.contains("lto = \"thin\""), "featherweight must use thin LTO");
    assert!(cargo_toml.contains("codegen-units = 4"), "featherweight must use codegen-units = 4");
    assert!(cargo_toml.contains("incremental = false"), "featherweight must set incremental = false");
    assert!(cargo_toml.contains("[profile.release]"), "[profile.release] must stay intact");
    assert!(cargo_toml.contains("[profile.fast-release]"), "[profile.fast-release] must stay intact");

    for hot_crate in [
        "cocut-render",
        "cocut-codecs",
        "cocut-color",
        "cocut-audio-dsp",
        "cocut-gpu",
        "craft-video",
        "craft-audio",
        "tiny-skia",
    ] {
        let header = format!("[profile.featherweight.package.{hot_crate}]");
        assert!(cargo_toml.contains(&header), "missing hot-path override {header}");
    }
}

// 2. GPU_EFFECTS registry and gpu_ok finite validation
#[test]
fn stress_02_gpu_fx_registry_includes_all_five_v2_effects() {
    for id in ["halation", "film_grain", "bloom", "chroma_key", "studio_relight"] {
        assert!(GPU_EFFECTS.contains(&id), "GPU_EFFECTS missing `{id}`");
    }

    let valid_ops = [
        FxOp::Halation { threshold: 0.5, intensity: 1.0, warmth: 0.8 },
        FxOp::FilmGrain { amount: 0.3, size: 1.5, seed: 7 },
        FxOp::Bloom { threshold: 0.4, intensity: 1.2, radius: 5.0 },
        FxOp::ChromaKey { key_rgb: [0.0, 1.0, 0.0], similarity: 0.2, smoothness: 0.1, spill: 0.5 },
        FxOp::StudioRelight { key_x: -0.5, key_y: -0.3, key_kelvin: 5600.0, key_intensity: 1.0, rim_intensity: 0.5 },
    ];
    for op in &valid_ops {
        assert!(op.gpu_ok(), "{op:?} should be gpu_ok");
    }

    let nan_ops = [
        FxOp::Halation { threshold: f32::NAN, intensity: 1.0, warmth: 0.5 },
        FxOp::FilmGrain { amount: f32::INFINITY, size: 1.0, seed: 1 },
        FxOp::Bloom { threshold: 0.5, intensity: f32::NAN, radius: 3.0 },
        FxOp::ChromaKey { key_rgb: [0.0, f32::NAN, 0.0], similarity: 0.2, smoothness: 0.1, spill: 0.5 },
        FxOp::StudioRelight { key_x: 0.0, key_y: 0.0, key_kelvin: f32::NAN, key_intensity: 1.0, rim_intensity: 0.5 },
    ];
    for op in &nan_ops {
        assert!(!op.gpu_ok(), "{op:?} with non-finite params must stay off GPU");
    }
}

// 3. Halation red-orange optical highlight bleed
#[test]
fn stress_03_halation_optical_red_orange_bleed_and_finiteness() {
    let base = highlight_scene(32, 32);
    let mut out = base.clone();
    FxOp::Halation { threshold: 0.5, intensity: 1.2, warmth: 0.85 }.apply(&mut out);
    assert!(out.px.iter().all(|v| v.is_finite()));
    let neighbor = out.get(13, 16);
    assert!(neighbor[0] > 0.05, "halation must lift red around highlight: {neighbor:?}");
    assert!(neighbor[0] > neighbor[2], "halation must bleed red-orange over blue: {neighbor:?}");

    let mut noop = base.clone();
    FxOp::Halation { threshold: 0.5, intensity: 0.0, warmth: 0.85 }.apply(&mut noop);
    assert_eq!(noop.px, base.px);
}

// 4. FilmGrain determinism, seed separation, and zero-amount identity
#[test]
fn stress_04_film_grain_determinism_seed_separation_and_midtone_weight() {
    let mid = Image::filled(24, 24, [0.2, 0.2, 0.2, 1.0]);
    let mut g1 = mid.clone();
    let mut g2 = mid.clone();
    let mut g3 = mid.clone();
    FxOp::FilmGrain { amount: 0.45, size: 1.5, seed: 101 }.apply(&mut g1);
    FxOp::FilmGrain { amount: 0.45, size: 1.5, seed: 101 }.apply(&mut g2);
    FxOp::FilmGrain { amount: 0.45, size: 1.5, seed: 202 }.apply(&mut g3);
    assert!(g1.px.iter().all(|v| v.is_finite()));
    assert_eq!(g1.px, g2.px, "identical seeds must produce identical grain");
    assert_ne!(g1.px, g3.px, "different seeds must produce distinct grain");

    let mut noop = mid.clone();
    FxOp::FilmGrain { amount: 0.0, size: 1.5, seed: 101 }.apply(&mut noop);
    assert_eq!(noop.px, mid.px);

    let white = Image::filled(24, 24, [1.0, 1.0, 1.0, 1.0]);
    let mut gw = white.clone();
    FxOp::FilmGrain { amount: 0.45, size: 1.5, seed: 101 }.apply(&mut gw);
    assert!(
        mean_luma_diff(&mid, &g1) > mean_luma_diff(&white, &gw),
        "35mm grain should weight midtones stronger than clipped highlights"
    );
}

// 5. Bloom soft highlight lift and radius scaling
#[test]
fn stress_05_bloom_soft_highlight_lift_and_radius_scaling() {
    let base = highlight_scene(32, 32);
    let mut small = base.clone();
    let mut large = base.clone();
    FxOp::Bloom { threshold: 0.5, intensity: 1.3, radius: 2.0 }.apply(&mut small);
    FxOp::Bloom { threshold: 0.5, intensity: 1.3, radius: 8.0 }.apply(&mut large);
    assert!(small.px.iter().all(|v| v.is_finite()));
    assert!(large.px.iter().all(|v| v.is_finite()));

    let near = small.get(13, 16);
    assert!(near[0] > 0.05 && near[1] > 0.05 && near[2] > 0.05, "bloom must lift all channels near highlight");
    let far_small = small.get(10, 16)[0];
    let far_large = large.get(10, 16)[0];
    assert!(far_large > far_small, "larger bloom radius should lift farther pixels: {far_large} vs {far_small}");
}

// 6. ChromaKey green & blue screen + spill suppression
#[test]
fn stress_06_chroma_key_green_and_blue_screen_with_spill_suppression() {
    let mut img = Image::new(3, 1);
    img.px[0..4].copy_from_slice(&[0.0, 1.0, 0.0, 1.0]); // pure green screen
    img.px[4..8].copy_from_slice(&[1.0, 0.0, 0.0, 1.0]); // pure red foreground
    img.px[8..12].copy_from_slice(&[0.35, 0.65, 0.35, 1.0]); // green-spilled edge
    FxOp::ChromaKey { key_rgb: [0.0, 1.0, 0.0], similarity: 0.2, smoothness: 0.1, spill: 0.8 }.apply(&mut img);
    assert!(img.px.iter().all(|v| v.is_finite()));
    assert!(img.get(0, 0)[3] < 0.01, "pure green should key out");
    assert!(img.get(1, 0)[3] > 0.99, "pure red should remain opaque");
    let edge = img.get(2, 0);
    if edge[3] > 1e-4 {
        assert!(edge[1] / edge[3] < 0.65, "green spill should be suppressed: {edge:?}");
    }

    let mut blue_img = Image::filled(2, 1, [0.0, 0.0, 1.0, 1.0]);
    blue_img.px[4..8].copy_from_slice(&[1.0, 0.5, 0.0, 1.0]);
    FxOp::ChromaKey { key_rgb: [0.0, 0.0, 1.0], similarity: 0.2, smoothness: 0.1, spill: 0.5 }.apply(&mut blue_img);
    assert!(blue_img.get(0, 0)[3] < 0.01, "pure blue should key out");
    assert!(blue_img.get(1, 0)[3] > 0.99, "orange foreground should remain opaque");
}

// 7. StudioRelight intensity and Kelvin temperature response
#[test]
fn stress_07_studio_relight_intensity_and_kelvin_response() {
    let base = gradient_scene(32, 24);
    let mut off = base.clone();
    let mut warm = base.clone();
    let mut cool = base.clone();
    FxOp::StudioRelight { key_x: -0.4, key_y: -0.3, key_kelvin: 5600.0, key_intensity: 0.0, rim_intensity: 0.0 }.apply(&mut off);
    FxOp::StudioRelight { key_x: -0.4, key_y: -0.3, key_kelvin: 2800.0, key_intensity: 1.8, rim_intensity: 0.6 }.apply(&mut warm);
    FxOp::StudioRelight { key_x: -0.4, key_y: -0.3, key_kelvin: 9000.0, key_intensity: 1.8, rim_intensity: 0.6 }.apply(&mut cool);

    assert!(warm.px.iter().all(|v| v.is_finite()));
    assert!(cool.px.iter().all(|v| v.is_finite()));
    assert!(warm.get(16, 12)[0] > off.get(16, 12)[0], "key_intensity must brighten illuminated area");
    let warm_rb = warm.get(16, 12)[0] - warm.get(16, 12)[2];
    let cool_rb = cool.get(16, 12)[0] - cool.get(16, 12)[2];
    assert!(warm_rb > cool_rb, "2800K key must be warmer than 9000K key");
}

// 8. Hardware dispatch plan maps all 6 backends
#[test]
fn stress_08_hw_dispatch_plan_maps_all_six_backends() {
    let cases = [
        (HwAccelBackend::Nvenc, "h264_nvenc", false),
        (HwAccelBackend::MediaFoundationQsv, "h264_qsv", false),
        (HwAccelBackend::Amf, "h264_amf", false),
        (HwAccelBackend::Vaapi, "h264_vaapi", false),
        (HwAccelBackend::VideoToolbox, "h264_videotoolbox", false),
        (HwAccelBackend::SoftwareSimdFallback, "libx264", true),
    ];
    for (backend, expected_enc, expected_fallback) in cases {
        let plan = build_hw_dispatch_plan(
            &caps_for(backend),
            "h264",
            1920,
            1080,
            30.0,
            EncodeSpeedProfile::BalancedStudio,
        );
        assert_eq!(plan.ffmpeg_encoder, expected_enc);
        assert_eq!(plan.fallback_to_software, expected_fallback);
        assert!(plan.estimated_speed_multiplier >= 1.0);
        assert!(plan.estimated_bitrate_kbps > 0);
        assert!(!plan.args.is_empty());
    }
}

// 9. Hardware dispatch multi-codec, unsupported fallback & safe ffmpeg probe
#[test]
fn stress_09_hw_dispatch_plan_multi_codec_and_fallback() {
    let nvenc_hevc = build_hw_dispatch_plan(&caps_for(HwAccelBackend::Nvenc), "hevc", 3840, 2160, 60.0, EncodeSpeedProfile::ArchivalMaster);
    assert_eq!(nvenc_hevc.ffmpeg_encoder, "hevc_nvenc");
    assert!(!nvenc_hevc.fallback_to_software);

    let nvenc_av1 = build_hw_dispatch_plan(&caps_for(HwAccelBackend::Nvenc), "av1", 1920, 1080, 30.0, EncodeSpeedProfile::Speed5x);
    assert_eq!(nvenc_av1.ffmpeg_encoder, "av1_nvenc");

    let prores_fb = build_hw_dispatch_plan(&caps_for(HwAccelBackend::Nvenc), "prores", 1920, 1080, 24.0, EncodeSpeedProfile::ArchivalMaster);
    assert!(prores_fb.fallback_to_software);
    assert_eq!(prores_fb.ffmpeg_encoder, "prores_ks");

    let unknown = build_hw_dispatch_plan(&caps_for(HwAccelBackend::Amf), "nonexistent_codec", 1280, 720, 30.0, EncodeSpeedProfile::BalancedStudio);
    assert!(unknown.fallback_to_software);
    assert_eq!(unknown.ffmpeg_encoder, "libx264");

    let probed = probe_ffmpeg_hw_encoders();
    assert!(probed.windows(2).all(|w| w[0] <= w[1]), "probe results must be sorted");
}

// 10. Multi-studio tab bar opens and initializes all 6 core studios with open project
#[test]
fn stress_10_multi_studio_open_tabs_and_document_init() {
    let ctx = egui::Context::default();
    let mut app = EditorApp::new(Session::default(), &ctx);
    let _ = app.session.execute("file.newProject", serde_json::json!({"name": "V2Stress", "force": true}));
    assert!(app.project_open());

    let studios = [
        StudioId::Sequence,
        StudioId::Composition,
        StudioId::ImagePhoto,
        StudioId::Vector,
        StudioId::Develop,
        StudioId::NodeLab,
    ];
    for studio in studios {
        open_studio(&mut app, &ctx, studio);
    }
    let st = load_state(&ctx);
    for studio in studios {
        assert!(st.open_studios.contains(&studio), "missing {studio:?} in open_studios");
    }
    assert!(app.session.project.motion.is_some());
    assert!(!app.session.project.photo_docs.is_empty());
    assert!(!app.session.project.vector_docs.is_empty());
    assert!(app.session.project.light_catalog.is_some());
}

// 11. Split view open, toggle, swap, close & ratio clamping invariants
#[test]
fn stress_11_split_view_open_toggle_swap_and_ratio_clamping() {
    let ctx = egui::Context::default();
    let mut app = EditorApp::new(Session::default(), &ctx);
    open_studio(&mut app, &ctx, StudioId::Sequence);
    open_studio_in_split(&mut app, &ctx, StudioId::NodeLab);

    let st = load_state(&ctx);
    assert_eq!(st.active_studio, StudioId::Sequence);
    assert_eq!(st.split_studio, Some(StudioId::NodeLab));
    assert!((0.25..=0.75).contains(&st.split_ratio));

    swap_split_studios(&mut app, &ctx);
    let swapped = load_state(&ctx);
    assert_eq!(swapped.active_studio, StudioId::NodeLab);
    assert_eq!(swapped.split_studio, Some(StudioId::Sequence));

    toggle_split_view(&ctx);
    assert_eq!(load_state(&ctx).split_studio, None);
    toggle_split_view(&ctx);
    assert!(load_state(&ctx).split_studio.is_some());

    close_studio_tab(&mut app, &ctx, StudioId::Sequence);
    let after_close = load_state(&ctx);
    assert_eq!(after_close.open_studios, vec![StudioId::NodeLab]);
    assert_eq!(after_close.split_studio, None);

    // Must never allow closing the final remaining tab.
    close_studio_tab(&mut app, &ctx, StudioId::NodeLab);
    assert_eq!(load_state(&ctx).open_studios, vec![StudioId::NodeLab]);
}

// 12. Live updater snapshot across all 8 phases
#[test]
fn stress_12_updater_live_snapshot_phases_and_has_available() {
    let ctx = egui::Context::default();
    let cases = [
        (UpdateUiPhase::Idle, false),
        (UpdateUiPhase::Checking, false),
        (UpdateUiPhase::UpToDate, false),
        (UpdateUiPhase::Available, true),
        (UpdateUiPhase::Downloading, true),
        (UpdateUiPhase::Verifying, true),
        (UpdateUiPhase::ReadyToRestart, true),
        (UpdateUiPhase::Error, false),
    ];
    for (phase, expected_avail) in cases {
        set_live_snapshot(
            &ctx,
            UpdateUiSnapshot {
                phase,
                current_version: "2.0.0".into(),
                available_version: expected_avail.then(|| "2.1.0".into()),
                release_url: expected_avail.then(|| "https://example.invalid/v2.1.0".into()),
                bytes_downloaded: if phase == UpdateUiPhase::Downloading { 512 } else { 0 },
                bytes_total: if expected_avail { 1024 } else { 0 },
                message: format!("phase={phase:?}"),
            },
        );
        let snap = live_snapshot(&ctx);
        assert_eq!(snap.phase, phase);
        assert_eq!(has_available_update(&ctx), expected_avail);
    }
}

// 13. One-shot download & restart request handoff
#[test]
fn stress_13_updater_download_and_restart_request_one_shot_handoff() {
    let ctx = egui::Context::default();
    assert!(!take_download_request(&ctx));
    assert!(!take_restart_request(&ctx));

    request_download(&ctx);
    assert!(take_download_request(&ctx));
    assert!(!take_download_request(&ctx), "download request must be consumed once");

    request_restart(&ctx);
    assert!(take_restart_request(&ctx));
    assert!(!take_restart_request(&ctx), "restart request must be consumed once");
}

// 14. End-to-end v2.0 coherence: workspace defaults, chained GPU ops, speed profiles & update flow
#[test]
fn stress_14_v2_end_to_end_pipeline_theme_gpu_hw_updater_coherence() {
    let ws = V1WorkspaceState::default();
    assert_eq!(ws.open_studios, vec![StudioId::Sequence]);
    assert!(ws.split_studio.is_none());
    assert!((0.25..=0.75).contains(&ws.split_ratio));

    let mut frame = gradient_scene(64, 36);
    let chain = [
        FxOp::StudioRelight { key_x: -0.5, key_y: -0.25, key_kelvin: 4500.0, key_intensity: 0.9, rim_intensity: 0.4 },
        FxOp::Bloom { threshold: 0.5, intensity: 0.6, radius: 4.0 },
        FxOp::Halation { threshold: 0.55, intensity: 0.5, warmth: 0.7 },
        FxOp::FilmGrain { amount: 0.18, size: 1.25, seed: 2026 },
        FxOp::ChromaKey { key_rgb: [0.0, 1.0, 0.0], similarity: 0.1, smoothness: 0.08, spill: 0.3 },
    ];
    for op in &chain {
        assert!(op.gpu_ok());
        op.apply(&mut frame);
    }
    assert_eq!((frame.w, frame.h), (64, 36));
    assert!(frame.px.iter().all(|v| v.is_finite()));

    let fast = build_hw_dispatch_plan(&caps_for(HwAccelBackend::Nvenc), "h264", 1920, 1080, 30.0, EncodeSpeedProfile::Speed5x);
    let bal = build_hw_dispatch_plan(&caps_for(HwAccelBackend::Nvenc), "h264", 1920, 1080, 30.0, EncodeSpeedProfile::BalancedStudio);
    let arch = build_hw_dispatch_plan(&caps_for(HwAccelBackend::Nvenc), "h264", 1920, 1080, 30.0, EncodeSpeedProfile::ArchivalMaster);
    assert!(fast.estimated_bitrate_kbps < bal.estimated_bitrate_kbps);
    assert!(bal.estimated_bitrate_kbps < arch.estimated_bitrate_kbps);

    let ctx = egui::Context::default();
    for phase in [
        UpdateUiPhase::Checking,
        UpdateUiPhase::Available,
        UpdateUiPhase::Downloading,
        UpdateUiPhase::Verifying,
        UpdateUiPhase::ReadyToRestart,
    ] {
        set_live_snapshot(
            &ctx,
            UpdateUiSnapshot {
                phase,
                current_version: "2.0.0".into(),
                available_version: Some("2.0.1".into()),
                release_url: Some("https://example.invalid/v2.0.1".into()),
                bytes_downloaded: 100,
                bytes_total: 100,
                message: "ok".into(),
            },
        );
        assert_eq!(live_snapshot(&ctx).phase, phase);
    }
}
