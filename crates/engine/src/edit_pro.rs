//! Edit (Video) Studio Pro state: Auto-Proxy 1/4-Res Cache Manager, Compound Clips &
//! Reusable Edit Templates Registry, and active timeline pro-FX state.

use std::collections::BTreeMap;

use cocut_render::pro_fx::{
    AdjustmentLayerSpec, AdjustmentLayerStack, AspectPreset, AutoReframeTrack,
    KineticCaptionConfig, ScreenStudioConfig, TransitionKind,
};
use cocut_scopes::shot_match::ShotMatchGrade;
use serde::{Deserialize, Serialize};

// ============================================================================
// 1. Auto-Proxy 1/4-Res Cache Manager
// ============================================================================

/// Proxy downscale factor for smooth weak-laptop 4K timeline scrubbing.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ProxyResolution {
    /// 1/4 resolution (e.g. 3840×2160 → 960×540, 16× fewer pixels).
    #[default]
    Quarter,
    /// 1/2 resolution (e.g. 3840×2160 → 1920×1080, 4× fewer pixels).
    Half,
}

impl ProxyResolution {
    pub fn divisor(self) -> u32 {
        match self {
            Self::Quarter => 4,
            Self::Half => 2,
        }
    }

    pub fn tag(self) -> &'static str {
        match self {
            Self::Quarter => "qtr",
            Self::Half => "half",
        }
    }

    pub fn from_name(s: &str) -> Option<Self> {
        match s.to_ascii_lowercase().replace(['/', '-', '_', ' '], "").as_str() {
            "quarter" | "14" | "qtr" | "025" | "low" => Some(Self::Quarter),
            "half" | "12" | "05" | "medium" => Some(Self::Half),
            _ => None,
        }
    }
}

/// Lifecycle state of a managed proxy cache entry.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ProxyStatus {
    Pending,
    #[default]
    Ready,
    Offline,
}

/// Mapping between a heavy full-resolution source clip and its lightweight proxy cache file.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProxyEntry {
    pub item_id: u64,
    pub source_path: String,
    pub proxy_path: String,
    pub source_width: u32,
    pub source_height: u32,
    pub proxy_width: u32,
    pub proxy_height: u32,
    pub scale: ProxyResolution,
    pub status: ProxyStatus,
    pub estimated_bitrate_mbps: f32,
}

/// Auto-Proxy 1/4-Res Cache Manager.
///
/// Maps heavy 4K/6K source clips to 1/4-res fast-scrub paths for timeline playback and
/// automatically swaps back to the original full-res source path during final export.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProxyManager {
    pub cache_dir: String,
    pub active_for_playback: bool,
    pub export_uses_originals: bool,
    pub entries: BTreeMap<u64, ProxyEntry>,
}

impl Default for ProxyManager {
    fn default() -> Self {
        Self {
            cache_dir: ".cocut_proxies".to_string(),
            active_for_playback: true,
            export_uses_originals: true,
            entries: BTreeMap::new(),
        }
    }
}

impl ProxyManager {
    /// Compute even-aligned proxy dimensions for a source frame size.
    pub fn proxy_dimensions(src_w: u32, src_h: u32, scale: ProxyResolution) -> (u32, u32) {
        let div = scale.divisor();
        let pw = ((src_w / div).max(64) / 2) * 2;
        let ph = ((src_h / div).max(64) / 2) * 2;
        (pw.max(64), ph.max(64))
    }

    /// Generate and register a deterministic proxy cache entry for an item.
    pub fn register_proxy(
        &mut self,
        item_id: u64,
        source_path: &str,
        src_w: u32,
        src_h: u32,
        scale: ProxyResolution,
    ) -> ProxyEntry {
        let (pw, ph) = Self::proxy_dimensions(src_w, src_h, scale);
        let stem = sanitize_file_stem(source_path);
        let proxy_path = format!("{}/{}_{}_{}.mp4", self.cache_dir, stem, scale.tag(), item_id);
        let megapixels = (pw as f32 * ph as f32) / 1_000_000.0;
        let estimated_bitrate_mbps = (megapixels * 6.5).clamp(2.5, 24.0);

        let entry = ProxyEntry {
            item_id,
            source_path: source_path.to_string(),
            proxy_path,
            source_width: src_w,
            source_height: src_h,
            proxy_width: pw,
            proxy_height: ph,
            scale,
            status: ProxyStatus::Ready,
            estimated_bitrate_mbps,
        };
        self.entries.insert(item_id, entry.clone());
        entry
    }

