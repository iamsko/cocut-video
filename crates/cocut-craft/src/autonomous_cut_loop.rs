//! Autonomous self-improving cut loop (`#25`).
//!
//! Forks candidate edits inside [`crate::superpowers::MultiverseTree`],
//! critiques contrast, face overlap, black gaps, LUFS loudness, pacing, and
//! hook energy, applies deterministic corrective passes, guarantees monotonic
//! score convergence, and promotes the winning branch.

#![forbid(unsafe_code)]
#![cfg_attr(
    not(test),
    deny(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::unimplemented,
        clippy::todo,
        clippy::unreachable
    )
)]

use serde::{Deserialize, Serialize};

use crate::superpowers::MultiverseTree;

/// Quantitative quality telemetry for one timeline cut candidate.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CutCandidateMetrics {
    pub contrast_ratio: f32,
    pub face_overlap_ratio: f32,
    pub black_gap_frames: u32,
    pub lufs_integrated: f32,
    pub pacing_asl_sec: f32,
    pub target_asl_sec: f32,
    pub hook_energy: f32,
}

impl Default for CutCandidateMetrics {
    fn default() -> Self {
        Self {
            contrast_ratio: 5.2,
            face_overlap_ratio: 0.0,
            black_gap_frames: 0,
            lufs_integrated: -14.0,
            pacing_asl_sec: 2.2,
            target_asl_sec: 2.2,
            hook_energy: 0.8,
        }
    }
}

impl CutCandidateMetrics {
    /// Deterministic quality score in `0.0..=100.0`.
    pub fn score(&self) -> f32 {
        let mut s = 100.0_f32;
        if self.contrast_ratio < 4.5 {
            s -= ((4.5 - self.contrast_ratio.max(0.0)) * 7.0).min(24.0);
        }
        s -= (self.face_overlap_ratio.clamp(0.0, 1.0) * 45.0).min(25.0);
        s -= ((self.black_gap_frames as f32) * 4.5).min(20.0);
        let lufs_err = (self.lufs_integrated - (-14.0)).abs();
        if lufs_err > 0.8 {
            s -= ((lufs_err - 0.8) * 2.5).min(15.0);
        }
        let target = self.target_asl_sec.max(0.4);
        let pacing_err = (self.pacing_asl_sec - target).abs();
        if pacing_err > 0.25 {
            s -= ((pacing_err - 0.25) * 6.0).min(10.0);
        }
        if self.hook_energy < 0.7 {
            s -= ((0.7 - self.hook_energy.max(0.0)) * 12.0).min(6.0);
        }
        s.clamp(0.0, 100.0)
    }
}

/// Actionable critique finding emitted for a candidate cut.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CutCritiqueIssue {
    pub category: String,
    pub severity: f32,
    pub message: String,
    pub suggested_fix: String,
}

/// Per-round execution trace inside [`AutonomousCutLoop::run_refinement_loop`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CutLoopIterationReport {
    pub round: usize,
    pub branch_id: u64,
    pub score_before: f32,
    pub score_after: f32,
    pub issues: Vec<CutCritiqueIssue>,
    pub metrics_after: CutCandidateMetrics,
    pub promoted: bool,
}

/// Final result of the self-improving multiverse cut loop.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CutLoopResult {
    pub initial_score: f32,
    pub final_score: f32,
    pub winning_branch_id: u64,
    pub final_metrics: CutCandidateMetrics,
    pub iterations: Vec<CutLoopIterationReport>,
    pub converged: bool,
    pub tree: MultiverseTree,
}

/// Self-improving iterative critique-and-fix optimizer backed by [`MultiverseTree`].
#[derive(Clone, Copy, Debug, Default)]
pub struct AutonomousCutLoop;

