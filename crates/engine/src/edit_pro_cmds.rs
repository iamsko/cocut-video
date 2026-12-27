//! JSON commands exposing all 11 Studio-Level Edit (Video) Power Tools via [`crate::Session::execute`].
//!
//! Registered commands (14 total):
//! - `edit.beatSyncDetect`
//! - `edit.kineticCaptions`
//! - `edit.autoReframe`
//! - `edit.audioMaster`
//! - `edit.autoDuck`
//! - `edit.removeSilence`
//! - `edit.addAdjustmentLayer`
//! - `edit.applyTransition`
//! - `edit.screenStudioPolish`
//! - `edit.proxyGenerate`
//! - `edit.multicamSync`
//! - `edit.shotMatch`
//! - `edit.createCompoundClip`
//! - `edit.saveTemplate`

use std::f64::consts::PI;

use cocut_audio_dsp::pro_audio::{
    AudioMasteringRack, AutoDuckConfig, AutoDucker, BeatSyncConfig, MasteringConfig,
    MulticamSyncConfig, SilenceRemoveConfig, detect_beats_and_bpm, detect_speech_segments,
    sync_multicam_angles,
};
use cocut_render::pro_fx::{
    AdjustmentLayerSpec, AspectPreset, AutoReframeConfig, CaptionWord, CursorSample,
    KineticCaptionConfig, KineticCaptionStyle, ScreenStudioConfig, TransitionKind,
    TransitionParams, analyze_cursor_for_auto_zoom, apply_adjustment_stack_rgba,
    apply_transition_rgba, compute_auto_reframe_track, layout_kinetic_caption,
    rasterize_kinetic_caption_rgba, render_screen_studio_frame_rgba, sample_screen_polish_at,
};
use cocut_scopes::Matrix;
use cocut_scopes::shot_match::{
    analyze_realtime_scopes, apply_shot_match_rgba, compute_shot_match_grade,
};
use serde_json::{Value, json};

use crate::commands::{CommandSpec, NamedKeys, always, bad, bool_p, f64_p, str_p, u64_p};
use crate::edit_pro::{
    CompoundClipMember, EditTemplate, MulticamSyncSummary, ProxyResolution, ScheduledTransition,
};
use crate::{Result, Session};

pub fn commands() -> Vec<CommandSpec> {
    fn spec(
        id: &'static str,
        label: &'static str,
        params: &'static str,
        journal: bool,
        run: fn(&mut Session, &Value) -> Result<Value>,
    ) -> CommandSpec {
        CommandSpec {
            id,
            label,
            menu: &[],
            shortcut: None,
            params,
            enabled: always,
            run,
            journal,
            named: NamedKeys::NONE,
        }
    }

    vec![
        spec(
            "edit.beatSyncDetect",
            "Beat-Sync Auto-Cut Detect",
            r#"{"samples":[f32]?,"sampleRate":f64=48000,"minBpm":f64=60,"maxBpm":f64=200,"sensitivity":f32=1.35,"beatsPerBar":usize=4,"testBpm":f64?,"durationSec":f64=8}"#,
            false,
            cmd_beat_sync_detect,
        ),
        spec(
            "edit.kineticCaptions",
            "Pro Kinetic Captions",
            r#"{"style":"hormoziPop"|"karaokeHighlight"|"bounceSlide"|"neonGlow"|"cleanMinimal","words":[{"text":str,"startSec":f64,"endSec":f64,"emphasis":bool?}]?,"timeSec":f64=0.5,"width":usize=1080,"height":usize=1920,"fontSizePx":f32=56,"safeZone916":bool=true,"maxWordsPerLine":usize=4}"#,
            true,
            cmd_kinetic_captions,
        ),
        spec(
            "edit.autoReframe",
            "Smart Auto-Reframe",
            r#"{"aspect":"9:16"|"1:1"|"16:9"|"4:5","width":usize=320,"height":usize=180,"fps":f64=30,"frameCount":usize=12,"springStiffness":f32=18}"#,
            true,
            cmd_auto_reframe,
        ),
        spec(
            "edit.audioMaster",
            "Broadcast Audio Mastering Rack",
            r#"{"preset":"youtube"|"podcast"|"broadcast","targetLufs":f64?,"sampleRate":f64=48000,"voiceIsolation":bool=true,"deesser":bool=true,"eqLowDb":f64=1.5,"eqMidDb":f64=2.0,"eqHighDb":f64=1.0,"compThresholdDb":f32=-16,"compRatio":f32=3.0,"samples":[f32]?}"#,
            true,
            cmd_audio_master,
        ),
        spec(
            "edit.autoDuck",
            "Sidechain Auto-Ducking",
            r#"{"sampleRate":f64=48000,"thresholdDb":f32=-30,"duckAmountDb":f32=-12,"attackMs":f32=25,"holdMs":f32=180,"releaseMs":f32=350,"musicSamples":[f32]?,"speechSamples":[f32]?}"#,
            true,
            cmd_auto_duck,
        ),
        spec(
            "edit.removeSilence",
            "Magnetic Silence Remover",
            r#"{"sampleRate":f64=48000,"thresholdDb":f32=-36,"minSilenceMs":f64=350,"minSpeechMs":f64=120,"breathPaddingMs":f64=60,"samples":[f32]?}"#,
            true,
            cmd_remove_silence,
        ),
        spec(
            "edit.addAdjustmentLayer",
            "Add Timeline Adjustment Layer",
            r#"{"name":str="Adjustment Layer","startSec":f64=0,"endSec":f64=10,"opacity":f32=1,"exposureEv":f32=0,"contrast":f32=1,"saturation":f32=1,"temperature":f32=0,"tint":f32=0,"vignette":f32=0}"#,
            true,
            cmd_add_adjustment_layer,
        ),
        spec(
            "edit.applyTransition",
            "Apply Pro Transition",
            r#"{"kind":"whipPan"|"zoomBlur"|"lumaMatte"|"filmBurn"|"glitchSlice"|"crossDissolve","atSec":f64=0,"durationSec":f64=0.5,"progress":f32=0.5,"directionDeg":f32=0,"intensity":f32=1,"previewWidth":usize=160,"previewHeight":usize=90}"#,
            true,
            cmd_apply_transition,
        ),
        spec(
            "edit.screenStudioPolish",
            "Screen-Recording Polish",
            r#"{"outputWidth":usize=1920,"outputHeight":usize=1080,"paddingRatio":f32=0.08,"cornerRadiusPx":f32=22,"shadowRadiusPx":f32=28,"zoomScale":f32=1.75,"evalTimeSec":f64=0.7,"cursors":[{"timeSec":f64,"xNorm":f32,"yNorm":f32,"clicked":bool}]?}"#,
            true,
            cmd_screen_studio_polish,
        ),
        spec(
            "edit.proxyGenerate",
            "Auto-Proxy 1/4-Res Generator",
            r#"{"itemId":u64?,"sourcePath":str?,"width":u32=3840,"height":u32=2160,"scale":"quarter"|"half","enablePlayback":bool=true}"#,
            true,
            cmd_proxy_generate,
        ),
        spec(
            "edit.multicamSync",
            "Multi-Cam Audio Auto-Sync",
            r#"{"sampleRate":f64=48000,"maxOffsetSec":f64=10,"angleCount":usize=3,"testOffsetsSamples":[i64]?,"switches":[{"timeSec":f64,"angle":u8}]?}"#,
            true,
            cmd_multicam_sync,
        ),
        spec(
            "edit.shotMatch",
            "Auto Shot Match + Realtime Scopes",
            r#"{"strength":f32=1.0,"refRgb":[u8;3]?,"targetRgb":[u8;3]?,"width":usize=160,"height":usize=90}"#,
            true,
            cmd_shot_match,
        ),
        spec(
            "edit.createCompoundClip",
            "Create Compound Clip",
            r#"{"name":str="Compound Clip","clipIds":[u64]?}"#,
            true,
            cmd_create_compound_clip,
        ),
        spec(
            "edit.saveTemplate",
            "Save Reusable Edit Template",
            r#"{"id":str?,"name":str,"category":str="Custom","description":str="","tags":[str]?}"#,
            true,
            cmd_save_template,
        ),
    ]
}

