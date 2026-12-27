//! Creation timelapse recorder and eased split-screen before/after wipe renderer.
//!
//! Uses progressive decimation so multi-hour editing sessions remain compact in RAM
//! while preserving evenly spaced keyframes from the opening frame to the final cut.

use crate::{CraftError, RgbaFrame};
use serde::{Deserialize, Serialize};

/// Target accelerated replay duration for a creation timelapse export.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum TimelapseDuration {
    /// Crisp 15-second reel recap.
    S15,
    /// Balanced 30-second studio recap.
    #[default]
    S30,
    /// Extended 60-second documentary recap.
    S60,
}

impl TimelapseDuration {
    /// Duration in whole seconds.
    pub const fn seconds(self) -> u32 {
        match self {
            Self::S15 => 15,
            Self::S30 => 30,
            Self::S60 => 60,
        }
    }

    /// Total output frame count for the requested frame rate.
    pub fn frame_count(self, fps: u32) -> usize {
        self.seconds().saturating_mul(fps.max(1)) as usize
    }
}

/// Memory and sampling configuration for [`CreationTimelapseRecorder`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct TimelapseConfig {
    /// Hard cap on retained keyframes before decimation doubles the sampling stride.
    pub max_keyframes: usize,
    /// Stored thumbnail width in pixels.
    pub thumb_width: u32,
    /// Stored thumbnail height in pixels.
    pub thumb_height: u32,
    /// Initial minimum spacing between accepted snapshots in milliseconds.
    pub base_interval_ms: u64,
}

impl Default for TimelapseConfig {
    fn default() -> Self {
        Self {
            max_keyframes: 64,
            thumb_width: 240,
            thumb_height: 135,
            base_interval_ms: 2_000,
        }
    }
}

/// A single decimated keyframe captured during an editing session.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TimelapseSnapshot {
    pub timestamp_ms: u64,
    pub label: String,
    pub frame: RgbaFrame,
}

/// Container/format target for [`CreationTimelapseRecorder::build_process_reel`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TimelapseExportFormat {
    #[default]
    Mp4H264,
    WebmVp9,
    AnimatedWebp,
    ImageSequencePng,
}

impl TimelapseExportFormat {
    /// Complete ordered list of all supported process timelapse export formats.
    pub const ALL: [Self; 4] = [
        Self::Mp4H264,
        Self::WebmVp9,
        Self::AnimatedWebp,
        Self::ImageSequencePng,
    ];

    /// Canonical file extension (without leading dot).
    pub const fn extension(self) -> &'static str {
        match self {
            Self::Mp4H264 => "mp4",
            Self::WebmVp9 => "webm",
            Self::AnimatedWebp => "webp",
            Self::ImageSequencePng => "png",
        }
    }

    /// Standard MIME content type for this export format.
    pub const fn mime_type(self) -> &'static str {
        match self {
            Self::Mp4H264 => "video/mp4",
            Self::WebmVp9 => "video/webm",
            Self::AnimatedWebp => "image/webp",
            Self::ImageSequencePng => "image/png",
        }
    }

    /// Human-readable format label.
    pub const fn label(self) -> &'static str {
        match self {
            Self::Mp4H264 => "MP4 (H.264)",
            Self::WebmVp9 => "WebM (VP9)",
            Self::AnimatedWebp => "Animated WebP",
            Self::ImageSequencePng => "PNG Sequence",
        }
    }

    /// Heuristic encoded bits per pixel per frame for size estimation.
    pub const fn bits_per_pixel_frame(self) -> f64 {
        match self {
            Self::Mp4H264 => 0.14,
            Self::WebmVp9 => 0.11,
            Self::AnimatedWebp => 0.24,
            Self::ImageSequencePng => 3.20,
        }
    }
}

/// Deterministic export plan produced by [`CreationTimelapseRecorder::build_process_reel`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TimelapseExportManifest {
    pub title: String,
    pub format: TimelapseExportFormat,
    pub fps: u32,
    pub duration_secs: u32,
    pub frame_count: usize,
    pub width: u32,
    pub height: u32,
    pub source_keyframes: usize,
    pub eased_source_indices: Vec<usize>,
    pub y4m_header: String,
    pub estimated_bytes: usize,
}

/// Lightweight ring-decimating recorder bounded for multi-hour sessions.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CreationTimelapseRecorder {
    config: TimelapseConfig,
    snapshots: Vec<TimelapseSnapshot>,
    decimation_factor: u64,
}

