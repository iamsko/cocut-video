//! CoCut v1.0 unified workspace state, pro studio registry, Still-by-Default canvas
//! choreography, Colab GPU burst client state, live collab room state, and mod store state.
//!
//! Stored inside `egui::Context` temp memory (`egui::Id::unique("cocut.v1.workspace")`) so it
//! integrates cleanly without altering `EditorApp`'s serialized struct layout.

use egui::{CornerRadius, Pos2, Rect, Stroke, pos2, vec2};
use serde::{Deserialize, Serialize};

use crate::EditorApp;
use crate::state::Mode;
use crate::v1_theme::{self, V1Palette};

/// Canonical pro studio identifiers across CoCut v1.1 (zero toy naming).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum StudioId {
    #[default]
    Sequence,
    Composition,
    ImagePhoto,
    Vector,
    Develop,
    Scene3D,
    SoundForge,
    Animate2D,
    LayoutDeck,
    NodeLab,
    Storyboard,
    Whiteboard,
    TypeForge,
    Cartography,
    AssetVault,
    CreatorPack,
    DocuForge,
    StageMap,
}

impl StudioId {
    /// Complete ordered list of all v1.1 studios (core + modular side-studios).
    pub const ALL: [Self; 18] = [
        Self::Sequence,
        Self::Composition,
        Self::ImagePhoto,
        Self::Vector,
        Self::Develop,
        Self::Scene3D,
        Self::SoundForge,
        Self::Animate2D,
        Self::LayoutDeck,
        Self::NodeLab,
        Self::Storyboard,
        Self::Whiteboard,
        Self::TypeForge,
        Self::Cartography,
        Self::AssetVault,
        Self::CreatorPack,
        Self::DocuForge,
        Self::StageMap,
    ];

    /// Pro display label shown in `+ Add`, Home cards, tooltips, and status bar.
    pub const fn label(self) -> &'static str {
        match self {
            Self::Sequence => "Sequence",
            Self::Composition => "Composition",
            Self::ImagePhoto => "Image / Photo",
            Self::Vector => "Vector",
            Self::Develop => "Develop",
            Self::Scene3D => "3D Scene",
            Self::SoundForge => "SoundForge",
            Self::Animate2D => "2D Animation",
            Self::LayoutDeck => "Layout & Deck",
            Self::NodeLab => "NodeLab",
            Self::Storyboard => "Storyboard",
            Self::Whiteboard => "Whiteboard",
            Self::TypeForge => "TypeForge",
            Self::Cartography => "Cartography / 3D Maps",
            Self::AssetVault => "Asset Vault",
            Self::CreatorPack => "Creator Pack",
            Self::DocuForge => "DocuForge",
            Self::StageMap => "StageMap",
        }
    }

    /// Short subtitle used in creation popovers and launcher cards.
    pub const fn subtitle(self) -> &'static str {
        match self {
            Self::Sequence => "Editorial timeline & multi-cam",
            Self::Composition => "Motion graphics & VFX layers",
            Self::ImagePhoto => "Layered raster & retouching",
            Self::Vector => "Bezier paths & artboards",
            Self::Develop => "Non-destructive RAW grading",
            Self::Scene3D => "Procedural staging & lighting",
            Self::SoundForge => "Multi-track mix & broadcast DSP",
            Self::Animate2D => "Frame-by-frame cel & rigs",
            Self::LayoutDeck => "Editorial grids & decks",
            Self::NodeLab => "Procedural shader & texture graph",
            Self::Storyboard => "Shot boards & script beats",
            Self::Whiteboard => "Hand-drawn ink & diagram motion",
            Self::TypeForge => "Vector glyph & variable font foundry",
            Self::Cartography => "3D globe, routes & geo-animation",
            Self::AssetVault => "Procedural overlays, LUTs & foley",
            Self::CreatorPack => "8 modular creator micro-studios",
            Self::DocuForge => "10 documentary & animation studios",
            Self::StageMap => "3D projector mapping & room illusions",
        }
    }

    /// Stable slug used by mod registry / IPC commands.
    pub const fn slug(self) -> &'static str {
        match self {
            Self::Sequence => "sequence",
            Self::Composition => "composition",
            Self::ImagePhoto => "photo",
            Self::Vector => "vector",
            Self::Develop => "develop",
            Self::Scene3D => "sculpt3d",
            Self::SoundForge => "soundforge",
            Self::Animate2D => "animate2d",
            Self::LayoutDeck => "layoutdeck",
            Self::NodeLab => "nodelab",
            Self::Storyboard => "storyboard",
            Self::Whiteboard => "whiteboard",
            Self::TypeForge => "typeforge",
            Self::Cartography => "cartography",
            Self::AssetVault => "assetvault",
            Self::CreatorPack => "creatorpack",
            Self::DocuForge => "docuforge",
            Self::StageMap => "stagemap",
        }
    }

    /// Native `Mode` backing this studio when embedded directly in the main shell.
    pub const fn mode(self) -> Option<Mode> {
        match self {
            Self::Sequence => Some(Mode::Edit),
            Self::Composition => Some(Mode::Motion),
            Self::ImagePhoto => Some(Mode::Photo),
            Self::Vector => Some(Mode::Vector),
            Self::Develop => Some(Mode::Develop),
            _ => None,
        }
    }

    /// Concise label used inside the top-bar Open-Studio Tab strip.
    pub const fn short_label(self) -> &'static str {
        match self {
            Self::Sequence => "Sequence",
            Self::Composition => "Motion",
            Self::ImagePhoto => "Photo",
            Self::Vector => "Vector",
            Self::Develop => "Develop",
            Self::Scene3D => "3D Scene",
            Self::SoundForge => "SoundForge",
            Self::Animate2D => "2D Anim",
            Self::LayoutDeck => "Layout",
            Self::NodeLab => "NodeLab",
            Self::Storyboard => "Storyboard",
            Self::Whiteboard => "Whiteboard",
            Self::TypeForge => "TypeForge",
            Self::Cartography => "3D Maps",
            Self::AssetVault => "Vault",
            Self::CreatorPack => "Creator",
            Self::DocuForge => "DocuForge",
            Self::StageMap => "StageMap",
        }
    }

    /// Category label used inside the All-18-Studios visual switcher.
    pub const fn category(self) -> &'static str {
        match self {
            Self::Sequence | Self::Composition | Self::ImagePhoto | Self::Vector | Self::Develop => "Core Studios",
            Self::Scene3D | Self::SoundForge | Self::NodeLab | Self::Animate2D => "Post & 3D",
            Self::LayoutDeck | Self::Storyboard | Self::Whiteboard | Self::TypeForge => "Design & Planning",
            Self::Cartography | Self::DocuForge | Self::StageMap => "Documentary & Live",
            Self::AssetVault | Self::CreatorPack => "Assets & Suite",
        }
    }

    /// Whether this studio uses an external embedded host body (`Motion`, `Photo`, `Vector`, `Develop`).
    pub const fn is_embedded(self) -> bool {
        matches!(self, Self::Composition | Self::ImagePhoto | Self::Vector | Self::Develop)
    }

    /// Maps an active `Mode` back to its canonical `StudioId`.
    pub const fn from_mode(mode: Mode) -> Self {
        match mode {
            Mode::Motion => Self::Composition,
            Mode::Photo => Self::ImagePhoto,
            Mode::Vector => Self::Vector,
            Mode::Develop => Self::Develop,
            Mode::Home | Mode::Import | Mode::Edit | Mode::Export => Self::Sequence,
        }
    }

    /// **Still-by-Default:** true for still/design studios that open on a calm full-screen
    /// canvas with NO timeline clutter until the user clicks `Timeline`.
    pub const fn is_still_by_default(self) -> bool {
        matches!(
            self,
            Self::ImagePhoto
                | Self::Vector
                | Self::Develop
                | Self::LayoutDeck
                | Self::TypeForge
                | Self::Whiteboard
                | Self::AssetVault
        )
    }

    /// Default center focus pill for this studio.
    pub const fn default_focus(self) -> CanvasFocus {
        if matches!(self, Self::NodeLab) {
            CanvasFocus::Nodes
        } else if self.is_still_by_default() {
            CanvasFocus::Canvas
        } else {
            CanvasFocus::Timeline
        }
    }
}

/// Top-bar `Canvas | Timeline | Nodes` focus selector.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum CanvasFocus {
    Canvas,
    #[default]
    Timeline,
    Nodes,
}

