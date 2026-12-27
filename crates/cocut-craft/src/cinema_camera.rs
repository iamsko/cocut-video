//! Virtual cinema camera rig, deterministic move presets, and anamorphic 2:1 oval bokeh.

use crate::{CraftError, RgbaFrame, pixel_luma};
use serde::{Deserialize, Serialize};
use std::f32::consts::TAU;

/// Curated cinema camera move presets evaluated deterministically over time.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum CameraMovePreset {
    /// Subtle organic breathing micro-drift.
    HandheldBreath,
    /// Constant subject framing while counter-moving dolly Z and focal length.
    DollyZoomVertigo,
    /// Rising arc sweep combining pedestal lift and gentle downward tilt.
    CraneJibSweep,
    /// Full 360-degree orbital track around the subject anchor.
    Orbit360,
    /// Fast eased yaw whip transition with transient shutter-blur hint.
    WhipPanTransition,
    /// Smooth focus plane pull from foreground to background.
    RackFocusPull,
    /// Locked tripod framing.
    #[default]
    StaticLocked,
}

/// Physical cinema lens characteristics including anamorphic squeeze ratio.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum LensProfile {
    Prime35mm,
    #[default]
    Prime50mm,
    Portrait85mm,
    Anamorphic40mm2x,
}

impl LensProfile {
    /// Base focal length in millimeters.
    pub const fn focal_length_mm(self) -> f32 {
        match self {
            Self::Prime35mm => 35.0,
            Self::Prime50mm => 50.0,
            Self::Portrait85mm => 85.0,
            Self::Anamorphic40mm2x => 40.0,
        }
    }

    /// Horizontal anamorphic desqueeze ratio (`2.0` for 2x anamorphic, `1.0` spherical).
    pub const fn squeeze_factor(self) -> f32 {
        match self {
            Self::Anamorphic40mm2x => 2.0,
            Self::Prime35mm | Self::Prime50mm | Self::Portrait85mm => 1.0,
        }
    }

    /// Default aperture f-stop.
    pub const fn default_aperture_fstop(self) -> f32 {
        match self {
            Self::Prime35mm => 2.0,
            Self::Prime50mm => 1.8,
            Self::Portrait85mm => 1.4,
            Self::Anamorphic40mm2x => 2.0,
        }
    }

    /// Approximate horizontal field of view in degrees on a 36 mm full-frame gate.
    pub fn horizontal_fov_deg(self) -> f32 {
        focal_to_fov_deg(self.focal_length_mm())
    }
}

/// Instantaneous evaluated camera pose at time `t`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct CameraPose {
    /// World position `[x, y, z]` in meters relative to subject origin.
    pub position: [f32; 3],
    /// Euler angles `[pitch, yaw, roll]` in degrees.
    pub rotation_deg: [f32; 3],
    /// Effective focal length in millimeters.
    pub focal_length_mm: f32,
    /// Focus plane distance in meters.
    pub focus_distance_m: f32,
    /// Aperture stop (`f/1.4`, `f/2.0`, ...).
    pub aperture_fstop: f32,
    /// Horizontal FOV in degrees derived from `focal_length_mm`.
    pub fov_deg: f32,
    /// Relative motion/shutter blur amount in `0.0..=1.0`.
    pub shutter_blur: f32,
}

/// Deterministic virtual cinema camera rig.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct CinemaCameraRig {
    pub preset: CameraMovePreset,
    pub lens: LensProfile,
    pub duration_secs: f32,
    pub intensity: f32,
    pub subject_distance_m: f32,
    pub seed: u64,
}

impl Default for CinemaCameraRig {
    fn default() -> Self {
        Self::new(CameraMovePreset::StaticLocked, LensProfile::Prime50mm)
    }
}

impl CinemaCameraRig {
    /// Build a rig with sensible defaults for the selected move and lens.
    pub fn new(preset: CameraMovePreset, lens: LensProfile) -> Self {
        Self {
            preset,
            lens,
            duration_secs: 4.0,
            intensity: 1.0,
            subject_distance_m: 3.0,
            seed: 42,
        }
    }