    /// Path to use while scrubbing / playing the timeline (returns 1/4-res proxy when active).
    pub fn resolve_playback_path<'a>(&'a self, item_id: u64, fallback_original: &'a str) -> &'a str {
        if self.active_for_playback
            && let Some(e) = self.entries.get(&item_id)
            && e.status == ProxyStatus::Ready
        {
            return e.proxy_path.as_str();
        }
        self.entries
            .get(&item_id)
            .map(|e| e.source_path.as_str())
            .unwrap_or(fallback_original)
    }

    /// Path to use during final render/export (always swaps back cleanly to the full-res original).
    pub fn resolve_export_path<'a>(&'a self, item_id: u64, fallback_original: &'a str) -> &'a str {
        if let Some(e) = self.entries.get(&item_id) {
            if self.export_uses_originals || e.status != ProxyStatus::Ready {
                return e.source_path.as_str();
            }
            return e.proxy_path.as_str();
        }
        fallback_original
    }

    pub fn set_playback_enabled(&mut self, enabled: bool) {
        self.active_for_playback = enabled;
    }

    pub fn mark_offline(&mut self, item_id: u64) -> bool {
        if let Some(e) = self.entries.get_mut(&item_id) {
            e.status = ProxyStatus::Offline;
            true
        } else {
            false
        }
    }

    pub fn list(&self) -> Vec<&ProxyEntry> {
        self.entries.values().collect()
    }
}

fn sanitize_file_stem(path: &str) -> String {
    let base = path
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or("clip");
    let stem = base.rsplit_once('.').map(|(s, _)| s).unwrap_or(base);
    let clean: String = stem
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '_' || c == '-' { c } else { '_' })
        .take(48)
        .collect();
    if clean.is_empty() { "clip".to_string() } else { clean }
}

// ============================================================================
// 2. Compound Clips & Reusable Edit Templates
// ============================================================================

/// Member clip inside a grouped [`CompoundClip`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CompoundClipMember {
    pub clip_id: u64,
    pub name: String,
    pub track_index: usize,
    pub is_audio: bool,
    pub start_sec: f64,
    pub duration_sec: f64,
}

/// Nested compound clip grouping multiple timeline clips + adjustment layers into one reusable unit.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CompoundClip {
    pub id: u64,
    pub name: String,
    pub source_sequence_id: Option<u64>,
    pub duration_sec: f64,
    pub members: Vec<CompoundClipMember>,
    pub adjustment_layers: Vec<AdjustmentLayerSpec>,
}

/// Portable reusable Edit Template capturing caption styles, grading layers, transitions,
/// loudness target, auto-reframe aspect, and Screen Studio polish settings.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EditTemplate {
    pub id: String,
    pub name: String,
    pub category: String,
    pub description: String,
    pub caption_style: Option<KineticCaptionConfig>,
    pub adjustment_layers: Vec<AdjustmentLayerSpec>,
    pub default_transition: Option<TransitionKind>,
    pub target_lufs: Option<f64>,
    pub reframe_aspect: Option<AspectPreset>,
    pub screen_studio: Option<ScreenStudioConfig>,
    pub tags: Vec<String>,
}

/// Registry for Compound Clips and reusable Edit Templates.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CompoundClipRegistry {
    pub next_compound_id: u64,
    pub compounds: BTreeMap<u64, CompoundClip>,
    pub templates: BTreeMap<String, EditTemplate>,
}

impl Default for CompoundClipRegistry {
    fn default() -> Self {
        Self {
            next_compound_id: 1,
            compounds: BTreeMap::new(),
            templates: BTreeMap::new(),
        }
    }
}

