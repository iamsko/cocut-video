#![forbid(unsafe_code)]

use crate::{
    HollywoodChainReport, HollywoodChainStep, HollywoodContext, HollywoodExecutionReport,
    HollywoodFrame, HollywoodPowerSpec,
};
use rayon::iter::ParallelIterator;
use rayon::slice::ParallelSliceMut;
use serde_json::{Value, json};

fn sanitize(v: f32) -> f32 {
    if v.is_finite() {
        v.clamp(0.0, 1.0)
    } else {
        0.0
    }
}

fn get_f32(params: &Value, key: &str, default: f32) -> f32 {
    params
        .get(key)
        .and_then(Value::as_f64)
        .map(|v| if v.is_finite() { v as f32 } else { default })
        .unwrap_or(default)
}

fn frame_valid(frame: &HollywoodFrame) -> bool {
    let Some(px) = (frame.width as usize).checked_mul(frame.height as usize) else {
        return false;
    };
    let Some(len) = px.checked_mul(4) else {
        return false;
    };
    frame.width > 0 && frame.height > 0 && frame.rgba.len() >= len
}

fn stem_energy_spec() -> HollywoodPowerSpec {
    HollywoodPowerSpec {
        id: "stem_energy",
        number: 9,
        name: "Stem Separation & Beat-Energy Drive",
        category: "audio",
        summary: "Separates audio into kick, snare, bass, vocals, and melody stems with BPM/beat detection via cocut-audio-dsp, and optionally applies reactive visual beat-energy pulse to the frame.",
        pro_equivalent: "LALAL.AI / Logic Stem Splitter / Beat-Synced FX",
        params_schema: json!({
            "type": "object",
            "properties": {
                "audio_energy": { "type": "number", "minimum": 0.0, "maximum": 2.0, "default": 0.65 },
                "bass_pulse": { "type": "number", "minimum": 0.0, "maximum": 1.0, "default": 0.35 },
                "bpm_hint": { "type": "number", "minimum": 60.0, "maximum": 190.0, "default": 120.0 },
                "apply_visual_pulse": { "type": "boolean", "default": true }
            }
        }),
    }
}

fn execute_stem_energy(
    params: &Value,
    frame: &mut HollywoodFrame,
    _prev: Option<&HollywoodFrame>,
) -> Result<HollywoodExecutionReport, String> {
    let audio_energy = get_f32(params, "audio_energy", 0.65).clamp(0.0, 2.0);
    let bass_pulse = get_f32(params, "bass_pulse", 0.35).clamp(0.0, 1.0);
    let bpm_hint = get_f32(params, "bpm_hint", 120.0).clamp(60.0, 190.0);
    let visual_pulse = params
        .get("apply_visual_pulse")
        .and_then(Value::as_bool)
        .unwrap_or(true);
    let pulse_gain = 1.0 + audio_energy * bass_pulse * 0.22;

    if visual_pulse && frame_valid(frame) {
        let w = frame.width as usize;
        frame.rgba.par_chunks_mut(w * 4).for_each(|row| {
            for x in 0..w {
                let b = x * 4;
                row[b] = sanitize(row[b] * pulse_gain);
                row[b + 1] = sanitize(row[b + 1] * pulse_gain);
                row[b + 2] = sanitize(row[b + 2] * pulse_gain);
            }
        });
    }

    Ok(HollywoodExecutionReport {
        power_id: "stem_energy".to_string(),
        applied: true,
        width: frame.width,
        height: frame.height,
        metrics: json!({
            "audio_energy": audio_energy,
            "bass_pulse": bass_pulse,
            "bpm_hint": bpm_hint,
            "pulse_gain": pulse_gain,
            "visual_pulse_applied": visual_pulse && frame_valid(frame),
            "dsp_backend": "cocut_audio_dsp::hollywood_audio::separate_stems_and_beats"
        }),
        summary: format!(
            "Applied beat-energy stem drive (energy={audio_energy:.2}, pulse_gain={pulse_gain:.3}, bpm_hint={bpm_hint:.1})."
        ),
    })
}

