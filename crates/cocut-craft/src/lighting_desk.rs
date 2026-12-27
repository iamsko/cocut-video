//! Top-down studio lighting desk with Kelvin-to-linear-RGB conversion and live RGBA relighting.

use crate::{CraftError, RgbaFrame, linear_to_srgb_u8, pixel_luma, srgb_u8_to_linear};
use serde::{Deserialize, Serialize};

/// Minimum supported color temperature in Kelvin.
pub const MIN_KELVIN: f32 = 2_700.0;
/// Maximum supported color temperature in Kelvin.
pub const MAX_KELVIN: f32 = 7_500.0;

/// Physical fixture class placed on the top-down lighting desk.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum LightKind {
    /// Large diffused primary key softbox.
    #[default]
    KeySoftbox,
    /// Narrow directional strip light for edge separation and rim glow.
    RimStrip,
    /// Accent linear tube practical fixture.
    TubePractical,
    /// Soft negative-contrast bounce fill source.
    BounceFill,
}

impl LightKind {
    /// Default beam cone spread in degrees.
    pub const fn default_cone_deg(self) -> f32 {
        match self {
            Self::KeySoftbox => 120.0,
            Self::RimStrip => 42.0,
            Self::TubePractical => 115.0,
            Self::BounceFill => 135.0,
        }
    }

    /// Relative specular crispness multiplier for rim highlights.
    pub const fn specular_weight(self) -> f32 {
        match self {
            Self::KeySoftbox => 0.16,
            Self::RimStrip => 0.42,
            Self::TubePractical => 0.28,
            Self::BounceFill => 0.05,
        }
    }
}

/// Draggable fixture node on the top-down lighting stage.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StudioLight {
    pub id: u32,
    pub name: String,
    pub kind: LightKind,
    /// Normalized horizontal rig position (`-1.5..=1.5`, `0.0` is center).
    pub x: f32,
    /// Normalized depth rig position (`-1.5..=1.5`, negative is behind subject, positive in front).
    pub y: f32,
    /// Elevation above subject plane (`0.1..=3.0`).
    pub height: f32,
    /// Color temperature in Kelvin (`2700..=7500`).
    pub kelvin: f32,
    /// Luminous intensity multiplier (`0.0..=4.0`).
    pub intensity: f32,
    /// Total beam cone angle in degrees (`15.0..=160.0`).
    pub cone_deg: f32,
    pub enabled: bool,
}

impl StudioLight {
    /// Create a new fixture with sensible defaults for its [`LightKind`].
    pub fn new(id: u32, name: impl Into<String>, kind: LightKind, kelvin: f32) -> Self {
        Self {
            id,
            name: name.into(),
            kind,
            x: 0.0,
            y: 0.8,
            height: 1.0,
            kelvin: kelvin.clamp(MIN_KELVIN, MAX_KELVIN),
            intensity: 1.0,
            cone_deg: kind.default_cone_deg(),
            enabled: true,
        }
    }

    /// Linear RGB color derived from [`Self::kelvin`].
    pub fn linear_rgb(&self) -> [f32; 3] {
        kelvin_to_linear_rgb(self.kelvin)
    }

    /// Clamp position, height, Kelvin, intensity, and cone into valid stage bounds.
    pub fn clamp_params(&mut self) {
        self.x = safe_clamp(self.x, -1.5, 1.5, 0.0);
        self.y = safe_clamp(self.y, -1.5, 1.5, 0.8);
        self.height = safe_clamp(self.height, 0.1, 3.0, 1.0);
        self.kelvin = safe_clamp(self.kelvin, MIN_KELVIN, MAX_KELVIN, 5_600.0);
        self.intensity = safe_clamp(self.intensity, 0.0, 4.0, 1.0);
        self.cone_deg = safe_clamp(self.cone_deg, 15.0, 160.0, self.kind.default_cone_deg());
    }
}

/// Curated lighting moods matching CoCut's documentary and studio environments.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StudioLightingPreset {
    #[default]
    ObsidianNoir,
    FernDarkGlass,
    EvidenceWarmDesk,
    StageMapNeonPortal,
    CleanEditorialDay,
    BroadcastStudio3Pt,
}

