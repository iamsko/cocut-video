//! #8 "How It Works" X-Ray & Exploded-Parts Studio.
//!
//! Signed 3D cutaway slice plane with glowing cross-section rim highlight,
//! radial/axial part explosion trajectory solver (`explode_t in 0.0..=1.0`),
//! and non-overlapping leader-line label layout.

use serde::{Deserialize, Serialize};

use crate::math::{
    ACCENT_AMBER, ACCENT_CYAN, ACCENT_EMERALD, OBSIDIAN_GRID, OBSIDIAN_INK, PreviewCanvas, Vec2,
    Vec3, clamp_finite, ease_in_out_cubic, finite_or,
};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CutawayPlane {
    pub enabled: bool,
    pub normal: Vec3,
    pub offset: f64,
    pub rim_glow: f64,
    pub rim_color: [f32; 3],
}

impl Default for CutawayPlane {
    fn default() -> Self {
        Self {
            enabled: true,
            normal: Vec3::new(0.0, 0.0, 1.0),
            offset: 0.0,
            rim_glow: 0.9,
            rim_color: [0.22, 0.74, 0.97],
        }
    }
}

impl CutawayPlane {
    /// Signed distance from `point` to the cutaway slice plane.
    pub fn signed_distance(&self, point: Vec3) -> f64 {
        let n = self.normal.sanitized().normalized();
        point.sanitized().dot(n) - finite_or(self.offset, 0.0)
    }

    /// True when the point is sliced away (positive half-space).
    pub fn is_clipped(&self, point: Vec3) -> bool {
        self.enabled && self.signed_distance(point) > 0.0
    }

    /// Rim glow strength near the cross-section cut seam.
    pub fn rim_intensity(&self, point: Vec3, band_width: f64) -> f64 {
        if !self.enabled {
            return 0.0;
        }
        let bw = clamp_finite(band_width, 0.005, 5.0, 0.12);
        let d = self.signed_distance(point).abs();
        ((1.0 - d / bw).clamp(0.0, 1.0)) * clamp_finite(self.rim_glow, 0.0, 2.0, 0.9)
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ExplodedPart {
    pub id: String,
    pub label: String,
    pub rest_pos: Vec3,
    pub explode_dir: Vec3,
    pub explode_distance: f64,
    pub current_pos: Vec3,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct LeaderLabelLayout {
    pub id: String,
    pub label: String,
    pub anchor: Vec2,
    pub label_pos: Vec2,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct XrayExplodedScene {
    pub cutaway: CutawayPlane,
    pub parts: Vec<ExplodedPart>,
    pub explode_t: f64,
}

impl Default for XrayExplodedScene {
    fn default() -> Self {
        Self {
            cutaway: CutawayPlane::default(),
            parts: Vec::new(),
            explode_t: 0.0,
        }
    }
}

/// Arrange leader-line callout labels with minimum vertical separation so they never overlap.
pub fn layout_leader_labels(anchors: &[(String, String, Vec2)], min_gap: f64) -> Vec<LeaderLabelLayout> {
    let gap = clamp_finite(min_gap, 0.02, 0.4, 0.11);
    let mut left = Vec::new();
    let mut right = Vec::new();
    for (id, label, p) in anchors {
        let pt = p.sanitized();
        if pt.x < 0.0 {
            left.push((id.clone(), label.clone(), pt));
        } else {
            right.push((id.clone(), label.clone(), pt));
        }
    }
    let mut out = Vec::with_capacity(anchors.len());
    place_side(&mut left, -0.78, gap, &mut out);
    place_side(&mut right, 0.78, gap, &mut out);
    out
}

fn place_side(
    items: &mut [(String, String, Vec2)],
    side_x: f64,
    gap: f64,
    out: &mut Vec<LeaderLabelLayout>,
) {
    items.sort_by(|a, b| a.2.y.total_cmp(&b.2.y));
    let mut prev_y = -0.95_f64;
    for (id, label, anchor) in items.iter() {
        let mut ly = anchor.y.clamp(-0.85, 0.85);
        if ly < prev_y + gap {
            ly = prev_y + gap;
        }
        ly = ly.min(0.9);
        prev_y = ly;
        out.push(LeaderLabelLayout {
            id: id.clone(),
            label: label.clone(),
            anchor: *anchor,
            label_pos: Vec2::new(side_x, ly),
        });
    }
}

impl XrayExplodedScene {
    pub fn set_cutaway_plane(&mut self, enabled: bool, normal: Vec3, offset: f64, rim_glow: f64) {
        self.cutaway = CutawayPlane {
            enabled,
            normal: normal.sanitized().normalized(),
            offset: finite_or(offset, 0.0),
            rim_glow: clamp_finite(rim_glow, 0.0, 2.0, 0.9),
            rim_color: self.cutaway.rim_color,
        };
    }

    pub fn explode_parts(&mut self, explode_t: f64, new_parts: Option<Vec<ExplodedPart>>) {
        if let Some(parts) = new_parts {
            self.parts = parts;
        }
        let u = ease_in_out_cubic(explode_t);
        self.explode_t = clamp_finite(explode_t, 0.0, 1.0, 0.0);
        for p in &mut self.parts {
            p.rest_pos = p.rest_pos.sanitized();
            let dir = p.explode_dir.sanitized().normalized();
            let dist = clamp_finite(p.explode_distance, 0.0, 50.0, 0.8);
            p.explode_dir = dir;
            p.explode_distance = dist;
            p.current_pos = p.rest_pos.add(dir.scale(dist * u)).sanitized();
        }
    }

    pub fn render_preview(&self, canvas: &mut PreviewCanvas) {
        canvas.draw_grid(28, OBSIDIAN_GRID);
        let cx = canvas.width as f64 * 0.5;
        let cy = canvas.height as f64 * 0.5;
        let scale = canvas.width.min(canvas.height) as f64 * 0.24;
        if self.cutaway.enabled {
            let cut_x = (cx + self.cutaway.offset * scale * 0.5).round() as i32;
            canvas.draw_line(cut_x, 18, cut_x, canvas.height as i32 - 18, ACCENT_CYAN);
        }
        let mut anchors = Vec::with_capacity(self.parts.len());
        for (i, p) in self.parts.iter().enumerate() {
            let px = (cx + p.current_pos.x * scale).round() as i32;
            let py = (cy - p.current_pos.y * scale).round() as i32;
            let col = if i % 2 == 0 { ACCENT_CYAN } else { ACCENT_EMERALD };
            canvas.stroke_rect(px - 14, py - 10, 28, 20, col);
            canvas.draw_circle(px, py, 3, ACCENT_AMBER, true);
            anchors.push((p.id.clone(), p.label.clone(), Vec2::new(p.current_pos.x.clamp(-0.6, 0.6), (-p.current_pos.y).clamp(-0.8, 0.8))));
        }
        for lbl in layout_leader_labels(&anchors, 0.14) {
            let ax = (cx + lbl.anchor.x * scale).round() as i32;
            let ay = (cy + lbl.anchor.y * scale).round() as i32;
            let lx = ((lbl.label_pos.x * 0.5 + 0.5) * canvas.width as f64).round() as i32;
            let ly = ((lbl.label_pos.y * 0.5 + 0.5) * canvas.height as f64).round() as i32;
            canvas.draw_line(ax, ay, lx, ly, OBSIDIAN_INK);
            canvas.draw_circle(lx, ly, 3, ACCENT_AMBER, true);
        }
    }
}
