#![forbid(unsafe_code)]

use crate::{HollywoodExecutionReport, HollywoodFrame, HollywoodPowerSpec};
use rayon::iter::ParallelIterator;
use rayon::slice::ParallelSliceMut;
use serde_json::{Value, json};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum LogSpace {
    SLog3,
    AppleLog,
    CLog,
    LogC,
    Rec709,
}

impl LogSpace {
    fn from_str(s: &str) -> Self {
        match s.to_ascii_lowercase().as_str() {
            "slog3" | "s-log3" => Self::SLog3,
            "apple_log" | "applelog" => Self::AppleLog,
            "clog" | "c-log" => Self::CLog,
            "logc" | "arri_logc" => Self::LogC,
            _ => Self::Rec709,
        }
    }

    fn as_str(self) -> &'static str {
        match self {
            Self::SLog3 => "slog3",
            Self::AppleLog => "apple_log",
            Self::CLog => "clog",
            Self::LogC => "logc",
            Self::Rec709 => "rec709",
        }
    }
}

fn get_f32(params: &Value, key: &str, default: f32) -> f32 {
    params
        .get(key)
        .and_then(Value::as_f64)
        .map(|v| if v.is_finite() { v as f32 } else { default })
        .unwrap_or(default)
}

fn sanitize(v: f32) -> f32 {
    if v.is_finite() {
        v.clamp(0.0, 1.0)
    } else {
        0.0
    }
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

pub fn spec() -> HollywoodPowerSpec {
    HollywoodPowerSpec {
        id: "aces_look_dna",
        number: 19,
        name: "ACES Log-to-ACEScg & Look DNA",
        category: "color",
        summary: "Transforms camera LOG footage (S-Log3, Apple Log, C-Log, LogC, Rec.709) into ACEScg with ACES RRT/ODT tone mapping and transfers Reinhard + CDF color harmony from a reference hero frame.",
        pro_equivalent: "DaVinci Resolve ACES Color Management & Color Match DNA",
        params_schema: json!({
            "type": "object",
            "properties": {
                "log_space": { "type": "string", "enum": ["slog3", "apple_log", "clog", "logc", "rec709"], "default": "rec709" },
                "exposure_ev": { "type": "number", "minimum": -4.0, "maximum": 4.0, "default": 0.0 },
                "aces_strength": { "type": "number", "minimum": 0.0, "maximum": 1.0, "default": 0.85 },
                "dna_strength": { "type": "number", "minimum": 0.0, "maximum": 1.0, "default": 0.75 },
                "cdf_weight": { "type": "number", "minimum": 0.0, "maximum": 1.0, "default": 0.35 }
            }
        }),
    }
}

fn log_to_linear(v: f32, space: LogSpace) -> f32 {
    let x = v.clamp(0.0, 1.0);
    match space {
        LogSpace::SLog3 => {
            if x >= 171.210_29 / 1023.0 {
                10.0f32.powf((x * 1023.0 - 420.0) / 261.5) * 0.19 - 0.01
            } else {
                (x * 1023.0 - 95.0) * 0.011_25 / (171.210_29 - 95.0)
            }
        }
        LogSpace::AppleLog => {
            if x < 0.092_9 {
                (x - 0.092_9) / 0.855_079_75
            } else {
                2.0f32.powf((x - 0.690_8) / 0.085_508) - 0.056_410_88
            }
        }
        LogSpace::CLog => (10.0f32.powf((x - 0.073_059_7) / 0.529_136) - 1.0) / 10.159_6,
        LogSpace::LogC => {
            if x > 0.149_658_2 {
                (10.0f32.powf((x - 0.385_537) / 0.247_189_6) - 0.052_272) / 5.555_556
            } else {
                (x - 0.092_809) / 5.367_655
            }
        }
        LogSpace::Rec709 => {
            if x <= 0.081 {
                x / 4.5
            } else {
                ((x + 0.099) / 1.099).powf(1.0 / 0.45)
            }
        }
    }
    .max(0.0)
}

fn linear_to_acescg(rgb: [f32; 3], space: LogSpace) -> [f32; 3] {
    // sRGB/Rec.709 -> AP1 (ACEScg) approximation matrix; slight gamut expansion for LOG spaces
    let m = match space {
        LogSpace::Rec709 => [
            [0.6131, 0.3395, 0.0474],
            [0.0702, 0.9164, 0.0134],
            [0.0206, 0.1096, 0.8698],
        ],
        LogSpace::SLog3 | LogSpace::LogC => [
            [0.7228, 0.1930, 0.0842],
            [0.0410, 0.9410, 0.0180],
            [0.0150, 0.0820, 0.9030],
        ],
        _ => [
            [0.6800, 0.2550, 0.0650],
            [0.0550, 0.9300, 0.0150],
            [0.0180, 0.0950, 0.8870],
        ],
    };
    [
        (m[0][0] * rgb[0] + m[0][1] * rgb[1] + m[0][2] * rgb[2]).max(0.0),
        (m[1][0] * rgb[0] + m[1][1] * rgb[1] + m[1][2] * rgb[2]).max(0.0),
        (m[2][0] * rgb[0] + m[2][1] * rgb[1] + m[2][2] * rgb[2]).max(0.0),
    ]
}

fn aces_rrt_odt_tonemap(x: f32) -> f32 {
    // Smooth Narkowicz ACES filmic fit mapping scene-referred ACEScg into display [0, 1]
    let v = x.max(0.0);
    let num = v * (2.51 * v + 0.03);
    let den = v * (2.43 * v + 0.59) + 0.14;
    let linear_out = if den > 1e-6 { (num / den).clamp(0.0, 1.0) } else { 0.0 };
    linear_out.powf(1.0 / 2.2).clamp(0.0, 1.0)
}

fn channel_stats(frame: &HollywoodFrame) -> ([f32; 3], [f32; 3]) {
    let px = (frame.width as usize) * (frame.height as usize);
    let mut sum = [0.0f64; 3];
    let mut sum2 = [0.0f64; 3];
    for i in 0..px {
        let b = i * 4;
        for c in 0..3 {
            let v = f64::from(sanitize(frame.rgba[b + c]));
            sum[c] += v;
            sum2[c] += v * v;
        }
    }
    let n = px.max(1) as f64;
    let mut mean = [0.0f32; 3];
    let mut std = [0.0f32; 3];
    for c in 0..3 {
        let m = sum[c] / n;
        let var = (sum2[c] / n - m * m).max(1e-6);
        mean[c] = m as f32;
        std[c] = var.sqrt().max(1e-3) as f32;
    }
    (mean, std)
}

fn build_cdf_luts(src: &HollywoodFrame, ref_frame: &HollywoodFrame) -> [[f32; 256]; 3] {
    let mut src_h = [[0u64; 256]; 3];
    let mut ref_h = [[0u64; 256]; 3];
    let spx = (src.width as usize) * (src.height as usize);
    let rpx = (ref_frame.width as usize) * (ref_frame.height as usize);
    for i in 0..spx {
        let b = i * 4;
        for c in 0..3 {
            let bin = (sanitize(src.rgba[b + c]) * 255.0).round() as usize;
            src_h[c][bin.min(255)] += 1;
        }
    }
    for i in 0..rpx {
        let b = i * 4;
        for c in 0..3 {
            let bin = (sanitize(ref_frame.rgba[b + c]) * 255.0).round() as usize;
            ref_h[c][bin.min(255)] += 1;
        }
    }
    let mut luts = [[0.0f32; 256]; 3];
    for c in 0..3 {
        let mut s_cdf = [0.0f64; 256];
        let mut r_cdf = [0.0f64; 256];
        let mut sa = 0u64;
        let mut ra = 0u64;
        for i in 0..256 {
            sa += src_h[c][i];
            ra += ref_h[c][i];
            s_cdf[i] = sa as f64 / spx.max(1) as f64;
            r_cdf[i] = ra as f64 / rpx.max(1) as f64;
        }
        let mut j = 0usize;
        for i in 0..256 {
            while j < 255 && r_cdf[j] < s_cdf[i] {
                j += 1;
            }
            luts[c][i] = j as f32 / 255.0;
        }
    }
    luts
}

pub fn apply_json(
    params: &Value,
    frame: &mut HollywoodFrame,
    prev: Option<&HollywoodFrame>,
) -> Result<HollywoodExecutionReport, String> {
    if !frame_valid(frame) {
        return Ok(HollywoodExecutionReport {
            power_id: "aces_look_dna".to_string(),
            applied: false,
            width: frame.width,
            height: frame.height,
            metrics: json!({ "reason": "empty_or_invalid_frame" }),
            summary: "Skipped aces_look_dna on empty frame.".to_string(),
        });
    }
    let space = LogSpace::from_str(
        params
            .get("log_space")
            .and_then(Value::as_str)
            .unwrap_or("rec709"),
    );
    let exposure_ev = get_f32(params, "exposure_ev", 0.0).clamp(-4.0, 4.0);
    let exp_gain = 2.0f32.powf(exposure_ev);
    let aces_strength = get_f32(params, "aces_strength", 0.85).clamp(0.0, 1.0);
    let dna_strength = get_f32(params, "dna_strength", 0.75).clamp(0.0, 1.0);
    let cdf_weight = get_f32(params, "cdf_weight", 0.35).clamp(0.0, 1.0);

    // Stage 1: Camera LOG -> ACEScg -> ACES RRT/ODT
    let w = frame.width as usize;
    frame.rgba.par_chunks_mut(w * 4).for_each(|row| {
        for x in 0..w {
            let b = x * 4;
            let orig = [sanitize(row[b]), sanitize(row[b + 1]), sanitize(row[b + 2])];
            let lin = [
                log_to_linear(orig[0], space) * exp_gain,
                log_to_linear(orig[1], space) * exp_gain,
                log_to_linear(orig[2], space) * exp_gain,
            ];
            let acescg = linear_to_acescg(lin, space);
            let mapped = [
                aces_rrt_odt_tonemap(acescg[0]),
                aces_rrt_odt_tonemap(acescg[1]),
                aces_rrt_odt_tonemap(acescg[2]),
            ];
            for c in 0..3 {
                row[b + c] = sanitize(orig[c] * (1.0 - aces_strength) + mapped[c] * aces_strength);
            }
        }
    });

    // Stage 2: Reinhard + CDF Look DNA transfer from hero reference frame (`prev`)
    let mut dna_applied = false;
    let (src_mean, src_std) = channel_stats(frame);
    let mut ref_mean_out = src_mean;
    if dna_strength > 0.0
        && let Some(rf) = prev
        && frame_valid(rf)
    {
        let (ref_mean, ref_std) = channel_stats(rf);
        ref_mean_out = ref_mean;
        let luts = build_cdf_luts(frame, rf);
        frame.rgba.par_chunks_mut(w * 4).for_each(|row| {
            for x in 0..w {
                let b = x * 4;
                for c in 0..3 {
                    let cur = sanitize(row[b + c]);
                    let reinhard = ((cur - src_mean[c]) * (ref_std[c] / src_std[c]) + ref_mean[c])
                        .clamp(0.0, 1.0);
                    let bin = ((cur * 255.0).round() as usize).min(255);
                    let cdf_v = luts[c][bin];
                    let target = reinhard * (1.0 - cdf_weight) + cdf_v * cdf_weight;
                    row[b + c] = sanitize(cur * (1.0 - dna_strength) + target * dna_strength);
                }
            }
        });
        dna_applied = true;
    }

    Ok(HollywoodExecutionReport {
        power_id: "aces_look_dna".to_string(),
        applied: true,
        width: frame.width,
        height: frame.height,
        metrics: json!({
            "log_space": space.as_str(),
            "exposure_ev": exposure_ev,
            "dna_applied": dna_applied,
            "src_mean_rgb": src_mean,
            "ref_mean_rgb": ref_mean_out
        }),
        summary: format!(
            "Converted {} -> ACEScg RRT/ODT (dna_transfer={dna_applied}).",
            space.as_str()
        ),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aces_look_dna_matches_hero_reference_color() {
        let hero = HollywoodFrame::new_filled(32, 32, [0.85, 0.55, 0.25, 1.0]);
        let mut shot = HollywoodFrame::new_filled(32, 32, [0.25, 0.35, 0.65, 1.0]);
        let report = apply_json(
            &json!({ "log_space": "slog3", "aces_strength": 0.4, "dna_strength": 0.9, "cdf_weight": 0.5 }),
            &mut shot,
            Some(&hero),
        )
        .expect("aces ok");
        assert!(report.applied);
        assert_eq!(report.metrics["dna_applied"], json!(true));
        let p = shot.pixel(16, 16);
        assert!(p[0] > p[2], "shot should shift warmer toward hero: {p:?}");
        assert!(shot.rgba.iter().all(|v| v.is_finite()));
    }
}
