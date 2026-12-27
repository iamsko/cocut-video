//! Post-export "Session Complete" wrap-up summary card metrics and formatting.

use crate::timelapse::TimelapseDuration;
use serde::{Deserialize, Serialize};

/// Raw metrics collected when a studio export completes.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct SessionWrapUpInput {
    pub project_name: String,
    pub session_duration_secs: u64,
    pub edits_applied: u64,
    pub layers_crafted: u64,
    pub exports_completed: u32,
    pub has_timelapse: bool,
    pub timelapse_duration: Option<TimelapseDuration>,
    pub review_link: Option<String>,
    pub output_paths: Vec<String>,
    pub health_passed: bool,
}

/// Ready-to-display summary payload for the post-export Session Complete card.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionWrapUpSummary {
    pub project_name: String,
    pub headline: String,
    pub formatted_duration: String,
    pub edits_applied: u64,
    pub layers_crafted: u64,
    pub exports_completed: u32,
    pub has_timelapse: bool,
    pub timelapse_label: Option<String>,
    pub review_link: Option<String>,
    pub output_paths: Vec<String>,
    pub health_passed: bool,
    pub health_label: String,
}

impl SessionWrapUpSummary {
    /// Build a presentation-ready summary card from raw session metrics.
    pub fn from_input(input: SessionWrapUpInput) -> Self {
        let formatted_duration = format_duration(input.session_duration_secs);
        let headline = if input.project_name.trim().is_empty() {
            "Session Complete".to_string()
        } else {
            format!("Session Complete — {}", input.project_name.trim())
        };
        let timelapse_label = if input.has_timelapse {
            let secs = input
                .timelapse_duration
                .unwrap_or(TimelapseDuration::S30)
                .seconds();
            Some(format!("{secs}s Creation Timelapse Ready"))
        } else {
            None
        };
        let health_label = if input.health_passed {
            "All pre-export checks passed".to_string()
        } else {
            "Review health warnings before publishing".to_string()
        };

        Self {
            project_name: input.project_name,
            headline,
            formatted_duration,
            edits_applied: input.edits_applied,
            layers_crafted: input.layers_crafted,
            exports_completed: input.exports_completed,
            has_timelapse: input.has_timelapse,
            timelapse_label,
            review_link: input.review_link,
            output_paths: input.output_paths,
            health_passed: input.health_passed,
            health_label,
        }
    }
}

/// Format elapsed seconds into concise human-readable duration (`"2h 14m"`, `"42m 08s"`, `"19s"`).
pub fn format_duration(secs: u64) -> String {
    let hours = secs / 3_600;
    let minutes = (secs % 3_600) / 60;
    let rem_secs = secs % 60;
    if hours > 0 {
        format!("{hours}h {minutes:02}m")
    } else if minutes > 0 {
        format!("{minutes}m {rem_secs:02}s")
    } else {
        format!("{rem_secs}s")
    }
}

#[cfg(test)]
mod tests {
    use crate::timelapse::TimelapseDuration;
    use crate::wrap_up::{SessionWrapUpInput, SessionWrapUpSummary, format_duration};

    #[test]
    fn formats_durations_cleanly() {
        assert_eq!(format_duration(19), "19s");
        assert_eq!(format_duration(2_528), "42m 08s");
        assert_eq!(format_duration(8_040), "2h 14m");
    }

    #[test]
    fn builds_complete_wrap_up_summary() {
        let summary = SessionWrapUpSummary::from_input(SessionWrapUpInput {
            project_name: "Autumn Cut".into(),
            session_duration_secs: 3_900,
            edits_applied: 142,
            layers_crafted: 18,
            exports_completed: 2,
            has_timelapse: true,
            timelapse_duration: Some(TimelapseDuration::S30),
            review_link: Some("https://review.cocut.local/s/abc123".into()),
            output_paths: vec!["renders/autumn_4k.mp4".into()],
            health_passed: true,
        });
        assert_eq!(summary.formatted_duration, "1h 05m");
        assert_eq!(
            summary.timelapse_label.as_deref(),
            Some("30s Creation Timelapse Ready")
        );
        assert!(summary.health_passed);
    }
}