    /// Build a studio-tailored cinema camera rig for any of CoCut's 18 studio slugs.
    pub fn for_studio_slug(slug: &str) -> Self {
        let mut rig = match slug.trim().to_ascii_lowercase().as_str() {
            "sequence" => Self::new(CameraMovePreset::HandheldBreath, LensProfile::Prime35mm),
            "composition" => Self::new(CameraMovePreset::CraneJibSweep, LensProfile::Anamorphic40mm2x),
            "photo" => Self::new(CameraMovePreset::RackFocusPull, LensProfile::Portrait85mm),
            "vector" => Self::new(CameraMovePreset::StaticLocked, LensProfile::Prime50mm),
            "develop" => Self::new(CameraMovePreset::RackFocusPull, LensProfile::Prime50mm),
            "sculpt3d" => Self::new(CameraMovePreset::Orbit360, LensProfile::Prime35mm),
            "soundforge" => Self::new(CameraMovePreset::HandheldBreath, LensProfile::Prime50mm),
            "animate2d" => Self::new(CameraMovePreset::WhipPanTransition, LensProfile::Prime35mm),
            "layoutdeck" => Self::new(CameraMovePreset::StaticLocked, LensProfile::Prime50mm),
            "nodelab" => Self::new(CameraMovePreset::DollyZoomVertigo, LensProfile::Prime35mm),
            "storyboard" => Self::new(CameraMovePreset::CraneJibSweep, LensProfile::Prime35mm),
            "whiteboard" => Self::new(CameraMovePreset::StaticLocked, LensProfile::Prime50mm),
            "typeforge" => Self::new(CameraMovePreset::RackFocusPull, LensProfile::Portrait85mm),
            "cartography" => Self::new(CameraMovePreset::CraneJibSweep, LensProfile::Prime35mm),
            "assetvault" => Self::new(CameraMovePreset::Orbit360, LensProfile::Prime50mm),
            "creatorpack" => Self::new(CameraMovePreset::WhipPanTransition, LensProfile::Anamorphic40mm2x),
            "docuforge" => Self::new(CameraMovePreset::DollyZoomVertigo, LensProfile::Anamorphic40mm2x),
            "stagemap" => Self::new(CameraMovePreset::Orbit360, LensProfile::Anamorphic40mm2x),
            _ => Self::new(CameraMovePreset::StaticLocked, LensProfile::Prime50mm),
        };
        rig.intensity = match slug.trim().to_ascii_lowercase().as_str() {
            "whiteboard" | "layoutdeck" | "vector" => 0.35,
            "docuforge" | "stagemap" | "sculpt3d" => 0.9,
            _ => 0.7,
        };
        rig
    }