impl CanvasFocus {
    pub const ALL: [Self; 3] = [Self::Canvas, Self::Timeline, Self::Nodes];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Canvas => "Canvas",
            Self::Timeline => "Timeline",
            Self::Nodes => "Nodes",
        }
    }
}

/// Active left-rail inspector drawer.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum InspectorDrawer {
    #[default]
    None,
    CinemaCamera,
    LightingDesk,
    VisualDna,
    Multiverse,
    TimeMachine,
}

/// Clean tactile UI sound cue queue drained by the host audio layer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TactileUiEvent {
    DialDetent,
    SoftClick,
    MagneticSnap,
    PrecisionCut,
    StudioMorph,
    RenderComplete,
    HealthCheckPass,
}

/// Tactile sound design profile selector.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum TactileProfile {
    #[default]
    QuietLuxury,
    PrecisionCamera,
    Silent,
}

impl TactileProfile {
    pub const ALL: [Self; 3] = [Self::QuietLuxury, Self::PrecisionCamera, Self::Silent];

    pub const fn label(self) -> &'static str {
        match self {
            Self::QuietLuxury => "Quiet Luxury",
            Self::PrecisionCamera => "Precision Camera",
            Self::Silent => "Silent",
        }
    }
}

/// 1-click keymap presets requested for CoCut v1.0.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum KeymapPreset {
    #[default]
    CoCut,
    Premiere,
    DaVinci,
    Photoshop,
    Blender,
}

impl KeymapPreset {
    pub const ALL: [Self; 5] = [
        Self::CoCut,
        Self::Premiere,
        Self::DaVinci,
        Self::Photoshop,
        Self::Blender,
    ];

    pub const fn label(self) -> &'static str {
        match self {
            Self::CoCut => "CoCut",
            Self::Premiere => "Premiere",
            Self::DaVinci => "DaVinci",
            Self::Photoshop => "Photoshop",
            Self::Blender => "Blender",
        }
    }

    /// Representative shortcut mapping summary shown under the active preset pill.
    pub const fn summary_rows(self) -> [(&'static str, &'static str); 4] {
        match self {
            Self::CoCut => [("Split / Cut", "Ctrl+K"), ("Select / Move", "V"), ("Play / Pause", "Space"), ("Command Palette", "Ctrl+Shift+P")],
            Self::Premiere => [("Razor / Cut", "C / Ctrl+K"), ("Ripple Trim", "B"), ("Mark In / Out", "I / O"), ("Shuttle", "J / K / L")],
            Self::DaVinci => [("Blade", "B"), ("Dynamic Trim", "W"), ("Color Page", "Shift+6"), ("Shuttle", "J / K / L")],
            Self::Photoshop => [("Move", "V"), ("Brush", "B"), ("Free Transform", "Ctrl+T"), ("Zoom", "Z / Pinch")],
            Self::Blender => [("Grab / Move", "G"), ("Rotate / Scale", "R / S"), ("Orbit", "Middle Drag"), ("Search", "F3 / Ctrl+K")],
        }
    }
}

/// Hardware encode backend option for weak-laptop and workstation setups.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum HwEncodeChoice {
    #[default]
    Auto,
    MediaFoundationQsv,
    Nvenc,
    Amf,
    Vaapi,
    SoftwareSimd,
}

impl HwEncodeChoice {
    pub const ALL: [Self; 6] = [
        Self::Auto,
        Self::MediaFoundationQsv,
        Self::Nvenc,
        Self::Amf,
        Self::Vaapi,
        Self::SoftwareSimd,
    ];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Auto => "Auto Detect",
            Self::MediaFoundationQsv => "MediaFoundation / QSV",
            Self::Nvenc => "NVENC",
            Self::Amf => "AMF",
            Self::Vaapi => "VAAPI",
            Self::SoftwareSimd => "Software SIMD",
        }
    }
}

/// Remote Colab GPU burst tier.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum GpuTier {
    #[default]
    L4,
    A100,
    LocalFallback,
}

impl GpuTier {
    pub const ALL: [Self; 3] = [Self::L4, Self::A100, Self::LocalFallback];

    pub const fn label(self) -> &'static str {
        match self {
            Self::L4 => "L4 24GB",
            Self::A100 => "A100 80GB",
            Self::LocalFallback => "Local CPU",
        }
    }
}

/// Colab GPU burst bar state (connects to local bridge at `127.0.0.1:18765`).
#[derive(Clone, Debug)]
pub struct ColabGpuState {
    pub endpoint: String,
    pub tier: GpuTier,
    pub connected: bool,
    pub vram_used_gb: f32,
    pub vram_total_gb: f32,
    pub burst_jobs: Vec<String>,
    pub last_status: String,
}

impl Default for ColabGpuState {
    fn default() -> Self {
        Self {
            endpoint: "http://127.0.0.1:18765".to_owned(),
            tier: GpuTier::L4,
            connected: false,
            vram_used_gb: 0.0,
            vram_total_gb: 24.0,
            burst_jobs: Vec::new(),
            last_status: "Ready to connect on 127.0.0.1:18765".to_owned(),
        }
    }
}

/// Live collaborator badge in the Share popover.
#[derive(Clone, Debug)]
pub struct PeerBadge {
    pub name: &'static str,
    pub studio: &'static str,
    pub tool: &'static str,
    pub color: egui::Color32,
}

/// Live room & Client Review link state.
#[derive(Clone, Debug)]
pub struct ShareRoomState {
    pub active: bool,
    pub voice_muted: bool,
    pub voice_deafened: bool,
    pub watermark: bool,
    pub review_link: String,
    pub approval: &'static str,
    pub peers: Vec<PeerBadge>,
}

impl Default for ShareRoomState {
    fn default() -> Self {
        Self {
            active: false,
            voice_muted: true,
            voice_deafened: false,
            watermark: true,
            review_link: "https://review.cocut.local/s/v1-demo-cut".to_owned(),
            approval: "Pending",
            peers: vec![
                PeerBadge { name: "You", studio: "Sequence", tool: "Select", color: v1_theme::ACCENT_COBALT },
            ],
        }
    }
}

/// Lightweight Time-Machine snapshot record for the header popover & drawer.
#[derive(Clone, Debug)]
pub struct SnapshotRecord {
    pub id: u64,
    pub label: String,
    pub timestamp: String,
    pub summary: String,
}

/// Crash-Shield journal indicator state.
#[derive(Clone, Debug)]
pub struct CrashShieldUiState {
    pub saved: bool,
    pub journal_ops: u32,
    pub snapshots: Vec<SnapshotRecord>,
    pub new_snapshot_name: String,
}

impl Default for CrashShieldUiState {
    fn default() -> Self {
        Self {
            saved: true,
            journal_ops: 0,
            new_snapshot_name: String::new(),
            snapshots: vec![
                SnapshotRecord { id: 1, label: "Baseline Cut".to_owned(), timestamp: "Session start".to_owned(), summary: "Clean project open".to_owned() },
                SnapshotRecord { id: 2, label: "Color Balance Pass".to_owned(), timestamp: "Auto checkpoint".to_owned(), summary: "+2 adjustment layers".to_owned() },
            ],
        }
    }
}

/// Active navigation section on the redesigned Home screen.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum HomeNavSection {
    #[default]
    Home,
    Projects,
    Templates,
    ModStore,
    AssetVault,
    ColabGpu,
    Updates,
    Settings,
}

/// One built-in optional studio/FX entry shown in the Mod & Studio Store.
#[derive(Clone, Debug)]
pub struct ModStoreEntry {
    pub slug: &'static str,
    pub name: &'static str,
    pub category: &'static str,
    pub summary: &'static str,
    pub disk_mb: f32,
    pub active_ram_mb: u32,
    pub installed: bool,
    pub enabled: bool,
    pub loaded: bool,
}

