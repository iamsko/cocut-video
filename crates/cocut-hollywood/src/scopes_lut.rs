#![forbid(unsafe_code)]

//! Broadcast Video Scopes (Waveform, RGB Parade, BT.709 Vectorscope, Histograms,
//! Skin-Tone I-Line Alignment) and 3D `.cube` LUT Parser, Exporter, Tetrahedral
//! Applier & Chain Baker.

use crate::{HollywoodChainStep, HollywoodFrame, clamp01, has_valid_buffer, sanitize};
use rayon::iter::ParallelIterator;
use rayon::slice::ParallelSliceMut;
use serde::{Deserialize, Serialize};
use std::fmt::Write as _;

const WAVEFORM_COLS: usize = 64;
const WAVEFORM_ROWS: usize = 32;
const VECTORSCOPE_SIZE: usize = 64;
const SKIN_LINE_DEG: f32 = 123.0;
const SKIN_TOLERANCE_DEG: f32 = 35.0;

mod serde_hist256 {
    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    pub fn serialize<S: Serializer>(arr: &[u32; 256], s: S) -> Result<S::Ok, S::Error> {
        arr.as_slice().serialize(s)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<[u32; 256], D::Error> {
        let v = Vec::<u32>::deserialize(d)?;
        v.try_into()
            .map_err(|bad: Vec<u32>| serde::de::Error::invalid_length(bad.len(), &"256"))
    }
}

/// Broadcast scope telemetry computed by [`compute_broadcast_scopes`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct BroadcastScopes {
    pub width: u32,
    pub height: u32,
    /// `64 × 32` luma waveform grid indexed as `row * 64 + col` (`row = 0` is black).
    pub waveform_bins: Vec<u32>,
    /// `64 × 32` red channel parade grid.
    pub parade_r: Vec<u32>,
    /// `64 × 32` green channel parade grid.
    pub parade_g: Vec<u32>,
    /// `64 × 32` blue channel parade grid.
    pub parade_b: Vec<u32>,
    /// `64 × 64` BT.709 `(Cb, Cr)` vectorscope density grid (`+Cb` right, `+Cr` up).
    pub vectorscope_grid: Vec<u32>,
    pub vectorscope_size: usize,
    #[serde(with = "serde_hist256")]
    pub histogram_luma: [u32; 256],
    #[serde(with = "serde_hist256")]
    pub histogram_r: [u32; 256],
    #[serde(with = "serde_hist256")]
    pub histogram_g: [u32; 256],
    #[serde(with = "serde_hist256")]
    pub histogram_b: [u32; 256],
    pub skin_line_alignment_pct: f32,
    pub highlight_clip_pct: f32,
    pub shadow_crush_pct: f32,
    pub gamut_clip_pct: f32,
    pub dynamic_range_stops: f32,
    pub avg_luma: f32,
    pub contrast_rms: f32,
}

#[inline]
fn inc_bin(buf: &mut [u32], idx: usize) {
    if let Some(slot) = buf.get_mut(idx) {
        *slot = slot.saturating_add(1);
    }
}

#[inline]
fn shortest_angle_deg(a: f32, b: f32) -> f32 {
    let mut d = (a - b) % 360.0;
    if d > 180.0 {
        d -= 360.0;
    } else if d < -180.0 {
        d += 360.0;
    }
    d
}

fn percentile_bin(hist: &[u32; 256], total: u64, fraction: f64) -> usize {
    if total == 0 {
        return 0;
    }
    let target = (total as f64 * fraction).ceil() as u64;
    let mut acc = 0_u64;
    for (idx, &count) in hist.iter().enumerate() {
        acc = acc.saturating_add(u64::from(count));
        if acc >= target {
            return idx;
        }
    }
    255
}