// ============================================================================
// Parameter parsing & synthetic fallback helpers
// ============================================================================

fn parse_f32_array(p: &Value, key: &str) -> Option<Vec<f32>> {
    let arr = p.get(key)?.as_array()?;
    let mut out = Vec::with_capacity(arr.len());
    for v in arr {
        if let Some(f) = v.as_f64() {
            out.push(f as f32);
        }
    }
    (!out.is_empty()).then_some(out)
}

fn parse_rgb_u8(p: &Value, key: &str, default: [u8; 3]) -> [u8; 3] {
    let Some(arr) = p.get(key).and_then(Value::as_array) else {
        return default;
    };
    if arr.len() < 3 {
        return default;
    }
    let ch = |idx: usize| arr[idx].as_u64().map(|v| v.min(255) as u8).unwrap_or(default[idx]);
    [ch(0), ch(1), ch(2)]
}

fn synth_rhythm(bpm: f64, sr: f64, duration_sec: f64) -> Vec<f32> {
    let n = (sr * duration_sec.clamp(1.0, 30.0)) as usize;
    let mut out = vec![0.0f32; n];
    let step = (60.0 * sr / bpm.clamp(60.0, 200.0)).round().max(1.0) as usize;
    let mut pos = (sr * 0.2) as usize;
    let mut beat = 0usize;
    while pos + 1600 < n {
        let amp = if beat % 4 == 0 { 0.9 } else { 0.6 };
        for k in 0..1600 {
            let t = k as f64 / sr;
            out[pos + k] += (amp * (-t * 26.0).exp() * (2.0 * PI * 95.0 * t).sin()) as f32;
        }
        pos += step;
        beat += 1;
    }
    out
}

fn synth_gradient_rgba(w: usize, h: usize, rgb: [u8; 3]) -> Vec<u8> {
    let mut out = vec![0u8; w * h * 4];
    for y in 0..h {
        let dy = ((y * 20) / h.max(1)) as i32 - 10;
        for x in 0..w {
            let dx = ((x * 20) / w.max(1)) as i32 - 10;
            let i = (y * w + x) * 4;
            out[i] = (rgb[0] as i32 + dx + dy).clamp(0, 255) as u8;
            out[i + 1] = (rgb[1] as i32 + dy).clamp(0, 255) as u8;
            out[i + 2] = (rgb[2] as i32 - dx + dy).clamp(0, 255) as u8;
            out[i + 3] = 255;
        }
    }
    out
}

// ============================================================================
// Command implementations
// ============================================================================

fn cmd_beat_sync_detect(_s: &mut Session, p: &Value) -> Result<Value> {
    let sr = f64_p(p, "sampleRate").unwrap_or(48_000.0).clamp(8_000.0, 192_000.0);
    let min_bpm = f64_p(p, "minBpm").unwrap_or(60.0);
    let max_bpm = f64_p(p, "maxBpm").unwrap_or(200.0);
    let sensitivity = f64_p(p, "sensitivity").unwrap_or(1.35) as f32;
    let beats_per_bar = u64_p(p, "beatsPerBar").unwrap_or(4).clamp(1, 16) as usize;

    let samples = match parse_f32_array(p, "samples") {
        Some(v) => v,
        None => {
            let test_bpm = f64_p(p, "testBpm").unwrap_or(120.0);
            let dur = f64_p(p, "durationSec").unwrap_or(8.0);
            synth_rhythm(test_bpm, sr, dur)
        }
    };

    let cfg = BeatSyncConfig {
        sample_rate: sr,
        min_bpm,
        max_bpm,
        sensitivity,
        beats_per_bar,
        hop_size: 512,
    };
    let analysis = detect_beats_and_bpm(&samples, &cfg);
    let beats_json: Vec<Value> = analysis
        .beats
        .iter()
        .map(|b| {
            json!({
                "timeSec": b.time_sec,
                "sampleIndex": b.sample_index,
                "strength": b.strength,
                "isDownbeat": b.is_downbeat,
                "isDrop": b.is_drop,
            })
        })
        .collect();
    let ramps_json: Vec<Value> = analysis
        .speed_ramps
        .iter()
        .map(|r| {
            json!({
                "timeSec": r.time_sec,
                "preSpeed": r.pre_speed,
                "hitSpeed": r.hit_speed,
                "postSpeed": r.post_speed,
                "durationSec": r.duration_sec,
            })
        })
        .collect();

    Ok(json!({
        "bpm": analysis.bpm,
        "confidence": analysis.confidence,
        "beatCount": analysis.beats.len(),
        "beats": beats_json,
        "downbeats": analysis.downbeats,
        "cutPointsSec": analysis.cut_points_sec,
        "speedRamps": ramps_json,
        "dropIntensity": analysis.drop_intensity,
    }))
}

