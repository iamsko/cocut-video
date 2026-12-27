//! Pre-export project health inspector and deterministic one-click auto-fixer.

use serde::{Deserialize, Serialize};

/// Diagnostic severity level reported by [`ProjectHealthInspector`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum HealthSeverity {
    Info,
    Warning,
    Error,
}

/// Specific project risk category checked before final export.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum HealthCategory {
    MissingMedia,
    TruePeakClipping,
    LowDpiUpscale,
    SafeAreaClipping,
    Unproxied4k,
}

/// Single diagnostic issue discovered during inspection.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HealthIssue {
    pub id: String,
    pub category: HealthCategory,
    pub severity: HealthSeverity,
    pub target: String,
    pub message: String,
    pub auto_fixable: bool,
    pub resolved: bool,
}

/// Media asset snapshot fed into the health inspector.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MediaItemState {
    pub id: String,
    pub path: String,
    pub exists: bool,
    pub width: u32,
    pub height: u32,
    pub has_proxy: bool,
    pub relink_candidate: Option<String>,
}

/// Layer resolution snapshot for detecting low-DPI upscaling.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LayerScaleState {
    pub id: String,
    pub source_width: u32,
    pub source_height: u32,
    pub render_width: u32,
    pub render_height: u32,
}

/// Caption box bounds snapshot for 9:16 safe-area validation.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CaptionBoxState {
    pub id: String,
    pub text: String,
    pub canvas_width: u32,
    pub canvas_height: u32,
    pub left_px: f32,
    pub right_px: f32,
    pub top_px: f32,
    pub bottom_px: f32,
}

/// Complete snapshot of project health inputs.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct ProjectHealthInput {
    pub media: Vec<MediaItemState>,
    pub true_peak_dbfs: f32,
    pub layers: Vec<LayerScaleState>,
    pub captions: Vec<CaptionBoxState>,
}

/// Aggregated result produced by [`ProjectHealthInspector::inspect`] or [`ProjectHealthInspector::fix_all`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HealthReport {
    pub issues: Vec<HealthIssue>,
    pub applied_fixes: Vec<String>,
    pub passed: bool,
}

/// Configurable pre-flight health scanner and deterministic fixer.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ProjectHealthInspector {
    /// Maximum allowed audio true peak in dBFS (default `-1.0`).
    pub true_peak_limit_dbfs: f32,
    /// Maximum allowed upscale ratio before flagging low-DPI blur (default `1.5`).
    pub max_upscale_factor: f32,
    /// Horizontal safe margin ratio on 9:16 vertical canvases.
    pub vertical_safe_side_ratio: f32,
    /// Top safe margin ratio on 9:16 vertical canvases.
    pub vertical_safe_top_ratio: f32,
    /// Bottom safe margin ratio on 9:16 vertical canvases (UI overlays).
    pub vertical_safe_bottom_ratio: f32,
}

impl Default for ProjectHealthInspector {
    fn default() -> Self {
        Self {
            true_peak_limit_dbfs: -1.0,
            max_upscale_factor: 1.5,
            vertical_safe_side_ratio: 0.08,
            vertical_safe_top_ratio: 0.12,
            vertical_safe_bottom_ratio: 0.20,
        }
    }
}

impl ProjectHealthInspector {
    /// Scan the project snapshot without modifying it.
    pub fn inspect(&self, input: &ProjectHealthInput) -> HealthReport {
        let mut issues = Vec::new();
        self.scan_media(&input.media, &mut issues);
        self.scan_true_peak(input.true_peak_dbfs, &mut issues);
        self.scan_layers(&input.layers, &mut issues);
        self.scan_captions(&input.captions, &mut issues);
        let passed = issues.iter().all(|i| i.severity != HealthSeverity::Error);
        HealthReport {
            issues,
            applied_fixes: Vec::new(),
            passed,
        }
    }

    /// Deterministically fix all auto-fixable issues and return the post-fix report.
    pub fn fix_all(&self, input: &mut ProjectHealthInput) -> HealthReport {
        let mut applied_fixes = Vec::new();
        self.fix_media(&mut input.media, &mut applied_fixes);
        if input.true_peak_dbfs > self.true_peak_limit_dbfs {
            let old = input.true_peak_dbfs;
            input.true_peak_dbfs = self.true_peak_limit_dbfs;
            applied_fixes.push(format!(
                "Normalized true peak from {old:.2} dBFS to {:.2} dBFS",
                self.true_peak_limit_dbfs
            ));
        }
        self.fix_layers(&mut input.layers, &mut applied_fixes);
        self.fix_captions(&mut input.captions, &mut applied_fixes);

        let mut report = self.inspect(input);
        report.applied_fixes = applied_fixes;
        report
    }