/// Computes broadcast waveform, RGB parade, BT.709 Cb/Cr vectorscope, 256-bin
/// histograms, skin-tone I-line (`123°`) alignment, clipping percentages,
/// dynamic range in stops, average luminance, and RMS contrast.
#[must_use]
pub fn compute_broadcast_scopes(frame: &HollywoodFrame) -> BroadcastScopes {
    let wave_len = WAVEFORM_COLS.saturating_mul(WAVEFORM_ROWS);
    let vec_len = VECTORSCOPE_SIZE.saturating_mul(VECTORSCOPE_SIZE);

    let mut out = BroadcastScopes {
        width: frame.width,
        height: frame.height,
        waveform_bins: vec![0_u32; wave_len],
        parade_r: vec![0_u32; wave_len],
        parade_g: vec![0_u32; wave_len],
        parade_b: vec![0_u32; wave_len],
        vectorscope_grid: vec![0_u32; vec_len],
        vectorscope_size: VECTORSCOPE_SIZE,
        histogram_luma: [0_u32; 256],
        histogram_r: [0_u32; 256],
        histogram_g: [0_u32; 256],
        histogram_b: [0_u32; 256],
        skin_line_alignment_pct: 0.0,
        highlight_clip_pct: 0.0,
        shadow_crush_pct: 0.0,
        gamut_clip_pct: 0.0,
        dynamic_range_stops: 0.0,
        avg_luma: 0.0,
        contrast_rms: 0.0,
    };

    if !has_valid_buffer(frame) {
        return out;
    }

    let w_us = frame.width as usize;
    let h_us = frame.height as usize;
    let total_px = w_us.saturating_mul(h_us);
    if total_px == 0 {
        return out;
    }

    let mut sum_luma = 0.0_f64;
    let mut sum_luma_sq = 0.0_f64;
    let mut highlight_clips = 0_u64;
    let mut shadow_crushes = 0_u64;
    let mut gamut_clips = 0_u64;
    let mut skin_score_sum = 0.0_f64;
    let mut skin_candidates = 0_u64;

    let max_row = WAVEFORM_ROWS.saturating_sub(1) as f32;
    let max_vec = VECTORSCOPE_SIZE.saturating_sub(1) as f32;

    for y in 0..h_us {
        let row_off = y.saturating_mul(w_us).saturating_mul(4);
        for x in 0..w_us {
            let base = row_off.saturating_add(x.saturating_mul(4));
            let raw_r = frame.rgba.get(base).copied().unwrap_or(0.0);
            let raw_g = frame.rgba.get(base.saturating_add(1)).copied().unwrap_or(0.0);
            let raw_b = frame.rgba.get(base.saturating_add(2)).copied().unwrap_or(0.0);

            let out_of_range = !raw_r.is_finite()
                || !raw_g.is_finite()
                || !raw_b.is_finite()
                || raw_r < 0.0
                || raw_r >= 0.999
                || raw_g < 0.0
                || raw_g >= 0.999
                || raw_b < 0.0
                || raw_b >= 0.999;
            if out_of_range {
                gamut_clips = gamut_clips.saturating_add(1);
            }

            let r = clamp01(raw_r);
            let g = clamp01(raw_g);
            let b = clamp01(raw_b);
            let luma = (0.2126 * r + 0.7152 * g + 0.0722 * b).clamp(0.0, 1.0);

            sum_luma += f64::from(luma);
            sum_luma_sq += f64::from(luma) * f64::from(luma);

            if luma >= 0.985 {
                highlight_clips = highlight_clips.saturating_add(1);
            }
            if luma <= 0.015 {
                shadow_crushes = shadow_crushes.saturating_add(1);
            }

            let col = x.saturating_mul(WAVEFORM_COLS) / w_us;
            let row_l = (luma * max_row).round() as usize;
            let row_r = (r * max_row).round() as usize;
            let row_g = (g * max_row).round() as usize;
            let row_b = (b * max_row).round() as usize;

            inc_bin(
                &mut out.waveform_bins,
                row_l.saturating_mul(WAVEFORM_COLS).saturating_add(col),
            );
            inc_bin(
                &mut out.parade_r,
                row_r.saturating_mul(WAVEFORM_COLS).saturating_add(col),
            );
            inc_bin(
                &mut out.parade_g,
                row_g.saturating_mul(WAVEFORM_COLS).saturating_add(col),
            );
            inc_bin(
                &mut out.parade_b,
                row_b.saturating_mul(WAVEFORM_COLS).saturating_add(col),
            );

            // BT.709 Cb / Cr in [-0.5, 0.5]
            let cb = (b - luma) / 1.8556;
            let cr = (r - luma) / 1.5748;
            let vx = ((cb + 0.5).clamp(0.0, 1.0) * max_vec).round() as usize;
            let vy = ((0.5 - cr).clamp(0.0, 1.0) * max_vec).round() as usize;
            inc_bin(
                &mut out.vectorscope_grid,
                vy.saturating_mul(VECTORSCOPE_SIZE).saturating_add(vx),
            );

            inc_bin(&mut out.histogram_luma, (luma * 255.0).round() as usize);
            inc_bin(&mut out.histogram_r, (r * 255.0).round() as usize);
            inc_bin(&mut out.histogram_g, (g * 255.0).round() as usize);
            inc_bin(&mut out.histogram_b, (b * 255.0).round() as usize);

            // Skin-tone I-line (~123° in BT.709 Cb/Cr space) on chromatic midtones.
            let chroma = cb.hypot(cr);
            if (0.15..=0.85).contains(&luma) && chroma >= 0.03 {
                let angle_deg = cr.atan2(cb).to_degrees();
                let diff = shortest_angle_deg(angle_deg, SKIN_LINE_DEG).abs();
                let align = (1.0 - diff / SKIN_TOLERANCE_DEG).clamp(0.0, 1.0);
                skin_score_sum += f64::from(align);
                skin_candidates = skin_candidates.saturating_add(1);
            }
        }
    }

    let n = total_px as f64;
    let avg = sum_luma / n;
    let var = (sum_luma_sq / n - avg * avg).max(0.0);

    let p01 = percentile_bin(&out.histogram_luma, total_px as u64, 0.01);
    let p99 = percentile_bin(&out.histogram_luma, total_px as u64, 0.99);
    let floor_luma = 1.0_f64 / 1024.0;
    let l01 = (p01 as f64 / 255.0).max(floor_luma);
    let l99 = (p99 as f64 / 255.0).max(l01);

    out.avg_luma = clamp01(avg as f32);
    out.contrast_rms = sanitize(var.sqrt() as f32);
    out.highlight_clip_pct = sanitize((highlight_clips as f64 * 100.0 / n) as f32);
    out.shadow_crush_pct = sanitize((shadow_crushes as f64 * 100.0 / n) as f32);
    out.gamut_clip_pct = sanitize((gamut_clips as f64 * 100.0 / n) as f32);
    out.dynamic_range_stops = sanitize((l99 / l01).log2().clamp(0.0, 16.0) as f32);
    out.skin_line_alignment_pct = if skin_candidates > 0 {
        sanitize((skin_score_sum * 100.0 / skin_candidates as f64) as f32)
    } else {
        0.0
    };
    out
}