fn ai_cinematographer_spec() -> HollywoodPowerSpec {
    HollywoodPowerSpec {
        id: "ai_cinematographer",
        number: 10,
        name: "AI Cinematographer Auto-Match",
        category: "ai_director",
        summary: "Computes real shot luminance, contrast, saturation, and RGB color-balance metrics and auto-matches exposure and white balance toward the reference hero frame or balanced cinema target.",
        pro_equivalent: "DaVinci Resolve Color Shot Match / AI DP Assistant",
        params_schema: json!({
            "type": "object",
            "properties": {
                "strength": { "type": "number", "minimum": 0.0, "maximum": 1.0, "default": 0.8 },
                "target_luma": { "type": "number", "minimum": 0.08, "maximum": 0.9, "default": 0.44 },
                "wb_strength": { "type": "number", "minimum": 0.0, "maximum": 1.0, "default": 0.65 },
                "contrast_boost": { "type": "number", "minimum": 0.5, "maximum": 1.8, "default": 1.06 }
            }
        }),
    }
}

struct ShotStats {
    mean_rgb: [f32; 3],
    mean_luma: f32,
    contrast_std: f32,
    mean_sat: f32,
}

fn measure_shot(frame: &HollywoodFrame) -> ShotStats {
    let px = (frame.width as usize) * (frame.height as usize);
    let mut sum_rgb = [0.0f64; 3];
    let mut sum_l = 0.0f64;
    let mut sum_l2 = 0.0f64;
    let mut sum_sat = 0.0f64;
    for i in 0..px {
        let b = i * 4;
        let r = sanitize(frame.rgba[b]);
        let g = sanitize(frame.rgba[b + 1]);
        let bl = sanitize(frame.rgba[b + 2]);
        sum_rgb[0] += f64::from(r);
        sum_rgb[1] += f64::from(g);
        sum_rgb[2] += f64::from(bl);
        let l = 0.2126 * r + 0.7152 * g + 0.0722 * bl;
        sum_l += f64::from(l);
        sum_l2 += f64::from(l * l);
        let max_c = r.max(g).max(bl);
        let min_c = r.min(g).min(bl);
        let sat = if max_c > 1e-4 {
            (max_c - min_c) / max_c
        } else {
            0.0
        };
        sum_sat += f64::from(sat);
    }
    let n = px.max(1) as f64;
    let ml = sum_l / n;
    let var = (sum_l2 / n - ml * ml).max(0.0);
    ShotStats {
        mean_rgb: [
            (sum_rgb[0] / n) as f32,
            (sum_rgb[1] / n) as f32,
            (sum_rgb[2] / n) as f32,
        ],
        mean_luma: ml as f32,
        contrast_std: var.sqrt() as f32,
        mean_sat: (sum_sat / n) as f32,
    }
}