impl Default for CreationTimelapseRecorder {
    fn default() -> Self {
        Self::new(TimelapseConfig::default())
    }
}

impl CreationTimelapseRecorder {
    /// Construct a new recorder using the supplied configuration.
    pub fn new(config: TimelapseConfig) -> Self {
        let clamped = TimelapseConfig {
            max_keyframes: config.max_keyframes.max(4),
            thumb_width: config.thumb_width.max(1),
            thumb_height: config.thumb_height.max(1),
            base_interval_ms: config.base_interval_ms,
        };
        Self {
            config: clamped,
            snapshots: Vec::new(),
            decimation_factor: 1,
        }
    }

    /// Attempt to record a snapshot. Returns `Ok(true)` if retained or `Ok(false)` if skipped
    /// by the current decimation interval.
    pub fn record(
        &mut self,
        timestamp_ms: u64,
        label: impl Into<String>,
        frame: &RgbaFrame,
    ) -> Result<bool, CraftError> {
        let min_interval = self
            .config
            .base_interval_ms
            .saturating_mul(self.decimation_factor);
        if let Some(last) = self.snapshots.last()
            && timestamp_ms >= last.timestamp_ms
            && timestamp_ms.saturating_sub(last.timestamp_ms) < min_interval
        {
            return Ok(false);
        }
        let thumb = if frame.width == self.config.thumb_width
            && frame.height == self.config.thumb_height
        {
            frame.clone()
        } else {
            frame.resize_nearest(self.config.thumb_width, self.config.thumb_height)?
        };
        if self.snapshots.len() >= self.config.max_keyframes {
            self.decimate_in_place();
        }
        self.snapshots.push(TimelapseSnapshot {
            timestamp_ms,
            label: label.into(),
            frame: thumb,
        });
        Ok(true)
    }

    /// Drop every odd interior snapshot while keeping the first and last frames intact.
    fn decimate_in_place(&mut self) {
        if self.snapshots.len() < 4 {
            return;
        }
        let last_idx = self.snapshots.len() - 1;
        let mut kept = Vec::with_capacity(self.snapshots.len() / 2 + 2);
        for (idx, snap) in self.snapshots.drain(..).enumerate() {
            if idx == 0 || idx == last_idx || idx % 2 == 0 {
                kept.push(snap);
            }
        }
        self.snapshots = kept;
        self.decimation_factor = self.decimation_factor.saturating_mul(2);
    }

    /// Number of retained keyframes.
    pub fn len(&self) -> usize {
        self.snapshots.len()
    }

    /// True when no keyframes have been captured.
    pub fn is_empty(&self) -> bool {
        self.snapshots.is_empty()
    }

    /// True when enough keyframes exist to render a meaningful replay.
    pub fn has_timelapse(&self) -> bool {
        self.snapshots.len() >= 2
    }

    /// Current stride multiplier applied to `base_interval_ms`.
    pub fn decimation_factor(&self) -> u64 {
        self.decimation_factor
    }

    /// Borrow all retained keyframes in chronological order.
    pub fn snapshots(&self) -> &[TimelapseSnapshot] {
        &self.snapshots
    }

    /// Approximate pixel buffer memory usage in bytes.
    pub fn memory_bytes(&self) -> usize {
        self.snapshots.iter().map(|s| s.frame.pixels.len()).sum()
    }

    /// Clear all captured snapshots and reset decimation.
    pub fn clear(&mut self) {
        self.snapshots.clear();
        self.decimation_factor = 1;
    }