/// Standard Adobe/DaVinci 3D `.cube` lookup table (red channel varies fastest).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CubeLut3D {
    pub title: String,
    pub size: usize,
    pub domain_min: [f32; 3],
    pub domain_max: [f32; 3],
    pub data: Vec<[f32; 3]>,
}

fn validate_lut(lut: &CubeLut3D) -> Result<(), String> {
    if !(2..=65).contains(&lut.size) {
        return Err(format!(
            "Invalid 3D LUT size {}: expected 2..=65",
            lut.size
        ));
    }
    let expected = lut
        .size
        .checked_mul(lut.size)
        .and_then(|v| v.checked_mul(lut.size))
        .ok_or_else(|| "LUT entry count overflows usize".to_owned())?;
    if lut.data.len() != expected {
        return Err(format!(
            "LUT data length {} does not match {}^3 ({expected})",
            lut.data.len(),
            lut.size
        ));
    }
    for c in 0..3 {
        let lo = lut.domain_min[c];
        let hi = lut.domain_max[c];
        if !lo.is_finite() || !hi.is_finite() || hi <= lo {
            return Err(format!("Invalid LUT domain on channel {c}: [{lo}, {hi}]"));
        }
    }
    Ok(())
}

fn parse_triplet(line: &str) -> Result<[f32; 3], String> {
    let mut parts = line.split_whitespace();
    let (Some(a), Some(b), Some(c), None) = (parts.next(), parts.next(), parts.next(), parts.next())
    else {
        return Err(format!("Expected 3 float values in line: '{line}'"));
    };
    let r = a
        .parse::<f32>()
        .map_err(|_| format!("Invalid float '{a}' in .cube LUT"))?;
    let g = b
        .parse::<f32>()
        .map_err(|_| format!("Invalid float '{b}' in .cube LUT"))?;
    let bl = c
        .parse::<f32>()
        .map_err(|_| format!("Invalid float '{c}' in .cube LUT"))?;
    if !r.is_finite() || !g.is_finite() || !bl.is_finite() {
        return Err(format!("Non-finite float triplet in .cube LUT: '{line}'"));
    }
    Ok([r, g, bl])
}