impl ModStoreEntry {
    /// Curated official v1.1 catalog (`0 MB when idle` across every optional side-studio).
    pub fn catalog() -> Vec<Self> {
        vec![
            Self { slug: "docuforge", name: "DocuForge", category: "Documentary", summary: "10 documentary & animation studios: 3D scenes, data, rigs, physics", disk_mb: 38.0, active_ram_mb: 96, installed: true, enabled: true, loaded: false },
            Self { slug: "stagemap", name: "StageMap", category: "Projection", summary: "3D projector mapping, keystone warp, portals & room illusions", disk_mb: 22.0, active_ram_mb: 64, installed: true, enabled: true, loaded: false },
            Self { slug: "whiteboard", name: "Whiteboard", category: "Motion", summary: "Minimum-jerk hand-drawn ink & diagrams", disk_mb: 4.2, active_ram_mb: 28, installed: true, enabled: true, loaded: false },
            Self { slug: "typeforge", name: "TypeForge", category: "Design", summary: "Vector glyph foundry & binary .ttf writer", disk_mb: 3.1, active_ram_mb: 18, installed: true, enabled: true, loaded: false },
            Self { slug: "cartography", name: "Cartography / 3D Maps", category: "3D & Geo", summary: "Orthographic globe & animated great-circle routes", disk_mb: 6.8, active_ram_mb: 42, installed: true, enabled: true, loaded: false },
            Self { slug: "assetvault", name: "Asset Vault", category: "Assets", summary: "Procedural film burns, grain, lower-thirds & foley", disk_mb: 5.4, active_ram_mb: 16, installed: true, enabled: true, loaded: false },
            Self { slug: "creatorpack", name: "Creator Pack", category: "Suite", summary: "8 modular creator tools (clips, mockups, lyric viz)", disk_mb: 7.9, active_ram_mb: 34, installed: false, enabled: false, loaded: false },
            Self { slug: "soundforge", name: "SoundForge", category: "Audio", summary: "Broadcast DSP chains, stems & mastering", disk_mb: 4.6, active_ram_mb: 24, installed: true, enabled: true, loaded: false },
            Self { slug: "sculpt3d", name: "3D Scene", category: "3D & Geo", summary: "Camera staging, studio lighting & geometry", disk_mb: 8.5, active_ram_mb: 64, installed: false, enabled: false, loaded: false },
            Self { slug: "animate2d", name: "2D Animation", category: "Motion", summary: "Onion-skin cel sheets & bone rigging", disk_mb: 3.9, active_ram_mb: 22, installed: false, enabled: false, loaded: false },
            Self { slug: "layoutdeck", name: "Layout & Deck", category: "Design", summary: "Multi-page editorial layouts & pitch decks", disk_mb: 3.4, active_ram_mb: 20, installed: true, enabled: true, loaded: false },
            Self { slug: "nodelab", name: "NodeLab", category: "FX", summary: "Visual shader, matte & texture node graph", disk_mb: 5.1, active_ram_mb: 32, installed: true, enabled: true, loaded: false },
            Self { slug: "storyboard", name: "Storyboard", category: "Planning", summary: "Beat boards, shot cards & script sync", disk_mb: 2.8, active_ram_mb: 14, installed: true, enabled: true, loaded: false },
        ]
    }
}

/// v1.0 Preferences persisted in UI state for Keymaps, Tactile Audio, Weak-Laptop & Layouts.
#[derive(Clone, Debug)]
pub struct V1StudioSettings {
    pub keymap: KeymapPreset,
    pub pinch_zoom: bool,
    pub pinch_sensitivity: f32,
    pub pen_pressure: bool,
    pub pen_tilt: bool,
    pub tactile_profile: TactileProfile,
    pub tactile_gain_db: f32,
    pub tile_budget_mb: u32,
    pub hw_encode: HwEncodeChoice,
    pub auto_unload_mods: bool,
    pub idle_unload_secs: u32,
    pub frame_deadline_60fps: bool,
    pub multi_monitor_popout: bool,
    pub file_assoc_note: String,
    pub show_in_settings: bool,
}

impl Default for V1StudioSettings {
    fn default() -> Self {
        Self {
            keymap: KeymapPreset::CoCut,
            pinch_zoom: true,
            pinch_sensitivity: 1.0,
            pen_pressure: true,
            pen_tilt: true,
            tactile_profile: TactileProfile::QuietLuxury,
            tactile_gain_db: -24.0,
            tile_budget_mb: 256,
            hw_encode: HwEncodeChoice::Auto,
            auto_unload_mods: true,
            idle_unload_secs: 180,
            frame_deadline_60fps: true,
            multi_monitor_popout: false,
            file_assoc_note: ".cocut ready".to_owned(),
            show_in_settings: false,
        }
    }
}

/// Release channel shown in the redesigned Updates panel.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum UpdateChannel {
    #[default]
    Stable,
    Insider,
    Nightly,
}

impl UpdateChannel {
    pub const ALL: [Self; 3] = [Self::Stable, Self::Insider, Self::Nightly];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Stable => "Stable",
            Self::Insider => "Insider",
            Self::Nightly => "Nightly",
        }
    }
}

/// Lighting node state for the Studio Lighting Desk drawer.
#[derive(Clone, Debug)]
pub struct LightingNodeUi {
    pub name: &'static str,
    pub pos_x: f32,
    pub pos_y: f32,
    pub kelvin: f32,
    pub intensity: f32,
    pub height: f32,
}

/// Multiverse project branch entry.
#[derive(Clone, Debug)]
pub struct MultiverseBranch {
    pub id: u64,
    pub name: String,
    pub detail: String,
}

/// One interactive node entry inside the docked NodeLab drawer.
#[derive(Clone, Debug)]
pub struct NodeLabNode {
    pub title: &'static str,
    pub subtitle: &'static str,
    pub color_kind: NodeColorKind,
    pub bypassed: bool,
    pub strength: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NodeColorKind {
    Emerald,
    Accent,
    Amber,
    Neutral,
}

impl NodeLabNode {
    pub fn default_chain() -> Vec<Self> {
        vec![
            Self { title: "Media Source", subtitle: "RGBA 4K", color_kind: NodeColorKind::Emerald, bypassed: false, strength: 1.0 },
            Self { title: "Color Space", subtitle: "Rec.709 -> ACES", color_kind: NodeColorKind::Accent, bypassed: false, strength: 1.0 },
            Self { title: "Film Grain + Halation", subtitle: "35mm Fine", color_kind: NodeColorKind::Amber, bypassed: false, strength: 0.45 },
            Self { title: "Master Output", subtitle: "Canvas / Export", color_kind: NodeColorKind::Neutral, bypassed: false, strength: 1.0 },
        ]
    }
}

/// Unified workspace state stored per egui context.
#[derive(Clone, Debug)]
pub struct V1WorkspaceState {
    pub active_studio: StudioId,
    pub active_side_studio: Option<StudioId>,
    /// Ordered list of currently open studio tabs in the top bar (never empty).
    pub open_studios: Vec<StudioId>,
    /// Optional secondary studio rendered side-by-side in Split View.
    pub split_studio: Option<StudioId>,
    /// Horizontal split divider ratio (always clamped to `0.25..=0.75`).
    pub split_ratio: f32,
    /// Whether the All-18-Studios visual switcher modal/popover is open.
    pub studio_switcher_open: bool,
    /// Live search query inside the All-18-Studios visual switcher.
    pub studio_switcher_filter: String,
    /// Interactive nodes displayed in the docked NodeLab drawer.
    pub nodelab_nodes: Vec<NodeLabNode>,
    /// Index of the selected node in `nodelab_nodes`.
    pub nodelab_selected: usize,
    pub canvas_focus: CanvasFocus,
    pub timeline_open: bool,
    pub nodes_drawer_open: bool,
    pub focus_mode: bool,
    pub session_start_s: Option<f64>,
    pub colab_gpu: ColabGpuState,
    pub share_room: ShareRoomState,
    pub crash_shield: CrashShieldUiState,
    pub active_drawer: InspectorDrawer,
    pub tactile_events: Vec<TactileUiEvent>,
    pub home_nav: HomeNavSection,
    pub settings: V1StudioSettings,
    pub mod_store: Vec<ModStoreEntry>,
    pub mod_filter: String,
    pub update_channel: UpdateChannel,
    pub last_mode_seen: Option<Mode>,
    pub camera_preset: usize,
    pub camera_lens: usize,
    pub camera_aperture: f32,
    pub lights: Vec<LightingNodeUi>,
    pub selected_light: usize,
    pub dna_extracted: bool,
    pub dna_grain: f32,
    pub dna_halation: f32,
    pub dna_swatches: [egui::Color32; 5],
    pub branches: Vec<MultiverseBranch>,
    pub active_branch: u64,
    pub ab_compare: bool,
    pub export_tab: ExportViewTab,
    pub export_health_fixed: bool,
    pub export_wrap_open: bool,
    pub export_jobs_mask: [bool; 6],
    pub export_speed_profile: usize,
    pub export_timelapse_secs: u16,
    pub edit_count: u32,
    // CoCut v1.1 fields
    pub walkie_holding: bool,
    pub walkie_last_note: String,
    pub copy_ninja_active_preset: Option<String>,
    pub ghost_cloak_enabled: bool,
    pub lookahead_warmed_secs: f32,
    pub mcp_http_port: u16,
    pub mcp_last_stress_summary: Option<String>,
    pub active_docu_sub_studio: usize,
    pub active_stagemap_mode: usize,
    // CoCut v1.2 fields
    pub mcp_compact_mode: bool,
    pub mcp_tokens_saved_session: u64,
    pub timelapse_export_format: usize,
    pub cinema_lighting_preset: usize,
    pub stagemap_wifi_companion_port: u16,
    // CoCut v1.3 fields
    pub copilot_drawer_open: bool,
    pub copilot_paused: bool,
    pub copilot_pending_diff: Option<String>,
    pub xray_guard_enabled: bool,
    pub vault_memory_enabled: bool,
    pub xray_last_score: u8,
    pub instant_render_hit_pct: f32,
    pub delta_update_status: Option<String>,
}

/// Sub-view selector on the Export page.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ExportViewTab {
    #[default]
    Standard,
    ExportAll,
    WrapUp,
}

