//! Studio-level Edit (Video) visual power tools — pure Rust, rayon-parallelized,
//! weak-laptop-optimized RGBA8 & linear-friendly compositors with zero `unsafe`.
//!
//! 1. **Pro Kinetic Captions Renderer** ([`KineticCaptionStyle`], [`layout_kinetic_caption`],
//!    [`rasterize_kinetic_caption_rgba`]): word-level pop/karaoke/bounce/neon captions with
//!    9:16 TikTok/Reels/Shorts safe-zone clamping, stroke, and drop shadow.
//! 2. **Smart Auto-Reframe** ([`compute_auto_reframe_track`], [`render_reframed_rgba`]):
//!    downsampled saliency + motion-centroid subject tracker with critically-damped spring pan
//!    smoothing and editable crop keyframes for 16:9 ↔ 9:16 ↔ 1:1.
//! 3. **Timeline Adjustment Layer & Transition Pack** ([`TransitionKind`], [`apply_transition_rgba`],
//!    [`AdjustmentLayerSpec`], [`apply_adjustment_stack_rgba`]): WhipPan, ZoomBlur, LumaMatte,
//!    FilmBurn, GlitchSlice, CrossDissolve + fused non-destructive adjustment stack.
//! 4. **Screen-Recording Polish ("Screen Studio Killer")** ([`ScreenStudioConfig`],
//!    [`analyze_cursor_for_auto_zoom`], [`render_screen_studio_frame_rgba`]): spring-damped
//!    auto-zoom around cursor clicks/dwell clusters, rounded corners, analytical soft drop shadow,
//!    multi-stop wallpaper gradient backdrop, and expanding click-ripple rings.

use rayon::prelude::{IndexedParallelIterator, ParallelIterator, ParallelSliceMut};
use serde::{Deserialize, Serialize};

// ============================================================================
// Shared pixel & math helpers
// ============================================================================

#[inline]
fn checked_rgba_len(w: usize, h: usize) -> Option<usize> {
    if w == 0 || h == 0 {
        return None;
    }
    w.checked_mul(h).and_then(|px| px.checked_mul(4))
}

#[inline]
fn clamp_u8(v: f32) -> u8 {
    v.clamp(0.0, 255.0).round() as u8
}

#[inline]
fn smoothstep(edge0: f32, edge1: f32, x: f32) -> f32 {
    let denom = edge1 - edge0;
    if denom.abs() < 1e-6 {
        return if x >= edge1 { 1.0 } else { 0.0 };
    }
    let t = ((x - edge0) / denom).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

#[inline]
fn sample_rgba8_bilinear(src: &[u8], w: usize, h: usize, x: f32, y: f32) -> [f32; 4] {
    let Some(req) = checked_rgba_len(w, h) else {
        return [0.0; 4];
    };
    if src.len() < req {
        return [0.0; 4];
    }
    let fx = x.clamp(0.0, (w - 1) as f32);
    let fy = y.clamp(0.0, (h - 1) as f32);
    let x0 = fx.floor() as usize;
    let y0 = fy.floor() as usize;
    let x1 = (x0 + 1).min(w - 1);
    let y1 = (y0 + 1).min(h - 1);
    let tx = fx - x0 as f32;
    let ty = fy - y0 as f32;

    let i00 = (y0 * w + x0) * 4;
    let i10 = (y0 * w + x1) * 4;
    let i01 = (y1 * w + x0) * 4;
    let i11 = (y1 * w + x1) * 4;

    let mut out = [0.0f32; 4];
    for c in 0..4 {
        let top = src[i00 + c] as f32 + (src[i10 + c] as f32 - src[i00 + c] as f32) * tx;
        let bot = src[i01 + c] as f32 + (src[i11 + c] as f32 - src[i01 + c] as f32) * tx;
        out[c] = top + (bot - top) * ty;
    }
    out
}

#[inline]
fn blend_over_u8(dst: &mut [u8], src_rgba: [u8; 4], extra_alpha: f32) {
    let sa = (src_rgba[3] as f32 / 255.0) * extra_alpha.clamp(0.0, 1.0);
    if sa <= 1e-4 || dst.len() < 4 {
        return;
    }
    let inv = 1.0 - sa;
    dst[0] = clamp_u8(src_rgba[0] as f32 * sa + dst[0] as f32 * inv);
    dst[1] = clamp_u8(src_rgba[1] as f32 * sa + dst[1] as f32 * inv);
    dst[2] = clamp_u8(src_rgba[2] as f32 * sa + dst[2] as f32 * inv);
    let da = dst[3] as f32 / 255.0;
    dst[3] = clamp_u8((sa + da * inv) * 255.0);
}

#[inline]
fn hash_u32(mut x: u32) -> u32 {
    x ^= x >> 16;
    x = x.wrapping_mul(0x7FEB_352D);
    x ^= x >> 15;
    x = x.wrapping_mul(0x846C_A68B);
    x ^= x >> 16;
    x
}

// ============================================================================
// 1. Pro Kinetic Captions Renderer
// ============================================================================

/// Kinetic caption visual preset style.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum KineticCaptionStyle {
    #[default]
    HormoziPop,
    KaraokeHighlight,
    BounceSlide,
    NeonGlow,
    CleanMinimal,
}

impl KineticCaptionStyle {
    pub fn from_name(name: &str) -> Option<Self> {
        match name.to_ascii_lowercase().replace(['-', '_', ' '], "").as_str() {
            "hormozipop" | "hormozi" | "pop" => Some(Self::HormoziPop),
            "karaokehighlight" | "karaoke" => Some(Self::KaraokeHighlight),
            "bounceslide" | "bounce" => Some(Self::BounceSlide),
            "neonglow" | "neon" => Some(Self::NeonGlow),
            "cleanminimal" | "minimal" | "clean" => Some(Self::CleanMinimal),
            _ => None,
        }
    }
}

/// One timed word in a kinetic caption track.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CaptionWord {
    pub text: String,
    pub start_sec: f64,
    pub end_sec: f64,
    #[serde(default)]
    pub emphasis: bool,
}

/// Configuration for kinetic caption layout & RGBA rasterization.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct KineticCaptionConfig {
    pub style: KineticCaptionStyle,
    pub font_size_px: f32,
    pub max_words_per_line: usize,
    /// Clamp captions inside TikTok/Reels/Shorts 9:16 UI safe zone.
    pub safe_zone_9_16: bool,
    pub primary_rgba: [u8; 4],
    pub highlight_rgba: [u8; 4],
    pub stroke_rgba: [u8; 4],
    pub stroke_px: u32,
    pub shadow_offset: [i32; 2],
    /// Vertical placement anchor in `0.0..=1.0` (0.72 = lower-middle safe area).
    pub y_anchor_norm: f32,
}

impl Default for KineticCaptionConfig {
    fn default() -> Self {
        Self {
            style: KineticCaptionStyle::HormoziPop,
            font_size_px: 56.0,
            max_words_per_line: 4,
            safe_zone_9_16: true,
            primary_rgba: [255, 255, 255, 255],
            highlight_rgba: [255, 224, 24, 255],
            stroke_rgba: [10, 10, 14, 255],
            stroke_px: 3,
            shadow_offset: [3, 4],
            y_anchor_norm: 0.72,
        }
    }
}

/// Positioned word box produced by [`layout_kinetic_caption`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WordLayoutBox {
    pub word_index: usize,
    pub text: String,
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    pub scale: f32,
    pub alpha: f32,
    pub fill_rgba: [u8; 4],
    pub is_active: bool,
    /// `0.0..=1.0` spoken progress across this word for karaoke fill.
    pub karaoke_fill: f32,
}

/// Computed caption frame layout ready for rasterization or UI overlay.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CaptionFrameLayout {
    pub boxes: Vec<WordLayoutBox>,
    /// Safe area rectangle `[x, y, width, height]` in pixels.
    pub safe_rect: [f32; 4],
    pub group_index: usize,
}

/// Compute the safe-area rectangle `[x, y, w, h]` in pixels.
/// For 9:16 social safe-zone: left 8%, right 16% (action buttons), top 14%, bottom 24% (caption chrome).
pub fn compute_safe_zone_rect(width: usize, height: usize, safe_zone_9_16: bool) -> [f32; 4] {
    let wf = width.max(1) as f32;
    let hf = height.max(1) as f32;
    if safe_zone_9_16 {
        let x0 = wf * 0.08;
        let x1 = wf * 0.84;
        let y0 = hf * 0.14;
        let y1 = hf * 0.76;
        [x0, y0, (x1 - x0).max(1.0), (y1 - y0).max(1.0)]
    } else {
        let x0 = wf * 0.05;
        let y0 = hf * 0.05;
        [x0, y0, wf * 0.90, hf * 0.90]
    }
}

