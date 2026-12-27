//! #7 History Timeline & Era Scroll Builder.
//!
//! Arbitrary era/year timeline (e.g. 1912 -> 1969 -> 2026), rolling film-reel odometer
//! date spinner kinematics, ink-stamp impact and typewriter reveal curves, and
//! directional motion-blurred whip-pan scroll state.

use serde::{Deserialize, Serialize};

use crate::math::{
    ACCENT_AMBER, ACCENT_CYAN, ACCENT_RED, OBSIDIAN_GRID, OBSIDIAN_INK, PreviewCanvas,
    clamp_finite, ease_in_out_cubic, ease_out_cubic, finite_or,
};

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct EraEvent {
    pub year: f64,
    pub title: String,
    pub subtitle: String,
    pub era_label: String,
    pub stamp_label: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct OdometerDigit {
    pub place: u32,
    pub digit: u8,
    pub roll_fraction: f64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ScrollSample {
    pub year: f64,
    pub velocity_years_per_s: f64,
    pub motion_blur_px: f64,
    pub digits: Vec<OdometerDigit>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct HistoryTimelineScene {
    pub events: Vec<EraEvent>,
    pub current_year: f64,
    pub target_year: f64,
    pub scroll_t: f64,
    pub stamp_t: f64,
    pub typewriter_t: f64,
}

impl Default for HistoryTimelineScene {
    fn default() -> Self {
        Self {
            events: Vec::new(),
            current_year: 1969.0,
            target_year: 2026.0,
            scroll_t: 0.0,
            stamp_t: 1.0,
            typewriter_t: 1.0,
        }
    }
}

/// Compute rolling film-reel odometer digits for an arbitrary year value.
pub fn compute_odometer_digits(year: f64) -> Vec<OdometerDigit> {
    let y = finite_or(year, 2000.0).clamp(-9999.0, 9999.0).abs();
    let base = y.floor() as u32;
    let frac = y.fract().clamp(0.0, 1.0);
    let places = [1000u32, 100, 10, 1];
    let mut out = Vec::with_capacity(places.len());
    for (i, &p) in places.iter().enumerate() {
        let digit = ((base / p) % 10) as u8;
        let carry = if i == places.len() - 1 {
            frac
        } else {
            let below = base % p;
            if below == p - 1 && frac > 0.7 {
                ((frac - 0.7) / 0.3).clamp(0.0, 1.0)
            } else {
                0.0
            }
        };
        out.push(OdometerDigit {
            place: p,
            digit,
            roll_fraction: carry,
        });
    }
    out
}

/// Ink-stamp impact scale and ink opacity curve (`t in 0..=1`).
pub fn ink_stamp_impact(t: f64) -> (f64, f64) {
    let u = clamp_finite(t, 0.0, 1.0, 1.0);
    if u < 0.2 {
        let p = ease_out_cubic(u / 0.2);
        (2.4 - 1.45 * p, p)
    } else {
        let settle = ease_out_cubic((u - 0.2) / 0.8);
        (0.95 + 0.05 * settle, 1.0)
    }
}

/// Deterministic typewriter revealed character count.
pub fn typewriter_reveal_count(text: &str, t: f64) -> usize {
    let u = clamp_finite(t, 0.0, 1.0, 1.0);
    let total = text.chars().count();
    ((total as f64) * u).round() as usize
}

impl HistoryTimelineScene {
    pub fn add_event(&mut self, mut ev: EraEvent) {
        ev.year = clamp_finite(ev.year, -9999.0, 9999.0, 2000.0);
        self.events.push(ev);
        self.events.sort_by(|a, b| a.year.total_cmp(&b.year));
    }

    pub fn scroll_to_year(&mut self, target_year: f64, progress: f64) -> ScrollSample {
        let from = finite_or(self.current_year, 1969.0);
        let to = clamp_finite(target_year, -9999.0, 9999.0, 2026.0);
        let u = clamp_finite(progress, 0.0, 1.0, 1.0);
        let eased = ease_in_out_cubic(u);
        let year = from + (to - from) * eased;
        let eps = 0.01;
        let e2 = ease_in_out_cubic((u + eps).min(1.0));
        let vel = ((to - from) * (e2 - eased)) / eps;
        let blur = (vel.abs() * 0.12).clamp(0.0, 32.0);
        self.target_year = to;
        self.scroll_t = u;
        self.current_year = year;
        ScrollSample {
            year,
            velocity_years_per_s: finite_or(vel, 0.0),
            motion_blur_px: blur,
            digits: compute_odometer_digits(year),
        }
    }

    pub fn render_preview(&self, canvas: &mut PreviewCanvas) {
        canvas.draw_grid(28, OBSIDIAN_GRID);
        let w = canvas.width as i32;
        let cy = canvas.height as i32 / 2;
        canvas.draw_line(20, cy, w - 20, cy, ACCENT_CYAN);
        let (min_y, max_y) = if self.events.len() >= 2 {
            (self.events[0].year, self.events[self.events.len() - 1].year.max(self.events[0].year + 1.0))
        } else {
            (1912.0, 2026.0)
        };
        let span = (max_y - min_y).max(1.0);
        for ev in &self.events {
            let frac = ((ev.year - min_y) / span).clamp(0.0, 1.0);
            let x = 32 + (frac * (w - 64) as f64).round() as i32;
            canvas.draw_line(x, cy - 28, x, cy + 28, ACCENT_AMBER);
            canvas.draw_circle(x, cy - 28, 5, ACCENT_AMBER, true);
        }
        let cur_frac = ((self.current_year - min_y) / span).clamp(0.0, 1.0);
        let px = 32 + (cur_frac * (w - 64) as f64).round() as i32;
        canvas.draw_line(px, 24, px, canvas.height as i32 - 24, ACCENT_RED);
        canvas.draw_circle(px, cy, 6, OBSIDIAN_INK, true);
    }
}