    /// Deterministically evaluate the camera pose at `t_secs`.
    pub fn evaluate(&self, t_secs: f32) -> CameraPose {
        let dur = if self.duration_secs.is_finite() {
            self.duration_secs.max(0.01)
        } else {
            4.0
        };
        let u = (t_secs / dur).clamp(0.0, 1.0);
        let amp = if self.intensity.is_finite() {
            self.intensity.clamp(0.0, 3.0)
        } else {
            1.0
        };
        let dist = if self.subject_distance_m.is_finite() {
            self.subject_distance_m.max(0.5)
        } else {
            3.0
        };
        let base_focal = self.lens.focal_length_mm();
        let phase = ((self.seed % 997) as f32) * 0.017;

        let mut pose = CameraPose {
            position: [0.0, 0.0, dist],
            rotation_deg: [0.0, 0.0, 0.0],
            focal_length_mm: base_focal,
            focus_distance_m: dist,
            aperture_fstop: self.lens.default_aperture_fstop(),
            fov_deg: focal_to_fov_deg(base_focal),
            shutter_blur: 0.0,
        };

        match self.preset {
            CameraMovePreset::StaticLocked => {}
            CameraMovePreset::HandheldBreath => {
                let s1 = (TAU * (t_secs * 0.65) + phase).sin();
                let s2 = (TAU * (t_secs * 1.13) + phase * 1.7).cos();
                let s3 = (TAU * (t_secs * 0.37) + phase * 0.5).sin();
                pose.position = [0.03 * amp * s1, 0.025 * amp * s2, dist + 0.02 * amp * s3];
                pose.rotation_deg = [0.45 * amp * s2, 0.6 * amp * s1, 0.35 * amp * s3];
            }
            CameraMovePreset::DollyZoomVertigo => {
                let e = ease_in_out(u);
                let scale = 1.0 + 0.85 * amp * e;
                let focal = (base_focal * scale).clamp(18.0, 200.0);
                // Preserve projected subject height: z / tan(fov/2) = const.
                let new_z = dist * (focal / base_focal);
                pose.position = [0.0, 0.0, new_z];
                pose.focal_length_mm = focal;
                pose.focus_distance_m = new_z;
                pose.fov_deg = focal_to_fov_deg(focal);
            }
            CameraMovePreset::CraneJibSweep => {
                let e = ease_in_out(u);
                let lift = 1.8 * amp * (e - 0.5);
                let sweep_x = 1.2 * amp * (u - 0.5);
                pose.position = [sweep_x, lift, dist];
                pose.rotation_deg = [-lift.atan2(dist).to_degrees(), -sweep_x.atan2(dist).to_degrees(), 0.0];
            }
            CameraMovePreset::Orbit360 => {
                let angle = TAU * u;
                let x = dist * angle.sin();
                let z = dist * angle.cos();
                pose.position = [x, 0.25 * amp * (angle * 2.0).sin(), z];
                pose.rotation_deg = [0.0, -angle.to_degrees(), 0.0];
            }
            CameraMovePreset::WhipPanTransition => {
                let e = ease_in_out(u);
                let yaw = (e - 0.5) * 90.0 * amp;
                let speed = (std::f32::consts::PI * u).sin().powi(2);
                pose.rotation_deg = [0.0, yaw, 0.0];
                pose.shutter_blur = (speed * amp).clamp(0.0, 1.0);
            }
            CameraMovePreset::RackFocusPull => {
                let e = ease_in_out(u);
                let near_m = (dist * 0.45).max(0.4);
                let far_m = dist * (1.5 + 0.6 * amp);
                pose.focus_distance_m = near_m + (far_m - near_m) * e;
            }
        }
        pose
    }

    /// Sample `frame_count` evenly spaced poses across `0.0..=duration_secs`.
    pub fn sample_path(&self, frame_count: usize) -> Vec<CameraPose> {
        let count = frame_count.max(1);
        let mut out = Vec::with_capacity(count);
        for i in 0..count {
            let u = if count == 1 {
                0.0
            } else {
                i as f32 / (count - 1) as f32
            };
            out.push(self.evaluate(u * self.duration_secs));
        }
        out
    }
}

/// Parameters controlling the separable anamorphic 2:1 oval bokeh pass.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct AnamorphicBokehOptions {
    /// Horizontal blur radius in pixels.
    pub radius_x: u32,
    /// Vertical blur radius in pixels (half of `radius_x` for classic 2:1 oval ratio).
    pub radius_y: u32,
    /// Luminance threshold above which specular highlights bloom.
    pub highlight_threshold: f32,
    /// Extra energy multiplier applied to bright highlights.
    pub highlight_boost: f32,
}

impl Default for AnamorphicBokehOptions {
    fn default() -> Self {
        Self {
            radius_x: 10,
            radius_y: 5,
            highlight_threshold: 0.72,
            highlight_boost: 0.65,
        }
    }
}