/// Compute animated word layout boxes at `time_sec`, clamped strictly within the safe zone.
pub fn layout_kinetic_caption(
    words: &[CaptionWord],
    time_sec: f64,
    width: usize,
    height: usize,
    cfg: &KineticCaptionConfig,
) -> CaptionFrameLayout {
    let safe_rect = compute_safe_zone_rect(width, height, cfg.safe_zone_9_16);
    if words.is_empty() || width == 0 || height == 0 {
        return CaptionFrameLayout { boxes: Vec::new(), safe_rect, group_index: 0 };
    }

    let group_size = cfg.max_words_per_line.clamp(1, 8);
    let active_word = find_active_word_index(words, time_sec);
    let Some(active_idx) = active_word else {
        return CaptionFrameLayout { boxes: Vec::new(), safe_rect, group_index: 0 };
    };

    let group_index = active_idx / group_size;
    let g_start = group_index * group_size;
    let g_end = (g_start + group_size).min(words.len());
    let group = &words[g_start..g_end];

    let base_h = cfg.font_size_px.clamp(14.0, 220.0);
    let char_adv = base_h * 0.62;
    let space_w = base_h * 0.36;

    // Measure unscaled total line width and shrink font scale if line exceeds safe width.
    let raw_widths: Vec<f32> = group
        .iter()
        .map(|w| (w.text.chars().count().max(1) as f32) * char_adv)
        .collect();
    let total_raw: f32 = raw_widths.iter().sum::<f32>() + space_w * (group.len().saturating_sub(1) as f32);
    let fit_scale = if total_raw > safe_rect[2] * 0.96 {
        (safe_rect[2] * 0.96) / total_raw.max(1.0)
    } else {
        1.0
    };

    let line_w = total_raw * fit_scale;
    let line_h = base_h * fit_scale;
    let safe_x_min = safe_rect[0];
    let safe_x_max = safe_rect[0] + safe_rect[2];
    let safe_y_min = safe_rect[1];
    let safe_y_max = safe_rect[1] + safe_rect[3];

    let mut cursor_x = (safe_x_min + (safe_rect[2] - line_w) * 0.5).clamp(safe_x_min, (safe_x_max - line_w).max(safe_x_min));
    let base_y = (height as f32 * cfg.y_anchor_norm.clamp(0.1, 0.95) - line_h * 0.5)
        .clamp(safe_y_min, (safe_y_max - line_h).max(safe_y_min));

    let mut boxes = Vec::with_capacity(group.len());
    for (local_i, w) in group.iter().enumerate() {
        let word_idx = g_start + local_i;
        let is_active = (w.start_sec..=w.end_sec).contains(&time_sec);
        let dur = (w.end_sec - w.start_sec).max(1e-3);
        let progress = ((time_sec - w.start_sec) / dur).clamp(0.0, 1.0) as f32;

        let (pop_scale, y_off, alpha, fill_rgba) = animate_word_style(cfg, w, is_active, progress, time_sec);
        let bw = raw_widths[local_i] * fit_scale;
        let bh = line_h;
        let final_y = (base_y + y_off * fit_scale).clamp(safe_y_min, (safe_y_max - bh).max(safe_y_min));
        let final_x = cursor_x.clamp(safe_x_min, (safe_x_max - bw).max(safe_x_min));

        boxes.push(WordLayoutBox {
            word_index: word_idx,
            text: w.text.clone(),
            x: final_x,
            y: final_y,
            width: bw,
            height: bh,
            scale: pop_scale * fit_scale,
            alpha,
            fill_rgba,
            is_active,
            karaoke_fill: if time_sec > w.end_sec { 1.0 } else { progress },
        });
        cursor_x += bw + space_w * fit_scale;
    }

    CaptionFrameLayout { boxes, safe_rect, group_index }
}

fn find_active_word_index(words: &[CaptionWord], time_sec: f64) -> Option<usize> {
    if let Some(i) = words.iter().position(|w| (w.start_sec..=w.end_sec).contains(&time_sec)) {
        return Some(i);
    }
    // Keep phrase visible for up to 0.25s between adjacent words in the same breath.
    for (i, w) in words.iter().enumerate() {
        if time_sec > w.end_sec && time_sec <= w.end_sec + 0.25 {
            return Some(i);
        }
    }
    None
}

fn animate_word_style(
    cfg: &KineticCaptionConfig,
    word: &CaptionWord,
    is_active: bool,
    progress: f32,
    time_sec: f64,
) -> (f32, f32, f32, [u8; 4]) {
    let spoken = time_sec >= word.start_sec;
    match cfg.style {
        KineticCaptionStyle::HormoziPop => {
            let pop = if is_active {
                let s = (-progress * 8.0).exp();
                1.14 + 0.16 * s * (progress * 18.0).sin().abs()
            } else {
                1.0
            };
            let color = if is_active || word.emphasis { cfg.highlight_rgba } else { cfg.primary_rgba };
            (pop, 0.0, if spoken { 1.0 } else { 0.85 }, color)
        }
        KineticCaptionStyle::KaraokeHighlight => {
            let color = if is_active || time_sec > word.end_sec { cfg.highlight_rgba } else { cfg.primary_rgba };
            let scale = if is_active { 1.08 } else { 1.0 };
            (scale, 0.0, 1.0, color)
        }
        KineticCaptionStyle::BounceSlide => {
            let y_off = if is_active {
                -((progress * std::f32::consts::PI).sin() * 14.0)
            } else if !spoken {
                10.0
            } else {
                0.0
            };
            let color = if is_active { cfg.highlight_rgba } else { cfg.primary_rgba };
            (if is_active { 1.12 } else { 1.0 }, y_off, if spoken { 1.0 } else { 0.55 }, color)
        }
        KineticCaptionStyle::NeonGlow => {
            let pulse = if is_active { 1.10 + 0.05 * (progress * std::f32::consts::TAU).sin() } else { 1.0 };
            let color = if is_active { cfg.highlight_rgba } else { [215, 245, 255, 255] };
            (pulse, 0.0, 1.0, color)
        }
        KineticCaptionStyle::CleanMinimal => {
            let color = if is_active { cfg.highlight_rgba } else { cfg.primary_rgba };
            (1.0, 0.0, if is_active { 1.0 } else { 0.82 }, color)
        }
    }
}

/// Rasterize and composite a [`CaptionFrameLayout`] onto an RGBA8 framebuffer (`width * height * 4`).
pub fn rasterize_kinetic_caption_rgba(
    dst: &mut [u8],
    width: usize,
    height: usize,
    layout: &CaptionFrameLayout,
    cfg: &KineticCaptionConfig,
) {
    let Some(req) = checked_rgba_len(width, height) else {
        return;
    };
    if dst.len() < req || layout.boxes.is_empty() {
        return;
    }
    for word_box in &layout.boxes {
        if cfg.style == KineticCaptionStyle::KaraokeHighlight && word_box.is_active {
            draw_rounded_pill(dst, width, height, word_box, [24, 24, 34, 185]);
        }
        if cfg.style == KineticCaptionStyle::NeonGlow && word_box.is_active {
            let glow = [cfg.highlight_rgba[0], cfg.highlight_rgba[1], cfg.highlight_rgba[2], 90];
            draw_rounded_pill(dst, width, height, word_box, glow);
        }
        rasterize_word_glyphs(dst, width, height, word_box, cfg);
    }
}

fn draw_rounded_pill(dst: &mut [u8], width: usize, height: usize, wb: &WordLayoutBox, rgba: [u8; 4]) {
    let pad = (wb.height * 0.14).max(3.0);
    let x0 = (wb.x - pad).floor().max(0.0) as usize;
    let y0 = (wb.y - pad * 0.6).floor().max(0.0) as usize;
    let x1 = ((wb.x + wb.width + pad).ceil() as usize).min(width);
    let y1 = ((wb.y + wb.height + pad * 0.6).ceil() as usize).min(height);
    let cx = wb.x + wb.width * 0.5;
    let cy = wb.y + wb.height * 0.5;
    let hx = (wb.width * 0.5 + pad).max(1.0);
    let hy = (wb.height * 0.5 + pad * 0.6).max(1.0);
    let r = (hy * 0.45).min(hx);

    for y in y0..y1 {
        let dy = (y as f32 + 0.5 - cy).abs() - (hy - r);
        for x in x0..x1 {
            let dx = (x as f32 + 0.5 - cx).abs() - (hx - r);
            let dist = (dx.max(0.0).hypot(dy.max(0.0)) + dx.max(dy).min(0.0)) - r;
            let cov = (0.5 - dist).clamp(0.0, 1.0);
            if cov > 0.01 {
                let idx = (y * width + x) * 4;
                blend_over_u8(&mut dst[idx..idx + 4], rgba, cov);
            }
        }
    }
}

fn rasterize_word_glyphs(
    dst: &mut [u8],
    width: usize,
    height: usize,
    wb: &WordLayoutBox,
    cfg: &KineticCaptionConfig,
) {
    let chars: Vec<char> = wb.text.chars().collect();
    if chars.is_empty() {
        return;
    }
    let cell_w = (wb.width / chars.len() as f32).max(4.0);
    let cell_h = wb.height.max(6.0);
    let center_x = wb.x + wb.width * 0.5;
    let center_y = wb.y + wb.height * 0.5;
    let pop = wb.scale.clamp(0.5, 2.0);
    let stroke = cfg.stroke_px.min(6) as i32;

    for (ci, &ch) in chars.iter().enumerate() {
        let bitmap = glyph_5x7(ch);
        let base_gx = wb.x + ci as f32 * cell_w;
        let gx = center_x + (base_gx - center_x) * pop;
        let gy = center_y + (wb.y - center_y) * pop;
        let gw = cell_w * 0.84 * pop;
        let gh = cell_h * 0.90 * pop;

        let sh_x = cfg.shadow_offset[0].saturating_abs();
        let sh_y = cfg.shadow_offset[1].saturating_abs();
        let px0 = (gx.floor() as i32).saturating_sub(stroke).saturating_sub(sh_x).max(0) as usize;
        let py0 = (gy.floor() as i32).saturating_sub(stroke).saturating_sub(sh_y).max(0) as usize;
        let px1 = (gx + gw).ceil().clamp(0.0, width as f32) as i32;
        let py1 = (gy + gh).ceil().clamp(0.0, height as f32) as i32;
        let px1 = px1.saturating_add(stroke).saturating_add(sh_x).saturating_add(1).min(width as i32).max(0) as usize;
        let py1 = py1.saturating_add(stroke).saturating_add(sh_y).saturating_add(1).min(height as i32).max(0) as usize;

        for py in py0..py1 {
            for px in px0..px1 {
                let rect = GlyphRect { gx, gy, gw, gh };
                let fill_hit = sample_glyph_hit(&bitmap, px as f32, py as f32, rect);
                let idx = (py * width + px) * 4;
                if fill_hit {
                    blend_over_u8(&mut dst[idx..idx + 4], wb.fill_rgba, wb.alpha);
                    continue;
                }
                if stroke > 0 && sample_glyph_dilated(&bitmap, px as f32, py as f32, rect, stroke as f32) {
                    blend_over_u8(&mut dst[idx..idx + 4], cfg.stroke_rgba, wb.alpha);
                    continue;
                }
                let sx = px as f32 - cfg.shadow_offset[0] as f32;
                let sy = py as f32 - cfg.shadow_offset[1] as f32;
                if sample_glyph_hit(&bitmap, sx, sy, rect) {
                    blend_over_u8(&mut dst[idx..idx + 4], [0, 0, 0, 145], wb.alpha);
                }
            }
        }
    }
}