impl Default for V1WorkspaceState {
    fn default() -> Self {
        Self {
            active_studio: StudioId::Sequence,
            active_side_studio: None,
            open_studios: vec![StudioId::Sequence],
            split_studio: None,
            split_ratio: 0.5,
            studio_switcher_open: false,
            studio_switcher_filter: String::new(),
            nodelab_nodes: NodeLabNode::default_chain(),
            nodelab_selected: 2,
            canvas_focus: CanvasFocus::Timeline,
            timeline_open: true,
            nodes_drawer_open: false,
            focus_mode: false,
            session_start_s: None,
            colab_gpu: ColabGpuState::default(),
            share_room: ShareRoomState::default(),
            crash_shield: CrashShieldUiState::default(),
            active_drawer: InspectorDrawer::None,
            tactile_events: Vec::new(),
            home_nav: HomeNavSection::Home,
            settings: V1StudioSettings::default(),
            mod_store: ModStoreEntry::catalog(),
            mod_filter: String::new(),
            update_channel: UpdateChannel::Stable,
            last_mode_seen: None,
            camera_preset: 0,
            camera_lens: 1,
            camera_aperture: 2.0,
            lights: vec![
                LightingNodeUi { name: "Key Softbox", pos_x: 0.28, pos_y: 0.30, kelvin: 5200.0, intensity: 1.0, height: 0.72 },
                LightingNodeUi { name: "Rim Strip", pos_x: 0.78, pos_y: 0.24, kelvin: 6200.0, intensity: 0.65, height: 0.80 },
                LightingNodeUi { name: "Tube Practical", pos_x: 0.76, pos_y: 0.76, kelvin: 3200.0, intensity: 0.45, height: 0.35 },
                LightingNodeUi { name: "Bounce Fill", pos_x: 0.24, pos_y: 0.72, kelvin: 4800.0, intensity: 0.35, height: 0.40 },
            ],
            selected_light: 0,
            dna_extracted: false,
            dna_grain: 0.18,
            dna_halation: 0.24,
            dna_swatches: [
                egui::Color32::from_rgb(0x16, 0x1A, 0x24),
                egui::Color32::from_rgb(0x3B, 0x5B, 0x82),
                egui::Color32::from_rgb(0x7C, 0x8B, 0x9E),
                egui::Color32::from_rgb(0xC9, 0xA8, 0x7C),
                egui::Color32::from_rgb(0xEC, 0xEF, 0xF4),
            ],
            branches: vec![
                MultiverseBranch { id: 1, name: "Main Cut".to_owned(), detail: "Primary timeline".to_owned() },
                MultiverseBranch { id: 2, name: "Director Grade".to_owned(), detail: "Warmer shadows".to_owned() },
            ],
            active_branch: 1,
            ab_compare: false,
            export_tab: ExportViewTab::Standard,
            export_health_fixed: false,
            export_wrap_open: false,
            export_jobs_mask: [true, true, true, true, true, false],
            export_speed_profile: 1,
            export_timelapse_secs: 30,
            edit_count: 14,
            walkie_holding: false,
            walkie_last_note: String::new(),
            copy_ninja_active_preset: None,
            ghost_cloak_enabled: false,
            lookahead_warmed_secs: 8.0,
            mcp_http_port: 18770,
            mcp_last_stress_summary: None,
            active_docu_sub_studio: 0,
            active_stagemap_mode: 0,
            mcp_compact_mode: true,
            mcp_tokens_saved_session: 0,
            timelapse_export_format: 0,
            cinema_lighting_preset: 0,
            stagemap_wifi_companion_port: 18775,
            copilot_drawer_open: false,
            copilot_paused: false,
            copilot_pending_diff: None,
            xray_guard_enabled: true,
            vault_memory_enabled: true,
            xray_last_score: 96,
            instant_render_hit_pct: 0.0,
            delta_update_status: None,
        }
    }
}

impl V1WorkspaceState {
    /// Emits a tactile UI event for the audio engine to drain.
    pub fn emit(&mut self, event: TactileUiEvent) {
        if self.tactile_events.len() < 64 {
            self.tactile_events.push(event);
        }
    }

    /// Applies Still-by-Default rules whenever the active mode transitions.
    /// Never clobbers `open_studios` or `split_studio`.
    pub fn sync_mode(&mut self, mode: Mode) {
        if self.last_mode_seen == Some(mode) {
            if mode == Mode::Edit
                && let Some(side) = self.active_side_studio
            {
                self.active_studio = side;
                if !self.open_studios.contains(&side) {
                    self.open_studios.push(side);
                }
            }
            return;
        }
        self.last_mode_seen = Some(mode);
        let studio = if mode == Mode::Edit {
            if let Some(side) = self.active_side_studio {
                side
            } else {
                StudioId::Sequence
            }
        } else {
            self.active_side_studio = None;
            StudioId::from_mode(mode)
        };
        self.active_studio = studio;
        if !self.open_studios.contains(&studio) {
            self.open_studios.push(studio);
        }
        let focus = studio.default_focus();
        self.canvas_focus = focus;
        self.timeline_open = focus == CanvasFocus::Timeline;
        self.nodes_drawer_open = focus == CanvasFocus::Nodes;
        self.emit(TactileUiEvent::StudioMorph);
    }

    /// Switches the top-bar `Canvas | Timeline | Nodes` focus pill.
    pub fn set_focus(&mut self, focus: CanvasFocus) {
        self.canvas_focus = focus;
        match focus {
            CanvasFocus::Canvas => {
                self.timeline_open = false;
                self.nodes_drawer_open = false;
            }
            CanvasFocus::Timeline => {
                self.timeline_open = true;
                self.nodes_drawer_open = false;
            }
            CanvasFocus::Nodes => {
                self.nodes_drawer_open = true;
            }
        }
        self.emit(TactileUiEvent::SoftClick);
    }

    /// Saves a named Time-Machine checkpoint.
    pub fn create_snapshot(&mut self, label: String) {
        let next_id = self.crash_shield.snapshots.iter().map(|s| s.id).max().unwrap_or(0) + 1;
        let clean = if label.trim().is_empty() { format!("Snapshot {next_id}") } else { label.trim().to_owned() };
        self.crash_shield.snapshots.push(SnapshotRecord {
            id: next_id,
            label: clean,
            timestamp: "Just now".to_owned(),
            summary: format!("{} journal ops saved", self.crash_shield.journal_ops),
        });
        self.crash_shield.saved = true;
        self.emit(TactileUiEvent::MagneticSnap);
    }
}

fn state_id() -> egui::Id {
    egui::Id::unique("cocut.v1.workspace")
}

/// Loads a snapshot clone of the v1.0 workspace state from `ctx`.
pub fn load_state(ctx: &egui::Context) -> V1WorkspaceState {
    ctx.data(|d| d.get_temp::<V1WorkspaceState>(state_id())).unwrap_or_default()
}

/// Saves the updated v1.0 workspace state back into `ctx`.
pub fn save_state(ctx: &egui::Context, state: V1WorkspaceState) {
    ctx.data_mut(|d| d.insert_temp(state_id(), state));
}

/// Mutates the v1.0 workspace state in place inside `ctx`.
pub fn with_state<R>(ctx: &egui::Context, f: impl FnOnce(&mut V1WorkspaceState) -> R) -> R {
    let mut state = load_state(ctx);
    let out = f(&mut state);
    save_state(ctx, state);
    out
}

