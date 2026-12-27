//! Curated catalog of 10 studio-grade starter project templates.

use serde::{Deserialize, Serialize};

/// Primary production discipline for a starter template.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum TemplateCategory {
    Cinema,
    SocialVertical,
    Motion,
    ProductStage,
    Editorial,
    Audio,
    VectorSystem,
    Storyboard,
}

/// Complete starter blueprint ready to initialize a new CoCut project.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StarterTemplate {
    pub id: String,
    pub name: String,
    pub tagline: String,
    pub category: TemplateCategory,
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    pub aspect_label: String,
    pub primary_studio: String,
    pub starter_presets: Vec<String>,
    pub starter_layers: Vec<String>,
}

/// Immutable catalog of built-in starter templates.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StarterTemplateCatalog {
    templates: Vec<StarterTemplate>,
}

impl Default for StarterTemplateCatalog {
    fn default() -> Self {
        Self::default_catalog()
    }
}

impl StarterTemplateCatalog {
    /// Build the default catalog containing 10 pro starter templates.
    pub fn default_catalog() -> Self {
        Self {
            templates: vec![
                build_template(
                    TemplateSpec {
                        id: "cinema-doc-grade",
                        name: "Cinema Documentary Grade",
                        tagline: "Wide dynamic range narrative cut with filmic tone curve and dialogue stem bus.",
                        category: TemplateCategory::Cinema,
                        dims: (3840, 2160, 24),
                        aspect: "16:9",
                    },
                    "timeline",
                    &["Neutral Log Curve", "Halation Subtle", "24fps Film Gate"],
                    &["V2 Grade Adjustment", "V1 Primary Assembly", "A1 Dialogue", "A2 Ambience"],
                ),
                build_template(
                    TemplateSpec {
                        id: "vertical-launch-reel",
                        name: "Vertical Launch Reel",
                        tagline: "High-tempo 9:16 social cut pre-masked with safe-area guides and kinetic captions.",
                        category: TemplateCategory::SocialVertical,
                        dims: (1080, 1920, 60),
                        aspect: "9:16",
                    },
                    "timeline",
                    &["9:16 Safe Margins", "Beat-Sync Markers", "Crisp Loudness -14 LUFS"],
                    &["V3 Kinetic Captions", "V2 Product Cuts", "V1 Backdrop", "A1 Music Bed"],
                ),
                build_template(
                    TemplateSpec {
                        id: "broadcast-title-package",
                        name: "Broadcast Title Package",
                        tagline: "Modular lower thirds, bumper stingers, and safe-titled end cards ready for broadcast.",
                        category: TemplateCategory::Motion,
                        dims: (1920, 1080, 30),
                        aspect: "16:9",
                    },
                    "motion",
                    &["Broadcast Legal Clamp", "Ease-Out Quint Curves", "Lower Third Rig"],
                    &["Title Master", "Lower Third Alpha", "Accent Wipe", "End Slate"],
                ),
                build_template(
                    TemplateSpec {
                        id: "spatial-product-stage",
                        name: "Spatial Product Stage",
                        tagline: "Three-point virtual studio lighting rig paired with subtle orbital camera sweep.",
                        category: TemplateCategory::ProductStage,
                        dims: (3840, 2160, 30),
                        aspect: "16:9",
                    },
                    "lighting",
                    &["Key 5600K Softbox", "Warm 3400K Rim Strip", "Orbit Turntable"],
                    &["Hero Subject", "Shadow Catcher", "Cyclorama Floor", "Key Light Rig"],
                ),
                build_template(
                    TemplateSpec {
                        id: "editorial-print-lookbook",
                        name: "Editorial Print Lookbook",
                        tagline: "High-resolution portrait canvas calibrated for tonal consistency across photo spreads.",
                        category: TemplateCategory::Editorial,
                        dims: (2400, 3000, 1),
                        aspect: "4:5",
                    },
                    "photo",
                    &["Soft Highlight Roll-Off", "Fine Grain 35", "Grid Guides 12-Col"],
                    &["Typography Overlay", "Grade Stack", "Hero Still", "Paper Margin"],
                ),
                build_template(
                    TemplateSpec {
                        id: "kinetic-type-manifesto",
                        name: "Kinetic Type Manifesto",
                        tagline: "60 fps motion typography sequence built around rhythmic stagger and clean contrast.",
                        category: TemplateCategory::Motion,
                        dims: (1920, 1080, 60),
                        aspect: "16:9",
                    },
                    "motion",
                    &["60fps Crisp Motion", "Split-Word Stagger", "High-Contrast Monochrome"],
                    &["Headline Beat 01", "Headline Beat 02", "Accent Rule", "Obsidian Ground"],
                ),
                build_template(
                    TemplateSpec {
                        id: "multicam-studio-session",
                        name: "Multicam Studio Session",
                        tagline: "Three-angle live session template with synchronized scratch audio and loudness metering.",
                        category: TemplateCategory::Cinema,
                        dims: (3840, 2160, 25),
                        aspect: "16:9",
                    },
                    "timeline",
                    &["3-Cam Angle Grid", "Timecode Sync Lock", "Auto-Duck Bed"],
                    &["Cam A Wide", "Cam B Tight", "Cam C Profile", "Master Mix Bus"],
                ),
                build_template(
                    TemplateSpec {
                        id: "narrative-beat-sheet",
                        name: "Narrative Beat Sheet",
                        tagline: "Widescreen animatic and visual storyboard canvas with shot timing and voice notes.",
                        category: TemplateCategory::Storyboard,
                        dims: (2560, 1440, 24),
                        aspect: "16:9",
                    },
                    "storyboard",
                    &["Rule-of-Thirds Grid", "Panel Timing Tags", "Sketch Ink Preset"],
                    &["Frame Annotations", "Rough Panels", "Camera Arrows", "Dialogue Track"],
                ),
                build_template(
                    TemplateSpec {
                        id: "dialogue-mastering-suite",
                        name: "Dialogue Mastering Suite",
                        tagline: "Broadcast-ready voice cleanup and true-peak limited stem layout for documentary audio.",
                        category: TemplateCategory::Audio,
                        dims: (1920, 1080, 24),
                        aspect: "16:9",
                    },
                    "audio",
                    &["True Peak -1.0 dBFS", "Voice Clarity EQ", "Gentle De-Esser"],
                    &["VO Primary", "Guest Mic A", "Guest Mic B", "Music Stem"],
                ),
                build_template(
                    TemplateSpec {
                        id: "vector-identity-system",
                        name: "Vector Identity System",
                        tagline: "Resolution-independent geometric workspace for clean mark systems and icon sheets.",
                        category: TemplateCategory::VectorSystem,
                        dims: (2048, 2048, 1),
                        aspect: "1:1",
                    },
                    "vector",
                    &["Pixel-Aligned Grid", "Optical Balance Guides", "Export Slices 1x/2x"],
                    &["Monogram Geometry", "Wordmark Construction", "Spacing Guides", "Swatches"],
                ),
            ],
        }
    }

