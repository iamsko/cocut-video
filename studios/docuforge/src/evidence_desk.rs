//! #2 Evidence Desk & Newspaper Highlighter.
//!
//! 3D perspective desk plane, document/PDF/court-exhibit cards, eased highlighter
//! strokes, magnifying-glass zoom lens, red-string catenary pinboard connector
//! solver, and moody warm spotlight falloff.

use serde::{Deserialize, Serialize};

use crate::math::{
    ACCENT_AMBER, ACCENT_RED, OBSIDIAN_GRID, OBSIDIAN_INK, OBSIDIAN_PANEL, PreviewCanvas, Vec2,
    clamp_finite, ease_out_cubic, finite_or,
};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct DocumentCard {
    pub id: String,
    pub title: String,
    pub excerpt: String,
    pub center: Vec2,
    pub size: Vec2,
    pub rotation_deg: f64,
    pub elevation: f64,
    pub pinned: bool,
}

impl Default for DocumentCard {
    fn default() -> Self {
        Self {
            id: "doc_1".into(),
            title: "Exhibit A — Ledger".into(),
            excerpt: "Redacted financial filing".into(),
            center: Vec2::new(0.0, 0.0),
            size: Vec2::new(0.32, 0.22),
            rotation_deg: -3.5,
            elevation: 0.02,
            pinned: true,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct HighlightStroke {
    pub doc_id: String,
    pub start: Vec2,
    pub end: Vec2,
    pub width: f64,
    pub color: [f32; 4],
    pub start_time_s: f64,
    pub duration_s: f64,
}

impl HighlightStroke {
    pub fn progress_at(&self, time_s: f64) -> f64 {
        let dur = clamp_finite(self.duration_s, 0.05, 60.0, 0.8);
        let raw = (finite_or(time_s, 0.0) - finite_or(self.start_time_s, 0.0)) / dur;
        ease_out_cubic(raw)
    }

    pub fn tip_at(&self, time_s: f64) -> Vec2 {
        self.start.sanitized().lerp(self.end.sanitized(), self.progress_at(time_s))
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct MagnifierLens {
    pub enabled: bool,
    pub center: Vec2,
    pub radius: f64,
    pub zoom: f64,
}

impl Default for MagnifierLens {
    fn default() -> Self {
        Self {
            enabled: false,
            center: Vec2::new(0.0, 0.0),
            radius: 0.16,
            zoom: 2.25,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PinboardLink {
    pub from_doc: String,
    pub to_doc: String,
    pub sag: f64,
    pub color: [f32; 3],
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct EvidenceDeskScene {
    pub tilt_deg: f64,
    pub spotlight_center: Vec2,
    pub spotlight_radius: f64,
    pub spotlight_warmth: f64,
    pub documents: Vec<DocumentCard>,
    pub highlights: Vec<HighlightStroke>,
    pub links: Vec<PinboardLink>,
    pub magnifier: MagnifierLens,
    pub playhead_s: f64,
}

impl Default for EvidenceDeskScene {
    fn default() -> Self {
        Self {
            tilt_deg: 28.0,
            spotlight_center: Vec2::new(0.0, -0.05),
            spotlight_radius: 0.65,
            spotlight_warmth: 0.82,
            documents: Vec::new(),
            highlights: Vec::new(),
            links: Vec::new(),
            magnifier: MagnifierLens::default(),
            playhead_s: 0.0,
        }
    }
}

/// Moody warm spotlight falloff in `0.0..=1.0`.
pub fn spotlight_falloff(point: Vec2, center: Vec2, radius: f64) -> f64 {
    let r = clamp_finite(radius, 0.05, 5.0, 0.65);
    let d = point.sanitized().distance(center.sanitized()) / r;
    (1.0 / (1.0 + d * d * 2.4)).clamp(0.0, 1.0)
}

/// Deterministic catenary curve approximation (hyperbolic cosine sag) for red pinboard strings.
pub fn solve_catenary_points(a: Vec2, b: Vec2, sag: f64, segments: usize) -> Vec<Vec2> {
    let pa = a.sanitized();
    let pb = b.sanitized();
    let n = segments.clamp(2, 128);
    let s = clamp_finite(sag, 0.0, 1.5, 0.12);
    let mut pts = Vec::with_capacity(n + 1);
    let k = 1.6_f64;
    let denom = (k.cosh() - 1.0).max(1e-6);
    for i in 0..=n {
        let t = i as f64 / n as f64;
        let x = pa.x + (pb.x - pa.x) * t;
        let base_y = pa.y + (pb.y - pa.y) * t;
        let u = t * 2.0 - 1.0;
        let drop = s * (1.0 - ((u * k).cosh() - 1.0) / denom);
        pts.push(Vec2::new(finite_or(x, 0.0), finite_or(base_y + drop, 0.0)));
    }
    pts
}

impl EvidenceDeskScene {
    pub fn place_document(&mut self, mut card: DocumentCard) {
        card.center = card.center.sanitized();
        card.size = Vec2::new(
            clamp_finite(card.size.x, 0.05, 1.5, 0.32),
            clamp_finite(card.size.y, 0.05, 1.5, 0.22),
        );
        card.rotation_deg = clamp_finite(card.rotation_deg, -180.0, 180.0, 0.0);
        card.elevation = clamp_finite(card.elevation, 0.0, 1.0, 0.02);
        self.documents.push(card);
    }

    pub fn add_highlight(&mut self, mut stroke: HighlightStroke) {
        stroke.start = stroke.start.sanitized();
        stroke.end = stroke.end.sanitized();
        stroke.width = clamp_finite(stroke.width, 0.004, 0.12, 0.025);
        stroke.start_time_s = finite_or(stroke.start_time_s, 0.0);
        stroke.duration_s = clamp_finite(stroke.duration_s, 0.05, 60.0, 0.8);
        self.highlights.push(stroke);
    }

    pub fn set_magnifier(&mut self, enabled: bool, center: Vec2, radius: f64, zoom: f64) {
        self.magnifier = MagnifierLens {
            enabled,
            center: center.sanitized(),
            radius: clamp_finite(radius, 0.04, 0.6, 0.16),
            zoom: clamp_finite(zoom, 1.0, 8.0, 2.25),
        };
    }

    pub fn link_pinboard(&mut self, from_doc: String, to_doc: String, sag: f64) -> Vec<Vec2> {
        let clamped_sag = clamp_finite(sag, 0.0, 1.0, 0.12);
        let a = self.doc_center(&from_doc).unwrap_or(Vec2::new(-0.25, -0.1));
        let b = self.doc_center(&to_doc).unwrap_or(Vec2::new(0.25, 0.1));
        self.links.push(PinboardLink {
            from_doc,
            to_doc,
            sag: clamped_sag,
            color: [0.94, 0.27, 0.27],
        });
        solve_catenary_points(a, b, clamped_sag, 16)
    }

    fn doc_center(&self, id: &str) -> Option<Vec2> {
        self.documents.iter().find(|d| d.id == id).map(|d| d.center)
    }

    pub fn render_preview(&self, canvas: &mut PreviewCanvas) {
        canvas.draw_grid(28, OBSIDIAN_GRID);
        let w = canvas.width as f64;
        let h = canvas.height as f64;
        let to_px = |p: Vec2| -> (i32, i32) {
            (((p.x * 0.5 + 0.5) * w).round() as i32, ((p.y * 0.5 + 0.5) * h).round() as i32)
        };
        for doc in &self.documents {
            let (cx, cy) = to_px(doc.center);
            let rw = (doc.size.x * w * 0.5).max(24.0) as i32;
            let rh = (doc.size.y * h * 0.5).max(18.0) as i32;
            canvas.fill_rect(cx - rw / 2, cy - rh / 2, rw, rh, OBSIDIAN_PANEL);
            canvas.stroke_rect(cx - rw / 2, cy - rh / 2, rw, rh, [0x46, 0x4E, 0x62, 0xFF]);
            if doc.pinned {
                canvas.draw_circle(cx, cy - rh / 2 + 5, 3, ACCENT_RED, true);
            }
        }
        for hl in &self.highlights {
            let a = to_px(hl.start);
            let b = to_px(hl.tip_at(self.playhead_s));
            for dy in -2..=2 {
                canvas.draw_line(a.0, a.1 + dy, b.0, b.1 + dy, [0xF5, 0x9E, 0x0B, 0xA0]);
            }
        }
        for link in &self.links {
            let a = self.doc_center(&link.from_doc).unwrap_or(Vec2::new(-0.3, -0.1));
            let b = self.doc_center(&link.to_doc).unwrap_or(Vec2::new(0.3, 0.1));
            let pts = solve_catenary_points(a, b, link.sag, 14);
            for win in pts.windows(2) {
                let p0 = to_px(win[0]);
                let p1 = to_px(win[1]);
                canvas.draw_line(p0.0, p0.1, p1.0, p1.1, ACCENT_RED);
            }
        }
        if self.magnifier.enabled {
            let (mcx, mcy) = to_px(self.magnifier.center);
            let r = (self.magnifier.radius * w.min(h) * 0.5).max(10.0) as i32;
            canvas.draw_circle(mcx, mcy, r, ACCENT_AMBER, false);
            canvas.draw_circle(mcx, mcy, r - 2, OBSIDIAN_INK, false);
        }
    }
}