#[derive(Clone, Copy)]
struct GlyphRect {
    gx: f32,
    gy: f32,
    gw: f32,
    gh: f32,
}

#[inline]
fn sample_glyph_hit(bitmap: &[u8; 7], px: f32, py: f32, rect: GlyphRect) -> bool {
    let u = (px + 0.5 - rect.gx) / rect.gw.max(1.0);
    let v = (py + 0.5 - rect.gy) / rect.gh.max(1.0);
    if !(0.0..1.0).contains(&u) || !(0.0..1.0).contains(&v) {
        return false;
    }
    let col = ((u * 5.0).floor() as usize).min(4);
    let row = ((v * 7.0).floor() as usize).min(6);
    ((bitmap[row] >> (4 - col)) & 1) != 0
}

#[inline]
fn sample_glyph_dilated(bitmap: &[u8; 7], px: f32, py: f32, rect: GlyphRect, r: f32) -> bool {
    const OFFSETS: [(f32, f32); 8] = [
        (-1.0, 0.0),
        (1.0, 0.0),
        (0.0, -1.0),
        (0.0, 1.0),
        (-0.7, -0.7),
        (0.7, -0.7),
        (-0.7, 0.7),
        (0.7, 0.7),
    ];
    for (ox, oy) in OFFSETS {
        if sample_glyph_hit(bitmap, px + ox * r, py + oy * r, rect) {
            return true;
        }
    }
    false
}

/// Compact built-in 5×7 uppercase + numeric + punctuation bitmap font (zero external font files).
fn glyph_5x7(ch: char) -> [u8; 7] {
    match ch.to_ascii_uppercase() {
        'A' => [0b01110, 0b10001, 0b10001, 0b11111, 0b10001, 0b10001, 0b10001],
        'B' => [0b11110, 0b10001, 0b10001, 0b11110, 0b10001, 0b10001, 0b11110],
        'C' => [0b01110, 0b10001, 0b10000, 0b10000, 0b10000, 0b10001, 0b01110],
        'D' => [0b11100, 0b10010, 0b10001, 0b10001, 0b10001, 0b10010, 0b11100],
        'E' => [0b11111, 0b10000, 0b10000, 0b11110, 0b10000, 0b10000, 0b11111],
        'F' => [0b11111, 0b10000, 0b10000, 0b11110, 0b10000, 0b10000, 0b10000],
        'G' => [0b01110, 0b10001, 0b10000, 0b10111, 0b10001, 0b10001, 0b01110],
        'H' => [0b10001, 0b10001, 0b10001, 0b11111, 0b10001, 0b10001, 0b10001],
        'I' => [0b01110, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0b01110],
        'J' => [0b00111, 0b00010, 0b00010, 0b00010, 0b10010, 0b10010, 0b01100],
        'K' => [0b10001, 0b10010, 0b10100, 0b11000, 0b10100, 0b10010, 0b10001],
        'L' => [0b10000, 0b10000, 0b10000, 0b10000, 0b10000, 0b10000, 0b11111],
        'M' => [0b10001, 0b11011, 0b10101, 0b10101, 0b10001, 0b10001, 0b10001],
        'N' => [0b10001, 0b11001, 0b10101, 0b10011, 0b10001, 0b10001, 0b10001],
        'O' => [0b01110, 0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b01110],
        'P' => [0b11110, 0b10001, 0b10001, 0b11110, 0b10000, 0b10000, 0b10000],
        'Q' => [0b01110, 0b10001, 0b10001, 0b10001, 0b10101, 0b10010, 0b01101],
        'R' => [0b11110, 0b10001, 0b10001, 0b11110, 0b10100, 0b10010, 0b10001],
        'S' => [0b01111, 0b10000, 0b10000, 0b01110, 0b00001, 0b00001, 0b11110],
        'T' => [0b11111, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100],
        'U' => [0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b01110],
        'V' => [0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b01010, 0b00100],
        'W' => [0b10001, 0b10001, 0b10001, 0b10101, 0b10101, 0b11011, 0b10001],
        'X' => [0b10001, 0b10001, 0b01010, 0b00100, 0b01010, 0b10001, 0b10001],
        'Y' => [0b10001, 0b10001, 0b01010, 0b00100, 0b00100, 0b00100, 0b00100],
        'Z' => [0b11111, 0b00001, 0b00010, 0b00100, 0b01000, 0b10000, 0b11111],
        '0' => [0b01110, 0b10001, 0b10011, 0b10101, 0b11001, 0b10001, 0b01110],
        '1' => [0b00100, 0b01100, 0b00100, 0b00100, 0b00100, 0b00100, 0b01110],
        '2' => [0b01110, 0b10001, 0b00001, 0b00110, 0b01000, 0b10000, 0b11111],
        '3' => [0b11110, 0b00001, 0b00001, 0b01110, 0b00001, 0b00001, 0b11110],
        '4' => [0b00010, 0b00110, 0b01010, 0b10010, 0b11111, 0b00010, 0b00010],
        '5' => [0b11111, 0b10000, 0b11110, 0b00001, 0b00001, 0b10001, 0b01110],
        '6' => [0b01110, 0b10000, 0b11110, 0b10001, 0b10001, 0b10001, 0b01110],
        '7' => [0b11111, 0b00001, 0b00010, 0b00100, 0b01000, 0b01000, 0b01000],
        '8' => [0b01110, 0b10001, 0b10001, 0b01110, 0b10001, 0b10001, 0b01110],
        '9' => [0b01110, 0b10001, 0b10001, 0b01111, 0b00001, 0b00001, 0b01110],
        '!' => [0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0b00000, 0b00100],
        '?' => [0b01110, 0b10001, 0b00001, 0b00110, 0b00100, 0b00000, 0b00100],
        '.' => [0b00000, 0b00000, 0b00000, 0b00000, 0b00000, 0b00000, 0b00100],
        ',' => [0b00000, 0b00000, 0b00000, 0b00000, 0b00000, 0b00100, 0b01000],
        '-' => [0b00000, 0b00000, 0b00000, 0b11111, 0b00000, 0b00000, 0b00000],
        '\'' => [0b00100, 0b00100, 0b00000, 0b00000, 0b00000, 0b00000, 0b00000],
        ' ' => [0; 7],
        _ => [0b01110, 0b10001, 0b00010, 0b00100, 0b00100, 0b00000, 0b00100],
    }
}

// ============================================================================
// 2. Smart Auto-Reframe (16:9 ↔ 9:16 ↔ 1:1)
// ============================================================================

/// Target aspect ratio preset for Smart Auto-Reframe.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AspectPreset {
    Landscape16x9,
    #[default]
    Portrait9x16,
    Square1x1,
    Vertical4x5,
    Custom {
        width: u32,
        height: u32,
    },
}

impl AspectPreset {
    pub fn ratio(self) -> f32 {
        match self {
            Self::Landscape16x9 => 16.0 / 9.0,
            Self::Portrait9x16 => 9.0 / 16.0,
            Self::Square1x1 => 1.0,
            Self::Vertical4x5 => 4.0 / 5.0,
            Self::Custom { width, height } => (width.max(1) as f32) / (height.max(1) as f32),
        }
    }

    pub fn from_name(s: &str) -> Option<Self> {
        match s.to_ascii_lowercase().replace([':', '/', '_', ' ', '-'], "").as_str() {
            "169" | "16x9" | "landscape" | "landscape16x9" => Some(Self::Landscape16x9),
            "916" | "9x16" | "portrait" | "portrait9x16" | "vertical" | "shorts" | "reels" | "tiktok" => Some(Self::Portrait9x16),
            "11" | "1x1" | "square" | "square1x1" => Some(Self::Square1x1),
            "45" | "4x5" | "vertical4x5" => Some(Self::Vertical4x5),
            _ => None,
        }
    }
}

/// Configuration for [`compute_auto_reframe_track`].
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AutoReframeConfig {
    pub target_aspect: AspectPreset,
    /// Analysis width cap for ultra-fast weak-laptop tracking (default 160 px).
    pub downsample_max_w: usize,
    /// Critically-damped spring stiffness (higher = snappier pan).
    pub spring_stiffness: f32,
    pub motion_weight: f32,
    pub saliency_weight: f32,
    /// Small deadband in normalized frame units to eliminate camera jitter.
    pub deadband_norm: f32,
}

impl Default for AutoReframeConfig {
    fn default() -> Self {
        Self {
            target_aspect: AspectPreset::Portrait9x16,
            downsample_max_w: 160,
            spring_stiffness: 18.0,
            motion_weight: 0.65,
            saliency_weight: 0.35,
            deadband_norm: 0.02,
        }
    }
}

/// Editable normalized crop keyframe (`0.0..=1.0` coordinates).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CropKeyframe {
    pub time_sec: f64,
    pub center_x: f32,
    pub center_y: f32,
    pub crop_w: f32,
    pub crop_h: f32,
    pub confidence: f32,
}

/// Smooth auto-reframe track containing editable keyframes.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AutoReframeTrack {
    pub src_width: usize,
    pub src_height: usize,
    pub target_aspect_ratio: f32,
    pub keyframes: Vec<CropKeyframe>,
}