    fn scan_media(&self, media: &[MediaItemState], out: &mut Vec<HealthIssue>) {
        for item in media {
            if !item.exists {
                let can_fix = item.relink_candidate.is_some();
                out.push(HealthIssue {
                    id: format!("missing-media:{}", item.id),
                    category: HealthCategory::MissingMedia,
                    severity: HealthSeverity::Error,
                    target: item.id.clone(),
                    message: format!("Missing media file: {}", item.path),
                    auto_fixable: can_fix,
                    resolved: false,
                });
            }
            if is_4k_or_larger(item.width, item.height) && !item.has_proxy {
                out.push(HealthIssue {
                    id: format!("unproxied-4k:{}", item.id),
                    category: HealthCategory::Unproxied4k,
                    severity: HealthSeverity::Warning,
                    target: item.id.clone(),
                    message: format!(
                        "Unproxied {}x{} stream may stall timeline scrubbing",
                        item.width, item.height
                    ),
                    auto_fixable: true,
                    resolved: false,
                });
            }
        }
    }

    fn scan_true_peak(&self, peak: f32, out: &mut Vec<HealthIssue>) {
        if peak.is_finite() && peak > self.true_peak_limit_dbfs {
            out.push(HealthIssue {
                id: "audio:true-peak".to_string(),
                category: HealthCategory::TruePeakClipping,
                severity: HealthSeverity::Error,
                target: "master-bus".to_string(),
                message: format!(
                    "Master true peak {peak:.2} dBFS exceeds {:.2} dBFS ceiling",
                    self.true_peak_limit_dbfs
                ),
                auto_fixable: true,
                resolved: false,
            });
        }
    }

    fn scan_layers(&self, layers: &[LayerScaleState], out: &mut Vec<HealthIssue>) {
        for layer in layers {
            if layer.source_width == 0 || layer.source_height == 0 {
                continue;
            }
            let scale_x = layer.render_width as f32 / layer.source_width as f32;
            let scale_y = layer.render_height as f32 / layer.source_height as f32;
            let factor = scale_x.max(scale_y);
            if factor > self.max_upscale_factor {
                out.push(HealthIssue {
                    id: format!("low-dpi:{}", layer.id),
                    category: HealthCategory::LowDpiUpscale,
                    severity: HealthSeverity::Warning,
                    target: layer.id.clone(),
                    message: format!(
                        "Layer upscaled {factor:.2}x ({}x{} -> {}x{})",
                        layer.source_width,
                        layer.source_height,
                        layer.render_width,
                        layer.render_height
                    ),
                    auto_fixable: true,
                    resolved: false,
                });
            }
        }
    }

    fn scan_captions(&self, captions: &[CaptionBoxState], out: &mut Vec<HealthIssue>) {
        for cap in captions {
            if !is_vertical_canvas(cap.canvas_width, cap.canvas_height) {
                continue;
            }
            let safe = self.vertical_safe_bounds(cap.canvas_width, cap.canvas_height);
            if cap.left_px < safe.0
                || cap.right_px > safe.1
                || cap.top_px < safe.2
                || cap.bottom_px > safe.3
            {
                out.push(HealthIssue {
                    id: format!("safe-area:{}", cap.id),
                    category: HealthCategory::SafeAreaClipping,
                    severity: HealthSeverity::Error,
                    target: cap.id.clone(),
                    message: format!(
                        "Caption '{}' extends outside 9:16 safe area",
                        cap.text
                    ),
                    auto_fixable: true,
                    resolved: false,
                });
            }
        }
    }

    fn fix_media(&self, media: &mut [MediaItemState], log: &mut Vec<String>) {
        for item in media {
            if !item.exists
                && let Some(candidate) = item.relink_candidate.clone()
            {
                item.path = candidate.clone();
                item.exists = true;
                log.push(format!("Relinked '{}' to {}", item.id, candidate));
            }
            if is_4k_or_larger(item.width, item.height) && !item.has_proxy {
                item.has_proxy = true;
                log.push(format!("Queued lightweight proxy for '{}'", item.id));
            }
        }
    }