impl AutonomousCutLoop {
    /// Inspect, fork, refine, monotonically score, and promote the winning branch.
    pub fn run_refinement_loop(initial: CutCandidateMetrics, max_rounds: usize) -> CutLoopResult {
        let initial_sanitized = sanitize_metrics(initial);
        let initial_score = initial_sanitized.score();
        let root_json = serde_json::to_string(&initial_sanitized).unwrap_or_else(|_| "{}".into());
        let mut tree = MultiverseTree::new("initial_cut", root_json, 0);

        let mut best_branch_id = tree.active_id();
        let mut best_metrics = initial_sanitized;
        let mut best_score = initial_score;
        let mut iterations = Vec::with_capacity(max_rounds.min(16));
        let rounds = max_rounds.min(32);

        for round in 1..=rounds {
            let issues = critique(&best_metrics);
            if issues.is_empty() {
                break;
            }
            let candidate = apply_corrective_pass(&best_metrics, &issues);
            let candidate_score = candidate.score();
            let promoted = candidate_score >= best_score;
            let state_json = serde_json::to_string(&candidate).unwrap_or_else(|_| "{}".into());
            let branch_id = tree.fork_branch(
                format!("round_{round}_refine"),
                state_json,
                (round as u64) * 1000,
            );
            let score_before = best_score;
            if promoted {
                let _ = tree.switch_branch(branch_id);
                best_branch_id = branch_id;
                best_score = candidate_score;
                best_metrics = candidate.clone();
            }
            iterations.push(CutLoopIterationReport {
                round,
                branch_id,
                score_before,
                score_after: best_score,
                issues,
                metrics_after: best_metrics.clone(),
                promoted,
            });
            if best_score >= 99.5 {
                break;
            }
        }

        let _ = tree.switch_branch(best_branch_id);
        let converged = best_score >= 95.0 || critique(&best_metrics).is_empty();
        CutLoopResult {
            initial_score,
            final_score: best_score,
            winning_branch_id: best_branch_id,
            final_metrics: best_metrics,
            iterations,
            converged,
            tree,
        }
    }
}

fn sanitize_metrics(mut m: CutCandidateMetrics) -> CutCandidateMetrics {
    m.contrast_ratio = if m.contrast_ratio.is_finite() { m.contrast_ratio.max(0.0) } else { 1.0 };
    m.face_overlap_ratio = if m.face_overlap_ratio.is_finite() {
        m.face_overlap_ratio.clamp(0.0, 1.0)
    } else {
        0.0
    };
    m.lufs_integrated = if m.lufs_integrated.is_finite() { m.lufs_integrated } else { -24.0 };
    m.target_asl_sec = if m.target_asl_sec.is_finite() { m.target_asl_sec.clamp(0.4, 20.0) } else { 2.2 };
    m.pacing_asl_sec = if m.pacing_asl_sec.is_finite() { m.pacing_asl_sec.max(0.1) } else { 4.0 };
    m.hook_energy = if m.hook_energy.is_finite() { m.hook_energy.clamp(0.0, 1.0) } else { 0.4 };
    m
}