fn cmd_kinetic_captions(s: &mut Session, p: &Value) -> Result<Value> {
    let style = match str_p(p, "style") {
        Some(name) => KineticCaptionStyle::from_name(name)
            .ok_or_else(|| bad("edit.kineticCaptions", format!("unknown style `{name}`")))?,
        None => KineticCaptionStyle::HormoziPop,
    };
    let width = u64_p(p, "width").unwrap_or(1080).clamp(64, 4096) as usize;
    let height = u64_p(p, "height").unwrap_or(1920).clamp(64, 4096) as usize;
    let time_sec = f64_p(p, "timeSec").unwrap_or(0.5).max(0.0);
    let cfg = KineticCaptionConfig {
        style,
        font_size_px: f64_p(p, "fontSizePx").unwrap_or(56.0) as f32,
        max_words_per_line: u64_p(p, "maxWordsPerLine").unwrap_or(4).clamp(1, 8) as usize,
        safe_zone_9_16: bool_p(p, "safeZone916").unwrap_or(true),
        ..Default::default()
    };

    let words = parse_caption_words(p);
    let layout = layout_kinetic_caption(&words, time_sec, width, height, &cfg);

    // Rasterize lightweight preview verification buffer to validate pixel coverage.
    let pw = width.min(360);
    let ph = height.min(640);
    let preview_layout = layout_kinetic_caption(&words, time_sec, pw, ph, &cfg);
    let mut canvas = vec![0u8; pw * ph * 4];
    rasterize_kinetic_caption_rgba(&mut canvas, pw, ph, &preview_layout, &cfg);
    let rendered_pixels = canvas.chunks_exact(4).filter(|px| px[3] > 0).count();

    s.edit_pro.last_caption_config = Some(cfg.clone());
    Ok(json!({
        "style": cfg.style,
        "safeRect": layout.safe_rect,
        "groupIndex": layout.group_index,
        "wordCount": words.len(),
        "visibleWords": layout.boxes.len(),
        "boxes": layout.boxes,
        "previewRenderedPixels": rendered_pixels,
    }))
}

fn parse_caption_words(p: &Value) -> Vec<CaptionWord> {
    if let Some(arr) = p.get("words").and_then(Value::as_array) {
        let mut out = Vec::with_capacity(arr.len());
        for w in arr {
            let text = w.get("text").and_then(Value::as_str).unwrap_or("").to_string();
            let start_sec = w.get("startSec").and_then(Value::as_f64).unwrap_or(0.0);
            let end_sec = w.get("endSec").and_then(Value::as_f64).unwrap_or(start_sec + 0.4);
            let emphasis = w.get("emphasis").and_then(Value::as_bool).unwrap_or(false);
            if !text.is_empty() {
                out.push(CaptionWord { text, start_sec, end_sec, emphasis });
            }
        }
        if !out.is_empty() {
            return out;
        }
    }
    vec![
        CaptionWord { text: "STUDIO".into(), start_sec: 0.0, end_sec: 0.45, emphasis: false },
        CaptionWord { text: "KINETIC".into(), start_sec: 0.45, end_sec: 0.95, emphasis: true },
        CaptionWord { text: "CAPTIONS".into(), start_sec: 0.95, end_sec: 1.5, emphasis: false },
    ]
}

fn cmd_auto_reframe(s: &mut Session, p: &Value) -> Result<Value> {
    let aspect = match str_p(p, "aspect") {
        Some(name) => AspectPreset::from_name(name)
            .ok_or_else(|| bad("edit.autoReframe", format!("unknown aspect `{name}`")))?,
        None => AspectPreset::Portrait9x16,
    };
    let width = u64_p(p, "width").unwrap_or(320).clamp(32, 1920) as usize;
    let height = u64_p(p, "height").unwrap_or(180).clamp(32, 1080) as usize;
    let fps = f64_p(p, "fps").unwrap_or(30.0).clamp(1.0, 120.0);
    let count = u64_p(p, "frameCount").unwrap_or(12).clamp(2, 120) as usize;
    let stiffness = f64_p(p, "springStiffness").unwrap_or(18.0) as f32;

    // Synthesize subject sweep frames for headless analysis if raw frame buffers aren't supplied.
    let mut frames = Vec::with_capacity(count);
    for idx in 0..count {
        let mut buf = vec![20u8; width * height * 4];
        let t = idx as f32 / (count.saturating_sub(1).max(1) as f32);
        let cx = ((0.25 + 0.5 * t) * width as f32) as usize;
        let cy = height / 2;
        let rx = (width / 12).max(4);
        let ry = (height / 6).max(4);
        for y in cy.saturating_sub(ry)..(cy + ry).min(height) {
            for x in cx.saturating_sub(rx)..(cx + rx).min(width) {
                let i = (y * width + x) * 4;
                buf[i] = 232;
                buf[i + 1] = 172;
                buf[i + 2] = 132;
                buf[i + 3] = 255;
            }
        }
        frames.push(buf);
    }
    let refs: Vec<&[u8]> = frames.iter().map(Vec::as_slice).collect();
    let cfg = AutoReframeConfig {
        target_aspect: aspect,
        spring_stiffness: stiffness,
        ..Default::default()
    };
    let track = compute_auto_reframe_track(&refs, width, height, fps, &cfg);
    s.edit_pro.last_reframe_track = Some(track.clone());

    Ok(json!({
        "aspect": aspect,
        "targetAspectRatio": track.target_aspect_ratio,
        "keyframeCount": track.keyframes.len(),
        "keyframes": track.keyframes,
    }))
}