impl CompoundClipRegistry {
    /// Group `members` and `adjustment_layers` into a new [`CompoundClip`].
    pub fn create_compound(
        &mut self,
        name: String,
        source_sequence_id: Option<u64>,
        members: Vec<CompoundClipMember>,
        adjustment_layers: Vec<AdjustmentLayerSpec>,
    ) -> CompoundClip {
        let id = self.next_compound_id.max(1);
        self.next_compound_id = id.saturating_add(1);
        let min_start = members.iter().map(|m| m.start_sec).fold(f64::INFINITY, f64::min);
        let max_end = members.iter().map(|m| m.start_sec + m.duration_sec).fold(0.0f64, f64::max);
        let duration_sec = if min_start.is_finite() { (max_end - min_start).max(0.0) } else { 0.0 };

        let compound = CompoundClip {
            id,
            name,
            source_sequence_id,
            duration_sec,
            members,
            adjustment_layers,
        };
        self.compounds.insert(id, compound.clone());
        compound
    }

    pub fn get_compound(&self, id: u64) -> Option<&CompoundClip> {
        self.compounds.get(&id)
    }

    pub fn list_compounds(&self) -> Vec<&CompoundClip> {
        self.compounds.values().collect()
    }

    /// Save (or overwrite) a reusable [`EditTemplate`] by normalized slug ID.
    pub fn save_template(&mut self, mut template: EditTemplate) -> EditTemplate {
        if template.id.trim().is_empty() {
            template.id = slugify(&template.name);
        }
        let id = template.id.clone();
        self.templates.insert(id, template.clone());
        template
    }

    pub fn get_template(&self, id: &str) -> Option<&EditTemplate> {
        self.templates.get(id)
    }

    pub fn list_templates(&self) -> Vec<&EditTemplate> {
        self.templates.values().collect()
    }

    pub fn export_template_json(&self, id: &str) -> Option<String> {
        let t = self.templates.get(id)?;
        serde_json::to_string_pretty(t).ok()
    }

    pub fn import_template_json(&mut self, json: &str) -> std::result::Result<EditTemplate, String> {
        let parsed: EditTemplate = serde_json::from_str(json).map_err(|e| e.to_string())?;
        Ok(self.save_template(parsed))
    }
}

fn slugify(name: &str) -> String {
    let s: String = name
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c.to_ascii_lowercase() } else { '-' })
        .collect();
    let trimmed = s.trim_matches('-');
    if trimmed.is_empty() { "template".to_string() } else { trimmed.to_string() }
}

// ============================================================================
// 3. Session-level EditProState container
// ============================================================================

/// Scheduled transition record stored on the session's Edit Pro state.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScheduledTransition {
    pub id: u64,
    pub kind: TransitionKind,
    pub at_sec: f64,
    pub duration_sec: f64,
    pub direction_deg: f32,
    pub intensity: f32,
}

/// Serializable summary of the most recent multi-cam waveform auto-sync.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MulticamSyncSummary {
    pub reference_angle: usize,
    pub angle_offsets_samples: Vec<i64>,
    pub angle_offsets_sec: Vec<f64>,
    pub angle_confidences: Vec<f32>,
    pub switch_events: Vec<(f64, u8)>,
}

/// All Edit Pro session state held inside [`crate::Session`].
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EditProState {
    pub proxies: ProxyManager,
    pub compounds: CompoundClipRegistry,
    pub adjustment_layers: AdjustmentLayerStack,
    pub transitions: Vec<ScheduledTransition>,
    pub last_caption_config: Option<KineticCaptionConfig>,
    pub last_reframe_track: Option<AutoReframeTrack>,
    pub last_screen_studio: Option<ScreenStudioConfig>,
    pub last_shot_match: Option<ShotMatchGrade>,
    pub last_multicam_sync: Option<MulticamSyncSummary>,
    pub last_target_lufs: Option<f64>,
}

impl EditProState {
    pub fn record_transition(&mut self, mut tr: ScheduledTransition) -> u64 {
        if tr.id == 0 {
            tr.id = self.transitions.iter().map(|t| t.id).max().unwrap_or(0) + 1;
        }
        let id = tr.id;
        self.transitions.push(tr);
        id
    }
}
