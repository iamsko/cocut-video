//! #3 Cinema Data & Money-Scale Animator.
//!
//! Animated bar/line/crash charts, eased ticking billion-dollar counter formatter,
//! 3D isometric unit-stack scale comparator with camera pull-back, and force-directed
//! glowing node connection web synced to voice cue timestamps.

use serde::{Deserialize, Serialize};

use crate::math::{
    ACCENT_AMBER, ACCENT_CYAN, ACCENT_EMERALD, ACCENT_RED, OBSIDIAN_GRID, PreviewCanvas, Vec2,
    clamp_finite, ease_out_cubic, finite_or, hash_unit,
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChartKind {
    #[default]
    Bar,
    Line,
    Crash,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct ChartSeries {
    pub title: String,
    pub kind: ChartKind,
    pub labels: Vec<String>,
    pub values: Vec<f64>,
    pub reveal_t: f64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ScaleStackSpec {
    pub label: String,
    pub value: f64,
    pub unit_value: f64,
    pub stacks: usize,
    pub height_units: f64,
    pub pullback_factor: f64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ConnectionNode {
    pub id: String,
    pub label: String,
    pub position: Vec2,
    pub cue_time_s: f64,
    pub weight: f64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ConnectionEdge {
    pub from_id: String,
    pub to_id: String,
    pub strength: f64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CinemaDataScene {
    pub chart: ChartSeries,
    pub counter_target: f64,
    pub counter_prefix: String,
    pub counter_progress: f64,
    pub stacks: Vec<ScaleStackSpec>,
    pub nodes: Vec<ConnectionNode>,
    pub edges: Vec<ConnectionEdge>,
    pub playhead_s: f64,
}

impl Default for CinemaDataScene {
    fn default() -> Self {
        Self {
            chart: ChartSeries {
                title: "Market Trajectory".into(),
                kind: ChartKind::Bar,
                labels: Vec::new(),
                values: Vec::new(),
                reveal_t: 1.0,
            },
            counter_target: 0.0,
            counter_prefix: "$".into(),
            counter_progress: 1.0,
            stacks: Vec::new(),
            nodes: Vec::new(),
            edges: Vec::new(),
            playhead_s: 0.0,
        }
    }
}

/// Format an eased ticking money counter (handles millions, billions, trillions).
pub fn format_money_counter(target: f64, progress: f64, prefix: &str) -> (f64, String) {
    let eased = ease_out_cubic(progress);
    let val = finite_or(target, 0.0) * eased;
    let abs_v = val.abs();
    let sign = if val < 0.0 { "-" } else { "" };
    let formatted = if abs_v >= 1_000_000_000_000.0 {
        format!("{sign}{prefix}{:.2}T", abs_v / 1_000_000_000_000.0)
    } else if abs_v >= 1_000_000_000.0 {
        format!("{sign}{prefix}{:.2}B", abs_v / 1_000_000_000.0)
    } else if abs_v >= 1_000_000.0 {
        format!("{sign}{prefix}{:.2}M", abs_v / 1_000_000.0)
    } else if abs_v >= 1_000.0 {
        format!("{sign}{prefix}{:.1}K", abs_v / 1_000.0)
    } else {
        format!("{sign}{prefix}{:.0}", abs_v)
    };
    (val, formatted)
}

/// Compute 3D isometric unit-stack heights and camera pull-back factor.
pub fn compute_scale_stacks(items: &[(String, f64)], unit_value: f64) -> Vec<ScaleStackSpec> {
    let unit = clamp_finite(unit_value, 1e-6, 1e15, 1.0);
    let mut max_height = 1.0_f64;
    let raw: Vec<(String, f64, usize, f64)> = items
        .iter()
        .map(|(label, val)| {
            let v = finite_or(*val, 0.0).max(0.0);
            let h = (v / unit).max(0.0);
            if h > max_height {
                max_height = h;
            }
            let stacks = h.ceil().min(10_000.0) as usize;
            (label.clone(), v, stacks, h)
        })
        .collect();
    let pullback = (1.0 + max_height.ln_1p() * 0.45).clamp(1.0, 20.0);
    raw.into_iter()
        .map(|(label, value, stacks, height_units)| ScaleStackSpec {
            label,
            value,
            unit_value: unit,
            stacks,
            height_units,
            pullback_factor: pullback,
        })
        .collect()
}

/// Deterministic force-directed relaxation for glowing node connection web.
pub fn evaluate_connection_web(
    nodes: &[ConnectionNode],
    edges: &[ConnectionEdge],
    iterations: usize,
) -> Vec<ConnectionNode> {
    let mut out = nodes.to_vec();
    for (idx, n) in out.iter_mut().enumerate() {
        if n.position.length() < 1e-6 {
            let ang = hash_unit(idx as u64 + 7) * std::f64::consts::TAU;
            n.position = Vec2::new(ang.cos() * 0.4, ang.sin() * 0.4);
        }
        n.position = n.position.sanitized();
    }
    let steps = iterations.clamp(1, 64);
    for _ in 0..steps {
        apply_web_step(&mut out, edges);
    }
    out
}

fn apply_web_step(nodes: &mut [ConnectionNode], edges: &[ConnectionEdge]) {
    let len = nodes.len();
    let mut forces = vec![Vec2::new(0.0, 0.0); len];
    for i in 0..len {
        for j in (i + 1)..len {
            let d = nodes[i].position.sub(nodes[j].position);
            let dist = d.length().max(0.04);
            let rep = 0.015 / (dist * dist);
            let push = d.normalized().scale(rep.min(0.25));
            forces[i] = forces[i].add(push);
            forces[j] = forces[j].sub(push);
        }
    }
    for e in edges {
        let Some(ia) = nodes.iter().position(|n| n.id == e.from_id) else {
            continue;
        };
        let Some(ib) = nodes.iter().position(|n| n.id == e.to_id) else {
            continue;
        };
        let d = nodes[ib].position.sub(nodes[ia].position);
        let k = clamp_finite(e.strength, 0.05, 5.0, 1.0) * 0.08;
        let pull = d.scale(k);
        forces[ia] = forces[ia].add(pull);
        forces[ib] = forces[ib].sub(pull);
    }
    for (i, n) in nodes.iter_mut().enumerate() {
        let gravity = n.position.scale(-0.04);
        let next = n.position.add(forces[i].add(gravity));
        n.position = Vec2::new(
            clamp_finite(next.x, -0.92, 0.92, 0.0),
            clamp_finite(next.y, -0.92, 0.92, 0.0),
        );
    }
}

impl CinemaDataScene {
    pub fn build_chart(&mut self, title: String, kind: ChartKind, labels: Vec<String>, values: Vec<f64>) {
        let clean_vals: Vec<f64> = values.into_iter().map(|v| finite_or(v, 0.0)).collect();
        self.chart = ChartSeries {
            title,
            kind,
            labels,
            values: clean_vals,
            reveal_t: 1.0,
        };
    }

    pub fn render_preview(&self, canvas: &mut PreviewCanvas) {
        canvas.draw_grid(28, OBSIDIAN_GRID);
        let w = canvas.width as i32;
        let h = canvas.height as i32;
        let margin = 24;
        let chart_w = (w - margin * 2).max(16);
        let chart_h = (h - margin * 2).max(16);
        let baseline = h - margin;

        if !self.chart.values.is_empty() {
            let max_v = self
                .chart
                .values
                .iter()
                .fold(1.0_f64, |acc, v| acc.max(v.abs()));
            let n = self.chart.values.len();
            let step = chart_w as f64 / n as f64;
            let line_col = match self.chart.kind {
                ChartKind::Crash => ACCENT_RED,
                ChartKind::Line => ACCENT_CYAN,
                ChartKind::Bar => ACCENT_EMERALD,
            };
            let mut prev = None;
            for (i, &val) in self.chart.values.iter().enumerate() {
                let norm = (val.abs() / max_v).clamp(0.0, 1.0) * ease_out_cubic(self.chart.reveal_t);
                let bh = (norm * chart_h as f64 * 0.72).round() as i32;
                let cx = margin + ((i as f64 + 0.5) * step).round() as i32;
                if self.chart.kind == ChartKind::Bar {
                    let bw = (step * 0.62).max(4.0) as i32;
                    canvas.fill_rect(cx - bw / 2, baseline - bh, bw, bh, line_col);
                } else {
                    let py = baseline - bh;
                    if let Some((px0, py0)) = prev {
                        canvas.draw_line(px0, py0, cx, py, line_col);
                    }
                    canvas.draw_circle(cx, py, 3, ACCENT_AMBER, true);
                    prev = Some((cx, py));
                }
            }
        }
        for e in &self.edges {
            let (Some(a), Some(b)) = (
                self.nodes.iter().find(|n| n.id == e.from_id),
                self.nodes.iter().find(|n| n.id == e.to_id),
            ) else {
                continue;
            };
            let ax = ((a.position.x * 0.45 + 0.5) * w as f64).round() as i32;
            let ay = ((a.position.y * 0.45 + 0.5) * h as f64).round() as i32;
            let bx = ((b.position.x * 0.45 + 0.5) * w as f64).round() as i32;
            let by = ((b.position.y * 0.45 + 0.5) * h as f64).round() as i32;
            canvas.draw_line(ax, ay, bx, by, ACCENT_CYAN);
        }
        for n in &self.nodes {
            if n.cue_time_s <= self.playhead_s + 1e-6 {
                let nx = ((n.position.x * 0.45 + 0.5) * w as f64).round() as i32;
                let ny = ((n.position.y * 0.45 + 0.5) * h as f64).round() as i32;
                canvas.draw_circle(nx, ny, 5, ACCENT_AMBER, true);
            }
        }
    }
}