/// Drains queued tactile UI events for an external `TactileSoundEngine` consumer.
pub fn drain_tactile_events(ctx: &egui::Context) -> Vec<TactileUiEvent> {
    with_state(ctx, |s| std::mem::take(&mut s.tactile_events))
}

/// Ensures a project exists and the requested core studio's backing document is initialized.
/// Always checks per-studio readiness regardless of whether a project was already open.
fn ensure_studio_ready(app: &mut EditorApp, studio: StudioId) {
    if !app.project_open() {
        let _ = app.session.execute(
            "file.newProject",
            serde_json::json!({"name": format!("{} Studio", studio.label()), "force": true}),
        );
    }
    match studio.mode() {
        Some(Mode::Motion) if app.session.project.motion.is_none() => {
            if let Ok(res) = app.session.execute("file.newMotionComp", serde_json::json!({})) {
                app.pending_motion_comp = res.get("comp").and_then(serde_json::Value::as_u64);
            }
        }
        Some(Mode::Photo) if app.session.project.photo_docs.is_empty() => {
            if let Ok(res) = app.session.execute(
                "file.newPhotoDoc",
                serde_json::json!({"name": "Untitled Canvas", "width": 1920, "height": 1080, "place": false}),
            ) {
                app.pending_photo_doc = res
                    .get("doc")
                    .or_else(|| res.get("item"))
                    .and_then(serde_json::Value::as_u64)
                    .map(cocut_project::ItemId);
            }
        }
        Some(Mode::Vector) if app.session.project.vector_docs.is_empty() => {
            if let Ok(res) = app.session.execute(
                "file.newVectorDoc",
                serde_json::json!({"name": "Untitled Artboard", "width": 1024, "height": 1024, "place": false}),
            ) {
                app.pending_vector_doc = res
                    .get("doc")
                    .or_else(|| res.get("item"))
                    .and_then(serde_json::Value::as_u64)
                    .map(cocut_project::ItemId);
            }
        }
        Some(Mode::Develop) if app.session.project.light_catalog.is_none() => {
            let _ = app.session.execute("file.newPhotoLibrary", serde_json::json!({}));
        }
        _ => {}
    }
}

/// Launches any core or modular side-studio in 1 click, keeping it in `open_studios` and
/// initializing its document even when another project/studio is already open.
pub fn open_studio(app: &mut EditorApp, ctx: &egui::Context, studio: StudioId) {
    ensure_studio_ready(app, studio);
    with_state(ctx, |s| {
        if !s.open_studios.contains(&studio) {
            s.open_studios.push(studio);
        }
        s.studio_switcher_open = false;
        s.active_studio = studio;
        if studio.mode().is_some() {
            s.active_side_studio = None;
            s.last_mode_seen = None;
        } else {
            s.active_side_studio = Some(studio);
            let focus = studio.default_focus();
            s.canvas_focus = focus;
            s.timeline_open = focus == CanvasFocus::Timeline;
            s.nodes_drawer_open = focus == CanvasFocus::Nodes;
            for m in &mut s.mod_store {
                if m.slug == studio.slug() {
                    m.installed = true;
                    m.enabled = true;
                    m.loaded = true;
                }
            }
            s.emit(TactileUiEvent::StudioMorph);
        }
    });
    if let Some(target_mode) = studio.mode() {
        app.set_mode(target_mode);
        with_state(ctx, |s| s.sync_mode(target_mode));
    } else {
        app.set_mode(Mode::Edit);
        with_state(ctx, |s| s.last_mode_seen = Some(Mode::Edit));
    }
    app.status(format!("Opened {}", studio.label()));
}

/// Opens `studio` in the secondary Split View pane without replacing the primary active studio.
pub fn open_studio_in_split(app: &mut EditorApp, ctx: &egui::Context, studio: StudioId) {
    ensure_studio_ready(app, studio);
    with_state(ctx, |s| {
        if !s.open_studios.contains(&studio) {
            s.open_studios.push(studio);
        }
        if !s.open_studios.contains(&s.active_studio) {
            s.open_studios.insert(0, s.active_studio);
        }
        s.studio_switcher_open = false;
        s.split_ratio = s.split_ratio.clamp(0.25, 0.75);
        if studio != s.active_studio {
            s.split_studio = Some(studio);
        } else if s.split_studio.is_none() {
            let fallback = s
                .open_studios
                .iter()
                .copied()
                .find(|candidate| *candidate != s.active_studio)
                .unwrap_or(if s.active_studio == StudioId::Sequence {
                    StudioId::Composition
                } else {
                    StudioId::Sequence
                });
            if !s.open_studios.contains(&fallback) {
                s.open_studios.push(fallback);
            }
            s.split_studio = Some(fallback);
        }
        if studio.mode().is_none() {
            for m in &mut s.mod_store {
                if m.slug == studio.slug() {
                    m.installed = true;
                    m.enabled = true;
                    m.loaded = true;
                }
            }
        }
        s.emit(TactileUiEvent::StudioMorph);
    });
    app.status(format!("Split view: {}", studio.label()));
}

/// Closes a studio tab from `open_studios` without ever leaving `open_studios` empty.
pub fn close_studio_tab(app: &mut EditorApp, ctx: &egui::Context, studio: StudioId) {
    let switch_to: Option<StudioId> = with_state(ctx, |s| {
        if s.open_studios.len() <= 1 {
            return None;
        }
        let Some(pos) = s.open_studios.iter().position(|x| *x == studio) else {
            return None;
        };
        s.open_studios.remove(pos);
        if s.split_studio == Some(studio) {
            s.split_studio = None;
        }
        if s.active_studio == studio {
            let next_idx = pos.min(s.open_studios.len() - 1);
            let next = s.open_studios[next_idx];
            s.active_studio = next;
            s.active_side_studio = if next.mode().is_some() { None } else { Some(next) };
            let focus = next.default_focus();
            s.canvas_focus = focus;
            s.timeline_open = focus == CanvasFocus::Timeline;
            s.nodes_drawer_open = focus == CanvasFocus::Nodes;
            s.emit(TactileUiEvent::SoftClick);
            Some(next)
        } else {
            s.emit(TactileUiEvent::SoftClick);
            None
        }
    });
    if let Some(next) = switch_to {
        let mode = next.mode().unwrap_or(Mode::Edit);
        app.set_mode(mode);
        with_state(ctx, |s| s.last_mode_seen = Some(mode));
    }
}

/// Toggles Split View on or off without discarding open studio tabs.
pub fn toggle_split_view(ctx: &egui::Context) {
    with_state(ctx, |s| {
        if s.split_studio.is_some() {
            s.split_studio = None;
        } else {
            let candidate = s
                .open_studios
                .iter()
                .copied()
                .find(|st| *st != s.active_studio)
                .unwrap_or(if s.active_studio == StudioId::Sequence {
                    StudioId::Composition
                } else {
                    StudioId::Sequence
                });
            if !s.open_studios.contains(&candidate) {
                s.open_studios.push(candidate);
            }
            s.split_studio = Some(candidate);
            s.split_ratio = s.split_ratio.clamp(0.25, 0.75);
        }
        s.emit(TactileUiEvent::StudioMorph);
    });
}

/// Swaps the primary and secondary studios while Split View is active.
pub fn swap_split_studios(app: &mut EditorApp, ctx: &egui::Context) {
    let next_primary = with_state(ctx, |s| {
        let sec = s.split_studio?;
        let old_primary = s.active_studio;
        s.active_studio = sec;
        s.split_studio = Some(old_primary);
        s.active_side_studio = if sec.mode().is_some() { None } else { Some(sec) };
        s.split_ratio = (1.0 - s.split_ratio).clamp(0.25, 0.75);
        s.emit(TactileUiEvent::StudioMorph);
        Some(sec)
    });
    if let Some(sec) = next_primary {
        ensure_studio_ready(app, sec);
        let mode = sec.mode().unwrap_or(Mode::Edit);
        app.set_mode(mode);
        with_state(ctx, |s| s.last_mode_seen = Some(mode));
    }
}