    fn fix_layers(&self, layers: &mut [LayerScaleState], log: &mut Vec<String>) {
        for layer in layers {
            if layer.source_width == 0 || layer.source_height == 0 {
                continue;
            }
            let max_w = ((layer.source_width as f32) * self.max_upscale_factor).floor() as u32;
            let max_h = ((layer.source_height as f32) * self.max_upscale_factor).floor() as u32;
            if layer.render_width > max_w || layer.render_height > max_h {
                layer.render_width = layer.render_width.min(max_w.max(1));
                layer.render_height = layer.render_height.min(max_h.max(1));
                log.push(format!(
                    "Clamped '{}' render size to {}x{} to prevent low-DPI blur",
                    layer.id, layer.render_width, layer.render_height
                ));
            }
        }
    }

    fn fix_captions(&self, captions: &mut [CaptionBoxState], log: &mut Vec<String>) {
        for cap in captions {
            if !is_vertical_canvas(cap.canvas_width, cap.canvas_height) {
                continue;
            }
            let safe = self.vertical_safe_bounds(cap.canvas_width, cap.canvas_height);
            let old = (cap.left_px, cap.right_px, cap.top_px, cap.bottom_px);
            cap.left_px = cap.left_px.clamp(safe.0, safe.1);
            cap.right_px = cap.right_px.clamp(cap.left_px, safe.1);
            cap.top_px = cap.top_px.clamp(safe.2, safe.3);
            cap.bottom_px = cap.bottom_px.clamp(cap.top_px, safe.3);
            if old != (cap.left_px, cap.right_px, cap.top_px, cap.bottom_px) {
                log.push(format!("Clamped caption '{}' inside 9:16 safe area", cap.id));
            }
        }
    }

    fn vertical_safe_bounds(&self, w: u32, h: u32) -> (f32, f32, f32, f32) {
        let wf = w as f32;
        let hf = h as f32;
        (
            wf * self.vertical_safe_side_ratio,
            wf * (1.0 - self.vertical_safe_side_ratio),
            hf * self.vertical_safe_top_ratio,
            hf * (1.0 - self.vertical_safe_bottom_ratio),
        )
    }
}

#[inline]
fn is_4k_or_larger(w: u32, h: u32) -> bool {
    w.max(h) >= 3_840 || w.saturating_mul(h) >= 3_840 * 2_160
}

#[inline]
fn is_vertical_canvas(w: u32, h: u32) -> bool {
    h > w && w > 0
}

#[cfg(test)]
mod tests {
    use crate::health_check::{
        CaptionBoxState, HealthCategory, LayerScaleState, MediaItemState, ProjectHealthInput,
        ProjectHealthInspector,
    };

    #[test]
    fn inspector_detects_and_fixes_all_categories() {
        let mut input = ProjectHealthInput {
            media: vec![
                MediaItemState {
                    id: "clip-a".into(),
                    path: "missing.mov".into(),
                    exists: false,
                    width: 3840,
                    height: 2160,
                    has_proxy: false,
                    relink_candidate: Some("backup/clip-a.mov".into()),
                },
            ],
            true_peak_dbfs: 0.4,
            layers: vec![LayerScaleState {
                id: "logo".into(),
                source_width: 400,
                source_height: 400,
                render_width: 1200,
                render_height: 1200,
            }],
            captions: vec![CaptionBoxState {
                id: "cap-1".into(),
                text: "Hello".into(),
                canvas_width: 1080,
                canvas_height: 1920,
                left_px: 10.0,
                right_px: 1070.0,
                top_px: 50.0,
                bottom_px: 1850.0,
            }],
        };

        let inspector = ProjectHealthInspector::default();
        let before = inspector.inspect(&input);
        assert!(!before.passed);
        assert!(before.issues.iter().any(|i| i.category == HealthCategory::MissingMedia));
        assert!(before.issues.iter().any(|i| i.category == HealthCategory::Unproxied4k));
        assert!(before.issues.iter().any(|i| i.category == HealthCategory::TruePeakClipping));
        assert!(before.issues.iter().any(|i| i.category == HealthCategory::LowDpiUpscale));
        assert!(before.issues.iter().any(|i| i.category == HealthCategory::SafeAreaClipping));

        let after = inspector.fix_all(&mut input);
        assert!(after.passed);
        assert!(after.issues.is_empty());
        assert_eq!(after.applied_fixes.len(), 5);
    }
}