/// Compute downsampled saliency + motion-centroid `(cx_norm, cy_norm, confidence)` for one frame.
pub fn analyze_frame_saliency_centroid(
    frame_rgba: &[u8],
    prev_rgba: Option<&[u8]>,
    width: usize,
    height: usize,
    cfg: &AutoReframeConfig,
) -> (f32, f32, f32) {
    let Some(req) = checked_rgba_len(width, height) else {
        return (0.5, 0.5, 0.0);
    };
    if width < 2 || height < 2 || frame_rgba.len() < req {
        return (0.5, 0.5, 0.0);
    }
    let step = width.div_ceil(cfg.downsample_max_w.clamp(32, 320)).max(1);
    let sw = width.div_ceil(step);
    let sh = height.div_ceil(step);
    let has_prev = prev_rgba.is_some_and(|p| p.len() >= req);

    let mut luma = vec![0.0f32; sw * sh];
    let mut prev_luma = if has_prev { vec![0.0f32; sw * sh] } else { Vec::new() };
    let mut skin_bonus = vec![0.0f32; sw * sh];

    for sy in 0..sh {
        let y = (sy * step).min(height - 1);
        for sx in 0..sw {
            let x = (sx * step).min(width - 1);
            let i = (y * width + x) * 4;
            let r = frame_rgba[i] as f32 / 255.0;
            let g = frame_rgba[i + 1] as f32 / 255.0;
            let b = frame_rgba[i + 2] as f32 / 255.0;
            let idx = sy * sw + sx;
            luma[idx] = 0.2126 * r + 0.7152 * g + 0.0722 * b;
            // Subtle skin-tone prior helps keep speakers centered.
            if r > 0.25 && g > 0.14 && b > 0.08 && r > g && g > b && (r - b) > 0.10 {
                skin_bonus[idx] = 0.35;
            }
            if let Some(prev) = prev_rgba
                && has_prev
            {
                let pr = prev[i] as f32 / 255.0;
                let pg = prev[i + 1] as f32 / 255.0;
                let pb = prev[i + 2] as f32 / 255.0;
                prev_luma[idx] = 0.2126 * pr + 0.7152 * pg + 0.0722 * pb;
            }
        }
    }

    let mut w_sum = 0.0f64;
    let mut x_sum = 0.0f64;
    let mut y_sum = 0.0f64;
    let mut peak_w = 0.0f32;

    for sy in 1..sh.saturating_sub(1) {
        for sx in 1..sw.saturating_sub(1) {
            let idx = sy * sw + sx;
            let gx = (luma[idx + 1] - luma[idx - 1]).abs();
            let gy = (luma[idx + sw] - luma[idx - sw]).abs();
            let edge = (gx + gy).min(1.0);
            let motion = if has_prev { (luma[idx] - prev_luma[idx]).abs() } else { 0.0 };
            let weight = cfg.saliency_weight.max(0.0) * (edge + skin_bonus[idx])
                + cfg.motion_weight.max(0.0) * motion * 2.5;
            if weight > 0.04 {
                let w64 = (weight * weight) as f64;
                w_sum += w64;
                x_sum += w64 * ((sx as f64 + 0.5) / sw as f64);
                y_sum += w64 * ((sy as f64 + 0.5) / sh as f64);
                if weight > peak_w {
                    peak_w = weight;
                }
            }
        }
    }

    if w_sum <= 1e-9 {
        return (0.5, 0.5, 0.1);
    }
    let cx = (x_sum / w_sum).clamp(0.0, 1.0) as f32;
    let cy = (y_sum / w_sum).clamp(0.0, 1.0) as f32;
    let conf = (peak_w * 1.4).clamp(0.0, 1.0);
    (cx, cy, conf)
}

/// Compute normalized crop window `(crop_w, crop_h)` inside a source frame of aspect `src_w/src_h`.
pub fn normalized_crop_size(src_w: usize, src_h: usize, target_ratio: f32) -> (f32, f32) {
    let src_ratio = (src_w.max(1) as f32) / (src_h.max(1) as f32);
    let tgt = target_ratio.clamp(0.25, 4.0);
    if tgt < src_ratio {
        ((tgt / src_ratio).clamp(0.1, 1.0), 1.0)
    } else {
        (1.0, (src_ratio / tgt).clamp(0.1, 1.0))
    }
}

/// Critically-damped spring pan step (`zeta = 1.0`).
#[inline]
fn spring_step(pos: &mut f32, vel: &mut f32, target: f32, stiffness: f32, dt: f32) {
    let omega = stiffness.clamp(1.0, 200.0).sqrt();
    let x = *pos - target;
    let exp = (-omega * dt).exp();
    let next_x = (x + (*vel + omega * x) * dt) * exp;
    let next_v = (*vel - (*vel + omega * x) * omega * dt) * exp;
    *pos = target + next_x;
    *vel = next_v;
}

/// Track subject across a sequence of RGBA8 frames and emit critically-damped crop keyframes.
pub fn compute_auto_reframe_track(
    frames: &[&[u8]],
    width: usize,
    height: usize,
    fps: f64,
    cfg: &AutoReframeConfig,
) -> AutoReframeTrack {
    let target_aspect_ratio = cfg.target_aspect.ratio();
    let (crop_w, crop_h) = normalized_crop_size(width, height, target_aspect_ratio);
    let fps = fps.clamp(1.0, 240.0);
    let dt = (1.0 / fps) as f32;

    let half_w = crop_w * 0.5;
    let half_h = crop_h * 0.5;
    let mut cx = 0.5f32;
    let mut cy = 0.5f32;
    let mut vx = 0.0f32;
    let mut vy = 0.0f32;
    let mut keyframes = Vec::with_capacity(frames.len());

    for (idx, frame) in frames.iter().enumerate() {
        let prev = if idx > 0 { Some(frames[idx - 1]) } else { None };
        let (raw_x, raw_y, conf) = analyze_frame_saliency_centroid(frame, prev, width, height, cfg);
        let target_x = raw_x.clamp(half_w, 1.0 - half_w);
        let target_y = raw_y.clamp(half_h, 1.0 - half_h);

        if idx == 0 {
            cx = target_x;
            cy = target_y;
        } else {
            let eff_tx = if (target_x - cx).abs() < cfg.deadband_norm { cx } else { target_x };
            let eff_ty = if (target_y - cy).abs() < cfg.deadband_norm { cy } else { target_y };
            spring_step(&mut cx, &mut vx, eff_tx, cfg.spring_stiffness, dt);
            spring_step(&mut cy, &mut vy, eff_ty, cfg.spring_stiffness, dt);
            cx = cx.clamp(half_w, 1.0 - half_w);
            cy = cy.clamp(half_h, 1.0 - half_h);
        }

        keyframes.push(CropKeyframe {
            time_sec: idx as f64 / fps,
            center_x: cx,
            center_y: cy,
            crop_w,
            crop_h,
            confidence: conf,
        });
    }

    AutoReframeTrack { src_width: width, src_height: height, target_aspect_ratio, keyframes }
}

/// Interpolate a [`CropKeyframe`] at any `time_sec` along an [`AutoReframeTrack`].
pub fn sample_reframe_at(track: &AutoReframeTrack, time_sec: f64) -> CropKeyframe {
    let Some(first) = track.keyframes.first() else {
        let (cw, ch) = normalized_crop_size(track.src_width, track.src_height, track.target_aspect_ratio);
        return CropKeyframe { time_sec, center_x: 0.5, center_y: 0.5, crop_w: cw, crop_h: ch, confidence: 0.0 };
    };
    if time_sec <= first.time_sec || track.keyframes.len() == 1 {
        return *first;
    }
    if let Some(last) = track.keyframes.last()
        && time_sec >= last.time_sec
    {
        return *last;
    }
    let idx = track.keyframes.partition_point(|k| k.time_sec < time_sec);
    let a = track.keyframes[idx.saturating_sub(1)];
    let b = track.keyframes[idx.min(track.keyframes.len() - 1)];
    let span = (b.time_sec - a.time_sec).max(1e-6);
    let t = smoothstep(0.0, 1.0, ((time_sec - a.time_sec) / span) as f32);
    CropKeyframe {
        time_sec,
        center_x: a.center_x + (b.center_x - a.center_x) * t,
        center_y: a.center_y + (b.center_y - a.center_y) * t,
        crop_w: a.crop_w + (b.crop_w - a.crop_w) * t,
        crop_h: a.crop_h + (b.crop_h - a.crop_h) * t,
        confidence: a.confidence + (b.confidence - a.confidence) * t,
    }
}

/// Crop and bilinear-resample an RGBA8 source frame into `out_w × out_h` according to `crop`.
pub fn render_reframed_rgba(
    src: &[u8],
    src_w: usize,
    src_h: usize,
    crop: &CropKeyframe,
    out_w: usize,
    out_h: usize,
) -> Vec<u8> {
    let Some(out_len) = checked_rgba_len(out_w, out_h) else {
        return Vec::new();
    };
    let Some(src_req) = checked_rgba_len(src_w, src_h) else {
        return vec![0; out_len];
    };
    if src.len() < src_req {
        return vec![0; out_len];
    }
    let cw = crop.crop_w.clamp(0.05, 1.0);
    let ch = crop.crop_h.clamp(0.05, 1.0);
    let x0 = (crop.center_x - cw * 0.5).clamp(0.0, 1.0 - cw) * (src_w as f32);
    let y0 = (crop.center_y - ch * 0.5).clamp(0.0, 1.0 - ch) * (src_h as f32);
    let span_x = cw * (src_w as f32);
    let span_y = ch * (src_h as f32);

    let mut out = vec![0u8; out_len];
    let inv_w = 1.0 / out_w.max(1) as f32;
    let inv_h = 1.0 / out_h.max(1) as f32;

    out.par_chunks_exact_mut(out_w * 4).enumerate().for_each(|(oy, row)| {
        let sy = y0 + (oy as f32 + 0.5) * inv_h * span_y - 0.5;
        for ox in 0..out_w {
            let sx = x0 + (ox as f32 + 0.5) * inv_w * span_x - 0.5;
            let px = sample_rgba8_bilinear(src, src_w, src_h, sx, sy);
            let i = ox * 4;
            row[i] = clamp_u8(px[0]);
            row[i + 1] = clamp_u8(px[1]);
            row[i + 2] = clamp_u8(px[2]);
            row[i + 3] = clamp_u8(px[3]);
        }
    });
    out
}

// ============================================================================
// 3. Timeline Adjustment Layer & Transition Pack
// ============================================================================

/// High-impact GPU/CPU transition shader preset.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TransitionKind {
    WhipPan,
    ZoomBlur,
    LumaMatte,
    FilmBurn,
    GlitchSlice,
    #[default]
    CrossDissolve,
}

impl TransitionKind {
    pub fn from_name(s: &str) -> Option<Self> {
        match s.to_ascii_lowercase().replace(['-', '_', ' '], "").as_str() {
            "whippan" | "whip" => Some(Self::WhipPan),
            "zoomblur" | "zoom" => Some(Self::ZoomBlur),
            "lumamatte" | "luma" => Some(Self::LumaMatte),
            "filmburn" | "burn" | "lightleak" => Some(Self::FilmBurn),
            "glitchslice" | "glitch" => Some(Self::GlitchSlice),
            "crossdissolve" | "dissolve" | "fade" => Some(Self::CrossDissolve),
            _ => None,
        }
    }
}