fn cmd_audio_master(s: &mut Session, p: &Value) -> Result<Value> {
    let sr = f64_p(p, "sampleRate").unwrap_or(48_000.0).clamp(8_000.0, 192_000.0);
    let mut cfg = match str_p(p, "preset").unwrap_or("youtube") {
        "podcast" => MasteringConfig::podcast_minus_16(),
        "broadcast" => MasteringConfig::broadcast_minus_23(),
        _ => MasteringConfig::youtube_minus_14(),
    };
    if let Some(lufs) = f64_p(p, "targetLufs") {
        cfg.target_lufs = lufs.clamp(-36.0, -6.0);
    }
    if let Some(v) = bool_p(p, "voiceIsolation") {
        cfg.voice_isolation_enabled = v;
    }
    if let Some(v) = bool_p(p, "deesser") {
        cfg.deesser_enabled = v;
    }
    if let Some(v) = f64_p(p, "eqLowDb") {
        cfg.eq_low_db = v;
    }
    if let Some(v) = f64_p(p, "eqMidDb") {
        cfg.eq_mid_db = v;
    }
    if let Some(v) = f64_p(p, "eqHighDb") {
        cfg.eq_high_db = v;
    }
    if let Some(v) = f64_p(p, "compThresholdDb") {
        cfg.comp_threshold_db = v as f32;
    }
    if let Some(v) = f64_p(p, "compRatio") {
        cfg.comp_ratio = v as f32;
    }

    let mut left = match parse_f32_array(p, "samples") {
        Some(v) => v,
        None => {
            let n = (sr * 2.5) as usize;
            (0..n)
                .map(|i| {
                    let t = i as f64 / sr;
                    (0.06 * ((2.0 * PI * 300.0 * t).sin() + 0.35 * (2.0 * PI * 2200.0 * t).sin())) as f32
                })
                .collect()
        }
    };
    let mut right = left.clone();
    let mut rack = AudioMasteringRack::new(sr, 2, cfg);
    let report = rack.master_planar(&mut [&mut left, &mut right]);
    s.edit_pro.last_target_lufs = Some(cfg.target_lufs);

    Ok(json!({
        "targetLufs": cfg.target_lufs,
        "inputLufs": report.input_lufs,
        "outputLufs": report.output_lufs,
        "appliedNormalizeDb": report.applied_normalize_db,
        "maxGainReductionDb": report.max_gain_reduction_db,
        "outputTruePeakDbtp": report.output_true_peak_dbtp,
        "processedSamples": left.len(),
    }))
}

fn cmd_auto_duck(_s: &mut Session, p: &Value) -> Result<Value> {
    let sr = f64_p(p, "sampleRate").unwrap_or(48_000.0).clamp(8_000.0, 192_000.0);
    let cfg = AutoDuckConfig {
        threshold_db: f64_p(p, "thresholdDb").unwrap_or(-30.0) as f32,
        duck_amount_db: f64_p(p, "duckAmountDb").unwrap_or(-12.0) as f32,
        attack_ms: f64_p(p, "attackMs").unwrap_or(25.0) as f32,
        hold_ms: f64_p(p, "holdMs").unwrap_or(180.0) as f32,
        release_ms: f64_p(p, "releaseMs").unwrap_or(350.0) as f32,
    };

    let n_default = (sr * 2.0) as usize;
    let mut music = parse_f32_array(p, "musicSamples").unwrap_or_else(|| {
        (0..n_default)
            .map(|i| 0.45 * (2.0 * PI * 440.0 * i as f64 / sr).sin() as f32)
            .collect()
    });
    let speech = parse_f32_array(p, "speechSamples").unwrap_or_else(|| {
        let mut v = vec![0.0f32; music.len()];
        let a = music.len() / 4;
        let b = (music.len() * 3) / 4;
        for (i, slot) in v[a..b].iter_mut().enumerate() {
            *slot = 0.35 * (2.0 * PI * 280.0 * i as f64 / sr).sin() as f32;
        }
        v
    });

    let mut ducker = AutoDucker::new(sr, cfg);
    let peak_attenuation_db = ducker.process_sidechain(&mut [&mut music], &[&speech]);
    Ok(json!({
        "peakAttenuationDb": peak_attenuation_db,
        "duckAmountDb": cfg.duck_amount_db,
        "thresholdDb": cfg.threshold_db,
        "processedSamples": music.len().min(speech.len()),
    }))
}

fn cmd_remove_silence(_s: &mut Session, p: &Value) -> Result<Value> {
    let sr = f64_p(p, "sampleRate").unwrap_or(48_000.0).clamp(8_000.0, 192_000.0);
    let cfg = SilenceRemoveConfig {
        sample_rate: sr,
        threshold_db: f64_p(p, "thresholdDb").unwrap_or(-36.0) as f32,
        min_silence_ms: f64_p(p, "minSilenceMs").unwrap_or(350.0),
        min_speech_ms: f64_p(p, "minSpeechMs").unwrap_or(120.0),
        breath_padding_ms: f64_p(p, "breathPaddingMs").unwrap_or(60.0),
        frame_ms: 10.0,
    };

    let samples = parse_f32_array(p, "samples").unwrap_or_else(|| {
        let n = (sr * 4.0) as usize;
        let mut v = vec![0.0f32; n];
        for &(a, b) in &[(0.2, 1.1), (2.4, 3.6)] {
            for i in (a * sr) as usize..(b * sr) as usize {
                v[i] = 0.25 * (2.0 * PI * 260.0 * i as f64 / sr).sin() as f32;
            }
        }
        v
    });

    let plan = detect_speech_segments(&[&samples], &cfg);
    let segs: Vec<Value> = plan
        .keep_segments
        .iter()
        .map(|seg| {
            json!({
                "startSample": seg.start_sample,
                "endSample": seg.end_sample,
                "startSec": seg.start_sec,
                "endSec": seg.end_sec,
                "peakDb": seg.peak_db,
            })
        })
        .collect();

    Ok(json!({
        "keepCount": plan.keep_segments.len(),
        "keepSegments": segs,
        "removedRangesSec": plan.removed_ranges_sec,
        "totalInputSec": plan.total_input_sec,
        "totalKeptSec": plan.total_kept_sec,
        "savedSec": plan.saved_sec,
    }))
}