/// Apply a fast separable horizontal+vertical oval bokeh blur pass on an RGBA buffer.
pub fn apply_anamorphic_bokeh(
    frame: &RgbaFrame,
    options: &AnamorphicBokehOptions,
) -> Result<RgbaFrame, CraftError> {
    let w = frame.width as usize;
    let h = frame.height as usize;
    if w == 0 || h == 0 {
        return Err(CraftError::InvalidDimensions {
            width: frame.width,
            height: frame.height,
        });
    }
    let rx = options.radius_x.min(32) as usize;
    let ry = options.radius_y.min(32) as usize;
    if rx == 0 && ry == 0 {
        return Ok(frame.clone());
    }
    let threshold = options.highlight_threshold.clamp(0.0, 1.0);
    let boost = options.highlight_boost.clamp(0.0, 3.0);

    // Promote source to boosted linear-weighted f32 buffer for smooth oval highlights.
    let mut src = vec![0.0_f32; w * h * 4];
    for idx in 0..(w * h) {
        let base = idx * 4;
        let rgba = [
            frame.pixels[base],
            frame.pixels[base + 1],
            frame.pixels[base + 2],
            frame.pixels[base + 3],
        ];
        let luma = pixel_luma(rgba);
        let gain = if luma > threshold {
            1.0 + boost * ((luma - threshold) / (1.0 - threshold).max(1e-4))
        } else {
            1.0
        };
        src[base] = f32::from(rgba[0]) * gain;
        src[base + 1] = f32::from(rgba[1]) * gain;
        src[base + 2] = f32::from(rgba[2]) * gain;
        src[base + 3] = f32::from(rgba[3]);
    }

    let horiz = blur_horizontal(&src, w, h, rx);
    let vert = blur_vertical(&horiz, w, h, ry);

    let mut out = vec![0u8; w * h * 4];
    for (dst, &val) in out.iter_mut().zip(vert.iter()) {
        *dst = val.round().clamp(0.0, 255.0) as u8;
    }
    RgbaFrame::from_raw(frame.width, frame.height, out)
}

fn blur_horizontal(src: &[f32], w: usize, h: usize, radius: usize) -> Vec<f32> {
    if radius == 0 {
        return src.to_vec();
    }
    let mut out = vec![0.0_f32; src.len()];
    let r_f = radius as f32 + 1.0;
    for y in 0..h {
        let row = y * w;
        for x in 0..w {
            let x0 = x.saturating_sub(radius);
            let x1 = (x + radius).min(w - 1);
            let mut acc = [0.0_f32; 4];
            let mut w_sum = 0.0_f32;
            for sx in x0..=x1 {
                let dist = x.abs_diff(sx) as f32;
                let weight = (r_f - dist).max(0.0);
                let b = (row + sx) * 4;
                acc[0] += src[b] * weight;
                acc[1] += src[b + 1] * weight;
                acc[2] += src[b + 2] * weight;
                acc[3] += src[b + 3] * weight;
                w_sum += weight;
            }
            let d = (row + x) * 4;
            let inv = 1.0 / w_sum.max(1e-6);
            out[d] = acc[0] * inv;
            out[d + 1] = acc[1] * inv;
            out[d + 2] = acc[2] * inv;
            out[d + 3] = acc[3] * inv;
        }
    }
    out
}

fn blur_vertical(src: &[f32], w: usize, h: usize, radius: usize) -> Vec<f32> {
    if radius == 0 {
        return src.to_vec();
    }
    let mut out = vec![0.0_f32; src.len()];
    let r_f = radius as f32 + 1.0;
    for y in 0..h {
        let y0 = y.saturating_sub(radius);
        let y1 = (y + radius).min(h - 1);
        for x in 0..w {
            let mut acc = [0.0_f32; 4];
            let mut w_sum = 0.0_f32;
            for sy in y0..=y1 {
                let dist = y.abs_diff(sy) as f32;
                let weight = (r_f - dist).max(0.0);
                let b = (sy * w + x) * 4;
                acc[0] += src[b] * weight;
                acc[1] += src[b + 1] * weight;
                acc[2] += src[b + 2] * weight;
                acc[3] += src[b + 3] * weight;
                w_sum += weight;
            }
            let d = (y * w + x) * 4;
            let inv = 1.0 / w_sum.max(1e-6);
            out[d] = acc[0] * inv;
            out[d + 1] = acc[1] * inv;
            out[d + 2] = acc[2] * inv;
            out[d + 3] = acc[3] * inv;
        }
    }
    out
}