/// Computes the outer body rect after reserving the 44px left rail, active inspector drawer,
/// docked NodeLab drawer, and optional slide-in timeline strip for still studios.
pub fn partition_body(app: &EditorApp, ctx: &egui::Context, full: Rect) -> BodyLayout {
    if matches!(app.ui.mode, Mode::Home | Mode::Import | Mode::Export) || app.ui.fullscreen_program {
        return BodyLayout { main: full, rail: None, inspector: None, nodes: None, still_timeline: None };
    }
    let state = load_state(ctx);
    let rail_w = if state.focus_mode { 0.0 } else { v1_theme::TOOL_RAIL_WIDTH };
    let rail = (rail_w > 0.0 && full.width() > 360.0).then(|| Rect::from_min_size(full.min, vec2(rail_w, full.height())));
    let mut remaining = if let Some(r) = rail { Rect::from_min_max(pos2(r.right(), full.top()), full.max) } else { full };

    let inspector = if state.active_drawer != InspectorDrawer::None && remaining.width() > 640.0 {
        let w = v1_theme::INSPECTOR_DRAWER_WIDTH.min(remaining.width() * 0.34);
        let rect = Rect::from_min_size(remaining.min, vec2(w, remaining.height()));
        remaining.min.x = rect.right();
        Some(rect)
    } else {
        None
    };

    let nodes = if state.nodes_drawer_open && remaining.height() > 360.0 {
        let h = v1_theme::NODES_DRAWER_HEIGHT.min(remaining.height() * 0.38);
        let rect = Rect::from_min_max(pos2(remaining.left(), remaining.bottom() - h), remaining.max);
        remaining.max.y = rect.top();
        Some(rect)
    } else {
        None
    };

    let still_timeline = if (app.ui.mode.is_embedded_studio()
        || (state.active_side_studio.is_some() && state.active_studio.is_still_by_default()))
        && state.timeline_open
        && remaining.height() > 360.0
    {
        let h = v1_theme::STILL_TIMELINE_HEIGHT.min(remaining.height() * 0.32);
        let rect = Rect::from_min_max(pos2(remaining.left(), remaining.bottom() - h), remaining.max);
        remaining.max.y = rect.top();
        Some(rect)
    } else {
        None
    };

    BodyLayout { main: remaining, rail, inspector, nodes, still_timeline }
}

/// Partitioned rects inside the main app body.
#[derive(Clone, Copy, Debug)]
pub struct BodyLayout {
    pub main: Rect,
    pub rail: Option<Rect>,
    pub inspector: Option<Rect>,
    pub nodes: Option<Rect>,
    pub still_timeline: Option<Rect>,
}

/// Draws the interactive docked NodeLab shader/texture graph drawer.
pub fn show_nodes_drawer(ui: &mut egui::Ui, rect: Rect) {
    let pal = V1Palette::of_ctx(ui.ctx());
    let mut state = load_state(ui.ctx());
    if state.nodelab_nodes.is_empty() {
        state.nodelab_nodes = NodeLabNode::default_chain();
        state.nodelab_selected = 2.min(state.nodelab_nodes.len().saturating_sub(1));
    }
    let selected_idx = state.nodelab_selected.min(state.nodelab_nodes.len().saturating_sub(1));
    let mut close_clicked = false;

    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(rect).id_salt("v1.nodes.drawer"));
    child.set_clip_rect(rect.intersect(ui.clip_rect()));
    {
        let p = child.painter();
        p.rect_filled(rect, 0, pal.bg_canvas);
        p.line_segment([rect.left_top(), rect.right_top()], v1_theme::hairline(pal.border_subtle));
        let step = 22.0;
        let mut y = rect.top() + 36.0;
        while y < rect.bottom() - 8.0 {
            let mut x = rect.left() + 18.0;
            while x < rect.right() - 8.0 {
                p.circle_filled(pos2(x, y), 1.0, pal.border_subtle);
                x += step;
            }
            y += step;
        }
    }

    let head = Rect::from_min_size(rect.min, vec2(rect.width(), 34.0));
    child.painter().rect_filled(head, 0, pal.bg_surface);
    child.painter().line_segment([head.left_bottom(), head.right_bottom()], v1_theme::hairline(pal.border_subtle));
    let mut head_ui = child.new_child(egui::UiBuilder::new().max_rect(head.shrink2(vec2(10.0, 2.0))));
    head_ui.horizontal_centered(|ui| {
        ui.label(egui::RichText::new("NodeLab").font(v1_theme::semibold_font(ui, 12.0)).color(pal.text_primary));
        let mut pending_emit: Option<TactileUiEvent> = None;
        if let Some(node) = state.nodelab_nodes.get_mut(selected_idx) {
            ui.label(egui::RichText::new("·").color(pal.text_dim));
            ui.label(egui::RichText::new(node.title).size(11.5).color(pal.text_muted));
            let bypass_lbl = if node.bypassed { "Bypassed" } else { "Active" };
            if v1_theme::pill_button(ui, bypass_lbl, !node.bypassed, pal).clicked() {
                node.bypassed = !node.bypassed;
                pending_emit = Some(TactileUiEvent::SoftClick);
            }
            ui.add_space(6.0);
            let mut pct = (node.strength * 100.0).round();
            if ui.add(egui::Slider::new(&mut pct, 0.0..=100.0).suffix("%").show_value(true)).changed() {
                node.strength = (pct / 100.0).clamp(0.0, 1.0);
                pending_emit = Some(TactileUiEvent::DialDetent);
            }
        }
        if let Some(ev) = pending_emit {
            state.emit(ev);
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if v1_theme::pill_button(ui, "Close", false, pal).clicked() {
                close_clicked = true;
            }
        });
    });

    let mid_y = rect.top() + 34.0 + (rect.height() - 34.0) * 0.5;
    let node_count = state.nodelab_nodes.len();
    let span = (rect.width() - 80.0).max(260.0);
    let node_w = (span / node_count.max(1) as f32 - 28.0).clamp(118.0, 184.0);
    let node_h = 68.0;
    let total_w = node_count as f32 * node_w + node_count.saturating_sub(1) as f32 * 34.0;
    let start_x = rect.center().x - total_w * 0.5;
    let mut prev_out: Option<(Pos2, bool)> = None;
    let mut newly_selected = None;
    let mut toggle_bypass_idx = None;

    for (idx, node) in state.nodelab_nodes.iter().enumerate() {
        let r = Rect::from_min_size(pos2(start_x + idx as f32 * (node_w + 34.0), mid_y - node_h * 0.5), vec2(node_w, node_h));
        let resp = child.interact(r, child.make_persistent_id(("v2.nodelab.node", idx)), egui::Sense::click())
            .on_hover_text("Click to inspect · Double-click to bypass");
        if resp.double_clicked() {
            toggle_bypass_idx = Some(idx);
        } else if resp.clicked() {
            newly_selected = Some(idx);
        }
        let dot = if node.bypassed {
            pal.text_dim
        } else {
            match node.color_kind {
                NodeColorKind::Emerald => pal.emerald,
                NodeColorKind::Accent => pal.accent,
                NodeColorKind::Amber => pal.amber,
                NodeColorKind::Neutral => pal.text_primary,
            }
        };
        let is_sel = idx == selected_idx;
        let in_pt = r.left_center();
        let out_pt = r.right_center();
        let p = child.painter();
        if let Some((from, src_bypassed)) = prev_out {
            let c1 = from + vec2(18.0, 0.0);
            let c2 = in_pt - vec2(18.0, 0.0);
            let wire_col = if src_bypassed {
                pal.text_dim.linear_multiply(0.45)
            } else {
                pal.accent.linear_multiply(0.85)
            };
            p.add(egui::Shape::CubicBezier(egui::epaint::CubicBezierShape::from_points_stroke(
                [from, c1, c2, in_pt],
                false,
                egui::Color32::TRANSPARENT,
                Stroke::new(if src_bypassed { 1.0 } else { 1.6 }, wire_col),
            )));
        }
        let card_fill = if is_sel {
            pal.bg_elevated
        } else if resp.hovered() {
            pal.bg_hover
        } else {
            pal.bg_surface
        };
        let card_stroke = if is_sel {
            pal.accent
        } else if resp.hovered() {
            pal.border_strong
        } else {
            pal.border_subtle
        };
        p.rect_filled(r, CornerRadius::same(7), card_fill);
        p.rect_stroke(r, CornerRadius::same(7), Stroke::new(if is_sel { 1.5 } else { 1.0 }, card_stroke), egui::StrokeKind::Inside);
        v1_theme::draw_status_dot(p, r.left_top() + vec2(12.0, 17.0), 3.4, dot);
        let title_col = if node.bypassed { pal.text_dim } else { pal.text_primary };
        p.text(r.left_top() + vec2(22.0, 17.0), egui::Align2::LEFT_CENTER, node.title, egui::FontId::proportional(11.5), title_col);
        p.text(r.left_top() + vec2(12.0, 38.0), egui::Align2::LEFT_CENTER, node.subtitle, egui::FontId::proportional(10.0), pal.text_muted);
        let pct_text = if node.bypassed { "BYPASSED".to_owned() } else { format!("{:.0}%", node.strength * 100.0) };
        p.text(r.left_top() + vec2(12.0, 54.0), egui::Align2::LEFT_CENTER, pct_text, egui::FontId::monospace(9.5), if node.bypassed { pal.text_dim } else { dot });
        if idx > 0 {
            p.circle_filled(in_pt, 3.5, pal.border_strong);
        }
        if idx + 1 < node_count {
            p.circle_filled(out_pt, 3.5, if node.bypassed { pal.text_dim } else { pal.accent });
        }
        prev_out = Some((out_pt, node.bypassed));
    }

    if let Some(idx) = toggle_bypass_idx {
        state.nodelab_selected = idx;
        if let Some(node) = state.nodelab_nodes.get_mut(idx) {
            node.bypassed = !node.bypassed;
        }
        state.emit(TactileUiEvent::SoftClick);
    } else if let Some(idx) = newly_selected {
        state.nodelab_selected = idx;
        state.emit(TactileUiEvent::SoftClick);
    }
    if close_clicked {
        state.set_focus(CanvasFocus::Canvas);
    }
    save_state(ui.ctx(), state);
}