impl StudioLightingPreset {
    /// Complete list of all 6 studio lighting presets.
    pub const ALL: [Self; 6] = [
        Self::ObsidianNoir,
        Self::FernDarkGlass,
        Self::EvidenceWarmDesk,
        Self::StageMapNeonPortal,
        Self::CleanEditorialDay,
        Self::BroadcastStudio3Pt,
    ];

    /// Human-readable display label.
    pub const fn label(self) -> &'static str {
        match self {
            Self::ObsidianNoir => "Obsidian Noir",
            Self::FernDarkGlass => "Dark-Glass Documentary",
            Self::EvidenceWarmDesk => "Evidence Warm Desk",
            Self::StageMapNeonPortal => "StageMap Neon Portal",
            Self::CleanEditorialDay => "Clean Editorial Day",
            Self::BroadcastStudio3Pt => "Broadcast 3-Point",
        }
    }
}

/// Interactive top-down studio lighting desk driving real-time RGBA relighting.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StudioLightingDesk {
    lights: Vec<StudioLight>,
    pub ambient: f32,
    pub exposure: f32,
    next_id: u32,
}

impl Default for StudioLightingDesk {
    fn default() -> Self {
        Self::default_three_point()
    }
}

impl StudioLightingDesk {
    /// Empty lighting desk with subtle ambient fill.
    pub fn new() -> Self {
        Self {
            lights: Vec::new(),
            ambient: 0.22,
            exposure: 1.0,
            next_id: 1,
        }
    }

    /// Balanced three-point studio setup: warm rim strip, daylight key softbox, and cool bounce.
    pub fn default_three_point() -> Self {
        let mut desk = Self::new();
        let mut key = StudioLight::new(0, "Key Softbox", LightKind::KeySoftbox, 5_600.0);
        key.x = -0.72;
        key.y = 0.78;
        key.height = 1.15;
        key.intensity = 1.35;

        let mut fill = StudioLight::new(0, "Bounce Fill", LightKind::BounceFill, 6_400.0);
        fill.x = 0.85;
        fill.y = 0.65;
        fill.height = 0.9;
        fill.intensity = 0.55;

        let mut rim = StudioLight::new(0, "Rim Strip", LightKind::RimStrip, 3_400.0);
        rim.x = 0.62;
        rim.y = -0.82;
        rim.height = 1.05;
        rim.intensity = 1.1;

        desk.add_light(key);
        desk.add_light(fill);
        desk.add_light(rim);
        desk
    }