#[inline]
fn focal_to_fov_deg(focal_mm: f32) -> f32 {
    let f = focal_mm.max(1.0);
    2.0 * (18.0 / f).atan().to_degrees()
}

#[inline]
fn ease_in_out(t: f32) -> f32 {
    let x = t.clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

#[cfg(test)]
mod tests {
    use crate::RgbaFrame;
    use crate::cinema_camera::{
        AnamorphicBokehOptions, CameraMovePreset, CinemaCameraRig, LensProfile,
        apply_anamorphic_bokeh,
    };

    #[test]
    fn dolly_zoom_keeps_subject_ratio_constant() {
        let rig = CinemaCameraRig::new(CameraMovePreset::DollyZoomVertigo, LensProfile::Prime50mm);
        let p0 = rig.evaluate(0.0);
        let p1 = rig.evaluate(rig.duration_secs);
        assert!(p1.focal_length_mm > p0.focal_length_mm);
        assert!(p1.position[2] > p0.position[2]);
        let ratio0 = p0.position[2] * (p0.fov_deg.to_radians() * 0.5).tan();
        let ratio1 = p1.position[2] * (p1.fov_deg.to_radians() * 0.5).tan();
        assert!((ratio0 - ratio1).abs() < 0.05);
    }

    #[test]
    fn anamorphic_lens_reports_2x_squeeze() {
        assert!((LensProfile::Anamorphic40mm2x.squeeze_factor() - 2.0).abs() < 1e-4);
        assert!((LensProfile::Prime50mm.squeeze_factor() - 1.0).abs() < 1e-4);
    }

    #[test]
    fn anamorphic_bokeh_spreads_wider_horizontally_than_vertically() {
        let frame = RgbaFrame::filled(31, 31, [0, 0, 0, 255]);
        if let Ok(mut f) = frame {
            f.set_pixel(15, 15, [255, 255, 255, 255]);
            let opts = AnamorphicBokehOptions {
                radius_x: 8,
                radius_y: 4,
                highlight_threshold: 0.5,
                highlight_boost: 0.5,
            };
            let res = apply_anamorphic_bokeh(&f, &opts);
            assert!(res.is_ok());
            if let Ok(out) = res {
                let horiz = out.pixel(21, 15).map(|p| p[0]).unwrap_or(0);
                let vert = out.pixel(15, 21).map(|p| p[0]).unwrap_or(0);
                assert!(horiz > vert);
            }
        }
    }

    #[test]
    fn studio_slug_factory_covers_all_18_studios() {
        let slugs = [
            "sequence", "composition", "photo", "vector", "develop", "sculpt3d",
            "soundforge", "animate2d", "layoutdeck", "nodelab", "storyboard", "whiteboard",
            "typeforge", "cartography", "assetvault", "creatorpack", "docuforge", "stagemap",
        ];
        for slug in slugs {
            let rig = CinemaCameraRig::for_studio_slug(slug);
            let pose = rig.evaluate(1.0);
            assert!(pose.fov_deg.is_finite() && pose.fov_deg > 10.0);
            assert!(pose.position[2].is_finite());
        }
        assert_eq!(
            CinemaCameraRig::for_studio_slug("docuforge").lens,
            LensProfile::Anamorphic40mm2x
        );
        assert_eq!(
            CinemaCameraRig::for_studio_slug("stagemap").preset,
            CameraMovePreset::Orbit360
        );
        assert_eq!(
            CinemaCameraRig::for_studio_slug("unknown_slug").preset,
            CameraMovePreset::StaticLocked
        );
    }
}