/// Draws the collapsible bottom timeline strip showing real active sequence tracks.
pub fn show_still_timeline_drawer(app: &EditorApp, ui: &mut egui::Ui, rect: Rect) {
    let pal = V1Palette::of_ctx(ui.ctx());
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(rect).id_salt("v1.still.timeline"));
    child.set_clip_rect(rect.intersect(ui.clip_rect()));
    {
        let p = child.painter();
        p.rect_filled(rect, 0, pal.bg_surface);
        p.line_segment([rect.left_top(), rect.right_top()], v1_theme::hairline(pal.border_subtle));
    }
    let head = Rect::from_min_size(rect.min, vec2(rect.width(), 30.0));
    let mut head_ui = child.new_child(egui::UiBuilder::new().max_rect(head.shrink2(vec2(10.0, 2.0))));
    let seq_opt = app.session.active_sequence();
    let track_count = seq_opt.map_or(0, |seq| seq.video_tracks.len() + seq.audio_tracks.len());
    head_ui.horizontal_centered(|ui| {
        ui.label(egui::RichText::new("Timeline").font(v1_theme::semibold_font(ui, 12.0)).color(pal.text_primary));
        let sub = if let Some(seq) = seq_opt {
            format!("{} · {} tracks", seq.settings.width.to_string() + "×" + &seq.settings.height.to_string(), track_count)
        } else {
            "No active sequence".to_owned()
        };
        ui.label(egui::RichText::new(sub).size(11.0).color(pal.text_muted));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if v1_theme::pill_button(ui, "Hide Timeline", false, pal).clicked() {
                with_state(ui.ctx(), |s| s.set_focus(CanvasFocus::Canvas));
            }
        });
    });

    let body = Rect::from_min_max(pos2(rect.left() + 12.0, rect.top() + 36.0), pos2(rect.right() - 12.0, rect.bottom() - 8.0));
    let Some(seq) = seq_opt else {
        let p = child.painter();
        p.rect_filled(body, CornerRadius::same(6), pal.bg_canvas);
        p.rect_stroke(body, CornerRadius::same(6), v1_theme::hairline(pal.border_subtle), egui::StrokeKind::Inside);
        p.text(
            body.center() - vec2(0.0, 8.0),
            egui::Align2::CENTER_CENTER,
            "No active sequence in this project",
            egui::FontId::proportional(12.5),
            pal.text_primary,
        );
        p.text(
            body.center() + vec2(0.0, 12.0),
            egui::Align2::CENTER_CENTER,
            "Switch to Sequence or create a clip to inspect live tracks here.",
            egui::FontId::proportional(11.0),
            pal.text_muted,
        );
        return;
    };

    let all_tracks: Vec<(&cocut_project::Track, bool)> = seq
        .video_tracks
        .iter()
        .rev()
        .map(|t| (t, true))
        .chain(seq.audio_tracks.iter().map(|t| (t, false)))
        .collect();
    if all_tracks.is_empty() {
        let p = child.painter();
        p.text(
            body.center(),
            egui::Align2::CENTER_CENTER,
            "Active sequence has no tracks yet.",
            egui::FontId::proportional(12.0),
            pal.text_muted,
        );
        return;
    }

    let max_end_ticks = all_tracks
        .iter()
        .flat_map(|(t, _)| t.items.iter())
        .map(|item| item.start.0.saturating_add(item.duration.0))
        .max()
        .unwrap_or(0)
        .max(cocut_time::TICKS_PER_SECOND * 10) as f64;

    let mut body_ui = child.new_child(egui::UiBuilder::new().max_rect(body).id_salt("v2.still.timeline.rows"));
    egui::ScrollArea::vertical().id_salt("v2.still.timeline.scroll").auto_shrink([false, false]).show(&mut body_ui, |ui| {
        let row_h = 30.0;
        let row_w = ui.available_width().max(120.0);
        for (idx, (track, is_video)) in all_tracks.iter().enumerate() {
            let (row, _) = ui.allocate_exact_size(vec2(row_w, row_h), egui::Sense::hover());
            let p = ui.painter();
            p.rect_filled(row, CornerRadius::same(5), pal.bg_canvas);
            p.rect_stroke(row, CornerRadius::same(5), v1_theme::hairline(pal.border_subtle), egui::StrokeKind::Inside);
            let label = format!("{} ({})", track.name, track.items.len());
            let accent = if *is_video {
                if idx % 2 == 0 { pal.accent } else { pal.emerald }
            } else {
                pal.amber
            };
            p.text(pos2(row.left() + 10.0, row.center().y), egui::Align2::LEFT_CENTER, label, egui::FontId::proportional(11.0), pal.text_muted);
            let lane_x = row.left() + 148.0;
            let lane_w = (row.width() - 158.0).max(40.0);
            if track.items.is_empty() {
                p.text(pos2(lane_x + 8.0, row.center().y), egui::Align2::LEFT_CENTER, "Empty track", egui::FontId::proportional(10.0), pal.text_dim);
            } else {
                for item in &track.items {
                    let s0 = (item.start.0 as f64 / max_end_ticks).clamp(0.0, 0.995) as f32;
                    let s1 = (item.start.0.saturating_add(item.duration.0) as f64 / max_end_ticks).clamp(s0 as f64 + 0.008, 1.0) as f32;
                    let clip = Rect::from_min_max(pos2(lane_x + lane_w * s0, row.top() + 4.0), pos2(lane_x + lane_w * s1, row.bottom() - 4.0));
                    p.rect_filled(clip, CornerRadius::same(4), accent.linear_multiply(0.24));
                    p.rect_stroke(clip, CornerRadius::same(4), Stroke::new(1.0, accent), egui::StrokeKind::Inside);
                    if clip.width() > 36.0 {
                        p.with_clip_rect(clip.shrink2(vec2(4.0, 0.0)).intersect(ui.clip_rect())).text(
                            clip.left_center() + vec2(4.0, 0.0),
                            egui::Align2::LEFT_CENTER,
                            &item.name,
                            egui::FontId::proportional(10.0),
                            pal.text_primary,
                        );
                    }
                }
            }
            ui.add_space(4.0);
        }
    });
}

/// Draws the subtle floating Smart Focus Mode session timer pill.
pub fn show_focus_overlay(ctx: &egui::Context) {
    let mut state = load_state(ctx);
    if !state.focus_mode {
        return;
    }
    let now = ctx.input(|i| i.time);
    let start = *state.session_start_s.get_or_insert(now);
    let elapsed = (now - start).max(0.0) as u64;
    let mins = elapsed / 60;
    let secs = elapsed % 60;
    save_state(ctx, state);
    ctx.request_repaint_after(std::time::Duration::from_secs(1));

    let pal = V1Palette::of_ctx(ctx);
    egui::Area::new(egui::Id::unique("cocut.v1.focusTimer"))
        .anchor(egui::Align2::CENTER_TOP, vec2(0.0, v1_theme::HEADER_HEIGHT + 10.0))
        .order(egui::Order::Foreground)
        .show(ctx, |ui| {
            v1_theme::drawer_frame(pal).inner_margin(egui::Margin::symmetric(12, 6)).show(ui, |ui| {
                ui.horizontal(|ui| {
                    let (r, _) = ui.allocate_exact_size(vec2(8.0, 8.0), egui::Sense::hover());
                    v1_theme::draw_status_dot(ui.painter(), r.center(), 3.2, pal.emerald);
                    ui.label(egui::RichText::new(format!("Focus  {mins:02}:{secs:02}")).size(11.0).strong().color(pal.text_primary));
                    if v1_theme::pill_button(ui, "Exit", false, pal).clicked() {
                        with_state(ctx, |s| {
                            s.focus_mode = false;
                            s.emit(TactileUiEvent::SoftClick);
                        });
                    }
                });
            });
        });
}

