//! #1 3D Event & Crime-Scene Studio.
//!
//! Dark-glass 3D architectural shells (rooms, streets, buildings, cabins),
//! Fresnel-rim glowing mannequins, laser sightline cones with distance readouts,
//! CCTV corner overlay metadata/timestamps, and cubic Hermite fly-through camera paths.

use serde::{Deserialize, Serialize};

use crate::math::{
    ACCENT_CYAN, ACCENT_RED, OBSIDIAN_GRID, OBSIDIAN_INK, PreviewCanvas, Vec3, clamp_finite,
    finite_or,
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RoomKind {
    #[default]
    Room,
    Street,
    Building,
    Cabin,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RoomArchitecture {
    pub kind: RoomKind,
    pub label: String,
    pub width_m: f64,
    pub depth_m: f64,
    pub height_m: f64,
    pub glass_opacity: f64,
    pub wall_tint: [f32; 3],
}

impl Default for RoomArchitecture {
    fn default() -> Self {
        Self {
            kind: RoomKind::Room,
            label: "Exhibit Room A".into(),
            width_m: 8.0,
            depth_m: 10.0,
            height_m: 3.4,
            glass_opacity: 0.28,
            wall_tint: [0.16, 0.24, 0.34],
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Mannequin3d {
    pub id: String,
    pub position: Vec3,
    pub yaw_deg: f64,
    pub height_m: f64,
    pub pose: String,
    pub rim_color: [f32; 3],
    pub fresnel_power: f64,
}

impl Default for Mannequin3d {
    fn default() -> Self {
        Self {
            id: "subject_1".into(),
            position: Vec3::new(0.0, 0.0, 0.0),
            yaw_deg: 0.0,
            height_m: 1.78,
            pose: "standing".into(),
            rim_color: [0.22, 0.74, 0.97],
            fresnel_power: 2.8,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SightlineCone {
    pub id: String,
    pub origin: Vec3,
    pub target: Vec3,
    pub half_angle_deg: f64,
    pub distance_m: f64,
    pub color: [f32; 3],
}

impl SightlineCone {
    pub fn new(id: String, origin: Vec3, target: Vec3, half_angle_deg: f64) -> Self {
        let o = origin.sanitized();
        let t = target.sanitized();
        let dist = finite_or(o.distance(t), 0.0);
        Self {
            id,
            origin: o,
            target: t,
            half_angle_deg: clamp_finite(half_angle_deg, 0.5, 60.0, 6.0),
            distance_m: dist,
            color: [0.94, 0.27, 0.27],
        }
    }

    pub fn readout_label(&self) -> String {
        format!("{:.2} m", self.distance_m)
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CctvOverlaySpec {
    pub enabled: bool,
    pub camera_id: String,
    pub timestamp_iso: String,
    pub frame_counter: u64,
    pub show_reticle: bool,
}

impl Default for CctvOverlaySpec {
    fn default() -> Self {
        Self {
            enabled: true,
            camera_id: "CAM-04".into(),
            timestamp_iso: "2026-11-04T02:14:09Z".into(),
            frame_counter: 0,
            show_reticle: true,
        }
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct CameraHermiteKey {
    pub time_s: f64,
    pub position: Vec3,
    pub tangent: Vec3,
    pub target: Vec3,
    pub fov_deg: f64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CrimeScene3d {
    pub room: RoomArchitecture,
    pub mannequins: Vec<Mannequin3d>,
    pub sightlines: Vec<SightlineCone>,
    pub camera_path: Vec<CameraHermiteKey>,
    pub cctv: CctvOverlaySpec,
    pub playhead_s: f64,
}

impl Default for CrimeScene3d {
    fn default() -> Self {
        Self {
            room: RoomArchitecture::default(),
            mannequins: Vec::new(),
            sightlines: Vec::new(),
            camera_path: Vec::new(),
            cctv: CctvOverlaySpec::default(),
            playhead_s: 0.0,
        }
    }
}

/// Fresnel rim intensity `clamp((1 - |N·V|)^power, 0, 1)`.
pub fn fresnel_rim_intensity(normal: Vec3, view_dir: Vec3, power: f64) -> f64 {
    let n = normal.sanitized().normalized();
    let v = view_dir.sanitized().normalized();
    let ndotv = n.dot(v).abs().clamp(0.0, 1.0);
    let p = clamp_finite(power, 0.25, 16.0, 2.5);
    (1.0 - ndotv).powf(p).clamp(0.0, 1.0)
}

/// Evaluate cubic Hermite camera position, target, and FOV at `time_s`.
pub fn evaluate_camera_hermite(keys: &[CameraHermiteKey], time_s: f64) -> (Vec3, Vec3, f64) {
    let t = finite_or(time_s, 0.0);
    if keys.is_empty() {
        return (Vec3::new(0.0, 3.2, 8.5), Vec3::new(0.0, 1.2, 0.0), 42.0);
    }
    if keys.len() == 1 || t <= keys[0].time_s {
        let k = &keys[0];
        return (
            k.position.sanitized(),
            k.target.sanitized(),
            clamp_finite(k.fov_deg, 15.0, 110.0, 42.0),
        );
    }
    let last = &keys[keys.len() - 1];
    if t >= last.time_s {
        return (
            last.position.sanitized(),
            last.target.sanitized(),
            clamp_finite(last.fov_deg, 15.0, 110.0, 42.0),
        );
    }
    let mut pair = (&keys[0], &keys[1]);
    for w in keys.windows(2) {
        if t >= w[0].time_s && t <= w[1].time_s {
            pair = (&w[0], &w[1]);
            break;
        }
    }
    let dt = (pair.1.time_s - pair.0.time_s).max(1e-6);
    let u = clamp_finite((t - pair.0.time_s) / dt, 0.0, 1.0, 0.0);
    let u2 = u * u;
    let u3 = u2 * u;
    let h00 = 2.0 * u3 - 3.0 * u2 + 1.0;
    let h10 = u3 - 2.0 * u2 + u;
    let h01 = -2.0 * u3 + 3.0 * u2;
    let h11 = u3 - u2;
    let pos = pair
        .0
        .position
        .sanitized()
        .scale(h00)
        .add(pair.0.tangent.sanitized().scale(h10 * dt))
        .add(pair.1.position.sanitized().scale(h01))
        .add(pair.1.tangent.sanitized().scale(h11 * dt));
    let tgt = pair.0.target.sanitized().lerp(pair.1.target.sanitized(), u);
    let fov = clamp_finite(
        pair.0.fov_deg + (pair.1.fov_deg - pair.0.fov_deg) * u,
        15.0,
        110.0,
        42.0,
    );
    (pos.sanitized(), tgt.sanitized(), fov)
}

impl CrimeScene3d {
    pub fn build_room(
        &mut self,
        kind: RoomKind,
        label: String,
        width_m: f64,
        depth_m: f64,
        height_m: f64,
        glass_opacity: f64,
    ) {
        self.room = RoomArchitecture {
            kind,
            label,
            width_m: clamp_finite(width_m, 2.0, 200.0, 8.0),
            depth_m: clamp_finite(depth_m, 2.0, 200.0, 10.0),
            height_m: clamp_finite(height_m, 2.0, 40.0, 3.4),
            glass_opacity: clamp_finite(glass_opacity, 0.05, 0.95, 0.28),
            wall_tint: self.room.wall_tint,
        };
    }

    pub fn add_mannequin(&mut self, mut m: Mannequin3d) {
        m.position = m.position.sanitized();
        m.yaw_deg = finite_or(m.yaw_deg, 0.0);
        m.height_m = clamp_finite(m.height_m, 0.4, 3.0, 1.78);
        m.fresnel_power = clamp_finite(m.fresnel_power, 0.25, 16.0, 2.8);
        self.mannequins.push(m);
    }

    pub fn add_sightline(&mut self, cone: SightlineCone) -> f64 {
        let d = cone.distance_m;
        self.sightlines.push(cone);
        d
    }

    pub fn set_camera_path(&mut self, mut keys: Vec<CameraHermiteKey>) {
        keys.sort_by(|a, b| {
            finite_or(a.time_s, 0.0).total_cmp(&finite_or(b.time_s, 0.0))
        });
        for k in &mut keys {
            k.time_s = finite_or(k.time_s, 0.0);
            k.position = k.position.sanitized();
            k.tangent = k.tangent.sanitized();
            k.target = k.target.sanitized();
            k.fov_deg = clamp_finite(k.fov_deg, 15.0, 110.0, 42.0);
        }
        self.camera_path = keys;
    }

    pub fn sample_camera(&self, time_s: f64) -> (Vec3, Vec3, f64) {
        evaluate_camera_hermite(&self.camera_path, time_s)
    }

    pub fn render_preview(&self, canvas: &mut PreviewCanvas) {
        canvas.draw_grid(24, OBSIDIAN_GRID);
        let cx = canvas.width as f64 * 0.5;
        let cy = canvas.height as f64 * 0.56;
        let scale = (canvas.width.min(canvas.height) as f64) * 0.065;
        let project = |p: Vec3| -> (i32, i32) {
            let px = cx + (p.x - p.z * 0.35) * scale;
            let py = cy - p.y * scale + p.z * scale * 0.38;
            (px.round() as i32, py.round() as i32)
        };
        let hw = self.room.width_m * 0.5;
        let hd = self.room.depth_m * 0.5;
        let hh = self.room.height_m;
        let floor = [
            project(Vec3::new(-hw, 0.0, -hd)),
            project(Vec3::new(hw, 0.0, -hd)),
            project(Vec3::new(hw, 0.0, hd)),
            project(Vec3::new(-hw, 0.0, hd)),
        ];
        let ceil = [
            project(Vec3::new(-hw, hh, -hd)),
            project(Vec3::new(hw, hh, -hd)),
            project(Vec3::new(hw, hh, hd)),
            project(Vec3::new(-hw, hh, hd)),
        ];
        for i in 0..4 {
            let j = (i + 1) % 4;
            canvas.draw_line(floor[i].0, floor[i].1, floor[j].0, floor[j].1, ACCENT_CYAN);
            canvas.draw_line(ceil[i].0, ceil[i].1, ceil[j].0, ceil[j].1, [0x2A, 0x52, 0x70, 0xCC]);
            canvas.draw_line(floor[i].0, floor[i].1, ceil[i].0, ceil[i].1, [0x2A, 0x52, 0x70, 0xAA]);
        }
        for m in &self.mannequins {
            let base = project(m.position);
            let head = project(Vec3::new(m.position.x, m.position.y + m.height_m, m.position.z));
            canvas.draw_line(base.0, base.1, head.0, head.1, ACCENT_CYAN);
            canvas.draw_circle(head.0, head.1, 6, ACCENT_CYAN, false);
            canvas.draw_circle(head.0, head.1, 3, OBSIDIAN_INK, true);
        }
        for s in &self.sightlines {
            let a = project(s.origin);
            let b = project(s.target);
            canvas.draw_line(a.0, a.1, b.0, b.1, ACCENT_RED);
            canvas.draw_circle(b.0, b.1, 4, ACCENT_RED, false);
        }
        if self.cctv.enabled {
            let w = canvas.width as i32;
            let h = canvas.height as i32;
            canvas.draw_line(12, 12, 34, 12, OBSIDIAN_INK);
            canvas.draw_line(12, 12, 12, 34, OBSIDIAN_INK);
            canvas.draw_line(w - 12, h - 12, w - 34, h - 12, OBSIDIAN_INK);
            canvas.draw_line(w - 12, h - 12, w - 12, h - 34, OBSIDIAN_INK);
            canvas.draw_circle(w - 22, 22, 4, ACCENT_RED, true);
        }
    }
}