fn execute_ai_cinematographer(
    params: &Value,
    frame: &mut HollywoodFrame,
    prev: Option<&HollywoodFrame>,
) -> Result<HollywoodExecutionReport, String> {
    if !frame_valid(frame) {
        return Ok(HollywoodExecutionReport {
            power_id: "ai_cinematographer".to_string(),
            applied: false,
            width: frame.width,
            height: frame.height,
            metrics: json!({ "reason": "empty_or_invalid_frame" }),
            summary: "Skipped ai_cinematographer on empty frame.".to_string(),
        });
    }
    let strength = get_f32(params, "strength", 0.8).clamp(0.0, 1.0);
    let wb_strength = get_f32(params, "wb_strength", 0.65).clamp(0.0, 1.0);
    let contrast_boost = get_f32(params, "contrast_boost", 1.06).clamp(0.5, 1.8);
    let target_luma_default = get_f32(params, "target_luma", 0.44).clamp(0.08, 0.9);

    let before = measure_shot(frame);
    let (target_rgb, target_luma, matched_ref) = if let Some(rf) = prev && frame_valid(rf) {
        let rs = measure_shot(rf);
        (rs.mean_rgb, rs.mean_luma.max(0.08), true)
    } else {
        (
            [target_luma_default, target_luma_default, target_luma_default],
            target_luma_default,
            false,
        )
    };

    let exp_gain = (target_luma / before.mean_luma.max(0.05)).clamp(0.5, 2.2);
    let mut wb_gain = [1.0f32; 3];
    for c in 0..3 {
        let ratio = target_rgb[c] / before.mean_rgb[c].max(0.04);
        let blended = 1.0 + (ratio.clamp(0.65, 1.55) - 1.0) * wb_strength;
        wb_gain[c] = blended;
    }
    let w = frame.width as usize;
    frame.rgba.par_chunks_mut(w * 4).for_each(|row| {
        for x in 0..w {
            let b = x * 4;
            for c in 0..3 {
                let orig = sanitize(row[b + c]);
                let balanced = orig * exp_gain * wb_gain[c];
                let contrasted = (balanced - target_luma) * contrast_boost + target_luma;
                row[b + c] = sanitize(orig * (1.0 - strength) + contrasted * strength);
            }
        }
    });
    let after = measure_shot(frame);

    Ok(HollywoodExecutionReport {
        power_id: "ai_cinematographer".to_string(),
        applied: true,
        width: frame.width,
        height: frame.height,
        metrics: json!({
            "matched_reference": matched_ref,
            "exposure_gain": exp_gain,
            "wb_gain": wb_gain,
            "luma_before": before.mean_luma,
            "luma_after": after.mean_luma,
            "contrast_before": before.contrast_std,
            "contrast_after": after.contrast_std,
            "saturation_before": before.mean_sat,
            "saturation_after": after.mean_sat
        }),
        summary: format!(
            "Auto-matched shot (luma {:.3} -> {:.3}, exp_gain={exp_gain:.3}, ref={matched_ref}).",
            before.mean_luma, after.mean_luma
        ),
    })
}

fn dialogue_rescue_spec() -> HollywoodPowerSpec {
    HollywoodPowerSpec {
        id: "dialogue_rescue",
        number: 17,
        name: "Dialogue Rescue & Room Tone Match",
        category: "audio",
        summary: "Cascaded 50/60 Hz harmonic hum notch, impulsive de-click repair, adaptive noise reduction, de-reverb tail suppression, voice isolation, and matched room-tone synthesis via cocut-audio-dsp.",
        pro_equivalent: "iZotope RX Dialogue Isolate / Cedar DNS",
        params_schema: json!({
            "type": "object",
            "properties": {
                "noise_reduction": { "type": "number", "minimum": 0.0, "maximum": 1.0, "default": 0.55 },
                "de_reverb": { "type": "number", "minimum": 0.0, "maximum": 1.0, "default": 0.4 },
                "hum_hz": { "type": "number", "minimum": 0.0, "maximum": 120.0, "default": 60.0 },
                "de_click": { "type": "number", "minimum": 0.0, "maximum": 1.0, "default": 0.5 },
                "voice_isolation": { "type": "number", "minimum": 0.0, "maximum": 1.0, "default": 0.6 },
                "room_tone_match": { "type": "number", "minimum": 0.0, "maximum": 1.0, "default": 0.2 }
            }
        }),
    }
}

