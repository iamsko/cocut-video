//! #10 Documentary Story & Tension Director.
//!
//! Hook -> Mystery -> Investigation -> Twist -> Climax -> Resolution tension curve
//! solver, automatic chapter title-card specs, sub-bass/drone tension swell audio
//! envelope, and lower-left source citation overlays.

use serde::{Deserialize, Serialize};

use crate::math::{
    ACCENT_AMBER, ACCENT_CYAN, ACCENT_RED, OBSIDIAN_GRID, OBSIDIAN_INK, OBSIDIAN_PANEL,
    PreviewCanvas, clamp_finite, finite_or, smoothstep,
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StoryPhase {
    #[default]
    Hook,
    Mystery,
    Investigation,
    Twist,
    Climax,
    Resolution,
}

impl StoryPhase {
    pub const ALL: [Self; 6] = [
        Self::Hook,
        Self::Mystery,
        Self::Investigation,
        Self::Twist,
        Self::Climax,
        Self::Resolution,
    ];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Hook => "Hook",
            Self::Mystery => "Mystery",
            Self::Investigation => "Investigation",
            Self::Twist => "Twist",
            Self::Climax => "Climax",
            Self::Resolution => "Resolution",
        }
    }

    pub const fn target_tension(self) -> f64 {
        match self {
            Self::Hook => 0.72,
            Self::Mystery => 0.45,
            Self::Investigation => 0.62,
            Self::Twist => 0.88,
            Self::Climax => 0.98,
            Self::Resolution => 0.28,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct StoryBeat {
    pub phase: StoryPhase,
    pub start_s: f64,
    pub end_s: f64,
    pub tension: f64,
    pub summary: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ChapterTitleCard {
    pub index: usize,
    pub title: String,
    pub phase: StoryPhase,
    pub start_s: f64,
    pub duration_s: f64,
    pub lower_third_accent: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SourceCitation {
    pub id: String,
    pub source_name: String,
    pub reference_date: String,
    pub url_or_archive: String,
    pub start_s: f64,
    pub end_s: f64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct StoryDirectorScene {
    pub title: String,
    pub total_duration_s: f64,
    pub beats: Vec<StoryBeat>,
    pub chapters: Vec<ChapterTitleCard>,
    pub citations: Vec<SourceCitation>,
    pub playhead_s: f64,
}

impl Default for StoryDirectorScene {
    fn default() -> Self {
        Self {
            title: "Documentary Cut".into(),
            total_duration_s: 360.0,
            beats: Vec::new(),
            chapters: Vec::new(),
            citations: Vec::new(),
            playhead_s: 0.0,
        }
    }
}

/// Evaluate interpolated tension curve & sub-bass/drone swell envelope at `time_s`.
/// Returns `(tension, sub_bass_db, drone_gain)`.
pub fn tension_audio_envelope(beats: &[StoryBeat], time_s: f64) -> (f64, f64, f64) {
    let t = finite_or(time_s, 0.0);
    let tension = if beats.is_empty() {
        0.35
    } else if let Some(b) = beats.iter().find(|b| t >= b.start_s && t <= b.end_s) {
        let dur = (b.end_s - b.start_s).max(1e-3);
        let u = smoothstep((t - b.start_s) / dur);
        let next_t = beats
            .iter()
            .find(|n| n.start_s >= b.end_s - 1e-3)
            .map_or(b.tension, |n| n.tension);
        clamp_finite(b.tension + (next_t - b.tension) * u * 0.35, 0.0, 1.0, 0.5)
    } else if t < beats[0].start_s {
        clamp_finite(beats[0].tension, 0.0, 1.0, 0.5)
    } else {
        clamp_finite(beats[beats.len() - 1].tension, 0.0, 1.0, 0.3)
    };
    let sub_bass_db = -30.0 + tension * 26.0;
    let drone_gain = (0.08 + tension * 0.72).clamp(0.0, 1.0);
    (tension, sub_bass_db, drone_gain)
}

impl StoryDirectorScene {
    pub fn plan_tension_arc(&mut self, title: String, total_duration_s: f64) {
        let dur = clamp_finite(total_duration_s, 10.0, 14_400.0, 360.0);
        let weights = [0.10, 0.16, 0.28, 0.14, 0.18, 0.14];
        let mut cursor = 0.0_f64;
        let mut beats = Vec::with_capacity(StoryPhase::ALL.len());
        for (phase, w) in StoryPhase::ALL.into_iter().zip(weights) {
            let end = cursor + dur * w;
            beats.push(StoryBeat {
                phase,
                start_s: cursor,
                end_s: end,
                tension: phase.target_tension(),
                summary: format!("{} beat", phase.label()),
            });
            cursor = end;
        }
        self.title = title;
        self.total_duration_s = dur;
        self.beats = beats;
    }

    pub fn generate_chapters(&mut self) -> &[ChapterTitleCard] {
        if self.beats.is_empty() {
            self.plan_tension_arc(self.title.clone(), self.total_duration_s);
        }
        self.chapters = self
            .beats
            .iter()
            .enumerate()
            .map(|(i, b)| ChapterTitleCard {
                index: i + 1,
                title: format!("CH {:02} — {}", i + 1, b.phase.label().to_uppercase()),
                phase: b.phase,
                start_s: b.start_s,
                duration_s: (b.end_s - b.start_s).min(4.5),
                lower_third_accent: "#38BDF8".into(),
            })
            .collect();
        &self.chapters
    }

    pub fn add_citation(&mut self, mut c: SourceCitation) {
        c.start_s = finite_or(c.start_s, 0.0).max(0.0);
        c.end_s = finite_or(c.end_s, c.start_s + 5.0).max(c.start_s + 0.5);
        self.citations.push(c);
    }

    pub fn render_preview(&self, canvas: &mut PreviewCanvas) {
        canvas.draw_grid(28, OBSIDIAN_GRID);
        let w = canvas.width as i32;
        let h = canvas.height as i32;
        let margin = 24;
        let span_w = (w - margin * 2).max(16) as f64;
        let span_h = (h - margin * 2).max(16) as f64;
        let base_y = h - margin;

        let mut prev = None;
        let samples = 48usize;
        let dur = self.total_duration_s.max(1.0);
        for i in 0..=samples {
            let frac = i as f64 / samples as f64;
            let (tension, _, _) = tension_audio_envelope(&self.beats, frac * dur);
            let px = margin + (frac * span_w).round() as i32;
            let py = base_y - (tension * span_h * 0.78).round() as i32;
            if let Some((x0, y0)) = prev {
                let col = if tension > 0.8 { ACCENT_RED } else { ACCENT_CYAN };
                canvas.draw_line(x0, y0, px, py, col);
            }
            prev = Some((px, py));
        }
        // Lower-left source citation bar preview.
        if !self.citations.is_empty() {
            canvas.fill_rect(18, h - 38, 120, 20, OBSIDIAN_PANEL);
            canvas.draw_line(18, h - 38, 18, h - 18, ACCENT_AMBER);
        }
        let ph_x = margin + ((self.playhead_s / dur).clamp(0.0, 1.0) * span_w).round() as i32;
        canvas.draw_line(ph_x, margin, ph_x, base_y, OBSIDIAN_INK);
    }
}