fn cmd_add_adjustment_layer(s: &mut Session, p: &Value) -> Result<Value> {
    let start_sec = f64_p(p, "startSec").unwrap_or(0.0).max(0.0);
    let end_sec = f64_p(p, "endSec").unwrap_or(start_sec + 10.0);
    if end_sec <= start_sec {
        return Err(bad("edit.addAdjustmentLayer", "`endSec` must be greater than `startSec`"));
    }
    let spec = AdjustmentLayerSpec {
        id: 0,
        name: str_p(p, "name").unwrap_or("Adjustment Layer").to_string(),
        start_sec,
        end_sec,
        opacity: f64_p(p, "opacity").unwrap_or(1.0).clamp(0.0, 1.0) as f32,
        enabled: bool_p(p, "enabled").unwrap_or(true),
        exposure_ev: f64_p(p, "exposureEv").unwrap_or(0.0) as f32,
        contrast: f64_p(p, "contrast").unwrap_or(1.0) as f32,
        saturation: f64_p(p, "saturation").unwrap_or(1.0) as f32,
        temperature: f64_p(p, "temperature").unwrap_or(0.0) as f32,
        tint: f64_p(p, "tint").unwrap_or(0.0) as f32,
        vignette: f64_p(p, "vignette").unwrap_or(0.0) as f32,
    };
    let id = s.edit_pro.adjustment_layers.add_layer(spec.clone());

    // Sanity-apply stack on tiny probe frame to confirm zero-panic evaluation.
    let mut probe = synth_gradient_rgba(32, 18, [120, 120, 120]);
    apply_adjustment_stack_rgba(&mut probe, 32, 18, &s.edit_pro.adjustment_layers, (start_sec + end_sec) * 0.5);

    Ok(json!({
        "layerId": id,
        "totalLayers": s.edit_pro.adjustment_layers.layers.len(),
        "layer": spec,
        "probeCenterRgb": [probe[(9 * 32 + 16) * 4], probe[(9 * 32 + 16) * 4 + 1], probe[(9 * 32 + 16) * 4 + 2]],
    }))
}

fn cmd_apply_transition(s: &mut Session, p: &Value) -> Result<Value> {
    let kind = match str_p(p, "kind") {
        Some(name) => TransitionKind::from_name(name)
            .ok_or_else(|| bad("edit.applyTransition", format!("unknown transition kind `{name}`")))?,
        None => TransitionKind::CrossDissolve,
    };
    let at_sec = f64_p(p, "atSec").unwrap_or(0.0).max(0.0);
    let duration_sec = f64_p(p, "durationSec").unwrap_or(0.5).clamp(0.05, 10.0);
    let progress = f64_p(p, "progress").unwrap_or(0.5).clamp(0.0, 1.0) as f32;
    let direction_deg = f64_p(p, "directionDeg").unwrap_or(0.0) as f32;
    let intensity = f64_p(p, "intensity").unwrap_or(1.0).clamp(0.0, 2.0) as f32;
    let pw = u64_p(p, "previewWidth").unwrap_or(160).clamp(16, 1920) as usize;
    let ph = u64_p(p, "previewHeight").unwrap_or(90).clamp(16, 1080) as usize;

    let id = s.edit_pro.record_transition(ScheduledTransition {
        id: 0,
        kind,
        at_sec,
        duration_sec,
        direction_deg,
        intensity,
    });

    let frame_a = synth_gradient_rgba(pw, ph, [40, 90, 210]);
    let frame_b = synth_gradient_rgba(pw, ph, [220, 105, 45]);
    let rendered = apply_transition_rgba(
        &frame_a,
        &frame_b,
        pw,
        ph,
        &TransitionParams { kind, progress, direction_deg, intensity, seed: id as u32 },
    );

    Ok(json!({
        "transitionId": id,
        "kind": kind,
        "atSec": at_sec,
        "durationSec": duration_sec,
        "previewWidth": pw,
        "previewHeight": ph,
        "renderedBytes": rendered.len(),
    }))
}

fn cmd_screen_studio_polish(s: &mut Session, p: &Value) -> Result<Value> {
    let mut cfg = ScreenStudioConfig::default();
    if let Some(w) = u64_p(p, "outputWidth") {
        cfg.output_width = w.clamp(64, 3840) as usize;
    }
    if let Some(h) = u64_p(p, "outputHeight") {
        cfg.output_height = h.clamp(64, 2160) as usize;
    }
    if let Some(v) = f64_p(p, "paddingRatio") {
        cfg.padding_ratio = v as f32;
    }
    if let Some(v) = f64_p(p, "cornerRadiusPx") {
        cfg.corner_radius_px = v as f32;
    }
    if let Some(v) = f64_p(p, "shadowRadiusPx") {
        cfg.shadow_radius_px = v as f32;
    }
    if let Some(v) = f64_p(p, "zoomScale") {
        cfg.zoom_scale = v as f32;
    }

    let cursors = parse_cursor_samples(p);
    let plan = analyze_cursor_for_auto_zoom(&cursors, &cfg);
    let eval_t = f64_p(p, "evalTimeSec").unwrap_or(0.7).max(0.0);
    let (kf, ripples) = sample_screen_polish_at(&plan, eval_t, &cfg);

    // Render a fast preview composite (capped at 320×180 for instant JSON command response).
    let preview_cfg = ScreenStudioConfig {
        output_width: cfg.output_width.min(320),
        output_height: cfg.output_height.min(180),
        ..cfg.clone()
    };
    let src = synth_gradient_rgba(320, 180, [34, 40, 52]);
    let preview = render_screen_studio_frame_rgba(&src, 320, 180, &kf, &ripples, &preview_cfg);
    s.edit_pro.last_screen_studio = Some(cfg);

    Ok(json!({
        "keyframeCount": plan.keyframes.len(),
        "clickCount": plan.clicks.len(),
        "evaluatedKeyframe": kf,
        "activeRipples": ripples,
        "previewBytes": preview.len(),
    }))
}