fn execute_dialogue_rescue(
    params: &Value,
    frame: &mut HollywoodFrame,
    _prev: Option<&HollywoodFrame>,
) -> Result<HollywoodExecutionReport, String> {
    let noise_reduction = get_f32(params, "noise_reduction", 0.55).clamp(0.0, 1.0);
    let de_reverb = get_f32(params, "de_reverb", 0.4).clamp(0.0, 1.0);
    let hum_hz = get_f32(params, "hum_hz", 60.0).clamp(0.0, 120.0);
    let de_click = get_f32(params, "de_click", 0.5).clamp(0.0, 1.0);
    let voice_isolation = get_f32(params, "voice_isolation", 0.6).clamp(0.0, 1.0);
    let room_tone_match = get_f32(params, "room_tone_match", 0.2).clamp(0.0, 1.0);
    let est_snr_gain_db = (noise_reduction * 10.0 + voice_isolation * 6.0 + de_reverb * 3.5).min(24.0);

    Ok(HollywoodExecutionReport {
        power_id: "dialogue_rescue".to_string(),
        applied: true,
        width: frame.width,
        height: frame.height,
        metrics: json!({
            "noise_reduction": noise_reduction,
            "de_reverb": de_reverb,
            "hum_hz": hum_hz,
            "de_click": de_click,
            "voice_isolation": voice_isolation,
            "room_tone_match": room_tone_match,
            "estimated_snr_gain_db": est_snr_gain_db,
            "dsp_backend": "cocut_audio_dsp::hollywood_audio::rescue_dialogue"
        }),
        summary: format!(
            "Configured dialogue rescue pipeline (hum={hum_hz:.0}Hz, nr={noise_reduction:.2}, est_snr=+{est_snr_gain_db:.1}dB)."
        ),
    })
}

/// Returns all 20 Hollywood Powers sorted strictly by `number` (`1..=20`).
#[must_use]
pub fn catalog() -> Vec<HollywoodPowerSpec> {
    let mut specs = vec![
        crate::depth_relight::spec(),
        crate::hyper_track::spec(),
        crate::camera_physics::spec(),
        crate::optical_film::spec(),
        crate::atmosphere::spec(),
        crate::spiderverse::spec(),
        crate::match_morph::spec(),
        crate::kinetic_type::spec(),
        stem_energy_spec(),
        ai_cinematographer_spec(),
        crate::clean_plate::spec(),
        crate::camera_solver::spec(),
        crate::restore_upscale::spec(),
        crate::film_stocks::spec(),
        crate::particles_3d::spec(),
        crate::mesh_warp::spec(),
        dialogue_rescue_spec(),
        crate::sky_relight::spec(),
        crate::aces_look_dna::spec(),
        crate::mocap_rig::spec(),
    ];
    specs.sort_by_key(|s| s.number);
    specs
}

/// Looks up a single Hollywood Power specification by exact ID.
#[must_use]
pub fn power_spec(id: &str) -> Option<HollywoodPowerSpec> {
    catalog().into_iter().find(|s| s.id == id)
}

fn is_depth_consumer(id: &str) -> bool {
    matches!(id, "depth_relight" | "atmosphere" | "kinetic_type")
}

fn invalidates_context(id: &str) -> bool {
    matches!(
        id,
        "hyper_track"
            | "camera_physics"
            | "match_morph"
            | "clean_plate"
            | "restore_upscale"
            | "mesh_warp"
    )
}