/// Parses an Adobe / DaVinci Resolve `.cube` 3D LUT string.
pub fn parse_cube_lut(text: &str) -> Result<CubeLut3D, String> {
    let mut title = String::new();
    let mut size: Option<usize> = None;
    let mut domain_min = [0.0_f32; 3];
    let mut domain_max = [1.0_f32; 3];
    let mut data: Vec<[f32; 3]> = Vec::new();

    for raw_line in text.lines() {
        let stripped = raw_line.split('#').next().unwrap_or("").trim();
        if stripped.is_empty() {
            continue;
        }
        if let Some(rest) = stripped.strip_prefix("TITLE") {
            let trimmed = rest.trim();
            title = trimmed
                .strip_prefix('"')
                .and_then(|s| s.strip_suffix('"'))
                .unwrap_or(trimmed)
                .to_owned();
            continue;
        }
        if stripped.starts_with("LUT_1D_SIZE") {
            return Err("1D .cube LUTs are not supported; expected LUT_3D_SIZE".to_owned());
        }
        if let Some(rest) = stripped.strip_prefix("LUT_3D_SIZE") {
            let parsed = rest
                .trim()
                .parse::<usize>()
                .map_err(|_| format!("Invalid LUT_3D_SIZE value: '{}'", rest.trim()))?;
            if !(2..=65).contains(&parsed) {
                return Err(format!("LUT_3D_SIZE {parsed} out of supported range 2..=65"));
            }
            let cap = parsed
                .checked_mul(parsed)
                .and_then(|v| v.checked_mul(parsed))
                .ok_or_else(|| "LUT_3D_SIZE overflows usize".to_owned())?;
            size = Some(parsed);
            data.reserve(cap);
            continue;
        }
        if let Some(rest) = stripped.strip_prefix("DOMAIN_MIN") {
            domain_min = parse_triplet(rest.trim())?;
            continue;
        }
        if let Some(rest) = stripped.strip_prefix("DOMAIN_MAX") {
            domain_max = parse_triplet(rest.trim())?;
            continue;
        }
        data.push(parse_triplet(stripped)?);
    }

    let final_size = size.ok_or_else(|| "Missing LUT_3D_SIZE header in .cube file".to_owned())?;
    let lut = CubeLut3D {
        title,
        size: final_size,
        domain_min,
        domain_max,
        data,
    };
    validate_lut(&lut)?;
    Ok(lut)
}

/// Exports a [`CubeLut3D`] to spec-compliant `.cube` text.
pub fn export_cube_lut(lut: &CubeLut3D) -> Result<String, String> {
    validate_lut(lut)?;
    let safe_title: String = lut
        .title
        .chars()
        .filter(|&c| c != '\n' && c != '\r' && c != '"')
        .collect();
    let mut out = String::with_capacity(lut.data.len().saturating_mul(28).saturating_add(128));
    if !safe_title.is_empty() {
        let _ = writeln!(out, "TITLE \"{safe_title}\"");
    }
    let _ = writeln!(out, "LUT_3D_SIZE {}", lut.size);
    let _ = writeln!(
        out,
        "DOMAIN_MIN {:.6} {:.6} {:.6}",
        sanitize(lut.domain_min[0]),
        sanitize(lut.domain_min[1]),
        sanitize(lut.domain_min[2])
    );
    let _ = writeln!(
        out,
        "DOMAIN_MAX {:.6} {:.6} {:.6}",
        sanitize(lut.domain_max[0]),
        sanitize(lut.domain_max[1]),
        sanitize(lut.domain_max[2])
    );
    out.push('\n');
    for rgb in &lut.data {
        let _ = writeln!(
            out,
            "{:.6} {:.6} {:.6}",
            sanitize(rgb[0]),
            sanitize(rgb[1]),
            sanitize(rgb[2])
        );
    }
    Ok(out)
}

