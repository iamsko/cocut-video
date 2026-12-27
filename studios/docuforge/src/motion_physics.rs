//! #9 Real Motion Physics.
//!
//! Deterministic 120 Hz fixed-substep 2D/3D rigid-body & constraint solver:
//! mass, gravity, restitution bounce, friction, Verlet catenary cables,
//! domino-chain toppling waves, and flow-field crowd/traffic ribbon trails.

use serde::{Deserialize, Serialize};

use crate::math::{
    ACCENT_AMBER, ACCENT_CYAN, ACCENT_EMERALD, OBSIDIAN_GRID, PreviewCanvas, Vec2, Vec3,
    clamp_finite, finite_or,
};

pub const FIXED_PHYSICS_DT: f64 = 1.0 / 120.0;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RigidBody {
    pub id: String,
    pub position: Vec3,
    pub velocity: Vec3,
    pub mass: f64,
    pub radius: f64,
    pub restitution: f64,
    pub friction: f64,
}

impl Default for RigidBody {
    fn default() -> Self {
        Self {
            id: "body_1".into(),
            position: Vec3::new(0.0, 2.0, 0.0),
            velocity: Vec3::new(0.0, 0.0, 0.0),
            mass: 1.0,
            radius: 0.2,
            restitution: 0.62,
            friction: 0.15,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CatenaryCable {
    pub id: String,
    pub nodes: Vec<Vec3>,
    pub prev_nodes: Vec<Vec3>,
    pub seg_length: f64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct DominoBlock {
    pub x: f64,
    pub tilt_rad: f64,
    pub angular_vel: f64,
    pub fallen: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct DominoChain {
    pub id: String,
    pub spacing: f64,
    pub blocks: Vec<DominoBlock>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct FlowRibbonSample {
    pub position: Vec2,
    pub velocity: Vec2,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct MotionPhysicsScene {
    pub gravity: f64,
    pub floor_y: f64,
    pub bodies: Vec<RigidBody>,
    pub cables: Vec<CatenaryCable>,
    pub dominos: Vec<DominoChain>,
    pub elapsed_s: f64,
    pub total_substeps: u64,
}

impl Default for MotionPhysicsScene {
    fn default() -> Self {
        Self {
            gravity: -9.81,
            floor_y: 0.0,
            bodies: Vec::new(),
            cables: Vec::new(),
            dominos: Vec::new(),
            elapsed_s: 0.0,
            total_substeps: 0,
        }
    }
}

impl MotionPhysicsScene {
    pub fn add_body(&mut self, mut b: RigidBody) {
        b.position = b.position.sanitized();
        b.velocity = b.velocity.sanitized();
        b.mass = clamp_finite(b.mass, 0.01, 10_000.0, 1.0);
        b.radius = clamp_finite(b.radius, 0.01, 20.0, 0.2);
        b.restitution = clamp_finite(b.restitution, 0.0, 0.99, 0.62);
        b.friction = clamp_finite(b.friction, 0.0, 1.0, 0.15);
        self.bodies.push(b);
    }

    pub fn add_cable(&mut self, id: String, start: Vec3, end: Vec3, segments: usize, slack: f64) {
        let n = segments.clamp(2, 64);
        let a = start.sanitized();
        let b = end.sanitized();
        let mut nodes = Vec::with_capacity(n + 1);
        for i in 0..=n {
            let t = i as f64 / n as f64;
            nodes.push(a.lerp(b, t));
        }
        let seg_len = (a.distance(b) / n as f64) * clamp_finite(1.0 + slack, 1.0, 2.5, 1.08);
        self.cables.push(CatenaryCable {
            id,
            prev_nodes: nodes.clone(),
            nodes,
            seg_length: seg_len.max(1e-3),
        });
    }

    pub fn add_domino_chain(&mut self, id: String, count: usize, spacing: f64, impulse: f64) {
        let n = count.clamp(2, 128);
        let sp = clamp_finite(spacing, 0.05, 2.0, 0.35);
        let mut blocks = Vec::with_capacity(n);
        for i in 0..n {
            blocks.push(DominoBlock {
                x: i as f64 * sp,
                tilt_rad: 0.0,
                angular_vel: if i == 0 { clamp_finite(impulse, 0.2, 20.0, 4.5) } else { 0.0 },
                fallen: false,
            });
        }
        self.dominos.push(DominoChain { id, spacing: sp, blocks });
    }

    /// Advance the simulation deterministically using fixed 120 Hz substeps.
    pub fn step_simulation(&mut self, duration_s: f64) -> u64 {
        let dur = clamp_finite(duration_s, 0.0, 10.0, FIXED_PHYSICS_DT);
        let steps = ((dur / FIXED_PHYSICS_DT).round() as u64).clamp(1, 1200);
        for _ in 0..steps {
            self.step_bodies(FIXED_PHYSICS_DT);
            self.step_cables(FIXED_PHYSICS_DT);
            self.step_dominos(FIXED_PHYSICS_DT);
            self.total_substeps = self.total_substeps.saturating_add(1);
            self.elapsed_s += FIXED_PHYSICS_DT;
        }
        steps
    }

    fn step_bodies(&mut self, dt: f64) {
        let g = finite_or(self.gravity, -9.81);
        let floor = finite_or(self.floor_y, 0.0);
        for b in &mut self.bodies {
            b.velocity.y += g * dt;
            b.position = b.position.add(b.velocity.scale(dt)).sanitized();
            let min_y = floor + b.radius;
            if b.position.y < min_y {
                b.position.y = min_y;
                if b.velocity.y < 0.0 {
                    b.velocity.y = -b.velocity.y * b.restitution;
                }
                let damp = (1.0 - b.friction * dt * 8.0).clamp(0.0, 1.0);
                b.velocity.x *= damp;
                b.velocity.z *= damp;
            }
        }
    }

    fn step_cables(&mut self, dt: f64) {
        let g = finite_or(self.gravity, -9.81);
        for cable in &mut self.cables {
            let count = cable.nodes.len();
            if count < 3 {
                continue;
            }
            for i in 1..(count - 1) {
                let vel = cable.nodes[i].sub(cable.prev_nodes[i]).scale(0.985);
                cable.prev_nodes[i] = cable.nodes[i];
                cable.nodes[i] = cable.nodes[i]
                    .add(vel)
                    .add(Vec3::new(0.0, g * dt * dt, 0.0))
                    .sanitized();
            }
            for _ in 0..4 {
                for i in 0..(count - 1) {
                    let delta = cable.nodes[i + 1].sub(cable.nodes[i]);
                    let dist = delta.length().max(1e-6);
                    let diff = (dist - cable.seg_length) / dist;
                    let corr = delta.scale(diff * 0.5);
                    if i > 0 {
                        cable.nodes[i] = cable.nodes[i].add(corr);
                    }
                    if i + 1 < count - 1 {
                        cable.nodes[i + 1] = cable.nodes[i + 1].sub(corr);
                    }
                }
            }
        }
    }

    fn step_dominos(&mut self, dt: f64) {
        let max_tilt = 1.28_f64;
        for chain in &mut self.dominos {
            let n = chain.blocks.len();
            for i in 0..n {
                let b = &mut chain.blocks[i];
                if b.tilt_rad > 0.01 || b.angular_vel > 0.0 {
                    b.angular_vel += 9.5 * b.tilt_rad.sin() * dt;
                    b.tilt_rad += b.angular_vel * dt;
                    if b.tilt_rad >= max_tilt {
                        b.tilt_rad = max_tilt;
                        b.angular_vel = 0.0;
                        b.fallen = true;
                    }
                }
            }
            for i in 0..n.saturating_sub(1) {
                if chain.blocks[i].tilt_rad > 0.35 && chain.blocks[i + 1].angular_vel == 0.0 && !chain.blocks[i + 1].fallen {
                    chain.blocks[i + 1].angular_vel = 3.8;
                }
            }
        }
    }

    /// Generate a deterministic curl-like flow-field ribbon trail for crowd/traffic overlays.
    pub fn sample_flow_ribbon(&self, seed_pos: Vec2, steps: usize) -> Vec<FlowRibbonSample> {
        let count = steps.clamp(2, 64);
        let mut p = seed_pos.sanitized();
        let mut out = Vec::with_capacity(count);
        for _ in 0..count {
            let angle = (p.x * 2.1 + self.elapsed_s * 0.35).sin()
                + (p.y * 1.7 - self.elapsed_s * 0.2).cos();
            let v = Vec2::new(angle.cos(), angle.sin()).scale(0.06);
            out.push(FlowRibbonSample { position: p, velocity: v });
            p = p.add(v).sanitized();
        }
        out
    }

    pub fn render_preview(&self, canvas: &mut PreviewCanvas) {
        canvas.draw_grid(28, OBSIDIAN_GRID);
        let cx = canvas.width as f64 * 0.5;
        let floor_py = (canvas.height as f64 * 0.78).round() as i32;
        canvas.draw_line(18, floor_py, canvas.width as i32 - 18, floor_py, ACCENT_EMERALD);
        let scale = 36.0;
        for b in &self.bodies {
            let bx = (cx + b.position.x * scale).round() as i32;
            let by = (floor_py as f64 - (b.position.y - self.floor_y) * scale).round() as i32;
            let r = (b.radius * scale).max(4.0) as i32;
            canvas.draw_circle(bx, by, r, ACCENT_AMBER, true);
        }
        for cable in &self.cables {
            for win in cable.nodes.windows(2) {
                let x0 = (cx + win[0].x * scale).round() as i32;
                let y0 = (floor_py as f64 - win[0].y * scale).round() as i32;
                let x1 = (cx + win[1].x * scale).round() as i32;
                let y1 = (floor_py as f64 - win[1].y * scale).round() as i32;
                canvas.draw_line(x0, y0, x1, y1, ACCENT_CYAN);
            }
        }
        for chain in &self.dominos {
            for block in &chain.blocks {
                let bx = 48.0 + block.x * 38.0;
                let tx = bx + block.tilt_rad.sin() * 26.0;
                let ty = floor_py as f64 - block.tilt_rad.cos() * 26.0;
                canvas.draw_line(bx.round() as i32, floor_py, tx.round() as i32, ty.round() as i32, ACCENT_CYAN);
            }
        }
    }
}