/// Parameters for [`apply_transition_rgba`].
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TransitionParams {
    pub kind: TransitionKind,
    /// Transition progress in `0.0..=1.0`.
    pub progress: f32,
    /// Direction angle in degrees (used by `WhipPan`).
    pub direction_deg: f32,
    /// Effect intensity in `0.0..=2.0`.
    pub intensity: f32,
    /// Deterministic PRNG seed (used by `GlitchSlice`).
    pub seed: u32,
}

impl Default for TransitionParams {
    fn default() -> Self {
        Self {
            kind: TransitionKind::CrossDissolve,
            progress: 0.5,
            direction_deg: 0.0,
            intensity: 1.0,
            seed: 42,
        }
    }
}

#[derive(Clone, Copy)]
struct TransitionRowCtx {
    w: usize,
    h: usize,
    y: usize,
    p: f32,
    intensity: f32,
    dir_deg: f32,
    seed: u32,
}

/// Render one transition frame blending RGBA8 `frame_a` -> `frame_b` in parallel across rows.
pub fn apply_transition_rgba(
    frame_a: &[u8],
    frame_b: &[u8],
    width: usize,
    height: usize,
    params: &TransitionParams,
) -> Vec<u8> {
    let Some(len) = checked_rgba_len(width, height) else {
        return Vec::new();
    };
    if frame_a.len() < len || frame_b.len() < len {
        return vec![0; len];
    }
    let p = params.progress.clamp(0.0, 1.0);
    let intensity = params.intensity.clamp(0.0, 2.0);
    let mut out = vec![0u8; len];

    out.par_chunks_exact_mut(width * 4).enumerate().for_each(|(y, row)| {
        let ctx = TransitionRowCtx {
            w: width,
            h: height,
            y,
            p,
            intensity,
            dir_deg: params.direction_deg,
            seed: params.seed,
        };
        match params.kind {
            TransitionKind::CrossDissolve => render_row_dissolve(row, frame_a, frame_b, ctx),
            TransitionKind::WhipPan => render_row_whip_pan(row, frame_a, frame_b, ctx),
            TransitionKind::ZoomBlur => render_row_zoom_blur(row, frame_a, frame_b, ctx),
            TransitionKind::LumaMatte => render_row_luma_matte(row, frame_a, frame_b, ctx),
            TransitionKind::FilmBurn => render_row_film_burn(row, frame_a, frame_b, ctx),
            TransitionKind::GlitchSlice => render_row_glitch_slice(row, frame_a, frame_b, ctx),
        }
    });
    out
}

fn render_row_dissolve(row: &mut [u8], a: &[u8], b: &[u8], ctx: TransitionRowCtx) {
    let t = smoothstep(0.0, 1.0, ctx.p);
    let inv = 1.0 - t;
    let base = ctx.y * ctx.w * 4;
    for i in 0..(ctx.w * 4) {
        row[i] = clamp_u8(a[base + i] as f32 * inv + b[base + i] as f32 * t);
    }
}

fn render_row_whip_pan(row: &mut [u8], a: &[u8], b: &[u8], ctx: TransitionRowCtx) {
    let (w, h, y, p, intensity) = (ctx.w, ctx.h, ctx.y, ctx.p, ctx.intensity);
    let ease = smoothstep(0.0, 1.0, p);
    let rad = ctx.dir_deg.to_radians();
    let (dx, dy) = (rad.cos(), rad.sin());
    let bell = (p * std::f32::consts::PI).sin();
    let blur_px = bell * intensity * (w.max(h) as f32) * 0.045;
    let shift_a_x = ease * dx * (w as f32);
    let shift_a_y = ease * dy * (h as f32);
    let shift_b_x = (ease - 1.0) * dx * (w as f32);
    let shift_b_y = (ease - 1.0) * dy * (h as f32);
    let use_b = p >= 0.5;
    let src = if use_b { b } else { a };
    let (sx_off, sy_off) = if use_b { (shift_b_x, shift_b_y) } else { (shift_a_x, shift_a_y) };

    for x in 0..w {
        let mut acc = [0.0f32; 4];
        for tap in -2i32..=2i32 {
            let frac = (tap as f32) * 0.5;
            let sx = x as f32 + sx_off + dx * blur_px * frac;
            let sy = y as f32 + sy_off + dy * blur_px * frac;
            let s = sample_rgba8_bilinear(src, w, h, sx, sy);
            for c in 0..4 {
                acc[c] += s[c];
            }
        }
        let i = x * 4;
        for c in 0..4 {
            row[i + c] = clamp_u8(acc[c] * 0.2);
        }
    }
}

fn render_row_zoom_blur(row: &mut [u8], a: &[u8], b: &[u8], ctx: TransitionRowCtx) {
    let (w, h, y, p, intensity) = (ctx.w, ctx.h, ctx.y, ctx.p, ctx.intensity);
    let cx = w as f32 * 0.5;
    let cy = h as f32 * 0.5;
    let bell = (p * std::f32::consts::PI).sin();
    let mix_b = smoothstep(0.35, 0.65, p);
    let scale_a = 1.0 + p * 0.85 * intensity;
    let scale_b = 1.0 + (1.0 - p) * 0.85 * intensity;
    let blur = bell * 0.14 * intensity;

    for x in 0..w {
        let rx = x as f32 - cx;
        let ry = y as f32 - cy;
        let mut ca = [0.0f32; 4];
        let mut cb = [0.0f32; 4];
        for tap in 0..5 {
            let f = 1.0 - (tap as f32 / 4.0) * blur;
            let sa = sample_rgba8_bilinear(a, w, h, cx + (rx / scale_a) * f, cy + (ry / scale_a) * f);
            let sb = sample_rgba8_bilinear(b, w, h, cx + (rx / scale_b) * f, cy + (ry / scale_b) * f);
            for c in 0..4 {
                ca[c] += sa[c];
                cb[c] += sb[c];
            }
        }
        let i = x * 4;
        for c in 0..4 {
            let v = (ca[c] * 0.2) * (1.0 - mix_b) + (cb[c] * 0.2) * mix_b;
            row[i + c] = clamp_u8(v);
        }
    }
}

fn render_row_luma_matte(row: &mut [u8], a: &[u8], b: &[u8], ctx: TransitionRowCtx) {
    let (w, y, p, intensity) = (ctx.w, ctx.y, ctx.p, ctx.intensity);
    let feather = (0.14 / intensity.max(0.25)).clamp(0.04, 0.35);
    let base = y * w * 4;
    for x in 0..w {
        let i = x * 4;
        let idx = base + i;
        let luma = (0.2126 * a[idx] as f32 + 0.7152 * a[idx + 1] as f32 + 0.0722 * a[idx + 2] as f32) / 255.0;
        let threshold = p * (1.0 + feather) - feather * 0.5;
        let mask = smoothstep(threshold - feather, threshold + feather, 1.0 - luma);
        let t = 1.0 - mask;
        for c in 0..4 {
            row[i + c] = clamp_u8(a[idx + c] as f32 * (1.0 - t) + b[idx + c] as f32 * t);
        }
    }
}

fn render_row_film_burn(row: &mut [u8], a: &[u8], b: &[u8], ctx: TransitionRowCtx) {
    let (w, h, y, p, intensity) = (ctx.w, ctx.h, ctx.y, ctx.p, ctx.intensity);
    let t = smoothstep(0.0, 1.0, p);
    let flash = (p * std::f32::consts::PI).sin().powi(2) * intensity;
    let ny = y as f32 / h.max(1) as f32;
    let base = y * w * 4;

    for x in 0..w {
        let i = x * 4;
        let idx = base + i;
        let nx = x as f32 / w.max(1) as f32;
        // Organic warm light-leak lobe drifting across frame.
        let lobe = ((nx * 3.1 + p * 4.2).sin() * 0.5 + 0.5) * ((ny * 2.4 - p * 2.5).cos() * 0.5 + 0.5);
        let burn = flash * (0.45 + 0.85 * lobe);
        let r = a[idx] as f32 * (1.0 - t) + b[idx] as f32 * t + burn * 235.0;
        let g = a[idx + 1] as f32 * (1.0 - t) + b[idx + 1] as f32 * t + burn * 125.0;
        let bl = a[idx + 2] as f32 * (1.0 - t) + b[idx + 2] as f32 * t + burn * 28.0;
        let al = a[idx + 3] as f32 * (1.0 - t) + b[idx + 3] as f32 * t;
        row[i] = clamp_u8(r);
        row[i + 1] = clamp_u8(g);
        row[i + 2] = clamp_u8(bl);
        row[i + 3] = clamp_u8(al);
    }
}

fn render_row_glitch_slice(row: &mut [u8], a: &[u8], b: &[u8], ctx: TransitionRowCtx) {
    let (w, y, p, intensity, seed) = (ctx.w, ctx.y, ctx.p, ctx.intensity, ctx.seed);
    let bell = (p * std::f32::consts::PI).sin();
    let strip = (y / 12) as u32;
    let h_val = hash_u32(strip.wrapping_mul(73_856_093) ^ seed ^ ((p * 20.0) as u32));
    let jitter = ((h_val & 0xFF) as f32 / 127.5) - 1.0;
    let shift = (jitter * bell * intensity * (w as f32) * 0.08).round() as isize;
    let chroma = (bell * intensity * 9.0).round() as isize;
    let src = if ((h_val >> 8) & 0xFF) as f32 / 255.0 < p { b } else { a };
    let row_base = y * w * 4;
    let wi = w as isize;

    for x in 0..w {
        let xr = (x as isize + shift + chroma).clamp(0, wi - 1) as usize;
        let xg = (x as isize + shift).clamp(0, wi - 1) as usize;
        let xb = (x as isize + shift - chroma).clamp(0, wi - 1) as usize;
        let i = x * 4;
        row[i] = src[row_base + xr * 4];
        row[i + 1] = src[row_base + xg * 4 + 1];
        row[i + 2] = src[row_base + xb * 4 + 2];
        row[i + 3] = src[row_base + xg * 4 + 3];
    }
}