    /// Construct a curated multi-light desk tuned for `preset`.
    pub fn from_preset(preset: StudioLightingPreset) -> Self {
        match preset {
            StudioLightingPreset::BroadcastStudio3Pt => Self::default_three_point(),
            StudioLightingPreset::ObsidianNoir => {
                let mut d = Self::new();
                d.ambient = 0.10;
                d.exposure = 1.05;
                let mut key = StudioLight::new(0, "Noir Key", LightKind::KeySoftbox, 5_200.0);
                key.x = -0.95;
                key.y = 0.55;
                key.intensity = 1.5;
                key.cone_deg = 78.0;
                let mut rim = StudioLight::new(0, "Cold Rim", LightKind::RimStrip, 7_200.0);
                rim.x = 0.85;
                rim.y = -0.90;
                rim.intensity = 1.35;
                d.add_light(key);
                d.add_light(rim);
                d
            }
            StudioLightingPreset::FernDarkGlass => {
                let mut d = Self::new();
                d.ambient = 0.14;
                d.exposure = 1.1;
                let mut top = StudioLight::new(0, "Glass Overhead", LightKind::TubePractical, 6_500.0);
                top.x = 0.0;
                top.y = 0.35;
                top.height = 1.65;
                top.intensity = 1.25;
                let mut edge_l = StudioLight::new(0, "Left Rim", LightKind::RimStrip, 7_000.0);
                edge_l.x = -1.1;
                edge_l.y = -0.7;
                edge_l.intensity = 1.15;
                let mut edge_r = StudioLight::new(0, "Right Rim", LightKind::RimStrip, 3_600.0);
                edge_r.x = 1.1;
                edge_r.y = -0.6;
                edge_r.intensity = 0.9;
                d.add_light(top);
                d.add_light(edge_l);
                d.add_light(edge_r);
                d
            }
            StudioLightingPreset::EvidenceWarmDesk => {
                let mut d = Self::new();
                d.ambient = 0.16;
                d.exposure = 1.08;
                let mut lamp = StudioLight::new(0, "Desk Tungsten", LightKind::KeySoftbox, 2_900.0);
                lamp.x = -0.35;
                lamp.y = 0.45;
                lamp.height = 0.85;
                lamp.cone_deg = 68.0;
                lamp.intensity = 1.75;
                let mut bounce = StudioLight::new(0, "Paper Bounce", LightKind::BounceFill, 3_800.0);
                bounce.x = 0.7;
                bounce.y = 0.75;
                bounce.intensity = 0.45;
                d.add_light(lamp);
                d.add_light(bounce);
                d
            }
            StudioLightingPreset::StageMapNeonPortal => {
                let mut d = Self::new();
                d.ambient = 0.12;
                d.exposure = 1.15;
                let mut tube_l = StudioLight::new(0, "Portal Cyan Tube", LightKind::TubePractical, 7_400.0);
                tube_l.x = -1.0;
                tube_l.y = 0.25;
                tube_l.intensity = 1.45;
                let mut tube_r = StudioLight::new(0, "Portal Warm Rim", LightKind::TubePractical, 3_100.0);
                tube_r.x = 1.0;
                tube_r.y = -0.5;
                tube_r.intensity = 1.3;
                d.add_light(tube_l);
                d.add_light(tube_r);
                d
            }
            StudioLightingPreset::CleanEditorialDay => {
                let mut d = Self::new();
                d.ambient = 0.34;
                d.exposure = 1.02;
                let mut key = StudioLight::new(0, "Window Daylight", LightKind::KeySoftbox, 5_600.0);
                key.x = -0.6;
                key.y = 0.9;
                key.height = 1.3;
                key.intensity = 1.2;
                let mut fill = StudioLight::new(0, "Soft Bounce", LightKind::BounceFill, 5_800.0);
                fill.x = 0.8;
                fill.y = 0.8;
                fill.intensity = 0.75;
                d.add_light(key);
                d.add_light(fill);
                d
            }
        }
    }

    /// Register a fixture on the desk, assigning a unique monotonic id.
    pub fn add_light(&mut self, mut light: StudioLight) -> u32 {
        let id = self.next_id;
        self.next_id = self.next_id.saturating_add(1);
        light.id = id;
        light.clamp_params();
        self.lights.push(light);
        id
    }

    /// Drag a light to a new normalized `(x, y)` coordinate on the top-down stage.
    pub fn move_light(&mut self, id: u32, x: f32, y: f32) -> bool {
        if let Some(light) = self.lights.iter_mut().find(|l| l.id == id) {
            light.x = safe_clamp(x, -1.5, 1.5, light.x);
            light.y = safe_clamp(y, -1.5, 1.5, light.y);
            return true;
        }
        false
    }

    /// Toggle a light fixture on or off.
    pub fn set_enabled(&mut self, id: u32, enabled: bool) -> bool {
        if let Some(light) = self.lights.iter_mut().find(|l| l.id == id) {
            light.enabled = enabled;
            return true;
        }
        false
    }

    /// Remove a light fixture by id.
    pub fn remove_light(&mut self, id: u32) -> bool {
        let before = self.lights.len();
        self.lights.retain(|l| l.id != id);
        self.lights.len() != before
    }

    /// Borrow all lights on the desk.
    pub fn lights(&self) -> &[StudioLight] {
        &self.lights
    }

    /// Mutably borrow all lights on the desk.
    pub fn lights_mut(&mut self) -> &mut [StudioLight] {
        &mut self.lights
    }

    /// Evaluate combined linear RGB irradiance at normalized surface coordinate `(px, py)`.
    pub fn shade_point(&self, px: f32, py: f32, normal: [f32; 3]) -> [f32; 3] {
        let amb = safe_clamp(self.ambient, 0.0, 2.0, 0.22);
        let mut irrad = [amb, amb, amb];
        let n = normalize3(normal);

        for light in &self.lights {
            if !light.enabled || light.intensity <= 0.0 {
                continue;
            }
            let contribution = evaluate_light(light, px, py, n);
            irrad[0] += contribution[0];
            irrad[1] += contribution[1];
            irrad[2] += contribution[2];
        }
        let exp = safe_clamp(self.exposure, 0.1, 4.0, 1.0);
        [irrad[0] * exp, irrad[1] * exp, irrad[2] * exp]
    }