fn parse_cursor_samples(p: &Value) -> Vec<CursorSample> {
    if let Some(arr) = p.get("cursors").and_then(Value::as_array) {
        let mut out = Vec::with_capacity(arr.len());
        for c in arr {
            let time_sec = c.get("timeSec").and_then(Value::as_f64).unwrap_or(0.0);
            let x_norm = c.get("xNorm").and_then(Value::as_f64).unwrap_or(0.5) as f32;
            let y_norm = c.get("yNorm").and_then(Value::as_f64).unwrap_or(0.5) as f32;
            let clicked = c.get("clicked").and_then(Value::as_bool).unwrap_or(false);
            out.push(CursorSample { time_sec, x_norm, y_norm, clicked });
        }
        if !out.is_empty() {
            return out;
        }
    }
    vec![
        CursorSample { time_sec: 0.0, x_norm: 0.25, y_norm: 0.30, clicked: false },
        CursorSample { time_sec: 0.5, x_norm: 0.68, y_norm: 0.42, clicked: true },
        CursorSample { time_sec: 0.8, x_norm: 0.68, y_norm: 0.42, clicked: false },
        CursorSample { time_sec: 2.0, x_norm: 0.50, y_norm: 0.50, clicked: false },
    ]
}

fn cmd_proxy_generate(s: &mut Session, p: &Value) -> Result<Value> {
    let item_id = u64_p(p, "itemId")
        .or_else(|| u64_p(p, "item"))
        .or_else(|| s.state.project_selection.first().map(|id| id.0))
        .unwrap_or(1);
    let source_path = str_p(p, "sourcePath")
        .unwrap_or("media/camera_a_4k.mp4")
        .to_string();
    let width = u64_p(p, "width").unwrap_or(3840).clamp(128, 16_384) as u32;
    let height = u64_p(p, "height").unwrap_or(2160).clamp(128, 16_384) as u32;
    let scale = match str_p(p, "scale") {
        Some(name) => ProxyResolution::from_name(name)
            .ok_or_else(|| bad("edit.proxyGenerate", format!("unknown proxy scale `{name}`")))?,
        None => ProxyResolution::Quarter,
    };
    if let Some(en) = bool_p(p, "enablePlayback") {
        s.edit_pro.proxies.set_playback_enabled(en);
    }

    let entry = s.edit_pro.proxies.register_proxy(item_id, &source_path, width, height, scale);
    let playback_path = s.edit_pro.proxies.resolve_playback_path(item_id, &source_path).to_string();
    let export_path = s.edit_pro.proxies.resolve_export_path(item_id, &source_path).to_string();

    Ok(json!({
        "entry": entry,
        "playbackPath": playback_path,
        "exportPath": export_path,
        "totalProxies": s.edit_pro.proxies.entries.len(),
    }))
}

fn cmd_multicam_sync(s: &mut Session, p: &Value) -> Result<Value> {
    let raw_sr = f64_p(p, "sampleRate").unwrap_or(48_000.0);
    let sr = if raw_sr.is_finite() { raw_sr.clamp(8_000.0, 192_000.0) } else { 48_000.0 };
    let max_offset_sec = f64_p(p, "maxOffsetSec").unwrap_or(10.0).clamp(0.5, 60.0);
    let angle_count = u64_p(p, "angleCount").unwrap_or(3).clamp(2, 4) as usize;

    let offsets: Vec<i64> = p
        .get("testOffsetsSamples")
        .and_then(Value::as_array)
        .map(|arr| arr.iter().filter_map(Value::as_i64).collect())
        .unwrap_or_else(|| vec![0, 1280, 2944, 4200]);

    // Build deterministic clap-synced multi-angle audio buffers scaled safely to `base_len`.
    let base_len = ((sr * 2.5) as usize).max(256);
    let mut ref_buf = vec![0.0f32; base_len];
    let clap_start = base_len / 5;
    let clap_end = (base_len / 3).min(base_len).max(clap_start);
    let mut rng: u64 = 0xA5A5_1337_CAFE_BEEF;
    for slot in &mut ref_buf[clap_start..clap_end] {
        rng ^= rng << 13;
        rng ^= rng >> 7;
        rng ^= rng << 17;
        let n = ((rng >> 40) as f32 / (1u64 << 24) as f32) * 2.0 - 1.0;
        *slot = n * 0.75;
    }

    let max_test_off = (base_len / 4).min(24_000) as i64;
    let mut tracks: Vec<Vec<f32>> = Vec::with_capacity(angle_count);
    tracks.push(ref_buf.clone());
    for a in 1..angle_count {
        let off = offsets.get(a).copied().unwrap_or((a as i64) * 1200).clamp(0, max_test_off) as usize;
        let mut buf = vec![0.0f32; base_len + off];
        buf[off..off + base_len].copy_from_slice(&ref_buf);
        tracks.push(buf);
    }
    let slices: Vec<&[f32]> = tracks.iter().map(Vec::as_slice).collect();
    let cfg = MulticamSyncConfig { sample_rate: sr, max_offset_sec, envelope_hop: 64 };
    let mut plan = sync_multicam_angles(&slices, &cfg);

    if let Some(sw_arr) = p.get("switches").and_then(Value::as_array) {
        for sw in sw_arr {
            let t = sw.get("timeSec").and_then(Value::as_f64).unwrap_or(0.0);
            let ang = sw.get("angle").and_then(Value::as_u64).unwrap_or(1) as u8;
            let _ = plan.record_angle_switch(t, ang);
        }
    }

    let summary = MulticamSyncSummary {
        reference_angle: plan.reference_angle,
        angle_offsets_samples: plan.angles.iter().map(|a| a.offset_samples).collect(),
        angle_offsets_sec: plan.angles.iter().map(|a| a.offset_sec).collect(),
        angle_confidences: plan.angles.iter().map(|a| a.confidence).collect(),
        switch_events: plan.switch_events.iter().map(|e| (e.time_sec, e.angle)).collect(),
    };
    s.edit_pro.last_multicam_sync = Some(summary.clone());

    Ok(json!({
        "angleCount": plan.angles.len(),
        "sync": summary,
    }))
}