/// Non-destructive Timeline Adjustment Layer specification.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AdjustmentLayerSpec {
    pub id: u64,
    pub name: String,
    pub start_sec: f64,
    pub end_sec: f64,
    pub opacity: f32,
    pub enabled: bool,
    /// Exposure shift in EV (`-4.0..=4.0`).
    pub exposure_ev: f32,
    /// Contrast multiplier (`0.2..=2.5`, 1.0 = neutral).
    pub contrast: f32,
    /// Saturation multiplier (`0.0..=2.5`, 1.0 = neutral).
    pub saturation: f32,
    /// Warm/cool temperature shift (`-1.0..=1.0`).
    pub temperature: f32,
    /// Green/magenta tint shift (`-1.0..=1.0`).
    pub tint: f32,
    /// Radial corner vignette darkening (`0.0..=1.0`).
    pub vignette: f32,
}

impl Default for AdjustmentLayerSpec {
    fn default() -> Self {
        Self {
            id: 1,
            name: "Adjustment Layer".to_string(),
            start_sec: 0.0,
            end_sec: 10.0,
            opacity: 1.0,
            enabled: true,
            exposure_ev: 0.0,
            contrast: 1.0,
            saturation: 1.0,
            temperature: 0.0,
            tint: 0.0,
            vignette: 0.0,
        }
    }
}

/// Ordered stack of non-destructive timeline adjustment layers.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AdjustmentLayerStack {
    pub layers: Vec<AdjustmentLayerSpec>,
}

impl AdjustmentLayerStack {
    pub fn add_layer(&mut self, mut spec: AdjustmentLayerSpec) -> u64 {
        if spec.id == 0 {
            let next = self.layers.iter().map(|l| l.id).max().unwrap_or(0) + 1;
            spec.id = next;
        }
        let id = spec.id;
        self.layers.push(spec);
        id
    }

    pub fn active_at(&self, time_sec: f64) -> Vec<&AdjustmentLayerSpec> {
        self.layers
            .iter()
            .filter(|l| l.enabled && l.opacity > 0.0 && time_sec >= l.start_sec && time_sec <= l.end_sec)
            .collect()
    }
}

/// Apply all active adjustment layers at `time_sec` in one fused rayon pass over an RGBA8 frame.
pub fn apply_adjustment_stack_rgba(
    frame: &mut [u8],
    width: usize,
    height: usize,
    stack: &AdjustmentLayerStack,
    time_sec: f64,
) {
    let active = stack.active_at(time_sec);
    let Some(req) = checked_rgba_len(width, height) else {
        return;
    };
    if active.is_empty() || frame.len() < req {
        return;
    }

    // Fuse active layers into effective grade scalars so we touch each pixel exactly once.
    let mut exp_ev = 0.0f32;
    let mut contrast = 1.0f32;
    let mut sat = 1.0f32;
    let mut temp = 0.0f32;
    let mut tint = 0.0f32;
    let mut vig = 0.0f32;
    for l in &active {
        let op = l.opacity.clamp(0.0, 1.0);
        exp_ev += l.exposure_ev.clamp(-4.0, 4.0) * op;
        contrast *= 1.0 + (l.contrast.clamp(0.2, 2.5) - 1.0) * op;
        sat *= 1.0 + (l.saturation.clamp(0.0, 2.5) - 1.0) * op;
        temp += l.temperature.clamp(-1.0, 1.0) * op;
        tint += l.tint.clamp(-1.0, 1.0) * op;
        vig = (vig + l.vignette.clamp(0.0, 1.0) * op).clamp(0.0, 1.0);
    }

    let gain = 2.0f32.powf(exp_ev);
    let r_wb = (1.0 + temp * 0.16 + tint * 0.05).clamp(0.5, 1.8);
    let g_wb = (1.0 - tint * 0.10).clamp(0.5, 1.8);
    let b_wb = (1.0 - temp * 0.16 + tint * 0.05).clamp(0.5, 1.8);
    let inv_w = 1.0 / width.max(1) as f32;
    let inv_h = 1.0 / height.max(1) as f32;

    frame.par_chunks_exact_mut(width * 4).enumerate().for_each(|(y, row)| {
        let dy = (y as f32 + 0.5) * inv_h - 0.5;
        for x in 0..width {
            let i = x * 4;
            let mut r = (row[i] as f32 / 255.0) * gain * r_wb;
            let mut g = (row[i + 1] as f32 / 255.0) * gain * g_wb;
            let mut b = (row[i + 2] as f32 / 255.0) * gain * b_wb;

            // Contrast around mid-grey 0.5.
            r = (r - 0.5) * contrast + 0.5;
            g = (g - 0.5) * contrast + 0.5;
            b = (b - 0.5) * contrast + 0.5;

            // Saturation.
            let luma = 0.2126 * r + 0.7152 * g + 0.0722 * b;
            r = luma + (r - luma) * sat;
            g = luma + (g - luma) * sat;
            b = luma + (b - luma) * sat;

            if vig > 1e-3 {
                let dx = (x as f32 + 0.5) * inv_w - 0.5;
                let dist2 = (dx * dx + dy * dy) * 2.0;
                let v_mul = (1.0 - vig * dist2.clamp(0.0, 1.0)).clamp(0.15, 1.0);
                r *= v_mul;
                g *= v_mul;
                b *= v_mul;
            }

            row[i] = clamp_u8(r * 255.0);
            row[i + 1] = clamp_u8(g * 255.0);
            row[i + 2] = clamp_u8(b * 255.0);
        }
    });
}

// ============================================================================
// 4. Screen-Recording Polish ("Screen Studio Killer")
// ============================================================================

/// Timestamped cursor sample in normalized recording coordinates (`0.0..=1.0`).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CursorSample {
    pub time_sec: f64,
    pub x_norm: f32,
    pub y_norm: f32,
    pub clicked: bool,
}

/// Multi-stop wallpaper gradient stop.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GradientStop {
    pub position: f32,
    pub rgba: [u8; 4],
}

/// Full configuration for Screen-Recording Polish ("Screen Studio Killer").
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScreenStudioConfig {
    pub output_width: usize,
    pub output_height: usize,
    /// Padding around the rounded screen recording window (`0.0..=0.25`).
    pub padding_ratio: f32,
    pub corner_radius_px: f32,
    pub shadow_radius_px: f32,
    pub shadow_offset_y_px: f32,
    pub shadow_opacity: f32,
    /// Target auto-zoom factor around clicks / cursor focus clusters (e.g. `1.75`).
    pub zoom_scale: f32,
    pub zoom_hold_sec: f64,
    pub spring_stiffness: f32,
    pub click_ripple_duration_sec: f64,
    pub click_ripple_max_radius_px: f32,
    pub click_ripple_rgba: [u8; 4],
    pub wallpaper_angle_deg: f32,
    pub wallpaper_stops: Vec<GradientStop>,
}

impl Default for ScreenStudioConfig {
    fn default() -> Self {
        Self {
            output_width: 1920,
            output_height: 1080,
            padding_ratio: 0.08,
            corner_radius_px: 22.0,
            shadow_radius_px: 28.0,
            shadow_offset_y_px: 14.0,
            shadow_opacity: 0.45,
            zoom_scale: 1.75,
            zoom_hold_sec: 1.2,
            spring_stiffness: 24.0,
            click_ripple_duration_sec: 0.45,
            click_ripple_max_radius_px: 42.0,
            click_ripple_rgba: [99, 179, 255, 220],
            wallpaper_angle_deg: 135.0,
            wallpaper_stops: vec![
                GradientStop { position: 0.0, rgba: [24, 28, 58, 255] },
                GradientStop { position: 0.5, rgba: [68, 42, 118, 255] },
                GradientStop { position: 1.0, rgba: [20, 92, 128, 255] },
            ],
        }
    }
}

/// Spring-damped camera zoom keyframe generated from cursor activity.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScreenZoomKeyframe {
    pub time_sec: f64,
    pub zoom: f32,
    pub focus_x: f32,
    pub focus_y: f32,
}

/// Active expanding click-ripple ring state at a specific timestamp.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClickRippleState {
    pub x_norm: f32,
    pub y_norm: f32,
    pub progress: f32,
    pub radius_px: f32,
    pub alpha: f32,
}

/// Analyzed cursor polish timeline with zoom keyframes and click impulses.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScreenPolishPlan {
    pub keyframes: Vec<ScreenZoomKeyframe>,
    pub clicks: Vec<(f64, f32, f32)>,
}

/// Analyze cursor path & clicks to generate critically-damped auto-zoom keyframes.
pub fn analyze_cursor_for_auto_zoom(samples: &[CursorSample], cfg: &ScreenStudioConfig) -> ScreenPolishPlan {
    if samples.is_empty() {
        return ScreenPolishPlan {
            keyframes: vec![ScreenZoomKeyframe { time_sec: 0.0, zoom: 1.0, focus_x: 0.5, focus_y: 0.5 }],
            clicks: Vec::new(),
        };
    }

    let mut clicks = Vec::new();
    let mut focus_events: Vec<(f64, f32, f32)> = Vec::new();
    let mut dwell_start = samples[0].time_sec;
    let mut dwell_anchor = (samples[0].x_norm, samples[0].y_norm);

    for s in samples {
        let x = s.x_norm.clamp(0.0, 1.0);
        let y = s.y_norm.clamp(0.0, 1.0);
        if s.clicked {
            clicks.push((s.time_sec, x, y));
            focus_events.push((s.time_sec, x, y));
        }
        let dist = (x - dwell_anchor.0).hypot(y - dwell_anchor.1);
        if dist < 0.035 {
            if s.time_sec - dwell_start >= 0.35 {
                focus_events.push((s.time_sec, x, y));
                dwell_start = s.time_sec;
            }
        } else {
            dwell_start = s.time_sec;
            dwell_anchor = (x, y);
        }
    }

    let target_zoom = cfg.zoom_scale.clamp(1.0, 4.0);
    let hold = cfg.zoom_hold_sec.clamp(0.2, 8.0);
    let mut zoom = 1.0f32;
    let mut v_zoom = 0.0f32;
    let mut fx = 0.5f32;
    let mut fy = 0.5f32;
    let mut v_fx = 0.0f32;
    let mut v_fy = 0.0f32;
    let mut keyframes = Vec::with_capacity(samples.len());
    let mut ev_idx = 0usize;

    for (idx, s) in samples.iter().enumerate() {
        let dt = if idx == 0 {
            1.0 / 30.0
        } else {
            if s.time_sec < samples[idx - 1].time_sec {
                ev_idx = 0;
            }
            (s.time_sec - samples[idx - 1].time_sec).clamp(1e-3, 0.25) as f32
        };
        while ev_idx + 1 < focus_events.len() && focus_events[ev_idx + 1].0 <= s.time_sec {
            ev_idx += 1;
        }
        let active_ev = focus_events
            .get(ev_idx)
            .filter(|(t, _, _)| s.time_sec >= *t && s.time_sec <= *t + hold);

        let (tz, tx, ty) = match active_ev {
            Some((_, ex, ey)) => (target_zoom, *ex, *ey),
            None => (1.0, 0.5, 0.5),
        };
        spring_step(&mut zoom, &mut v_zoom, tz, cfg.spring_stiffness, dt);
        spring_step(&mut fx, &mut v_fx, tx, cfg.spring_stiffness, dt);
        spring_step(&mut fy, &mut v_fy, ty, cfg.spring_stiffness, dt);
        zoom = zoom.clamp(1.0, 4.0);
        fx = fx.clamp(0.0, 1.0);
        fy = fy.clamp(0.0, 1.0);

        keyframes.push(ScreenZoomKeyframe { time_sec: s.time_sec, zoom, focus_x: fx, focus_y: fy });
    }

    ScreenPolishPlan { keyframes, clicks }
}