    /// Apply a live pseudo-normal relighting pass across an RGBA frame.
    pub fn apply_relight(&self, frame: &RgbaFrame) -> Result<RgbaFrame, CraftError> {
        let w = frame.width;
        let h = frame.height;
        if w == 0 || h == 0 {
            return Err(CraftError::InvalidDimensions {
                width: w,
                height: h,
            });
        }
        let mut pixels = vec![0u8; frame.pixels.len()];
        let wf = (w.max(2) - 1) as f32;
        let hf = (h.max(2) - 1) as f32;

        for y in 0..h {
            let py = 1.0 - 2.0 * (y as f32 / hf);
            for x in 0..w {
                let px = 2.0 * (x as f32 / wf) - 1.0;
                let normal = estimate_normal(frame, x, y);
                let irrad = self.shade_point(px, py, normal);
                let idx = ((y as usize) * (w as usize) + (x as usize)) * 4;
                let r = srgb_u8_to_linear(frame.pixels[idx]) * irrad[0];
                let g = srgb_u8_to_linear(frame.pixels[idx + 1]) * irrad[1];
                let b = srgb_u8_to_linear(frame.pixels[idx + 2]) * irrad[2];
                pixels[idx] = linear_to_srgb_u8(r);
                pixels[idx + 1] = linear_to_srgb_u8(g);
                pixels[idx + 2] = linear_to_srgb_u8(b);
                pixels[idx + 3] = frame.pixels[idx + 3];
            }
        }
        RgbaFrame::from_raw(w, h, pixels)
    }
}

/// Convert correlated color temperature (`2700..=7500 K`) into linear RGB (`0.0..=1.0`).
pub fn kelvin_to_linear_rgb(kelvin: f32) -> [f32; 3] {
    let temp = safe_clamp(kelvin, MIN_KELVIN, MAX_KELVIN, 5_600.0) / 100.0;
    let r_srgb = if temp <= 66.0 {
        1.0
    } else {
        (329.698_73 * (temp - 60.0).powf(-0.133_204_76) / 255.0).clamp(0.0, 1.0)
    };
    let g_srgb = if temp <= 66.0 {
        (99.470_8 * temp.ln() - 161.119_57) / 255.0
    } else {
        (288.122_16 * (temp - 60.0).powf(-0.075_514_85)) / 255.0
    }
    .clamp(0.0, 1.0);
    let b_srgb = if temp >= 66.0 {
        1.0
    } else if temp <= 19.0 {
        0.0
    } else {
        (138.517_73 * (temp - 10.0).ln() - 305.044_8) / 255.0
    }
    .clamp(0.0, 1.0);

    [
        srgb_channel_to_linear(r_srgb),
        srgb_channel_to_linear(g_srgb),
        srgb_channel_to_linear(b_srgb),
    ]
}

fn evaluate_light(light: &StudioLight, px: f32, py: f32, normal: [f32; 3]) -> [f32; 3] {
    let lx = light.x - px;
    let ly = light.y - py;
    let lz = light.height;
    let dist_sq = (lx * lx + ly * ly + lz * lz).max(0.08);
    let dist = dist_sq.sqrt();
    let ldir = [lx / dist, ly / dist, lz / dist];

    let ndotl = (normal[0] * ldir[0] + normal[1] * ldir[1] + normal[2] * ldir[2]).max(0.0);
    let cone_cos = (light.cone_deg.to_radians() * 0.5).cos();
    let aim = normalize3([-light.x, -light.y, -light.height]);
    let neg_l = [-ldir[0], -ldir[1], -ldir[2]];
    let spot_dot = aim[0] * neg_l[0] + aim[1] * neg_l[1] + aim[2] * neg_l[2];
    let spot = smoothstep_range(cone_cos, (cone_cos + 0.25).min(1.0), spot_dot);

    // Subtle specular sheen for rim/tube fixtures facing toward camera +Z.
    let half_vec = normalize3([ldir[0], ldir[1], ldir[2] + 1.0]);
    let ndoth = (normal[0] * half_vec[0] + normal[1] * half_vec[1] + normal[2] * half_vec[2]).max(0.0);
    let spec = ndoth.powf(12.0) * light.kind.specular_weight();

    let atten = light.intensity / (0.65 + 0.55 * dist_sq);
    let energy = (ndotl + spec) * spot * atten;
    let color = light.linear_rgb();
    [color[0] * energy, color[1] * energy, color[2] * energy]
}

