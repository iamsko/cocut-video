//! CoCut Studio Craft toolkit.
//!
//! Pure-Rust, zero-asset modules powering tactile interface sound design,
//! creation timelapses, before/after wipes, virtual cinema cameras, studio
//! relighting, project health checks, starter templates, wrap-up summaries,
//! and multi-studio creative superpowers.

#![forbid(unsafe_code)]

pub mod autonomous_cut_loop;
pub mod cinema_camera;
pub mod copy_ninja;
pub mod ghost_cloak;
pub mod health_check;
pub mod lighting_desk;
pub mod multi_format_redirector;
pub mod superpowers;
pub mod tactile_sfx;
pub mod templates;
pub mod timelapse;
pub mod walkie_director;
pub mod wrap_up;

use serde::{Deserialize, Serialize};
use thiserror::Error;

/// Shared error type across `cocut-craft` modules.
#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum CraftError {
    /// Image dimensions must be non-zero and fit within addressable memory.
    #[error("invalid frame dimensions: {width}x{height}")]
    InvalidDimensions { width: u32, height: u32 },
    /// Provided RGBA byte buffer does not match `width * height * 4`.
    #[error("buffer length mismatch: expected {expected} bytes, got {actual}")]
    BufferLengthMismatch { expected: usize, actual: usize },
    /// Two images required to match dimensions did not match.
    #[error("frame size mismatch: left is {left_w}x{left_h}, right is {right_w}x{right_h}")]
    FrameSizeMismatch {
        left_w: u32,
        left_h: u32,
        right_w: u32,
        right_h: u32,
    },
    /// Operation requires at least one recorded frame or keyframe.
    #[error("no recorded frames available for {context}")]
    EmptyRecording { context: &'static str },
    /// Parameter fell outside the supported domain.
    #[error("invalid parameter '{name}': {reason}")]
    InvalidParameter {
        name: &'static str,
        reason: &'static str,
    },
    /// Referenced project branch does not exist in the multiverse tree.
    #[error("branch id {0} not found")]
    BranchNotFound(u64),
    /// Macro definition failed structural or placeholder validation.
    #[error("macro validation failed: {0}")]
    MacroValidation(String),
    /// JSON serialization or deserialization failed.
    #[error("json error: {0}")]
    Json(String),
}

/// Straight-alpha 8-bit RGBA raster buffer shared across craft processors.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RgbaFrame {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}

impl RgbaFrame {
    /// Validate dimensions and wrap an existing RGBA byte vector.
    pub fn from_raw(width: u32, height: u32, pixels: Vec<u8>) -> Result<Self, CraftError> {
        let expected = Self::expected_byte_len(width, height)?;
        if pixels.len() != expected {
            return Err(CraftError::BufferLengthMismatch {
                expected,
                actual: pixels.len(),
            });
        }
        Ok(Self {
            width,
            height,
            pixels,
        })
    }

    /// Allocate a frame filled with a single RGBA color.
    pub fn filled(width: u32, height: u32, rgba: [u8; 4]) -> Result<Self, CraftError> {
        let expected = Self::expected_byte_len(width, height)?;
        let mut pixels = Vec::with_capacity(expected);
        let pixel_count = expected / 4;
        for _ in 0..pixel_count {
            pixels.extend_from_slice(&rgba);
        }
        Ok(Self {
            width,
            height,
            pixels,
        })
    }

    /// Compute the required byte length (`width * height * 4`), rejecting zero or overflow.
    pub fn expected_byte_len(width: u32, height: u32) -> Result<usize, CraftError> {
        if width == 0 || height == 0 {
            return Err(CraftError::InvalidDimensions { width, height });
        }
        let pixels = (width as usize)
            .checked_mul(height as usize)
            .and_then(|n| n.checked_mul(4))
            .ok_or(CraftError::InvalidDimensions { width, height })?;
        Ok(pixels)
    }

    /// Read a pixel if `(x, y)` lies inside frame bounds.
    pub fn pixel(&self, x: u32, y: u32) -> Option<[u8; 4]> {
        if x >= self.width || y >= self.height {
            return None;
        }
        let idx = ((y as usize) * (self.width as usize) + (x as usize)) * 4;
        let slice = self.pixels.get(idx..idx + 4)?;
        Some([slice[0], slice[1], slice[2], slice[3]])
    }

    /// Write a pixel if `(x, y)` lies inside frame bounds.
    pub fn set_pixel(&mut self, x: u32, y: u32, rgba: [u8; 4]) -> bool {
        if x >= self.width || y >= self.height {
            return false;
        }
        let idx = ((y as usize) * (self.width as usize) + (x as usize)) * 4;
        if let Some(slice) = self.pixels.get_mut(idx..idx + 4) {
            slice.copy_from_slice(&rgba);
            return true;
        }
        false
    }