/// Evaluate camera zoom keyframe and active expanding click-ripple rings at `time_sec`.
pub fn sample_screen_polish_at(
    plan: &ScreenPolishPlan,
    time_sec: f64,
    cfg: &ScreenStudioConfig,
) -> (ScreenZoomKeyframe, Vec<ClickRippleState>) {
    let kf = sample_zoom_kf(&plan.keyframes, time_sec);
    let dur = cfg.click_ripple_duration_sec.clamp(0.05, 3.0);
    let max_r = cfg.click_ripple_max_radius_px.clamp(6.0, 200.0);
    let mut ripples = Vec::new();
    for &(ct, cx, cy) in &plan.clicks {
        let age = time_sec - ct;
        if (0.0..=dur).contains(&age) {
            let p = (age / dur) as f32;
            let eased = 1.0 - (1.0 - p) * (1.0 - p);
            ripples.push(ClickRippleState {
                x_norm: cx,
                y_norm: cy,
                progress: p,
                radius_px: 4.0 + eased * max_r,
                alpha: (1.0 - p).powf(1.4),
            });
        }
    }
    (kf, ripples)
}

fn sample_zoom_kf(kfs: &[ScreenZoomKeyframe], time_sec: f64) -> ScreenZoomKeyframe {
    let Some(first) = kfs.first() else {
        return ScreenZoomKeyframe { time_sec, zoom: 1.0, focus_x: 0.5, focus_y: 0.5 };
    };
    if time_sec <= first.time_sec || kfs.len() == 1 {
        return *first;
    }
    if let Some(last) = kfs.last()
        && time_sec >= last.time_sec
    {
        return *last;
    }
    let idx = kfs.partition_point(|k| k.time_sec < time_sec);
    let a = kfs[idx.saturating_sub(1)];
    let b = kfs[idx.min(kfs.len() - 1)];
    let span = (b.time_sec - a.time_sec).max(1e-6);
    let t = ((time_sec - a.time_sec) / span).clamp(0.0, 1.0) as f32;
    ScreenZoomKeyframe {
        time_sec,
        zoom: a.zoom + (b.zoom - a.zoom) * t,
        focus_x: a.focus_x + (b.focus_x - a.focus_x) * t,
        focus_y: a.focus_y + (b.focus_y - a.focus_y) * t,
    }
}

/// Composite a polished Screen-Studio frame in one analytical rayon pass:
/// multi-stop gradient wallpaper + soft drop shadow + rounded zoomed window + click ripples.
pub fn render_screen_studio_frame_rgba(
    src: &[u8],
    src_w: usize,
    src_h: usize,
    kf: &ScreenZoomKeyframe,
    ripples: &[ClickRippleState],
    cfg: &ScreenStudioConfig,
) -> Vec<u8> {
    let out_w = cfg.output_width.max(1);
    let out_h = cfg.output_height.max(1);
    let Some(out_len) = checked_rgba_len(out_w, out_h) else {
        return Vec::new();
    };
    let mut out = vec![0u8; out_len];
    let Some(src_req) = checked_rgba_len(src_w, src_h) else {
        return out;
    };
    if src.len() < src_req {
        return out;
    }

    let pad = cfg.padding_ratio.clamp(0.0, 0.30);
    let win_w = (out_w as f32) * (1.0 - 2.0 * pad);
    let win_h = (out_h as f32) * (1.0 - 2.0 * pad);
    let win_cx = out_w as f32 * 0.5;
    let win_cy = out_h as f32 * 0.5;
    let half_w = win_w * 0.5;
    let half_h = win_h * 0.5;
    let radius = cfg.corner_radius_px.clamp(0.0, half_w.min(half_h));
    let shadow_r = cfg.shadow_radius_px.clamp(1.0, 160.0);
    let shadow_op = cfg.shadow_opacity.clamp(0.0, 0.95);
    let zoom = kf.zoom.clamp(1.0, 4.0);

    // Precompute wallpaper gradient projection vector.
    let rad = cfg.wallpaper_angle_deg.to_radians();
    let (gx, gy) = (rad.cos(), rad.sin());
    let inv_w = 1.0 / out_w as f32;
    let inv_h = 1.0 / out_h as f32;

    // Camera viewport in normalized source coordinates.
    let view_w = 1.0 / zoom;
    let view_h = 1.0 / zoom;
    let view_x0 = (kf.focus_x - view_w * 0.5).clamp(0.0, 1.0 - view_w);
    let view_y0 = (kf.focus_y - view_h * 0.5).clamp(0.0, 1.0 - view_h);
    let win_x0 = win_cx - half_w;
    let win_y0 = win_cy - half_h;
    let inv_win_w = 1.0 / win_w.max(1.0);
    let inv_win_h = 1.0 / win_h.max(1.0);
    let inv_view_w = 1.0 / view_w.max(1e-4);
    let inv_view_h = 1.0 / view_h.max(1e-4);
    let rip_alpha_scale = cfg.click_ripple_rgba[3] as f32 / 255.0;

    // Hoist ripple screen coordinates once outside the parallel row loop.
    let prepared_ripples: Vec<PreparedRipple> = ripples
        .iter()
        .map(|rip| {
            let rx = win_x0 + (rip.x_norm - view_x0) * inv_view_w * win_w;
            let ry = win_y0 + (rip.y_norm - view_y0) * inv_view_h * win_h;
            PreparedRipple {
                rx,
                ry,
                radius: rip.radius_px,
                outer_r: rip.radius_px + 3.5,
                alpha_base: rip.alpha * rip_alpha_scale,
            }
        })
        .collect();

    out.par_chunks_exact_mut(out_w * 4).enumerate().for_each(|(y, row)| {
        let yf = y as f32 + 0.5;
        let ny = yf * inv_h - 0.5;
        let wv = ((yf - win_y0) * inv_win_h).clamp(0.0, 1.0);
        let sv = (view_y0 + wv * view_h) * (src_h as f32) - 0.5;

        for x in 0..out_w {
            let xf = x as f32 + 0.5;
            // Test window rounded-rect SDF first: ~70% of 1080p pixels are fully inside the window
            // (`cov >= 0.999`) and skip wallpaper gradient + shadow SDF + exp() completely.
            let sdf = rounded_box_sdf(xf - win_cx, yf - win_cy, half_w, half_h, radius);
            let cov = (0.5 - sdf).clamp(0.0, 1.0);

            let mut px = if cov >= 0.999 {
                let wu = ((xf - win_x0) * inv_win_w).clamp(0.0, 1.0);
                let su = (view_x0 + wu * view_w) * (src_w as f32) - 0.5;
                sample_rgba8_bilinear(src, src_w, src_h, su, sv)
            } else {
                let nx = xf * inv_w - 0.5;
                let grad_t = (nx * gx + ny * gy + 0.5).clamp(0.0, 1.0);
                let mut bg = eval_gradient(&cfg.wallpaper_stops, grad_t);

                // Analytical soft Gaussian drop shadow around rounded window rectangle.
                let sh_sdf = rounded_box_sdf(xf - win_cx, yf - (win_cy + cfg.shadow_offset_y_px), half_w, half_h, radius);
                if sh_sdf < shadow_r * 2.2 {
                    let norm = sh_sdf.max(0.0) / shadow_r;
                    let sh_alpha = (-norm * norm * 2.2).exp() * shadow_op;
                    let inv_s = 1.0 - sh_alpha;
                    bg[0] *= inv_s;
                    bg[1] *= inv_s;
                    bg[2] *= inv_s;
                }
                if cov > 0.002 {
                    let wu = ((xf - win_x0) * inv_win_w).clamp(0.0, 1.0);
                    let su = (view_x0 + wu * view_w) * (src_w as f32) - 0.5;
                    let sp = sample_rgba8_bilinear(src, src_w, src_h, su, sv);
                    let inv_c = 1.0 - cov;
                    bg[0] = sp[0] * cov + bg[0] * inv_c;
                    bg[1] = sp[1] * cov + bg[1] * inv_c;
                    bg[2] = sp[2] * cov + bg[2] * inv_c;
                }
                bg
            };

            if cov > 0.002 && !prepared_ripples.is_empty() {
                apply_ripples_pixel(&mut px, xf, yf, cov, &prepared_ripples, cfg.click_ripple_rgba);
            }

            let i = x * 4;
            row[i] = clamp_u8(px[0]);
            row[i + 1] = clamp_u8(px[1]);
            row[i + 2] = clamp_u8(px[2]);
            row[i + 3] = 255;
        }
    });
    out
}