fn critique(m: &CutCandidateMetrics) -> Vec<CutCritiqueIssue> {
    let mut out = Vec::new();
    if m.contrast_ratio < 4.5 {
        out.push(CutCritiqueIssue {
            category: "contrast".into(),
            severity: (4.5 - m.contrast_ratio).clamp(0.1, 4.5),
            message: format!("Caption/UI contrast {:.2}:1 is below WCAG AA 4.5:1", m.contrast_ratio),
            suggested_fix: "Boost scrim opacity and nudge text luminance".into(),
        });
    }
    if m.face_overlap_ratio > 0.02 {
        out.push(CutCritiqueIssue {
            category: "face_overlap".into(),
            severity: m.face_overlap_ratio,
            message: format!("Overlays cover {:.1}% of detected face box", m.face_overlap_ratio * 100.0),
            suggested_fix: "Shift overlays into lower safe band".into(),
        });
    }
    if m.black_gap_frames > 0 {
        out.push(CutCritiqueIssue {
            category: "black_gaps".into(),
            severity: m.black_gap_frames as f32,
            message: format!("Detected {} unintended black gap frame(s)", m.black_gap_frames),
            suggested_fix: "Ripple-close zero-luma edit gaps".into(),
        });
    }
    let lufs_err = (m.lufs_integrated - (-14.0)).abs();
    if lufs_err > 0.8 {
        out.push(CutCritiqueIssue {
            category: "loudness".into(),
            severity: lufs_err,
            message: format!("Loudness {:.1} LUFS misses -14.0 LUFS target", m.lufs_integrated),
            suggested_fix: "Apply normalize limiter pass toward -14.0 LUFS".into(),
        });
    }
    let pacing_err = (m.pacing_asl_sec - m.target_asl_sec).abs();
    if pacing_err > 0.25 {
        out.push(CutCritiqueIssue {
            category: "pacing".into(),
            severity: pacing_err,
            message: format!(
                "ASL {:.2}s drifts from target {:.2}s",
                m.pacing_asl_sec, m.target_asl_sec
            ),
            suggested_fix: "Trim/extend B-roll handles toward target ASL".into(),
        });
    }
    if m.hook_energy < 0.7 {
        out.push(CutCritiqueIssue {
            category: "hook_energy".into(),
            severity: 0.7 - m.hook_energy,
            message: format!("Opening hook energy {:.2} is below 0.70 target", m.hook_energy),
            suggested_fix: "Move peak motion beat into first 2.0s".into(),
        });
    }
    out
}

fn apply_corrective_pass(m: &CutCandidateMetrics, issues: &[CutCritiqueIssue]) -> CutCandidateMetrics {
    let mut next = m.clone();
    for issue in issues {
        match issue.category.as_str() {
            "contrast" => {
                next.contrast_ratio = (next.contrast_ratio + (4.9 - next.contrast_ratio) * 0.65)
                    .min(7.5);
            }
            "face_overlap" => {
                next.face_overlap_ratio = (next.face_overlap_ratio * 0.25).max(0.0);
                if next.face_overlap_ratio < 0.015 {
                    next.face_overlap_ratio = 0.0;
                }
            }
            "black_gaps" => {
                next.black_gap_frames = next.black_gap_frames.saturating_sub(2);
            }
            "loudness" => {
                next.lufs_integrated += (-14.0 - next.lufs_integrated) * 0.7;
            }
            "pacing" => {
                next.pacing_asl_sec += (next.target_asl_sec - next.pacing_asl_sec) * 0.65;
            }
            "hook_energy" => {
                next.hook_energy = (next.hook_energy + (0.82 - next.hook_energy) * 0.65).min(0.95);
            }
            _ => {}
        }
    }
    next
}

#[cfg(test)]
mod tests {
    use crate::autonomous_cut_loop::{AutonomousCutLoop, CutCandidateMetrics};

    #[test]
    fn loop_converges_monotonically_and_promotes_winning_branch() {
        let initial = CutCandidateMetrics {
            contrast_ratio: 2.1,
            face_overlap_ratio: 0.42,
            black_gap_frames: 4,
            lufs_integrated: -22.5,
            pacing_asl_sec: 5.0,
            target_asl_sec: 1.8,
            hook_energy: 0.35,
        };
        let res = AutonomousCutLoop::run_refinement_loop(initial, 6);
        assert!(res.final_score > res.initial_score + 40.0);
        assert!(res.converged);
        assert_eq!(res.tree.active_id(), res.winning_branch_id);
        assert!(res.winning_branch_id > 1);
        assert!(!res.iterations.is_empty());

        let mut prev = res.initial_score;
        for step in &res.iterations {
            assert!(step.score_after >= prev);
            prev = step.score_after;
        }
    }

    #[test]
    fn already_clean_cut_stops_immediately() {
        let res = AutonomousCutLoop::run_refinement_loop(CutCandidateMetrics::default(), 5);
        assert!(res.converged);
        assert_eq!(res.final_score, res.initial_score);
        assert_eq!(res.winning_branch_id, 1);
        assert!(res.iterations.is_empty());
    }
}