    /// Build a cubic-eased process timelapse export manifest across all recorded snapshots.
    pub fn build_process_reel(
        &self,
        duration: TimelapseDuration,
        fps: u32,
        format: TimelapseExportFormat,
        title: &str,
    ) -> Result<TimelapseExportManifest, CraftError> {
        let Some(first) = self.snapshots.first() else {
            return Err(CraftError::EmptyRecording {
                context: "process reel export",
            });
        };
        let safe_fps = fps.clamp(1, 120);
        let duration_secs = duration.seconds();
        let frame_count = duration.frame_count(safe_fps).max(1);
        let width = first.frame.width.max(1);
        let height = first.frame.height.max(1);
        let source_keyframes = self.snapshots.len();
        let max_src_idx = source_keyframes.saturating_sub(1);

        let mut eased_source_indices = Vec::with_capacity(frame_count);
        for i in 0..frame_count {
            let u = if frame_count <= 1 {
                1.0
            } else {
                i as f32 / (frame_count - 1) as f32
            };
            let eased = ease_in_out_cubic(u);
            let idx = (eased * (max_src_idx as f32)).round() as usize;
            eased_source_indices.push(idx.min(max_src_idx));
        }

        let clean_title = {
            let trimmed = title.trim();
            if trimmed.is_empty() {
                "CoCut Process Reel".to_string()
            } else {
                trimmed.to_string()
            }
        };
        let y4m_header = format!("YUV4MPEG2 W{width} H{height} F{safe_fps}:1 Ip A1:1 C420mpeg2\n");
        let pixels_total = (width as f64) * (height as f64) * (frame_count as f64);
        let est = ((pixels_total * format.bits_per_pixel_frame()) / 8.0).ceil() as usize;
        let estimated_bytes = est.max(128);

        Ok(TimelapseExportManifest {
            title: clean_title,
            format,
            fps: safe_fps,
            duration_secs,
            frame_count,
            width,
            height,
            source_keyframes,
            eased_source_indices,
            y4m_header,
            estimated_bytes,
        })
    }
}

/// Styling parameters for [`render_before_after_wipe`].
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct WipeStyle {
    /// Core divider line color (default cobalt).
    pub divider_color: [u8; 4],
    /// Outer contrast hairline color (default obsidian).
    pub edge_color: [u8; 4],
    /// Total divider width in pixels (default 2 px).
    pub divider_width_px: u32,
    /// Output frame rate (default 60 fps).
    pub fps: u32,
    /// Full left-to-right-and-return cycle duration in seconds.
    pub duration_secs: f32,
}

impl Default for WipeStyle {
    fn default() -> Self {
        Self {
            divider_color: [0x3B, 0x82, 0xF6, 0xFF],
            edge_color: [0x0F, 0x11, 0x16, 0xFF],
            divider_width_px: 2,
            fps: 60,
            duration_secs: 3.0,
        }
    }
}

/// Render an accelerated creation timelapse with smooth cross-frame interpolation
/// and a subtle corner progress bar.
pub fn render_timelapse_sequence(
    recorder: &CreationTimelapseRecorder,
    duration: TimelapseDuration,
    fps: u32,
) -> Result<Vec<RgbaFrame>, CraftError> {
    let snaps = recorder.snapshots();
    if snaps.is_empty() {
        return Err(CraftError::EmptyRecording {
            context: "timelapse replay",
        });
    }
    let out_count = duration.frame_count(fps).max(1);
    let mut frames = Vec::with_capacity(out_count);
    if snaps.len() == 1 {
        for i in 0..out_count {
            let mut f = snaps[0].frame.clone();
            let progress = if out_count <= 1 {
                1.0
            } else {
                i as f32 / (out_count - 1) as f32
            };
            draw_corner_progress_bar(&mut f, progress);
            frames.push(f);
        }
        return Ok(frames);
    }

    let seg_count = (snaps.len() - 1) as f32;
    for i in 0..out_count {
        let progress = if out_count <= 1 {
            1.0
        } else {
            i as f32 / (out_count - 1) as f32
        };
        let pos = progress * seg_count;
        let idx_a = (pos.floor() as usize).min(snaps.len() - 2);
        let idx_b = idx_a + 1;
        let frac = smoothstep(pos - idx_a as f32);
        let mut blended = blend_frames(&snaps[idx_a].frame, &snaps[idx_b].frame, frac)?;
        draw_corner_progress_bar(&mut blended, progress);
        frames.push(blended);
    }
    Ok(frames)
}

/// Render an eased left-to-right-and-return split-screen wipe comparing `before` and `after`.
pub fn render_before_after_wipe(
    before: &RgbaFrame,
    after: &RgbaFrame,
    style: &WipeStyle,
) -> Result<Vec<RgbaFrame>, CraftError> {
    before.ensure_same_size(after)?;
    let fps = style.fps.max(1) as f32;
    let secs = if style.duration_secs.is_finite() {
        style.duration_secs.max(0.25)
    } else {
        3.0
    };
    let total_frames = ((fps * secs).round() as usize).max(2);
    let mut frames = Vec::with_capacity(total_frames);
    let w = before.width;
    let div_w = style.divider_width_px.max(1);

    for i in 0..total_frames {
        let u = i as f32 / (total_frames - 1) as f32;
        let tri = if u <= 0.5 { u * 2.0 } else { (1.0 - u) * 2.0 };
        let eased = ease_in_out_cubic(tri);
        let split_x = ((eased * w as f32).round() as u32).min(w);
        let mut out = compose_wipe_frame(before, after, split_x)?;
        draw_divider_line(&mut out, split_x, div_w, style);
        frames.push(out);
    }
    Ok(frames)
}