#[cfg(test)]
mod tests {
    use crate::state::Mode;
    use crate::v1_theme::{ACCENT_COBALT, BG_CANVAS};
    use crate::panels::v1_workspace::{
        CanvasFocus, ModStoreEntry, StudioId, TactileUiEvent, V1WorkspaceState,
    };

    #[test]
    fn still_studios_default_to_calm_canvas_without_timeline() {
        for still in [StudioId::ImagePhoto, StudioId::Vector, StudioId::Develop, StudioId::LayoutDeck, StudioId::TypeForge] {
            assert!(still.is_still_by_default(), "{still:?} should be still by default");
            assert_eq!(still.default_focus(), CanvasFocus::Canvas);
        }
        for motion in [StudioId::Sequence, StudioId::Composition, StudioId::SoundForge, StudioId::Animate2D] {
            assert!(!motion.is_still_by_default(), "{motion:?} should default to timeline");
            assert_eq!(motion.default_focus(), CanvasFocus::Timeline);
        }
        assert_eq!(StudioId::NodeLab.default_focus(), CanvasFocus::Nodes);
    }

    #[test]
    fn mode_sync_toggles_timeline_and_emits_morph_event() {
        let mut ws = V1WorkspaceState::default();
        ws.sync_mode(Mode::Photo);
        assert_eq!(ws.canvas_focus, CanvasFocus::Canvas);
        assert!(!ws.timeline_open);
        assert!(!ws.nodes_drawer_open);
        assert_eq!(ws.tactile_events.last(), Some(&TactileUiEvent::StudioMorph));

        ws.set_focus(CanvasFocus::Timeline);
        assert!(ws.timeline_open);
        ws.set_focus(CanvasFocus::Nodes);
        assert!(ws.nodes_drawer_open);
    }

    #[test]
    fn studio_labels_use_strict_pro_naming() {
        for studio in StudioId::ALL {
            let label = studio.label();
            assert!(!label.contains("Make Logo"), "toy label found: {label}");
            assert!(!label.contains("Make Photo"), "toy label found: {label}");
        }
        assert_eq!(StudioId::ALL.len(), 18);
    }

    #[test]
    fn open_studio_from_home_launches_docuforge_and_stagemap() {
        let ctx = egui::Context::default();
        for (studio, slug) in [(StudioId::DocuForge, "docuforge"), (StudioId::StageMap, "stagemap")] {
            let mut app = crate::EditorApp::new(cocut_engine::Session::default(), &ctx);
            app.ui.mode = Mode::Home;
            crate::panels::v1_workspace::open_studio(&mut app, &ctx, studio);
            let st = crate::panels::v1_workspace::load_state(&ctx);
            assert_eq!(st.active_side_studio, Some(studio));
            assert_eq!(st.active_studio, studio);
            assert_eq!(studio.slug(), slug);
            assert!(st.mod_store.iter().any(|m| m.slug == slug && m.loaded));
            assert_eq!(app.ui.mode, Mode::Edit);
            assert_eq!(st.mcp_http_port, 18770);
            assert!(st.mcp_compact_mode);
            assert_eq!(st.stagemap_wifi_companion_port, 18775);
        }
    }

    #[test]
    fn mod_store_catalog_defaults_to_unloaded_zero_idle_ram() {
        let mods = ModStoreEntry::catalog();
        assert!(mods.len() >= 10);
        for m in &mods {
            assert!(!m.loaded, "mod {} should start unloaded at idle", m.slug);
        }
        assert_ne!(BG_CANVAS, ACCENT_COBALT);
    }

    #[test]
    fn v1_3_copilot_and_xray_defaults_are_obsidian_ready() {
        let ws = V1WorkspaceState::default();
        assert!(!ws.copilot_drawer_open);
        assert!(!ws.copilot_paused);
        assert!(ws.copilot_pending_diff.is_none());
        assert!(ws.xray_guard_enabled);
        assert!(ws.vault_memory_enabled);
        assert_eq!(ws.xray_last_score, 96);
        assert!(ws.instant_render_hit_pct.abs() < f32::EPSILON);
        assert!(ws.delta_update_status.is_none());
        assert_eq!(ws.open_studios, vec![StudioId::Sequence]);
        assert!(ws.split_studio.is_none());
        assert!((0.25..=0.75).contains(&ws.split_ratio));
    }

    #[test]
    fn opening_five_studios_sequentially_initializes_all_with_open_project() {
        let ctx = egui::Context::default();
        let mut app = crate::EditorApp::new(cocut_engine::Session::default(), &ctx);
        app.session.execute("file.newProject", serde_json::json!({"name": "Multi", "force": true})).unwrap();
        assert!(app.project_open());

        for studio in [
            StudioId::Sequence,
            StudioId::Composition,
            StudioId::ImagePhoto,
            StudioId::Vector,
            StudioId::Develop,
            StudioId::NodeLab,
        ] {
            crate::panels::v1_workspace::open_studio(&mut app, &ctx, studio);
        }

        let st = crate::panels::v1_workspace::load_state(&ctx);
        assert_eq!(st.open_studios.len(), 6);
        for studio in [
            StudioId::Sequence,
            StudioId::Composition,
            StudioId::ImagePhoto,
            StudioId::Vector,
            StudioId::Develop,
            StudioId::NodeLab,
        ] {
            assert!(st.open_studios.contains(&studio), "missing {studio:?} in open_studios");
        }
        assert!(app.session.project.motion.is_some(), "motion comp must initialize even with open project");
        assert!(!app.session.project.photo_docs.is_empty(), "photo doc must initialize even with open project");
        assert!(!app.session.project.vector_docs.is_empty(), "vector doc must initialize even with open project");
        assert!(app.session.project.light_catalog.is_some(), "develop catalog must initialize even with open project");
    }

    #[test]
    fn split_view_and_close_studio_tab_preserve_invariants() {
        let ctx = egui::Context::default();
        let mut app = crate::EditorApp::new(cocut_engine::Session::default(), &ctx);
        crate::panels::v1_workspace::open_studio(&mut app, &ctx, StudioId::Sequence);
        crate::panels::v1_workspace::open_studio_in_split(&mut app, &ctx, StudioId::Whiteboard);

        let st = crate::panels::v1_workspace::load_state(&ctx);
        assert_eq!(st.active_studio, StudioId::Sequence);
        assert_eq!(st.split_studio, Some(StudioId::Whiteboard));
        assert!(st.open_studios.contains(&StudioId::Whiteboard));

        crate::panels::v1_workspace::toggle_split_view(&ctx);
        assert_eq!(crate::panels::v1_workspace::load_state(&ctx).split_studio, None);

        crate::panels::v1_workspace::toggle_split_view(&ctx);
        assert!(crate::panels::v1_workspace::load_state(&ctx).split_studio.is_some());

        // Closing split studio clears split_studio cleanly.
        crate::panels::v1_workspace::close_studio_tab(&mut app, &ctx, StudioId::Whiteboard);
        let st = crate::panels::v1_workspace::load_state(&ctx);
        assert_eq!(st.split_studio, None);
        assert_eq!(st.open_studios, vec![StudioId::Sequence]);

        // Closing the last remaining tab is prevented so open_studios is never empty.
        crate::panels::v1_workspace::close_studio_tab(&mut app, &ctx, StudioId::Sequence);
        let st = crate::panels::v1_workspace::load_state(&ctx);
        assert_eq!(st.open_studios, vec![StudioId::Sequence]);

        // sync_mode never clobbers existing open_studios or split_studio.
        let mut ws = V1WorkspaceState::default();
        ws.open_studios = vec![StudioId::Sequence, StudioId::Vector, StudioId::NodeLab];
        ws.split_studio = Some(StudioId::NodeLab);
        ws.sync_mode(Mode::Vector);
        assert_eq!(ws.open_studios, vec![StudioId::Sequence, StudioId::Vector, StudioId::NodeLab]);
        assert_eq!(ws.split_studio, Some(StudioId::NodeLab));
    }
}