#[inline]
fn lut_entry(lut: &CubeLut3D, r: usize, g: usize, b: usize) -> [f32; 3] {
    let idx = b
        .saturating_mul(lut.size)
        .saturating_add(g)
        .saturating_mul(lut.size)
        .saturating_add(r);
    lut.data.get(idx).copied().unwrap_or([0.0; 3])
}

#[inline]
fn eval_tetrahedral(lut: &CubeLut3D, r: f32, g: f32, b: f32) -> [f32; 3] {
    let max_i = lut.size.saturating_sub(1);
    let max_f = max_i as f32;

    let fx = ((sanitize(r) - lut.domain_min[0]) / (lut.domain_max[0] - lut.domain_min[0]))
        .clamp(0.0, 1.0)
        * max_f;
    let fy = ((sanitize(g) - lut.domain_min[1]) / (lut.domain_max[1] - lut.domain_min[1]))
        .clamp(0.0, 1.0)
        * max_f;
    let fz = ((sanitize(b) - lut.domain_min[2]) / (lut.domain_max[2] - lut.domain_min[2]))
        .clamp(0.0, 1.0)
        * max_f;

    let r0 = (fx.floor() as usize).min(max_i);
    let g0 = (fy.floor() as usize).min(max_i);
    let b0 = (fz.floor() as usize).min(max_i);
    let r1 = r0.saturating_add(1).min(max_i);
    let g1 = g0.saturating_add(1).min(max_i);
    let b1 = b0.saturating_add(1).min(max_i);

    let dr = fx - r0 as f32;
    let dg = fy - g0 as f32;
    let db = fz - b0 as f32;

    let c000 = lut_entry(lut, r0, g0, b0);
    let c111 = lut_entry(lut, r1, g1, b1);

    let mut out = [0.0_f32; 3];
    if dr > dg {
        if dg > db {
            let c100 = lut_entry(lut, r1, g0, b0);
            let c110 = lut_entry(lut, r1, g1, b0);
            for i in 0..3 {
                out[i] =
                    c000[i] + dr * (c100[i] - c000[i]) + dg * (c110[i] - c100[i]) + db * (c111[i] - c110[i]);
            }
        } else if dr > db {
            let c100 = lut_entry(lut, r1, g0, b0);
            let c101 = lut_entry(lut, r1, g0, b1);
            for i in 0..3 {
                out[i] =
                    c000[i] + dr * (c100[i] - c000[i]) + db * (c101[i] - c100[i]) + dg * (c111[i] - c101[i]);
            }
        } else {
            let c001 = lut_entry(lut, r0, g0, b1);
            let c101 = lut_entry(lut, r1, g0, b1);
            for i in 0..3 {
                out[i] =
                    c000[i] + db * (c001[i] - c000[i]) + dr * (c101[i] - c001[i]) + dg * (c111[i] - c101[i]);
            }
        }
    } else if db > dg {
        let c001 = lut_entry(lut, r0, g0, b1);
        let c011 = lut_entry(lut, r0, g1, b1);
        for i in 0..3 {
            out[i] =
                c000[i] + db * (c001[i] - c000[i]) + dg * (c011[i] - c001[i]) + dr * (c111[i] - c011[i]);
        }
    } else if db > dr {
        let c010 = lut_entry(lut, r0, g1, b0);
        let c011 = lut_entry(lut, r0, g1, b1);
        for i in 0..3 {
            out[i] =
                c000[i] + dg * (c010[i] - c000[i]) + db * (c011[i] - c010[i]) + dr * (c111[i] - c011[i]);
        }
    } else {
        let c010 = lut_entry(lut, r0, g1, b0);
        let c110 = lut_entry(lut, r1, g1, b0);
        for i in 0..3 {
            out[i] =
                c000[i] + dg * (c010[i] - c000[i]) + dr * (c110[i] - c010[i]) + db * (c111[i] - c110[i]);
        }
    }
    [sanitize(out[0]), sanitize(out[1]), sanitize(out[2])]
}