fn compose_wipe_frame(
    before: &RgbaFrame,
    after: &RgbaFrame,
    split_x: u32,
) -> Result<RgbaFrame, CraftError> {
    let w = before.width as usize;
    let h = before.height as usize;
    let split = (split_x as usize).min(w);
    let mut pixels = vec![0u8; before.pixels.len()];
    for y in 0..h {
        let row_start = y * w * 4;
        let split_byte = row_start + split * 4;
        let row_end = row_start + w * 4;
        pixels[row_start..split_byte].copy_from_slice(&after.pixels[row_start..split_byte]);
        pixels[split_byte..row_end].copy_from_slice(&before.pixels[split_byte..row_end]);
    }
    RgbaFrame::from_raw(before.width, before.height, pixels)
}

fn draw_divider_line(frame: &mut RgbaFrame, split_x: u32, div_w: u32, style: &WipeStyle) {
    let half = div_w / 2;
    let start = split_x.saturating_sub(half);
    let end = start.saturating_add(div_w).min(frame.width);
    for x in start..end {
        // Alternate obsidian edge and cobalt core for crisp 2px contrast.
        let color = if div_w >= 2 && x == start {
            style.edge_color
        } else {
            style.divider_color
        };
        for y in 0..frame.height {
            frame.set_pixel(x, y, color);
        }
    }
}

fn blend_frames(a: &RgbaFrame, b: &RgbaFrame, t: f32) -> Result<RgbaFrame, CraftError> {
    a.ensure_same_size(b)?;
    let inv = 1.0 - t;
    let mut pixels = Vec::with_capacity(a.pixels.len());
    for (&pa, &pb) in a.pixels.iter().zip(b.pixels.iter()) {
        let v = (f32::from(pa) * inv + f32::from(pb) * t)
            .round()
            .clamp(0.0, 255.0) as u8;
        pixels.push(v);
    }
    RgbaFrame::from_raw(a.width, a.height, pixels)
}

fn draw_corner_progress_bar(frame: &mut RgbaFrame, progress: f32) {
    let w = frame.width;
    let h = frame.height;
    if w < 12 || h < 8 {
        return;
    }
    let margin = (w / 48).clamp(2, 12);
    let bar_w = (w / 5).clamp(8, 180);
    let bar_h = (h / 90).clamp(2, 4);
    let x0 = w.saturating_sub(margin + bar_w);
    let y0 = h.saturating_sub(margin + bar_h);
    let fill_w = (bar_w as f32 * progress.clamp(0.0, 1.0)).round() as u32;
    let track = [0x14, 0x18, 0x20, 0xFF];
    let fill = [0x3B, 0x82, 0xF6, 0xFF];
    for dy in 0..bar_h {
        for dx in 0..bar_w {
            let color = if dx < fill_w { fill } else { track };
            frame.set_pixel(x0 + dx, y0 + dy, color);
        }
    }
}