    /// Return all templates in catalog order.
    pub fn all(&self) -> &[StarterTemplate] {
        &self.templates
    }

    /// Find a template by its stable identifier.
    pub fn by_id(&self, id: &str) -> Option<&StarterTemplate> {
        self.templates.iter().find(|t| t.id == id)
    }

    /// Filter templates belonging to `category`.
    pub fn by_category(&self, category: TemplateCategory) -> Vec<&StarterTemplate> {
        self.templates
            .iter()
            .filter(|t| t.category == category)
            .collect()
    }

    /// Case-insensitive substring search across template name, tagline, and studio.
    pub fn search(&self, query: &str) -> Vec<&StarterTemplate> {
        let needle = query.trim().to_ascii_lowercase();
        if needle.is_empty() {
            return self.templates.iter().collect();
        }
        self.templates
            .iter()
            .filter(|t| {
                t.name.to_ascii_lowercase().contains(&needle)
                    || t.tagline.to_ascii_lowercase().contains(&needle)
                    || t.primary_studio.to_ascii_lowercase().contains(&needle)
            })
            .collect()
    }
}

#[derive(Clone, Copy)]
struct TemplateSpec<'a> {
    id: &'a str,
    name: &'a str,
    tagline: &'a str,
    category: TemplateCategory,
    dims: (u32, u32, u32),
    aspect: &'a str,
}

fn build_template(
    spec: TemplateSpec<'_>,
    primary_studio: &str,
    presets: &[&str],
    layers: &[&str],
) -> StarterTemplate {
    StarterTemplate {
        id: spec.id.to_string(),
        name: spec.name.to_string(),
        tagline: spec.tagline.to_string(),
        category: spec.category,
        width: spec.dims.0,
        height: spec.dims.1,
        fps: spec.dims.2,
        aspect_label: spec.aspect.to_string(),
        primary_studio: primary_studio.to_string(),
        starter_presets: presets.iter().map(|s| (*s).to_string()).collect(),
        starter_layers: layers.iter().map(|s| (*s).to_string()).collect(),
    }
}

#[cfg(test)]
mod tests {
    use crate::templates::{StarterTemplateCatalog, TemplateCategory};

    #[test]
    fn catalog_contains_ten_unique_pro_templates() {
        let catalog = StarterTemplateCatalog::default_catalog();
        assert_eq!(catalog.all().len(), 10);
        for t in catalog.all() {
            assert!(!t.name.contains("Make Logo"));
            assert!(!t.name.contains("Make Photo"));
            assert!(t.width > 0 && t.height > 0);
        }
        assert!(catalog.by_id("cinema-doc-grade").is_some());
        assert!(!catalog.by_category(TemplateCategory::Motion).is_empty());
        assert!(!catalog.search("vertical").is_empty());
    }
}