fn estimate_normal(frame: &RgbaFrame, x: u32, y: u32) -> [f32; 3] {
    let x_l = x.saturating_sub(1);
    let x_r = (x + 1).min(frame.width - 1);
    let y_u = y.saturating_sub(1);
    let y_d = (y + 1).min(frame.height - 1);
    let l = frame.pixel(x_l, y).map(pixel_luma).unwrap_or(0.5);
    let r = frame.pixel(x_r, y).map(pixel_luma).unwrap_or(0.5);
    let u = frame.pixel(x, y_u).map(pixel_luma).unwrap_or(0.5);
    let d = frame.pixel(x, y_d).map(pixel_luma).unwrap_or(0.5);
    normalize3([(l - r) * 1.4, (d - u) * 1.4, 1.0])
}

#[inline]
fn normalize3(v: [f32; 3]) -> [f32; 3] {
    let len = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    if len <= 1e-6 {
        [0.0, 0.0, 1.0]
    } else {
        [v[0] / len, v[1] / len, v[2] / len]
    }
}

#[inline]
fn smoothstep_range(edge0: f32, edge1: f32, x: f32) -> f32 {
    let span = (edge1 - edge0).max(1e-5);
    let t = ((x - edge0) / span).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

#[inline]
fn srgb_channel_to_linear(s: f32) -> f32 {
    if s <= 0.04045 {
        s / 12.92
    } else {
        ((s + 0.055) / 1.055).powf(2.4)
    }
}

#[inline]
fn safe_clamp(v: f32, min: f32, max: f32, fallback: f32) -> f32 {
    if v.is_finite() {
        v.clamp(min, max)
    } else {
        fallback
    }
}

#[cfg(test)]
mod tests {
    use crate::RgbaFrame;
    use crate::lighting_desk::{
        StudioLightingDesk, StudioLightingPreset, kelvin_to_linear_rgb,
    };

    #[test]
    fn kelvin_warm_has_more_red_than_cool() {
        let warm = kelvin_to_linear_rgb(2_700.0);
        let cool = kelvin_to_linear_rgb(7_500.0);
        assert!(warm[0] > warm[2]);
        assert!(cool[2] > warm[2]);
    }

    #[test]
    fn relight_responds_to_moving_key_light() {
        let desk_left = {
            let mut d = StudioLightingDesk::new();
            let mut key = crate::lighting_desk::StudioLight::new(
                0,
                "Key",
                crate::lighting_desk::LightKind::KeySoftbox,
                5_600.0,
            );
            key.x = -0.9;
            key.y = 0.0;
            key.intensity = 2.0;
            d.add_light(key);
            d
        };
        let mut desk_right = desk_left.clone();
        assert!(desk_right.move_light(1, 0.9, 0.0));

        if let Ok(frame) = RgbaFrame::filled(16, 16, [180, 180, 180, 255]) {
            let left_out = desk_left.apply_relight(&frame);
            let right_out = desk_right.apply_relight(&frame);
            if let (Ok(l), Ok(r)) = (left_out, right_out) {
                let l_left_px = l.pixel(1, 8).map(|p| p[0]).unwrap_or(0);
                let r_left_px = r.pixel(1, 8).map(|p| p[0]).unwrap_or(0);
                assert!(l_left_px > r_left_px);
            }
        }
    }

    #[test]
    fn all_six_lighting_presets_build_valid_rigs() {
        assert_eq!(StudioLightingPreset::ALL.len(), 6);
        for preset in StudioLightingPreset::ALL {
            let desk = StudioLightingDesk::from_preset(preset);
            assert!(!desk.lights().is_empty());
            assert!(!preset.label().is_empty());
            assert!(desk.ambient >= 0.0 && desk.exposure > 0.0);
        }
    }
}
