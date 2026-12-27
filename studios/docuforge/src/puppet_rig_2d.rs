//! #5 2D Character Puppet & Live Face Rig.
//!
//! 2D hierarchical bone chain with 2-bone analytic IK and multi-bone FABRIK solver,
//! PCM voiceover -> 9-viseme mouth-shape track generator, Verlet spring-pendulum
//! secondary hair/clothes bounce, and `[yaw, pitch, roll, blink, mouth_open]` head-pose mapper.

use serde::{Deserialize, Serialize};

use crate::math::{
    ACCENT_AMBER, ACCENT_CYAN, OBSIDIAN_GRID, OBSIDIAN_INK, PreviewCanvas, Vec2, clamp_finite,
    finite_or,
};

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct BoneNode {
    pub name: String,
    pub parent: Option<usize>,
    pub position: Vec2,
    pub length: f64,
    pub angle_rad: f64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Viseme {
    #[default]
    Rest,
    Ah,
    Ee,
    Oh,
    Oo,
    Ff,
    Mm,
    Ll,
    Th,
}

impl Viseme {
    pub const ALL: [Self; 9] = [
        Self::Rest,
        Self::Ah,
        Self::Ee,
        Self::Oh,
        Self::Oo,
        Self::Ff,
        Self::Mm,
        Self::Ll,
        Self::Th,
    ];
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct VisemeKey {
    pub time_s: f64,
    pub viseme: Viseme,
    pub energy: f64,
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize)]
pub struct HeadPoseInput {
    pub yaw_deg: f64,
    pub pitch_deg: f64,
    pub roll_deg: f64,
    pub blink: f64,
    pub mouth_open: f64,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct HeadPoseRig {
    pub head_offset: Vec2,
    pub head_roll_rad: f64,
    pub eye_open: f64,
    pub mouth_open: f64,
    pub raw: HeadPoseInput,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SecondaryPendulum {
    pub position: Vec2,
    pub prev_position: Vec2,
    pub rest_length: f64,
    pub damping: f64,
}

impl Default for SecondaryPendulum {
    fn default() -> Self {
        Self {
            position: Vec2::new(0.0, 0.2),
            prev_position: Vec2::new(0.0, 0.2),
            rest_length: 0.18,
            damping: 0.96,
        }
    }
}

impl SecondaryPendulum {
    pub fn step(&mut self, anchor: Vec2, dt: f64, gravity: f64) {
        let a = anchor.sanitized();
        let h = clamp_finite(dt, 1e-4, 0.1, 1.0 / 60.0);
        let damp = clamp_finite(self.damping, 0.5, 0.999, 0.96);
        let g = clamp_finite(gravity, -40.0, 40.0, 9.81);
        let vel = self.position.sanitized().sub(self.prev_position.sanitized()).scale(damp);
        let next = self.position.sanitized().add(vel).add(Vec2::new(0.0, g * h * h));
        let delta = next.sub(a);
        let len = delta.length().max(1e-6);
        let rest = clamp_finite(self.rest_length, 0.01, 5.0, 0.18);
        self.prev_position = self.position.sanitized();
        self.position = a.add(delta.scale(rest / len)).sanitized();
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct PuppetRigScene {
    pub bones: Vec<BoneNode>,
    pub visemes: Vec<VisemeKey>,
    pub head_pose: HeadPoseRig,
    pub hair_pendulum: SecondaryPendulum,
    pub ik_target: Vec2,
}

/// Analytic 2-bone IK returning `(shoulder, elbow, wrist)` positions.
pub fn solve_two_bone_ik(root: Vec2, target: Vec2, len_a: f64, len_b: f64) -> (Vec2, Vec2, Vec2) {
    let r = root.sanitized();
    let t = target.sanitized();
    let la = clamp_finite(len_a, 1e-3, 100.0, 0.25);
    let lb = clamp_finite(len_b, 1e-3, 100.0, 0.25);
    let dir = t.sub(r);
    let max_reach = (la + lb - 1e-4).max(1e-3);
    let min_reach = (la - lb).abs() + 1e-4;
    let dist = dir.length().clamp(min_reach, max_reach);
    let base_angle = dir.y.atan2(dir.x);
    let cos_a = ((la * la + dist * dist - lb * lb) / (2.0 * la * dist)).clamp(-1.0, 1.0);
    let joint_angle = base_angle - cos_a.acos();
    let elbow = Vec2::new(r.x + joint_angle.cos() * la, r.y + joint_angle.sin() * la);
    let wrist = r.add(dir.normalized().scale(dist));
    (r, elbow.sanitized(), wrist.sanitized())
}

/// Multi-joint FABRIK 2D solver preserving segment lengths.
pub fn solve_fabrik_2d(joints: &[Vec2], target: Vec2, iterations: usize) -> Vec<Vec2> {
    if joints.len() < 2 {
        return joints.iter().map(|j| j.sanitized()).collect();
    }
    let mut pts: Vec<Vec2> = joints.iter().map(|j| j.sanitized()).collect();
    let lengths: Vec<f64> = pts
        .windows(2)
        .map(|w| w[0].distance(w[1]).max(1e-4))
        .collect();
    let root = pts[0];
    let tgt = target.sanitized();
    let total_len: f64 = lengths.iter().sum();
    if root.distance(tgt) >= total_len {
        let dir = tgt.sub(root).normalized();
        for i in 1..pts.len() {
            pts[i] = pts[i - 1].add(dir.scale(lengths[i - 1]));
        }
        return pts;
    }
    let iters = iterations.clamp(1, 32);
    for _ in 0..iters {
        let last = pts.len() - 1;
        pts[last] = tgt;
        for i in (0..last).rev() {
            let d = pts[i].sub(pts[i + 1]).normalized();
            pts[i] = pts[i + 1].add(d.scale(lengths[i]));
        }
        pts[0] = root;
        for i in 0..last {
            let d = pts[i + 1].sub(pts[i]).normalized();
            pts[i + 1] = pts[i].add(d.scale(lengths[i]));
        }
    }
    pts
}

/// Convert PCM samples into a deterministic 9-viseme mouth-shape track.
pub fn audio_pcm_to_visemes(samples: &[f32], sample_rate_hz: u32, hop_ms: u32) -> Vec<VisemeKey> {
    let sr = sample_rate_hz.max(1000) as usize;
    let hop = ((sr * hop_ms.max(10) as usize) / 1000).max(16);
    if samples.is_empty() {
        return Vec::new();
    }
    let mut keys = Vec::new();
    let mut offset = 0usize;
    while offset < samples.len() {
        let end = (offset + hop).min(samples.len());
        let chunk = &samples[offset..end];
        let rms = compute_rms(chunk);
        let zcr = compute_zcr(chunk);
        let viseme = classify_viseme(rms, zcr);
        keys.push(VisemeKey {
            time_s: offset as f64 / sr as f64,
            viseme,
            energy: rms.clamp(0.0, 1.0),
        });
        offset = end;
    }
    keys
}

fn compute_rms(chunk: &[f32]) -> f64 {
    if chunk.is_empty() {
        return 0.0;
    }
    let sum: f64 = chunk
        .iter()
        .map(|&s| {
            let v = if s.is_finite() { f64::from(s) } else { 0.0 };
            v * v
        })
        .sum();
    (sum / chunk.len() as f64).sqrt()
}

fn compute_zcr(chunk: &[f32]) -> f64 {
    if chunk.len() < 2 {
        return 0.0;
    }
    let mut crossings = 0usize;
    for w in chunk.windows(2) {
        let a = if w[0].is_finite() { w[0] } else { 0.0 };
        let b = if w[1].is_finite() { w[1] } else { 0.0 };
        if (a >= 0.0 && b < 0.0) || (a < 0.0 && b >= 0.0) {
            crossings += 1;
        }
    }
    crossings as f64 / (chunk.len() - 1) as f64
}

fn classify_viseme(rms: f64, zcr: f64) -> Viseme {
    if rms < 0.02 {
        Viseme::Rest
    } else if rms < 0.06 {
        if zcr > 0.3 { Viseme::Ff } else { Viseme::Mm }
    } else if zcr > 0.35 {
        Viseme::Th
    } else if zcr > 0.22 {
        Viseme::Ee
    } else if zcr > 0.14 {
        Viseme::Ll
    } else if rms > 0.35 {
        Viseme::Ah
    } else if rms > 0.2 {
        Viseme::Oh
    } else {
        Viseme::Oo
    }
}

impl PuppetRigScene {
    pub fn apply_head_pose(&mut self, input: HeadPoseInput) -> HeadPoseRig {
        let yaw = clamp_finite(input.yaw_deg, -90.0, 90.0, 0.0);
        let pitch = clamp_finite(input.pitch_deg, -60.0, 60.0, 0.0);
        let roll = clamp_finite(input.roll_deg, -45.0, 45.0, 0.0);
        let blink = clamp_finite(input.blink, 0.0, 1.0, 0.0);
        let mouth_open = clamp_finite(input.mouth_open, 0.0, 1.0, 0.0);
        let rig = HeadPoseRig {
            head_offset: Vec2::new(yaw / 90.0 * 0.18, pitch / 60.0 * 0.12),
            head_roll_rad: roll.to_radians(),
            eye_open: (1.0 - blink).clamp(0.0, 1.0),
            mouth_open,
            raw: HeadPoseInput { yaw_deg: yaw, pitch_deg: pitch, roll_deg: roll, blink, mouth_open },
        };
        self.head_pose = rig.clone();
        rig
    }

    pub fn render_preview(&self, canvas: &mut PreviewCanvas) {
        canvas.draw_grid(28, OBSIDIAN_GRID);
        let cx = canvas.width as i32 / 2;
        let cy = canvas.height as i32 / 2;
        let hx = cx + (self.head_pose.head_offset.x * 160.0).round() as i32;
        let hy = cy - 42 + (self.head_pose.head_offset.y * 160.0).round() as i32;
        canvas.draw_circle(hx, hy, 26, ACCENT_CYAN, false);
        let eye_h = (self.head_pose.eye_open * 6.0).round().max(1.0) as i32;
        canvas.fill_rect(hx - 12, hy - 8, 6, eye_h, OBSIDIAN_INK);
        canvas.fill_rect(hx + 6, hy - 8, 6, eye_h, OBSIDIAN_INK);
        let mouth_h = (2.0 + self.head_pose.mouth_open * 12.0).round() as i32;
        canvas.fill_rect(hx - 8, hy + 8, 16, mouth_h, ACCENT_AMBER);
        // Torso & arms
        canvas.draw_line(cx, hy + 26, cx, cy + 44, ACCENT_CYAN);
        let (s, e, w) = solve_two_bone_ik(
            Vec2::new(cx as f64, (hy + 34) as f64),
            Vec2::new(
                cx as f64 + 62.0 + finite_or(self.ik_target.x, 0.0) * 80.0,
                cy as f64 + finite_or(self.ik_target.y, 0.0) * 80.0,
            ),
            48.0,
            44.0,
        );
        canvas.draw_line(s.x as i32, s.y as i32, e.x as i32, e.y as i32, ACCENT_CYAN);
        canvas.draw_line(e.x as i32, e.y as i32, w.x as i32, w.y as i32, ACCENT_AMBER);
        canvas.draw_circle(e.x as i32, e.y as i32, 3, OBSIDIAN_INK, true);
        canvas.draw_circle(w.x as i32, w.y as i32, 4, ACCENT_AMBER, true);
    }
}