/// Applies a 3D `.cube` LUT using exact 6-tetrahedron tetrahedral interpolation,
/// blended by `intensity` in `[0.0, 1.0]` while preserving alpha.
pub fn apply_cube_lut_tetrahedral(
    frame: &HollywoodFrame,
    lut: &CubeLut3D,
    intensity: f32,
) -> Result<HollywoodFrame, String> {
    validate_lut(lut)?;
    if frame.width == 0 || frame.height == 0 {
        return Ok(frame.clone());
    }
    if !has_valid_buffer(frame) {
        return Err("Frame buffer is empty or truncated".to_owned());
    }

    let mix = clamp01(intensity);
    let w_us = frame.width as usize;
    let row_floats = w_us.saturating_mul(4);
    let mut out = frame.clone();

    out.rgba
        .par_chunks_exact_mut(row_floats)
        .for_each(|row| {
            for x in 0..w_us {
                let base = x.saturating_mul(4);
                let (Some(&r), Some(&g), Some(&b)) = (
                    row.get(base),
                    row.get(base.saturating_add(1)),
                    row.get(base.saturating_add(2)),
                ) else {
                    continue;
                };
                let graded = eval_tetrahedral(lut, r, g, b);
                let sr = sanitize(r);
                let sg = sanitize(g);
                let sb = sanitize(b);
                if let Some(slot) = row.get_mut(base..base.saturating_add(3)) {
                    slot[0] = sanitize(sr + (graded[0] - sr) * mix);
                    slot[1] = sanitize(sg + (graded[1] - sg) * mix);
                    slot[2] = sanitize(sb + (graded[2] - sb) * mix);
                }
            }
        });

    Ok(out)
}