#[derive(Clone, Copy)]
struct PreparedRipple {
    rx: f32,
    ry: f32,
    radius: f32,
    outer_r: f32,
    alpha_base: f32,
}

#[inline]
fn apply_ripples_pixel(
    px: &mut [f32; 4],
    xf: f32,
    yf: f32,
    cov: f32,
    ripples: &[PreparedRipple],
    rgba: [u8; 4],
) {
    for rip in ripples {
        let dx = xf - rip.rx;
        let dy = yf - rip.ry;
        if dx.abs() > rip.outer_r || dy.abs() > rip.outer_r {
            continue;
        }
        let ring_dist = (dx.hypot(dy) - rip.radius).abs();
        if ring_dist < 3.5 {
            let ring_a = ((3.5 - ring_dist) / 3.5) * rip.alpha_base * cov;
            let inv_r = 1.0 - ring_a;
            px[0] = rgba[0] as f32 * ring_a + px[0] * inv_r;
            px[1] = rgba[1] as f32 * ring_a + px[1] * inv_r;
            px[2] = rgba[2] as f32 * ring_a + px[2] * inv_r;
        }
    }
}

#[inline]
fn rounded_box_sdf(px: f32, py: f32, hx: f32, hy: f32, r: f32) -> f32 {
    let qx = px.abs() - (hx - r);
    let qy = py.abs() - (hy - r);
    qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - r
}

fn eval_gradient(stops: &[GradientStop], t: f32) -> [f32; 4] {
    if stops.is_empty() {
        return [24.0, 28.0, 44.0, 255.0];
    }
    if stops.len() == 1 || t <= stops[0].position {
        let c = stops[0].rgba;
        return [c[0] as f32, c[1] as f32, c[2] as f32, c[3] as f32];
    }
    for win in stops.windows(2) {
        let (a, b) = (win[0], win[1]);
        if t <= b.position {
            let span = (b.position - a.position).max(1e-5);
            let f = ((t - a.position) / span).clamp(0.0, 1.0);
            return [
                a.rgba[0] as f32 + (b.rgba[0] as f32 - a.rgba[0] as f32) * f,
                a.rgba[1] as f32 + (b.rgba[1] as f32 - a.rgba[1] as f32) * f,
                a.rgba[2] as f32 + (b.rgba[2] as f32 - a.rgba[2] as f32) * f,
                255.0,
            ];
        }
    }
    let last = stops[stops.len() - 1].rgba;
    [last[0] as f32, last[1] as f32, last[2] as f32, 255.0]
}

// ============================================================================
// Unit & Weak-Laptop 1080p Stress Tests
// ============================================================================

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use super::{
        AdjustmentLayerSpec, AdjustmentLayerStack, AspectPreset, AutoReframeConfig, CaptionWord,
        CursorSample, KineticCaptionConfig, KineticCaptionStyle, ScreenStudioConfig, TransitionKind,
        TransitionParams, analyze_cursor_for_auto_zoom, apply_adjustment_stack_rgba,
        apply_transition_rgba, compute_auto_reframe_track, layout_kinetic_caption,
        rasterize_kinetic_caption_rgba, render_reframed_rgba, render_screen_studio_frame_rgba,
        sample_reframe_at, sample_screen_polish_at,
    };

    fn solid_rgba(w: usize, h: usize, rgba: [u8; 4]) -> Vec<u8> {
        let mut v = vec![0u8; w * h * 4];
        for px in v.chunks_exact_mut(4) {
            px.copy_from_slice(&rgba);
        }
        v
    }

    #[test]
    fn kinetic_captions_layout_clamps_to_9_16_safe_zone_and_rasterizes() {
        let words = vec![
            CaptionWord { text: "BUILD".into(), start_sec: 0.0, end_sec: 0.4, emphasis: false },
            CaptionWord { text: "FAST".into(), start_sec: 0.4, end_sec: 0.9, emphasis: true },
            CaptionWord { text: "VIDEOS".into(), start_sec: 0.9, end_sec: 1.4, emphasis: false },
        ];
        let cfg = KineticCaptionConfig { style: KineticCaptionStyle::HormoziPop, safe_zone_9_16: true, ..Default::default() };
        let layout = layout_kinetic_caption(&words, 0.55, 1080, 1920, &cfg);
        assert_eq!(layout.boxes.len(), 3);
        assert!(layout.boxes[1].is_active);
        assert!(layout.boxes[1].scale > 1.0);

        // Verify strict 9:16 safe-zone containment.
        let [sx, sy, sw, sh] = layout.safe_rect;
        for b in &layout.boxes {
            assert!(b.x >= sx - 1.0 && b.x + b.width <= sx + sw + 1.0);
            assert!(b.y >= sy - 1.0 && b.y + b.height <= sy + sh + 1.0);
        }

        let mut frame = solid_rgba(540, 960, [20, 20, 24, 255]);
        let small_layout = layout_kinetic_caption(&words, 0.55, 540, 960, &cfg);
        rasterize_kinetic_caption_rgba(&mut frame, 540, 960, &small_layout, &cfg);
        let lit_pixels = frame.chunks_exact(4).filter(|p| p[0] > 200 && p[1] > 180).count();
        assert!(lit_pixels > 100, "expected visible caption glyphs, got {lit_pixels}");
    }

    #[test]
    fn auto_reframe_tracks_moving_subject_from_16_9_to_9_16() {
        let (w, h) = (320, 180);
        let mut frames = Vec::new();
        for f in 0..16 {
            let mut img = solid_rgba(w, h, [18, 22, 28, 255]);
            // Bright moving subject sweeping from left to right.
            let cx = 60 + f * 12;
            let cy = 90;
            for y in (cy - 20)..(cy + 20) {
                for x in (cx - 16)..(cx + 16) {
                    let i = (y * w + x) * 4;
                    img[i] = 240;
                    img[i + 1] = 175;
                    img[i + 2] = 135;
                }
            }
            frames.push(img);
        }
        let refs: Vec<&[u8]> = frames.iter().map(Vec::as_slice).collect();
        let cfg = AutoReframeConfig { target_aspect: AspectPreset::Portrait9x16, ..Default::default() };
        let track = compute_auto_reframe_track(&refs, w, h, 30.0, &cfg);
        assert_eq!(track.keyframes.len(), 16);
        let first_x = track.keyframes[0].center_x;
        let last_x = track.keyframes[15].center_x;
        assert!(last_x > first_x + 0.12, "expected rightward pan: {first_x:.3} -> {last_x:.3}");

        let mid = sample_reframe_at(&track, 0.25);
        let reframed = render_reframed_rgba(&frames[8], w, h, &mid, 108, 192);
        assert_eq!(reframed.len(), 108 * 192 * 4);
    }

    #[test]
    fn transitions_and_adjustment_layers_execute_cleanly() {
        let (w, h) = (320, 180);
        let a = solid_rgba(w, h, [30, 80, 210, 255]);
        let b = solid_rgba(w, h, [220, 90, 40, 255]);
        for kind in [
            TransitionKind::WhipPan,
            TransitionKind::ZoomBlur,
            TransitionKind::LumaMatte,
            TransitionKind::FilmBurn,
            TransitionKind::GlitchSlice,
            TransitionKind::CrossDissolve,
        ] {
            let out = apply_transition_rgba(&a, &b, w, h, &TransitionParams { kind, progress: 0.5, ..Default::default() });
            assert_eq!(out.len(), w * h * 4);
        }

        let mut stack = AdjustmentLayerStack::default();
        stack.add_layer(AdjustmentLayerSpec {
            exposure_ev: 1.0,
            contrast: 1.15,
            saturation: 1.2,
            temperature: 0.25,
            vignette: 0.35,
            ..Default::default()
        });
        let mut frame = solid_rgba(w, h, [80, 80, 80, 255]);
        apply_adjustment_stack_rgba(&mut frame, w, h, &stack, 2.0);
        let center_idx = ((h / 2) * w + (w / 2)) * 4;
        assert!(frame[center_idx] > 140, "expected brightened warm center, got {}", frame[center_idx]);
    }

    #[test]
    fn screen_studio_auto_zoom_and_1080p_stress_timing() {
        let cfg = ScreenStudioConfig::default();
        let samples = vec![
            CursorSample { time_sec: 0.0, x_norm: 0.2, y_norm: 0.2, clicked: false },
            CursorSample { time_sec: 0.5, x_norm: 0.72, y_norm: 0.35, clicked: true },
            CursorSample { time_sec: 0.7, x_norm: 0.72, y_norm: 0.35, clicked: false },
            CursorSample { time_sec: 1.0, x_norm: 0.72, y_norm: 0.35, clicked: false },
            CursorSample { time_sec: 2.5, x_norm: 0.5, y_norm: 0.5, clicked: false },
        ];
        let plan = analyze_cursor_for_auto_zoom(&samples, &cfg);
        let (kf_click, ripples) = sample_screen_polish_at(&plan, 0.75, &cfg);
        assert!(kf_click.zoom > 1.15, "expected zoom-in after click, got {:.2}", kf_click.zoom);
        assert_eq!(ripples.len(), 1);

        // 1080p weak-laptop stress timing check for both transition and Screen Studio composite.
        let (w, h) = (1920, 1080);
        let frame_a = solid_rgba(w, h, [40, 120, 200, 255]);
        let frame_b = solid_rgba(w, h, [200, 80, 50, 255]);

        let t0 = Instant::now();
        let tr_out = apply_transition_rgba(
            &frame_a,
            &frame_b,
            w,
            h,
            &TransitionParams { kind: TransitionKind::FilmBurn, progress: 0.5, ..Default::default() },
        );
        let tr_ms = t0.elapsed().as_secs_f64() * 1000.0;
        assert_eq!(tr_out.len(), w * h * 4);
        assert!(tr_ms < 2_000.0, "1080p FilmBurn transition took {tr_ms:.1} ms");

        let t1 = Instant::now();
        let ss_out = render_screen_studio_frame_rgba(&frame_a, w, h, &kf_click, &ripples, &cfg);
        let ss_ms = t1.elapsed().as_secs_f64() * 1000.0;
        assert_eq!(ss_out.len(), w * h * 4);
        assert!(ss_ms < 3_000.0, "1080p Screen Studio frame took {ss_ms:.1} ms");
    }
}