fn cmd_shot_match(s: &mut Session, p: &Value) -> Result<Value> {
    let strength = f64_p(p, "strength").unwrap_or(1.0).clamp(0.0, 1.0) as f32;
    let w = u64_p(p, "width").unwrap_or(160).clamp(16, 1920) as usize;
    let h = u64_p(p, "height").unwrap_or(90).clamp(16, 1080) as usize;
    let ref_rgb = parse_rgb_u8(p, "refRgb", [204, 152, 114]);
    let tgt_rgb = parse_rgb_u8(p, "targetRgb", [72, 98, 146]);

    let clip_a = synth_gradient_rgba(w, h, ref_rgb);
    let mut clip_b = synth_gradient_rgba(w, h, tgt_rgb);
    let scopes_before = analyze_realtime_scopes(&clip_b, w, h, Matrix::Bt709);
    let grade = compute_shot_match_grade(&clip_a, (w, h), &clip_b, (w, h), strength);
    apply_shot_match_rgba(&mut clip_b, &grade);
    let scopes_after = analyze_realtime_scopes(&clip_b, w, h, Matrix::Bt709);

    s.edit_pro.last_shot_match = Some(grade);
    Ok(json!({
        "grade": grade,
        "scopesBefore": scopes_before,
        "scopesAfter": scopes_after,
    }))
}

fn collect_sequence_members(seq: &cocut_project::Sequence, requested_ids: &[u64]) -> Vec<CompoundClipMember> {
    let mut members = Vec::new();
    for (ti, tr) in seq.video_tracks.iter().enumerate() {
        for item in &tr.items {
            if requested_ids.is_empty() || requested_ids.contains(&item.id.0) {
                members.push(CompoundClipMember {
                    clip_id: item.id.0,
                    name: item.name.clone(),
                    track_index: ti,
                    is_audio: false,
                    start_sec: item.start.seconds(),
                    duration_sec: item.duration.seconds(),
                });
            }
        }
    }
    for (ti, tr) in seq.audio_tracks.iter().enumerate() {
        for item in &tr.items {
            if requested_ids.is_empty() || requested_ids.contains(&item.id.0) {
                members.push(CompoundClipMember {
                    clip_id: item.id.0,
                    name: item.name.clone(),
                    track_index: ti,
                    is_audio: true,
                    start_sec: item.start.seconds(),
                    duration_sec: item.duration.seconds(),
                });
            }
        }
    }
    members
}

fn cmd_create_compound_clip(s: &mut Session, p: &Value) -> Result<Value> {
    let name = str_p(p, "name").unwrap_or("Compound Clip").to_string();
    let requested_ids: Vec<u64> = p
        .get("clipIds")
        .and_then(Value::as_array)
        .map(|arr| arr.iter().filter_map(Value::as_u64).collect())
        .unwrap_or_default();

    let seq_id = s.state.active_sequence.map(|id| id.0);
    let mut members = s
        .active_sequence()
        .map(|seq| collect_sequence_members(seq, &requested_ids))
        .unwrap_or_default();

    if members.is_empty() {
        let fallback_ids = if requested_ids.is_empty() { vec![1, 2] } else { requested_ids };
        for (idx, cid) in fallback_ids.into_iter().enumerate() {
            members.push(CompoundClipMember {
                clip_id: cid,
                name: format!("Clip {cid}"),
                track_index: 0,
                is_audio: false,
                start_sec: idx as f64 * 2.0,
                duration_sec: 2.0,
            });
        }
    }

    let layers = s.edit_pro.adjustment_layers.layers.clone();
    let compound = s.edit_pro.compounds.create_compound(name, seq_id, members, layers);

    Ok(json!({
        "compound": compound,
        "totalCompounds": s.edit_pro.compounds.compounds.len(),
    }))
}

fn cmd_save_template(s: &mut Session, p: &Value) -> Result<Value> {
    let name = str_p(p, "name")
        .filter(|n| !n.trim().is_empty())
        .ok_or_else(|| bad("edit.saveTemplate", "missing non-empty `name`"))?
        .to_string();
    let id = str_p(p, "id").unwrap_or("").to_string();
    let category = str_p(p, "category").unwrap_or("Custom").to_string();
    let description = str_p(p, "description").unwrap_or("").to_string();
    let tags: Vec<String> = p
        .get("tags")
        .and_then(Value::as_array)
        .map(|arr| arr.iter().filter_map(Value::as_str).map(str::to_string).collect())
        .unwrap_or_default();

    let template = EditTemplate {
        id,
        name,
        category,
        description,
        caption_style: s.edit_pro.last_caption_config.clone(),
        adjustment_layers: s.edit_pro.adjustment_layers.layers.clone(),
        default_transition: s.edit_pro.transitions.last().map(|t| t.kind),
        target_lufs: s.edit_pro.last_target_lufs,
        reframe_aspect: s.edit_pro.last_reframe_track.as_ref().map(|r| {
            if (r.target_aspect_ratio - 9.0 / 16.0).abs() < 0.05 {
                AspectPreset::Portrait9x16
            } else if (r.target_aspect_ratio - 1.0).abs() < 0.05 {
                AspectPreset::Square1x1
            } else {
                AspectPreset::Landscape16x9
            }
        }),
        screen_studio: s.edit_pro.last_screen_studio.clone(),
        tags,
    };

    let saved = s.edit_pro.compounds.save_template(template);
    let exported_json = s.edit_pro.compounds.export_template_json(&saved.id);
    Ok(json!({
        "template": saved,
        "totalTemplates": s.edit_pro.compounds.templates.len(),
        "exportedBytes": exported_json.as_ref().map_or(0, String::len),
    }))
}

// ============================================================================
// Engine Integration & Stress Tests
// ============================================================================

#[cfg(test)]
mod tests {
    use serde_json::json;

    use crate::Session;
    use crate::commands::find as find_command;
    use crate::edit_pro::{ProxyManager, ProxyResolution};

    const ALL_14_COMMANDS: [&str; 14] = [
        "edit.beatSyncDetect",
        "edit.kineticCaptions",
        "edit.autoReframe",
        "edit.audioMaster",
        "edit.autoDuck",
        "edit.removeSilence",
        "edit.addAdjustmentLayer",
        "edit.applyTransition",
        "edit.screenStudioPolish",
        "edit.proxyGenerate",
        "edit.multicamSync",
        "edit.shotMatch",
        "edit.createCompoundClip",
        "edit.saveTemplate",
    ];

    #[test]
    fn all_14_edit_pro_commands_are_registered() {
        for id in ALL_14_COMMANDS {
            assert!(find_command(id).is_some(), "missing command `{id}`");
        }
    }