/// Bakes a Hollywood Power chain into a portable DaVinci/Adobe 3D `.cube` LUT
/// by evaluating a `(size × size, size)` identity lattice through [`crate::execute_chain`].
pub fn bake_chain_to_cube_lut(
    steps: &[HollywoodChainStep],
    size: usize,
    title: &str,
) -> Result<CubeLut3D, String> {
    if !(2..=33).contains(&size) {
        return Err(format!("Bake LUT size {size} out of supported range 2..=33"));
    }
    let width = size
        .checked_mul(size)
        .ok_or_else(|| "Bake LUT lattice width overflows usize".to_owned())?;
    let total_entries = width
        .checked_mul(size)
        .ok_or_else(|| "Bake LUT lattice size overflows usize".to_owned())?;
    let total_floats = total_entries
        .checked_mul(4)
        .ok_or_else(|| "Bake LUT RGBA buffer overflows usize".to_owned())?;

    let mut rgba = vec![0.0_f32; total_floats];
    let denom = size.saturating_sub(1) as f32;

    for bi in 0..size {
        let bf = bi as f32 / denom;
        let row_off = bi.saturating_mul(width);
        for gi in 0..size {
            let gf = gi as f32 / denom;
            let g_off = row_off.saturating_add(gi.saturating_mul(size));
            for ri in 0..size {
                let rf = ri as f32 / denom;
                let base = g_off.saturating_add(ri).saturating_mul(4);
                if let Some(slot) = rgba.get_mut(base..base.saturating_add(4)) {
                    slot[0] = rf;
                    slot[1] = gf;
                    slot[2] = bf;
                    slot[3] = 1.0;
                }
            }
        }
    }

    let mut lattice = HollywoodFrame {
        width: width as u32,
        height: size as u32,
        rgba,
    };
    let _report = crate::execute_chain(steps, &mut lattice, None)?;

    let mut data = Vec::with_capacity(total_entries);
    for i in 0..total_entries {
        let base = i.saturating_mul(4);
        let r = clamp01(lattice.rgba.get(base).copied().unwrap_or(0.0));
        let g = clamp01(lattice.rgba.get(base.saturating_add(1)).copied().unwrap_or(0.0));
        let b = clamp01(lattice.rgba.get(base.saturating_add(2)).copied().unwrap_or(0.0));
        data.push([r, g, b]);
    }

    Ok(CubeLut3D {
        title: title.to_owned(),
        size,
        domain_min: [0.0, 0.0, 0.0],
        domain_max: [1.0, 1.0, 1.0],
        data,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn identity_lut(size: usize) -> CubeLut3D {
        let mut data = Vec::with_capacity(size * size * size);
        let denom = (size - 1) as f32;
        for b in 0..size {
            for g in 0..size {
                for r in 0..size {
                    data.push([r as f32 / denom, g as f32 / denom, b as f32 / denom]);
                }
            }
        }
        CubeLut3D {
            title: "Identity".to_owned(),
            size,
            domain_min: [0.0, 0.0, 0.0],
            domain_max: [1.0, 1.0, 1.0],
            data,
        }
    }

    #[test]
    fn scopes_gray_white_and_skin_patch() {
        let gray = HollywoodFrame::new_filled(16, 16, [0.5, 0.5, 0.5, 1.0]);
        let sg = compute_broadcast_scopes(&gray);
        assert!((sg.avg_luma - 0.5).abs() < 0.01);
        assert!(sg.contrast_rms < 1e-4);
        assert_eq!(sg.highlight_clip_pct, 0.0);
        assert_eq!(sg.shadow_crush_pct, 0.0);
        assert_eq!(sg.dynamic_range_stops, 0.0);

        let white = HollywoodFrame::new_filled(8, 8, [1.0, 1.0, 1.0, 1.0]);
        let sw = compute_broadcast_scopes(&white);
        assert!(sw.highlight_clip_pct > 99.0);
        assert!(sw.gamut_clip_pct > 99.0);

        let skin = HollywoodFrame::new_filled(16, 16, [0.76, 0.55, 0.42, 1.0]);
        let ss = compute_broadcast_scopes(&skin);
        assert!(
            ss.skin_line_alignment_pct > 75.0,
            "expected high skin-line alignment, got {}",
            ss.skin_line_alignment_pct
        );
    }

    #[test]
    fn cube_lut_parse_export_roundtrip_and_errors() {
        let lut = identity_lut(5);
        let text = export_cube_lut(&lut).expect("export ok");
        let reparsed = parse_cube_lut(&text).expect("reparse ok");
        assert_eq!(reparsed.title, "Identity");
        assert_eq!(reparsed.size, 5);
        assert_eq!(reparsed.data.len(), 125);
        for (a, b) in lut.data.iter().zip(reparsed.data.iter()) {
            for c in 0..3 {
                assert!((a[c] - b[c]).abs() < 1e-5);
            }
        }

        assert!(parse_cube_lut("LUT_3D_SIZE 1\n0 0 0\n").is_err());
        assert!(parse_cube_lut("LUT_3D_SIZE 2\n0 0 0\n1 1 1\n").is_err());
        assert!(parse_cube_lut("TITLE Bad\n0 0 0\n").is_err());
        assert!(parse_cube_lut("LUT_1D_SIZE 16\n").is_err());
    }

    #[test]
    fn identity_tetrahedral_lut_is_exact_and_preserves_alpha() {
        let lut = identity_lut(9);
        let mut frame = HollywoodFrame::new_filled(10, 6, [0.23, 0.57, 0.81, 0.42]);
        frame.set_pixel(4, 2, [0.91, 0.14, 0.37, 0.77]);
        let out = apply_cube_lut_tetrahedral(&frame, &lut, 1.0).expect("apply ok");
        for i in 0..frame.rgba.len() {
            assert!(
                (frame.rgba[i] - out.rgba[i]).abs() < 1e-5,
                "idx {i}: {} vs {}",
                frame.rgba[i],
                out.rgba[i]
            );
        }
    }

    #[test]
    fn bake_film_stock_chain_produces_valid_cube() {
        let steps = vec![HollywoodChainStep {
            id: "film_stocks".to_owned(),
            params: serde_json::json!({
                "stock": "kodak_2383",
                "grain": 0.0,
                "halation": 0.0,
                "strength": 1.0
            }),
            bypassed: false,
        }];
        let lut = bake_chain_to_cube_lut(&steps, 5, "Kodak 2383").expect("bake ok");
        assert_eq!(lut.size, 5);
        assert_eq!(lut.data.len(), 125);
        let id = identity_lut(5);
        let diff: f32 = lut
            .data
            .iter()
            .zip(id.data.iter())
            .map(|(a, b)| (a[0] - b[0]).abs() + (a[1] - b[1]).abs() + (a[2] - b[2]).abs())
            .sum();
        assert!(diff > 0.5, "expected non-trivial baked LUT, diff={diff}");

        let text = export_cube_lut(&lut).expect("export ok");
        let reparsed = parse_cube_lut(&text).expect("reparse ok");
        assert_eq!(reparsed.size, 5);
        assert_eq!(reparsed.title, "Kodak 2383");
    }
}