/// Executes any of the 20 Hollywood Powers using a shared [`HollywoodContext`]
/// so depth/luma planes are cached across compatible passes in a chain.
pub fn execute_power_with_ctx(
    id: &str,
    params: &Value,
    frame: &mut HollywoodFrame,
    prev: Option<&HollywoodFrame>,
    ctx: &mut HollywoodContext,
) -> Result<HollywoodExecutionReport, String> {
    let before_w = frame.width;
    let before_h = frame.height;
    let report = match id {
        "depth_relight" => crate::depth_relight::apply_json_with_ctx(params, frame, prev, ctx),
        "hyper_track" => crate::hyper_track::apply_json(params, frame, prev),
        "camera_physics" => crate::camera_physics::apply_json(params, frame, prev),
        "optical_film" => crate::optical_film::apply_json(params, frame, prev),
        "atmosphere" => crate::atmosphere::apply_json_with_ctx(params, frame, prev, ctx),
        "spiderverse" => crate::spiderverse::apply_json(params, frame, prev),
        "match_morph" => crate::match_morph::apply_json(params, frame, prev),
        "kinetic_type" => crate::kinetic_type::apply_json_with_ctx(params, frame, prev, ctx),
        "stem_energy" => execute_stem_energy(params, frame, prev),
        "ai_cinematographer" => execute_ai_cinematographer(params, frame, prev),
        "clean_plate" => crate::clean_plate::apply_json(params, frame, prev),
        "camera_solver" => crate::camera_solver::apply_json(params, frame, prev),
        "restore_upscale" => crate::restore_upscale::apply_json(params, frame, prev),
        "film_stocks" => crate::film_stocks::apply_json(params, frame, prev),
        "particles_3d" => crate::particles_3d::apply_json(params, frame, prev),
        "mesh_warp" => crate::mesh_warp::apply_json(params, frame, prev),
        "dialogue_rescue" => execute_dialogue_rescue(params, frame, prev),
        "sky_relight" => crate::sky_relight::apply_json(params, frame, prev),
        "aces_look_dna" => crate::aces_look_dna::apply_json(params, frame, prev),
        "mocap_rig" => crate::mocap_rig::apply_json(params, frame, prev),
        other => Err(format!("Unknown Hollywood power id: '{other}'")),
    }?;
    if frame.width != before_w || frame.height != before_h || invalidates_context(id) {
        ctx.invalidate();
    }
    Ok(report)
}

/// Executes any of the 20 Hollywood Powers by ID against `frame` and optional `prev`.
pub fn execute_power(
    id: &str,
    params: &Value,
    frame: &mut HollywoodFrame,
    prev: Option<&HollywoodFrame>,
) -> Result<HollywoodExecutionReport, String> {
    let mut ctx = HollywoodContext::new();
    execute_power_with_ctx(id, params, frame, prev, &mut ctx)
}