    /// Nearest-neighbor resize into `dst_width x dst_height`.
    pub fn resize_nearest(&self, dst_width: u32, dst_height: u32) -> Result<Self, CraftError> {
        let mut out = Self::filled(dst_width, dst_height, [0, 0, 0, 255])?;
        if self.width == 0 || self.height == 0 {
            return Err(CraftError::InvalidDimensions {
                width: self.width,
                height: self.height,
            });
        }
        for y in 0..dst_height {
            let sy = ((y as u64) * (self.height as u64) / (dst_height as u64)) as u32;
            let sy = sy.min(self.height - 1);
            for x in 0..dst_width {
                let sx = ((x as u64) * (self.width as u64) / (dst_width as u64)) as u32;
                let sx = sx.min(self.width - 1);
                if let Some(px) = self.pixel(sx, sy) {
                    out.set_pixel(x, y, px);
                }
            }
        }
        Ok(out)
    }

    /// Verify that two frames share identical dimensions.
    pub fn ensure_same_size(&self, other: &Self) -> Result<(), CraftError> {
        if self.width != other.width || self.height != other.height {
            return Err(CraftError::FrameSizeMismatch {
                left_w: self.width,
                left_h: self.height,
                right_w: other.width,
                right_h: other.height,
            });
        }
        Ok(())
    }
}

/// Convert an sRGB byte channel (`0..=255`) to linear light (`0.0..=1.0`).
#[inline]
pub(crate) fn srgb_u8_to_linear(v: u8) -> f32 {
    let s = f32::from(v) / 255.0;
    if s <= 0.04045 {
        s / 12.92
    } else {
        ((s + 0.055) / 1.055).powf(2.4)
    }
}

/// Convert a linear light value (`0.0..=1.0`) back to an sRGB byte (`0..=255`).
#[inline]
pub(crate) fn linear_to_srgb_u8(v: f32) -> u8 {
    let c = v.clamp(0.0, 1.0);
    let s = if c <= 0.003_130_8 {
        c * 12.92
    } else {
        1.055 * c.powf(1.0 / 2.4) - 0.055
    };
    (s * 255.0).round().clamp(0.0, 255.0) as u8
}

/// Perceived Rec.709 luminance in `0.0..=1.0` from sRGB bytes.
#[inline]
pub(crate) fn pixel_luma(rgba: [u8; 4]) -> f32 {
    (0.2126 * f32::from(rgba[0]) + 0.7152 * f32::from(rgba[1]) + 0.0722 * f32::from(rgba[2]))
        / 255.0
}

pub use autonomous_cut_loop::{
    AutonomousCutLoop, CutCandidateMetrics, CutCritiqueIssue, CutLoopIterationReport,
    CutLoopResult,
};
pub use cinema_camera::{
    AnamorphicBokehOptions, CameraMovePreset, CameraPose, CinemaCameraRig, LensProfile,
    apply_anamorphic_bokeh,
};
pub use copy_ninja::{
    CopyNinjaExtractor, NinjaStyleBlueprint, SpringSubtitleCurve, ZoneColorLut,
};
pub use ghost_cloak::{GhostCloakEngine, OwnershipSealReceipt, ScrubAuditReport};
pub use health_check::{
    CaptionBoxState, HealthCategory, HealthIssue, HealthReport, HealthSeverity, LayerScaleState,
    MediaItemState, ProjectHealthInput, ProjectHealthInspector,
};
pub use lighting_desk::{
    LightKind, StudioLight, StudioLightingDesk, StudioLightingPreset, kelvin_to_linear_rgb,
};
pub use multi_format_redirector::{
    DeliverableLayoutKind, ElementRole, MasterSceneElement, MasterSceneSpec,
    MultiFormatRedirector, RedirectedElementRect, RedirectedLayoutPlan,
};
pub use superpowers::{
    BranchComparison, BranchNode, BurstJobKind, BurstJobRequest, BurstJobResponse, BurstJobStatus,
    ColabGpuBurstClient, ColorSwatch, CrossStudioMacro, DEFAULT_COLAB_ENDPOINT, GpuTier,
    MacroExecutionLog, MacroParam, MacroStep, MultiverseTree, VisualDnaCloner, VisualDnaProfile,
};
pub use tactile_sfx::{
    DEFAULT_MASTER_GAIN_DBFS, DIAL_MIN_COOLDOWN_MS, MAX_MASTER_GAIN_DBFS, MIN_MASTER_GAIN_DBFS,
    SAMPLE_RATE_HZ, TactileCue, TactileProfile, TactileSoundEngine, encode_wav_pcm16,
};
pub use templates::{StarterTemplate, StarterTemplateCatalog, TemplateCategory};
pub use timelapse::{
    CreationTimelapseRecorder, TimelapseConfig, TimelapseDuration, TimelapseExportFormat,
    TimelapseExportManifest, TimelapseSnapshot, WipeStyle, render_before_after_wipe,
    render_timelapse_sequence,
};
pub use walkie_director::{
    DirectorDispatchTicket, WalkieSessionSnapshot, WalkieTalkieDirector,
};
pub use wrap_up::{SessionWrapUpInput, SessionWrapUpSummary, format_duration};