#[inline]
fn smoothstep(t: f32) -> f32 {
    let x = t.clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

#[inline]
fn ease_in_out_cubic(t: f32) -> f32 {
    let x = t.clamp(0.0, 1.0);
    if x < 0.5 {
        4.0 * x * x * x
    } else {
        1.0 - (-2.0 * x + 2.0).powi(3) * 0.5
    }
}

#[cfg(test)]
mod tests {
    use crate::RgbaFrame;
    use crate::timelapse::{
        CreationTimelapseRecorder, TimelapseConfig, TimelapseDuration, TimelapseExportFormat,
        WipeStyle, render_before_after_wipe, render_timelapse_sequence,
    };

    #[test]
    fn recorder_decimates_to_stay_bounded() {
        let mut rec = CreationTimelapseRecorder::new(TimelapseConfig {
            max_keyframes: 6,
            thumb_width: 8,
            thumb_height: 4,
            base_interval_ms: 100,
        });
        let frame = RgbaFrame::filled(16, 8, [100, 120, 140, 255]).ok();
        assert!(frame.is_some());
        if let Some(ref f) = frame {
            for i in 0..40u64 {
                let res = rec.record(i * 1_000, format!("step-{i}"), f);
                assert!(res.is_ok());
            }
        }
        assert!(rec.len() <= 6);
        assert!(rec.decimation_factor() >= 2);
        assert!(rec.has_timelapse());
    }

    #[test]
    fn timelapse_sequence_interpolates_and_draws_progress() {
        let mut rec = CreationTimelapseRecorder::new(TimelapseConfig {
            max_keyframes: 8,
            thumb_width: 24,
            thumb_height: 16,
            base_interval_ms: 0,
        });
        if let (Ok(a), Ok(b)) = (
            RgbaFrame::filled(24, 16, [0, 0, 0, 255]),
            RgbaFrame::filled(24, 16, [200, 200, 200, 255]),
        ) {
            assert!(rec.record(0, "start", &a).is_ok());
            assert!(rec.record(1000, "end", &b).is_ok());
        }
        let seq = render_timelapse_sequence(&rec, TimelapseDuration::S15, 2);
        assert!(seq.is_ok());
        if let Ok(frames) = seq {
            assert_eq!(frames.len(), 30);
            let first = frames[0].pixel(0, 0);
            let last = frames[29].pixel(0, 0);
            assert_eq!(first, Some([0, 0, 0, 255]));
            assert_eq!(last, Some([200, 200, 200, 255]));
        }
    }

    #[test]
    fn before_after_wipe_sweeps_out_and_returns() {
        let before = RgbaFrame::filled(20, 10, [10, 10, 10, 255]);
        let after = RgbaFrame::filled(20, 10, [240, 240, 240, 255]);
        if let (Ok(b), Ok(a)) = (before, after) {
            let style = WipeStyle {
                fps: 10,
                duration_secs: 1.0,
                ..WipeStyle::default()
            };
            let frames = render_before_after_wipe(&b, &a, &style);
            assert!(frames.is_ok());
            if let Ok(list) = frames {
                assert_eq!(list.len(), 10);
                // Midpoint frame shows mostly `after` pixels on the left side.
                assert_eq!(list[4].pixel(0, 0), Some([240, 240, 240, 255]));
                // Final frame returns to `before`.
                assert_eq!(list[9].pixel(15, 5), Some([10, 10, 10, 255]));
            }
        }
    }

    #[test]
    fn process_reel_manifest_supports_all_four_formats_and_eased_sampling() {
        let empty = CreationTimelapseRecorder::default();
        assert!(
            empty
                .build_process_reel(
                    TimelapseDuration::S15,
                    30,
                    TimelapseExportFormat::Mp4H264,
                    "Empty"
                )
                .is_err()
        );

        let mut rec = CreationTimelapseRecorder::new(TimelapseConfig {
            max_keyframes: 16,
            thumb_width: 32,
            thumb_height: 18,
            base_interval_ms: 0,
        });
        for i in 0..5u64 {
            let v = (i * 50) as u8;
            if let Ok(f) = RgbaFrame::filled(32, 18, [v, v, v, 255]) {
                assert!(rec.record(i * 1000, format!("k{i}"), &f).is_ok());
            }
        }

        let mut prev_est = 0usize;
        for fmt in TimelapseExportFormat::ALL {
            let manifest = rec.build_process_reel(TimelapseDuration::S15, 24, fmt, "Build Log");
            assert!(manifest.is_ok());
            if let Ok(m) = manifest {
                assert_eq!(m.format, fmt);
                assert_eq!(m.frame_count, 360);
                assert_eq!(m.source_keyframes, 5);
                assert_eq!(m.eased_source_indices.len(), 360);
                assert_eq!(m.eased_source_indices[0], 0);
                assert_eq!(m.eased_source_indices[359], 4);
                assert!(m.y4m_header.starts_with("YUV4MPEG2 W32 H18 F24:1"));
                assert!(m.estimated_bytes >= 128);
                // Ensure monotonic non-decreasing cubic sampling.
                for w in m.eased_source_indices.windows(2) {
                    assert!(w[1] >= w[0]);
                }
                if fmt == TimelapseExportFormat::ImageSequencePng {
                    assert!(m.estimated_bytes > prev_est);
                }
                prev_est = m.estimated_bytes.max(prev_est);
            }
        }
    }
}