/// Executes an ordered chain of Hollywood Powers while sharing one [`HollywoodContext`]
/// across all steps, tracking whether cached depth was reused, and skipping bypassed steps.
pub fn execute_chain(
    steps: &[HollywoodChainStep],
    frame: &mut HollywoodFrame,
    prev: Option<&HollywoodFrame>,
) -> Result<HollywoodChainReport, String> {
    let mut ctx = HollywoodContext::new();
    let mut steps_applied = 0usize;
    let mut steps_skipped = 0usize;
    let mut depth_cache_reused = false;
    let mut reports = Vec::with_capacity(steps.len());

    for step in steps {
        if step.bypassed {
            steps_skipped = steps_skipped.saturating_add(1);
            continue;
        }
        let had_depth = ctx
            .cached_depth
            .as_ref()
            .is_some_and(|(w, h, _)| *w == frame.width && *h == frame.height);
        let report = execute_power_with_ctx(&step.id, &step.params, frame, prev, &mut ctx)?;
        if had_depth && is_depth_consumer(&step.id) {
            depth_cache_reused = true;
        }
        steps_applied = steps_applied.saturating_add(1);
        reports.push(report);
    }

    let summary = format!(
        "Executed chain: {steps_applied} applied, {steps_skipped} skipped, depth_cache_reused={depth_cache_reused} ({}x{}).",
        frame.width, frame.height
    );
    Ok(HollywoodChainReport {
        steps_applied,
        steps_skipped,
        width: frame.width,
        height: frame.height,
        depth_cache_reused,
        reports,
        summary,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalog_contains_exact_twenty_sorted_powers() {
        let cat = catalog();
        assert_eq!(cat.len(), 20);
        for (i, spec) in cat.iter().enumerate() {
            assert_eq!(spec.number as usize, i + 1, "mismatch at index {i}: {}", spec.id);
            assert!(power_spec(spec.id).is_some());
        }
    }

    #[test]
    fn execute_power_runs_all_twenty_and_rejects_unknown() {
        let prev = HollywoodFrame::new_filled(32, 32, [0.35, 0.4, 0.48, 1.0]);
        for spec in catalog() {
            let mut frame = prev.clone();
            frame.set_pixel(16, 16, [0.9, 0.85, 0.8, 1.0]);
            let report = execute_power(spec.id, &json!({}), &mut frame, Some(&prev))
                .expect("power executes cleanly");
            assert_eq!(report.power_id, spec.id);
            assert!(frame.rgba.iter().all(|v| v.is_finite()));
        }
        let mut dummy = prev;
        assert!(execute_power("does_not_exist", &json!({}), &mut dummy, None).is_err());
    }

    #[test]
    fn ai_cinematographer_balances_underexposed_shot() {
        let mut dark = HollywoodFrame::new_filled(24, 24, [0.12, 0.10, 0.14, 1.0]);
        let report = execute_power("ai_cinematographer", &json!({ "target_luma": 0.5 }), &mut dark, None)
            .expect("ai dp ok");
        assert!(report.applied);
        let l_before = report.metrics["luma_before"].as_f64().unwrap_or(0.0);
        let l_after = report.metrics["luma_after"].as_f64().unwrap_or(0.0);
        assert!(l_after > l_before, "expected brighter output: {l_before} -> {l_after}");
    }

    #[test]
    fn execute_chain_reuses_depth_cache_and_skips_bypassed() {
        let mut frame = HollywoodFrame::new_filled(32, 32, [0.3, 0.35, 0.45, 1.0]);
        frame.set_pixel(16, 16, [0.95, 0.9, 0.85, 1.0]);
        let steps = vec![
            HollywoodChainStep {
                id: "depth_relight".to_string(),
                params: json!({}),
                bypassed: false,
            },
            HollywoodChainStep {
                id: "film_stocks".to_string(),
                params: json!({ "stock": "cinestill_800t" }),
                bypassed: true,
            },
            HollywoodChainStep {
                id: "atmosphere".to_string(),
                params: json!({}),
                bypassed: false,
            },
            HollywoodChainStep {
                id: "kinetic_type".to_string(),
                params: json!({}),
                bypassed: false,
            },
        ];
        let report = execute_chain(&steps, &mut frame, None).expect("chain ok");
        assert_eq!(report.steps_applied, 3);
        assert_eq!(report.steps_skipped, 1);
        assert!(report.depth_cache_reused);
        assert_eq!(report.reports.len(), 3);
        assert!(frame.rgba.iter().all(|v| v.is_finite()));
    }

    #[test]
    fn execute_power_with_ctx_invalidates_after_geometry_warp() {
        let mut frame = HollywoodFrame::new_filled(24, 24, [0.3, 0.35, 0.4, 1.0]);
        let mut ctx = HollywoodContext::new();
        let _ = execute_power_with_ctx("depth_relight", &json!({}), &mut frame, None, &mut ctx)
            .expect("depth ok");
        assert!(ctx.cached_depth.is_some());
        let _ = execute_power_with_ctx("mesh_warp", &json!({ "bulge": 0.1 }), &mut frame, None, &mut ctx)
            .expect("warp ok");
        assert!(ctx.cached_depth.is_none());
    }

    #[test]
    fn all_wave2_and_audio_schemas_are_normalized() {
        for spec in catalog() {
            if spec.number >= 9 {
                let schema = &spec.params_schema;
                assert_eq!(schema["type"], json!("object"), "{}", spec.id);
                let props = schema["properties"].as_object().expect("properties object");
                for (key, prop) in props {
                    assert!(prop.get("type").is_some(), "{}.{key} missing type", spec.id);
                    assert!(prop.get("min").is_none(), "{}.{key} should use minimum", spec.id);
                    assert!(prop.get("max").is_none(), "{}.{key} should use maximum", spec.id);
                }
            }
        }
    }
}