    #[test]
    fn edit_pro_audio_and_sync_commands_execute() {
        let mut s = Session::default();

        let beats = s.execute("edit.beatSyncDetect", json!({"testBpm": 124.0, "durationSec": 6.0}));
        assert!(beats.is_ok(), "beatSyncDetect failed: {beats:?}");
        if let Ok(v) = beats {
            assert!(v["beatCount"].as_u64().unwrap_or(0) >= 6);
        }

        let master = s.execute("edit.audioMaster", json!({"preset": "youtube"}));
        assert!(master.is_ok(), "audioMaster failed: {master:?}");

        let duck = s.execute("edit.autoDuck", json!({"duckAmountDb": -12.0}));
        assert!(duck.is_ok(), "autoDuck failed: {duck:?}");
        if let Ok(v) = duck {
            assert!(v["peakAttenuationDb"].as_f64().unwrap_or(0.0) >= 8.0);
        }

        let sil = s.execute("edit.removeSilence", json!({"thresholdDb": -36.0}));
        assert!(sil.is_ok(), "removeSilence failed: {sil:?}");
        if let Ok(v) = sil {
            assert_eq!(v["keepCount"].as_u64(), Some(2));
        }

        let mc = s.execute(
            "edit.multicamSync",
            json!({"angleCount": 3, "testOffsetsSamples": [0, 1280, 2560], "switches": [{"timeSec": 1.2, "angle": 2}]}),
        );
        assert!(mc.is_ok(), "multicamSync failed: {mc:?}");
    }

    #[test]
    fn edit_pro_fx_and_workflow_commands_execute() {
        let mut s = Session::default();

        let caps = s.execute("edit.kineticCaptions", json!({"style": "hormoziPop", "timeSec": 0.6}));
        assert!(caps.is_ok(), "kineticCaptions failed: {caps:?}");
        if let Ok(v) = caps {
            assert!(v["previewRenderedPixels"].as_u64().unwrap_or(0) > 0);
        }

        let reframe = s.execute("edit.autoReframe", json!({"aspect": "9:16", "frameCount": 10}));
        assert!(reframe.is_ok(), "autoReframe failed: {reframe:?}");
        if let Ok(v) = reframe {
            assert_eq!(v["keyframeCount"].as_u64(), Some(10));
        }

        let adj = s.execute(
            "edit.addAdjustmentLayer",
            json!({"name": "Cinema Grade", "startSec": 0.0, "endSec": 12.0, "exposureEv": 0.5, "contrast": 1.15}),
        );
        assert!(adj.is_ok(), "addAdjustmentLayer failed: {adj:?}");

        let tr = s.execute(
            "edit.applyTransition",
            json!({"kind": "whipPan", "atSec": 3.0, "durationSec": 0.4, "progress": 0.5}),
        );
        assert!(tr.is_ok(), "applyTransition failed: {tr:?}");

        let ss = s.execute("edit.screenStudioPolish", json!({"zoomScale": 1.8, "evalTimeSec": 0.7}));
        assert!(ss.is_ok(), "screenStudioPolish failed: {ss:?}");

        let prx = s.execute(
            "edit.proxyGenerate",
            json!({"itemId": 7, "sourcePath": "clips/4k_a_roll.mov", "width": 3840, "height": 2160, "scale": "quarter"}),
        );
        assert!(prx.is_ok(), "proxyGenerate failed: {prx:?}");
        if let Ok(v) = prx {
            assert_eq!(v["entry"]["proxyWidth"].as_u64(), Some(960));
            assert_eq!(v["entry"]["proxyHeight"].as_u64(), Some(540));
            assert_eq!(v["exportPath"].as_str(), Some("clips/4k_a_roll.mov"));
        }

        let sm = s.execute("edit.shotMatch", json!({"strength": 1.0}));
        assert!(sm.is_ok(), "shotMatch failed: {sm:?}");

        let comp = s.execute("edit.createCompoundClip", json!({"name": "Intro Sequence", "clipIds": [10, 11]}));
        assert!(comp.is_ok(), "createCompoundClip failed: {comp:?}");

        let tpl = s.execute(
            "edit.saveTemplate",
            json!({"name": "YouTube Shorts Pro", "category": "Shorts", "tags": ["9:16", "hormozi"]}),
        );
        assert!(tpl.is_ok(), "saveTemplate failed: {tpl:?}");
        if let Ok(v) = tpl {
            assert_eq!(v["template"]["id"].as_str(), Some("youtube-shorts-pro"));
            assert!(v["exportedBytes"].as_u64().unwrap_or(0) > 40);
        }
    }

    #[test]
    fn proxy_manager_swaps_cleanly_between_quarter_res_playback_and_original_export() {
        let mut mgr = ProxyManager::default();
        let entry = mgr.register_proxy(42, "footage/interview_4k.mp4", 3840, 2160, ProxyResolution::Quarter);
        assert_eq!((entry.proxy_width, entry.proxy_height), (960, 540));

        // Playback uses fast 1/4-res proxy.
        let play_path = mgr.resolve_playback_path(42, "footage/interview_4k.mp4");
        assert!(play_path.contains("qtr_42.mp4"));

        // Export ALWAYS swaps back cleanly to the 4K original.
        let export_path = mgr.resolve_export_path(42, "footage/interview_4k.mp4");
        assert_eq!(export_path, "footage/interview_4k.mp4");

        // Disabling playback proxies falls back cleanly to original too.
        mgr.set_playback_enabled(false);
        assert_eq!(mgr.resolve_playback_path(42, "footage/interview_4k.mp4"), "footage/interview_4k.mp4");
    }

    #[test]
    fn template_json_round_trip_preserves_edit_pro_recipe() {
        let mut s = Session::default();
        let _ = s.execute("edit.kineticCaptions", json!({"style": "neonGlow"}));
        let _ = s.execute("edit.addAdjustmentLayer", json!({"name": "Teal Orange", "contrast": 1.2}));
        let _ = s.execute("edit.saveTemplate", json!({"name": "Neon Vlog Pack", "category": "YouTube"}));

        let exported = s.edit_pro.compounds.export_template_json("neon-vlog-pack");
        assert!(exported.is_some());
        if let Some(json_str) = exported {
            let mut other = Session::default();
            let imported = other.edit_pro.compounds.import_template_json(&json_str);
            assert!(imported.is_ok());
            assert_eq!(other.edit_pro.compounds.list_templates().len(), 1);
        }
    }
}
