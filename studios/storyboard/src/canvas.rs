//! Quadtree-culled infinite canvas engine for CoCut Storyboard.
//!
//! Stores board items in deterministic `BTreeMap`s for collab-ready serialization,
//! indexes world-space AABBs in a flat-arena iterative [`SpatialQuadtree`] for
//! sub-millisecond viewport frustum culling over 10,000+ items, and tracks edits
//! via compact delta [`BoardOp`] entries for bounded-RAM undo/redo.

use std::collections::{BTreeMap, HashSet};

use serde::{Deserialize, Serialize};
use thiserror::Error;

/// Current deterministic board JSON schema version.
pub const BOARD_SCHEMA_VERSION: u32 = 1;

/// Default frame rate used when a board is created without an explicit FPS.
pub const DEFAULT_FPS: f64 = 24.0;

/// Default spoken words-per-minute used for dialogue runtime estimation.
pub const DEFAULT_WPM: f64 = 150.0;

/// Maximum undo history depth kept in memory (weak-laptop friendly).
pub const MAX_UNDO_HISTORY: usize = 128;

/// Maximum quadtree depth (guarantees bounded tree height even for degenerate clusters).
const QUADTREE_MAX_DEPTH: u8 = 10;

/// Leaf split threshold before subdividing a quadtree node.
const QUADTREE_LEAF_CAPACITY: usize = 16;

/// Minimum leaf width/height in world units before refusing further subdivision.
const QUADTREE_MIN_EXTENT: f64 = 32.0;

/// Errors returned by storyboard canvas and serialization operations.
#[derive(Debug, Error)]
pub enum BoardError {
    #[error("item {0} not found on storyboard")]
    ItemNotFound(u64),
    #[error("connector {0} not found on storyboard")]
    ConnectorNotFound(u64),
    #[error("cannot connect item {0} to itself")]
    SelfConnection(u64),
    #[error("invalid board JSON: {0}")]
    Json(#[from] serde_json::Error),
    #[error("invalid parameter: {0}")]
    InvalidParam(String),
}

/// Sanitize a floating-point value, falling back to `fallback` when NaN or infinite.
#[inline]
pub fn sanitize_f64(value: f64, fallback: f64) -> f64 {
    if value.is_finite() { value } else { fallback }
}

/// Sanitize a positive duration in seconds into `[0.1, 86_400.0]`.
#[inline]
pub fn sanitize_duration_sec(sec: f64) -> f64 {
    sanitize_f64(sec, 3.0).clamp(0.1, 86_400.0)
}

/// Axis-aligned bounding box in unbounded world-space coordinates.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Rect2D {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

impl Default for Rect2D {
    fn default() -> Self {
        Self { x: 0.0, y: 0.0, width: 260.0, height: 180.0 }
    }
}

impl Rect2D {
    /// Create a sanitized rectangle with finite coordinates and non-negative size.
    pub fn new(x: f64, y: f64, width: f64, height: f64) -> Self {
        Self {
            x: sanitize_f64(x, 0.0),
            y: sanitize_f64(y, 0.0),
            width: sanitize_f64(width, 0.0).max(0.0),
            height: sanitize_f64(height, 0.0).max(0.0),
        }
    }

    #[inline]
    pub fn min_x(self) -> f64 {
        self.x
    }

    #[inline]
    pub fn min_y(self) -> f64 {
        self.y
    }

    #[inline]
    pub fn max_x(self) -> f64 {
        self.x + self.width
    }

    #[inline]
    pub fn max_y(self) -> f64 {
        self.y + self.height
    }

    #[inline]
    pub fn center(self) -> (f64, f64) {
        (self.x + self.width * 0.5, self.y + self.height * 0.5)
    }

    /// True if `self` and `other` overlap (inclusive of shared edges).
    #[inline]
    pub fn intersects(self, other: Self) -> bool {
        self.min_x() <= other.max_x()
            && self.max_x() >= other.min_x()
            && self.min_y() <= other.max_y()
            && self.max_y() >= other.min_y()
    }

    /// True if `self` fully encloses `other`.
    #[inline]
    pub fn contains_rect(self, other: Self) -> bool {
        other.min_x() >= self.min_x()
            && other.max_x() <= self.max_x()
            && other.min_y() >= self.min_y()
            && other.max_y() <= self.max_y()
    }

    /// True if world point `(px, py)` lies inside `self`.
    #[inline]
    pub fn contains_point(self, px: f64, py: f64) -> bool {
        px.is_finite()
            && py.is_finite()
            && px >= self.min_x()
            && px <= self.max_x()
            && py >= self.min_y()
            && py <= self.max_y()
    }

    /// Expand all four sides by `margin` world units.
    #[inline]
    pub fn expand(self, margin: f64) -> Self {
        let m = sanitize_f64(margin, 0.0).max(0.0);
        Self::new(self.x - m, self.y - m, self.width + m * 2.0, self.height + m * 2.0)
    }

    /// Return the smallest rectangle enclosing both `self` and `other`.
    #[inline]
    pub fn union(self, other: Self) -> Self {
        let min_x = self.min_x().min(other.min_x());
        let min_y = self.min_y().min(other.min_y());
        let max_x = self.max_x().max(other.max_x());
        let max_y = self.max_y().max(other.max_y());
        Self::new(min_x, min_y, (max_x - min_x).max(0.0), (max_y - min_y).max(0.0))
    }
}

/// Production status color tag for a shot card.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ShotStatus {
    #[default]
    Draft,
    Storyboarded,
    InProduction,
    VfxPending,
    Approved,
    Locked,
}

impl ShotStatus {
    pub const ALL: [Self; 6] = [
        Self::Draft,
        Self::Storyboarded,
        Self::InProduction,
        Self::VfxPending,
        Self::Approved,
        Self::Locked,
    ];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Draft => "Draft",
            Self::Storyboarded => "Storyboarded",
            Self::InProduction => "In Production",
            Self::VfxPending => "VFX Pending",
            Self::Approved => "Approved",
            Self::Locked => "Locked",
        }
    }

    /// Refined Dark Studio accent RGB (muted, readable, zero neon).
    pub const fn rgb(self) -> [u8; 3] {
        match self {
            Self::Draft => [0x78, 0x82, 0x94],
            Self::Storyboarded => [0x4C, 0x82, 0xC9],
            Self::InProduction => [0xD4, 0x9B, 0x4B],
            Self::VfxPending => [0x9B, 0x7A, 0xC8],
            Self::Approved => [0x58, 0x94, 0x7B],
            Self::Locked => [0xB8, 0x62, 0x5B],
        }
    }

    pub fn from_str_loose(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "storyboarded" | "boarded" => Self::Storyboarded,
            "in_production" | "in production" | "shooting" | "filming" => Self::InProduction,
            "vfx_pending" | "vfx" | "vfx pending" => Self::VfxPending,
            "approved" | "done" | "ready" => Self::Approved,
            "locked" | "final" => Self::Locked,
            _ => Self::Draft,
        }
    }
}

/// Camera movement notation for shot cards.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CameraMove {
    #[default]
    Static,
    Pan,
    Tilt,
    DollyIn,
    DollyOut,
    Truck,
    Crane,
    Handheld,
    Steadicam,
    Drone,
    WhipPan,
    Zoom,
}

impl CameraMove {
    pub const ALL: [Self; 12] = [
        Self::Static,
        Self::Pan,
        Self::Tilt,
        Self::DollyIn,
        Self::DollyOut,
        Self::Truck,
        Self::Crane,
        Self::Handheld,
        Self::Steadicam,
        Self::Drone,
        Self::WhipPan,
        Self::Zoom,
    ];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Static => "Static",
            Self::Pan => "Pan",
            Self::Tilt => "Tilt",
            Self::DollyIn => "Dolly In",
            Self::DollyOut => "Dolly Out",
            Self::Truck => "Truck",
            Self::Crane => "Crane",
            Self::Handheld => "Handheld",
            Self::Steadicam => "Steadicam",
            Self::Drone => "Drone",
            Self::WhipPan => "Whip Pan",
            Self::Zoom => "Zoom",
        }
    }

    pub fn from_str_loose(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().replace([' ', '-'], "_").as_str() {
            "pan" => Self::Pan,
            "tilt" => Self::Tilt,
            "dolly_in" | "push_in" | "push" => Self::DollyIn,
            "dolly_out" | "pull_out" | "pull" => Self::DollyOut,
            "truck" | "track" | "tracking" => Self::Truck,
            "crane" | "jib" => Self::Crane,
            "handheld" => Self::Handheld,
            "steadicam" | "gimbal" => Self::Steadicam,
            "drone" | "aerial" => Self::Drone,
            "whip_pan" | "whip" => Self::WhipPan,
            "zoom" => Self::Zoom,
            _ => Self::Static,
        }
    }
}

/// Narrative structure role for a Beat-Sheet `SectionColumn`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BeatKind {
    Hook,
    #[default]
    ActI,
    ActII,
    ActIII,
    Climax,
    Outro,
    Custom,
}

impl BeatKind {
    pub const ALL: [Self; 7] = [
        Self::Hook,
        Self::ActI,
        Self::ActII,
        Self::ActIII,
        Self::Climax,
        Self::Outro,
        Self::Custom,
    ];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Hook => "Hook",
            Self::ActI => "Act I",
            Self::ActII => "Act II",
            Self::ActIII => "Act III",
            Self::Climax => "Climax",
            Self::Outro => "Outro",
            Self::Custom => "Section",
        }
    }

    pub const fn default_hex(self) -> &'static str {
        match self {
            Self::Hook => "#D49B4B",
            Self::ActI => "#4C82C9",
            Self::ActII => "#58947B",
            Self::ActIII => "#9B7AC8",
            Self::Climax => "#C4635C",
            Self::Outro => "#6A8FA8",
            Self::Custom => "#6F7785",
        }
    }

    pub fn from_str_loose(raw: &str) -> Self {
        let lower = raw.trim().to_ascii_lowercase();
        if lower.contains("hook") || lower.contains("cold open") || lower.contains("teaser") {
            Self::Hook
        } else if lower.contains("act iii") || lower.contains("act 3") || lower.contains("resolution") {
            Self::ActIII
        } else if lower.contains("act ii") || lower.contains("act 2") || lower.contains("confrontation") {
            Self::ActII
        } else if lower.contains("act i") || lower.contains("act 1") || lower.contains("setup") {
            Self::ActI
        } else if lower.contains("climax") || lower.contains("finale") {
            Self::Climax
        } else if lower.contains("outro") || lower.contains("credits") || lower.contains("epilogue") {
            Self::Outro
        } else {
            Self::Custom
        }
    }
}

/// Structured shot card payload.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ShotCardData {
    pub shot_number: String,
    #[serde(default)]
    pub scene_heading: String,
    #[serde(default)]
    pub title: String,
    pub duration_sec: f64,
    #[serde(default)]
    pub camera_move: CameraMove,
    #[serde(default = "default_lens_mm")]
    pub lens_mm: u16,
    #[serde(default)]
    pub speaker: String,
    #[serde(default)]
    pub dialogue_vo: String,
    #[serde(default)]
    pub action_notes: String,
    #[serde(default)]
    pub vfx_cues: Vec<String>,
    #[serde(default)]
    pub sfx_cues: Vec<String>,
    #[serde(default)]
    pub thumbnail_ref: String,
    #[serde(default)]
    pub status: ShotStatus,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub beat_column_id: Option<u64>,
    #[serde(default)]
    pub order_index: u32,
}

fn default_lens_mm() -> u16 {
    35
}

impl Default for ShotCardData {
    fn default() -> Self {
        Self {
            shot_number: "01A".to_owned(),
            scene_heading: "INT. STUDIO - DAY".to_owned(),
            title: "Opening Establishing Shot".to_owned(),
            duration_sec: 3.5,
            camera_move: CameraMove::Static,
            lens_mm: 35,
            speaker: String::new(),
            dialogue_vo: String::new(),
            action_notes: String::new(),
            vfx_cues: Vec::new(),
            sfx_cues: Vec::new(),
            thumbnail_ref: String::new(),
            status: ShotStatus::Draft,
            beat_column_id: None,
            order_index: 0,
        }
    }
}

/// Freeform sticky note payload.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StickyNoteData {
    pub title: String,
    pub body: String,
    #[serde(default = "default_note_hex")]
    pub color_hex: String,
    #[serde(default)]
    pub tags: Vec<String>,
}

fn default_note_hex() -> String {
    "#3B3424".to_owned()
}

impl Default for StickyNoteData {
    fn default() -> Self {
        Self {
            title: "Production Note".to_owned(),
            body: String::new(),
            color_hex: default_note_hex(),
            tags: Vec::new(),
        }
    }
}

/// Visual reference image card payload.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ReferenceImageData {
    pub label: String,
    #[serde(default)]
    pub asset_ref: String,
    #[serde(default = "default_aspect_ratio")]
    pub aspect_ratio: f64,
    #[serde(default)]
    pub caption: String,
    #[serde(default = "default_ref_accent")]
    pub accent_hex: String,
}

fn default_aspect_ratio() -> f64 {
    16.0 / 9.0
}

fn default_ref_accent() -> String {
    "#394B63".to_owned()
}

impl Default for ReferenceImageData {
    fn default() -> Self {
        Self {
            label: "Look Reference".to_owned(),
            asset_ref: String::new(),
            aspect_ratio: default_aspect_ratio(),
            caption: String::new(),
            accent_hex: default_ref_accent(),
        }
    }
}

/// Color mood / continuity palette chip payload.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PaletteChipData {
    pub name: String,
    pub colors_hex: Vec<String>,
    #[serde(default)]
    pub mood_note: String,
}

impl Default for PaletteChipData {
    fn default() -> Self {
        Self {
            name: "Nocturne Look".to_owned(),
            colors_hex: vec![
                "#181D26".to_owned(),
                "#354A63".to_owned(),
                "#7B8FA3".to_owned(),
                "#C99B59".to_owned(),
                "#E8E2D8".to_owned(),
            ],
            mood_note: "Cool slate shadows with warm key highlights".to_owned(),
        }
    }
}

/// Beat-sheet section column grouping shots horizontally/vertically.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SectionColumnData {
    pub title: String,
    #[serde(default)]
    pub beat_kind: BeatKind,
    #[serde(default = "default_column_hex")]
    pub color_hex: String,
    #[serde(default)]
    pub column_order: u32,
    #[serde(default)]
    pub collapsed: bool,
}

fn default_column_hex() -> String {
    "#4C82C9".to_owned()
}

impl Default for SectionColumnData {
    fn default() -> Self {
        Self {
            title: "Act I - Setup".to_owned(),
            beat_kind: BeatKind::ActI,
            color_hex: BeatKind::ActI.default_hex().to_owned(),
            column_order: 0,
            collapsed: false,
        }
    }
}

/// Tagged enum of all 5 storyboard canvas item payloads.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum BoardItemKind {
    ShotCard(ShotCardData),
    StickyNote(StickyNoteData),
    ReferenceImage(ReferenceImageData),
    PaletteChip(PaletteChipData),
    SectionColumn(SectionColumnData),
}

impl BoardItemKind {
    pub const fn type_name(&self) -> &'static str {
        match self {
            Self::ShotCard(_) => "shot_card",
            Self::StickyNote(_) => "sticky_note",
            Self::ReferenceImage(_) => "reference_image",
            Self::PaletteChip(_) => "palette_chip",
            Self::SectionColumn(_) => "section_column",
        }
    }
}

/// A single positioned element on the infinite storyboard canvas.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct BoardItem {
    pub id: u64,
    pub rect: Rect2D,
    #[serde(default)]
    pub z_index: i32,
    #[serde(default)]
    pub locked: bool,
    pub kind: BoardItemKind,
}

/// Directional arrow connecting two storyboard items (`from_id -> to_id`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ConnectorArrow {
    pub id: u64,
    pub from_id: u64,
    pub to_id: u64,
    #[serde(default)]
    pub label: String,
    #[serde(default = "default_connector_hex")]
    pub color_hex: String,
    #[serde(default = "default_true")]
    pub curved: bool,
    #[serde(default)]
    pub dashed: bool,
}

fn default_connector_hex() -> String {
    "#6B8CAE".to_owned()
}

fn default_true() -> bool {
    true
}

/// Visual styling options for a directional [`ConnectorArrow`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConnectorStyle {
    pub label: String,
    pub color_hex: String,
    pub curved: bool,
    pub dashed: bool,
}

impl Default for ConnectorStyle {
    fn default() -> Self {
        Self {
            label: String::new(),
            color_hex: default_connector_hex(),
            curved: true,
            dashed: false,
        }
    }
}

/// Alignment guide emitted while dragging an item on the canvas.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SnapGuide {
    Vertical { x: f64, y_start: f64, y_end: f64 },
    Horizontal { y: f64, x_start: f64, x_end: f64 },
}

/// Output of [`Storyboard::compute_snap_guides`].
#[derive(Clone, Debug, PartialEq)]
pub struct SnapResult {
    pub snapped_rect: Rect2D,
    pub guides: Vec<SnapGuide>,
}

/// Lightweight entry stored inside [`SpatialQuadtree`] nodes.
#[derive(Clone, Copy, Debug)]
struct QuadEntry {
    id: u64,
    rect: Rect2D,
}

/// Single arena node in the flat [`SpatialQuadtree`].
#[derive(Clone, Debug)]
struct QuadNode {
    bounds: Rect2D,
    entries: Vec<QuadEntry>,
    children: Option<[usize; 4]>,
    depth: u8,
}

/// High-performance flat-arena iterative 2D quadtree for viewport frustum culling.
///
/// Items straddling child boundaries remain in their parent node so every item is
/// stored exactly once and viewport queries never emit duplicate IDs.
#[derive(Clone, Debug)]
pub struct SpatialQuadtree {
    nodes: Vec<QuadNode>,
    root_bounds: Rect2D,
    item_count: usize,
}

impl Default for SpatialQuadtree {
    fn default() -> Self {
        Self::new(Rect2D::new(-4096.0, -4096.0, 8192.0, 8192.0))
    }
}

impl SpatialQuadtree {
    /// Construct an empty quadtree covering `root_bounds`.
    pub fn new(root_bounds: Rect2D) -> Self {
        let safe_bounds = Rect2D::new(
            root_bounds.x,
            root_bounds.y,
            root_bounds.width.max(QUADTREE_MIN_EXTENT * 4.0),
            root_bounds.height.max(QUADTREE_MIN_EXTENT * 4.0),
        );
        Self {
            nodes: vec![QuadNode { bounds: safe_bounds, entries: Vec::new(), children: None, depth: 0 }],
            root_bounds: safe_bounds,
            item_count: 0,
        }
    }

    /// Build a fresh quadtree enclosing all provided `(id, rect)` entries.
    pub fn build_from_iter<I>(items: I) -> Self
    where
        I: IntoIterator<Item = (u64, Rect2D)>,
    {
        let collected: Vec<(u64, Rect2D)> = items.into_iter().collect();
        if collected.is_empty() {
            return Self::default();
        }
        let mut bounds = collected[0].1;
        for &(_, rect) in collected.iter().skip(1) {
            bounds = bounds.union(rect);
        }
        let pad = bounds.width.max(bounds.height).max(256.0) * 0.15;
        let padded = bounds.expand(pad);
        let mut tree = Self::new(padded);
        tree.nodes.reserve((collected.len() / 8).min(4096));
        for (id, rect) in collected {
            tree.insert_internal(id, rect);
        }
        tree
    }

    /// Number of indexed entries.
    pub fn len(&self) -> usize {
        self.item_count
    }

    pub fn is_empty(&self) -> bool {
        self.item_count == 0
    }

    pub fn root_bounds(&self) -> Rect2D {
        self.root_bounds
    }

    /// Insert a single entry. Returns `false` if `rect` lies outside `root_bounds`
    /// (signalling the caller to mark the index dirty for a bounds-expanding rebuild).
    pub fn try_insert(&mut self, id: u64, rect: Rect2D) -> bool {
        if !self.root_bounds.contains_rect(rect) {
            return false;
        }
        self.insert_internal(id, rect);
        true
    }

    fn insert_internal(&mut self, id: u64, rect: Rect2D) {
        let entry = QuadEntry { id, rect };
        let mut node_idx = 0usize;

        loop {
            let Some(node) = self.nodes.get(node_idx) else {
                return;
            };
            let bounds = node.bounds;
            let depth = node.depth;
            let children = node.children;

            if let Some(child_ids) = children {
                if let Some(q) = quadrant_for_rect(bounds, rect) {
                    node_idx = child_ids[q];
                    continue;
                }
                if let Some(target) = self.nodes.get_mut(node_idx) {
                    target.entries.push(entry);
                    self.item_count += 1;
                }
                return;
            }

            let should_split = node.entries.len() >= QUADTREE_LEAF_CAPACITY
                && depth < QUADTREE_MAX_DEPTH
                && bounds.width >= QUADTREE_MIN_EXTENT * 2.0
                && bounds.height >= QUADTREE_MIN_EXTENT * 2.0;

            if !should_split {
                if let Some(target) = self.nodes.get_mut(node_idx) {
                    target.entries.push(entry);
                    self.item_count += 1;
                }
                return;
            }

            self.subdivide_node(node_idx);
        }
    }

    fn subdivide_node(&mut self, node_idx: usize) {
        let Some(node) = self.nodes.get(node_idx) else {
            return;
        };
        let b = node.bounds;
        let next_depth = node.depth.saturating_add(1);
        let hw = b.width * 0.5;
        let hh = b.height * 0.5;
        let base_idx = self.nodes.len();

        let child_bounds = [
            Rect2D::new(b.x, b.y, hw, hh),
            Rect2D::new(b.x + hw, b.y, hw, hh),
            Rect2D::new(b.x, b.y + hh, hw, hh),
            Rect2D::new(b.x + hw, b.y + hh, hw, hh),
        ];

        for cb in child_bounds {
            self.nodes.push(QuadNode { bounds: cb, entries: Vec::new(), children: None, depth: next_depth });
        }

        let child_ids = [base_idx, base_idx + 1, base_idx + 2, base_idx + 3];
        let existing = match self.nodes.get_mut(node_idx) {
            Some(parent) => {
                parent.children = Some(child_ids);
                std::mem::take(&mut parent.entries)
            }
            None => return,
        };

        let mut staying = Vec::new();
        for item in existing {
            if let Some(q) = quadrant_for_rect(b, item.rect) {
                if let Some(child) = self.nodes.get_mut(child_ids[q]) {
                    child.entries.push(item);
                }
            } else {
                staying.push(item);
            }
        }
        if let Some(parent) = self.nodes.get_mut(node_idx) {
            parent.entries = staying;
        }
    }

    /// Iteratively query all item IDs whose AABB intersects `viewport`.
    /// Zero recursion (cannot stack overflow) and zero duplicates.
    pub fn query_rect(&self, viewport: Rect2D, out: &mut Vec<u64>) {
        out.clear();
        if self.nodes.is_empty() || !self.root_bounds.intersects(viewport) {
            return;
        }
        let mut stack = [0usize; 64];
        let mut sp = 1usize;
        stack[0] = 0;

        while sp > 0 {
            sp -= 1;
            let idx = stack[sp];
            let Some(node) = self.nodes.get(idx) else {
                continue;
            };
            if !node.bounds.intersects(viewport) {
                continue;
            }
            for entry in &node.entries {
                if entry.rect.intersects(viewport) {
                    out.push(entry.id);
                }
            }
            if let Some(children) = node.children {
                for child_idx in children {
                    if let Some(child) = self.nodes.get(child_idx)
                        && child.bounds.intersects(viewport)
                        && sp < stack.len()
                    {
                        stack[sp] = child_idx;
                        sp += 1;
                    }
                }
            }
        }
    }

    /// Query all item IDs containing world point `(x, y)`.
    pub fn query_point(&self, x: f64, y: f64, out: &mut Vec<u64>) {
        self.query_rect(Rect2D::new(x, y, 0.0, 0.0), out);
    }
}

/// Returns which child quadrant (`0=NW, 1=NE, 2=SW, 3=SE`) strictly contains `rect`,
/// or `None` if `rect` straddles the vertical or horizontal midpoint.
#[inline]
fn quadrant_for_rect(parent: Rect2D, rect: Rect2D) -> Option<usize> {
    let mid_x = parent.x + parent.width * 0.5;
    let mid_y = parent.y + parent.height * 0.5;

    let left = rect.max_x() <= mid_x;
    let right = rect.min_x() >= mid_x;
    let top = rect.max_y() <= mid_y;
    let bottom = rect.min_y() >= mid_y;

    match (left, right, top, bottom) {
        (true, false, true, false) => Some(0),
        (false, true, true, false) => Some(1),
        (true, false, false, true) => Some(2),
        (false, true, false, true) => Some(3),
        _ => None,
    }
}

/// Compact reversible delta operations for bounded-memory undo/redo.
#[derive(Clone, Debug)]
enum BoardOp {
    AddItem(BoardItem),
    RemoveItem {
        item: BoardItem,
        removed_connectors: Vec<ConnectorArrow>,
    },
    ReplaceItem {
        before: BoardItem,
        after: BoardItem,
    },
    AddConnector(ConnectorArrow),
    RemoveConnector(ConnectorArrow),
    BulkReplace {
        before_items: BTreeMap<u64, BoardItem>,
        before_connectors: BTreeMap<u64, ConnectorArrow>,
        before_script: String,
        after_items: BTreeMap<u64, BoardItem>,
        after_connectors: BTreeMap<u64, ConnectorArrow>,
        after_script: String,
    },
}

/// Persistent deterministic storyboard document + lazily-synced quadtree & undo stack.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Storyboard {
    #[serde(default = "default_schema_version")]
    pub schema_version: u32,
    pub board_id: String,
    pub title: String,
    #[serde(default = "default_fps")]
    pub fps: f64,
    #[serde(default = "default_wpm")]
    pub wpm: f64,
    #[serde(default)]
    pub revision: u64,
    #[serde(default = "default_next_id")]
    pub next_id: u64,
    #[serde(default)]
    pub items: BTreeMap<u64, BoardItem>,
    #[serde(default)]
    pub connectors: BTreeMap<u64, ConnectorArrow>,
    #[serde(default)]
    pub script_source: String,
    #[serde(skip)]
    quadtree: SpatialQuadtree,
    #[serde(skip)]
    spatial_dirty: bool,
    #[serde(skip)]
    undo_stack: Vec<BoardOp>,
    #[serde(skip)]
    redo_stack: Vec<BoardOp>,
}

fn default_schema_version() -> u32 {
    BOARD_SCHEMA_VERSION
}

fn default_fps() -> f64 {
    DEFAULT_FPS
}

fn default_wpm() -> f64 {
    DEFAULT_WPM
}

fn default_next_id() -> u64 {
    1
}

impl Default for Storyboard {
    fn default() -> Self {
        Self::new("Untitled Storyboard")
    }
}

impl PartialEq for Storyboard {
    fn eq(&self, other: &Self) -> bool {
        self.schema_version == other.schema_version
            && self.board_id == other.board_id
            && self.title == other.title
            && self.fps == other.fps
            && self.wpm == other.wpm
            && self.revision == other.revision
            && self.next_id == other.next_id
            && self.items == other.items
            && self.connectors == other.connectors
            && self.script_source == other.script_source
    }
}

impl Storyboard {
    /// Create a fresh empty storyboard.
    pub fn new(title: impl Into<String>) -> Self {
        let clean_title = title.into();
        let slug: String = clean_title
            .chars()
            .filter(|c| c.is_ascii_alphanumeric())
            .take(20)
            .collect::<String>()
            .to_ascii_lowercase();
        let board_id = if slug.is_empty() { "board-main".to_owned() } else { format!("board-{slug}") };
        Self {
            schema_version: BOARD_SCHEMA_VERSION,
            board_id,
            title: if clean_title.trim().is_empty() { "Untitled Storyboard".to_owned() } else { clean_title },
            fps: DEFAULT_FPS,
            wpm: DEFAULT_WPM,
            revision: 0,
            next_id: 1,
            items: BTreeMap::new(),
            connectors: BTreeMap::new(),
            script_source: String::new(),
            quadtree: SpatialQuadtree::default(),
            spatial_dirty: false,
            undo_stack: Vec::new(),
            redo_stack: Vec::new(),
        }
    }

    /// Create a starter 3-act storyboard populated with Beat Columns, Shot Cards,
    /// Palette Chip, Sticky Note, and Connector Arrows.
    pub fn starter_template(title: impl Into<String>) -> Self {
        let mut board = Self::new(title);
        let col1 = board.add_section_column(
            Rect2D::new(40.0, 40.0, 320.0, 560.0),
            SectionColumnData {
                title: "Hook / Act I".to_owned(),
                beat_kind: BeatKind::Hook,
                color_hex: BeatKind::Hook.default_hex().to_owned(),
                column_order: 0,
                collapsed: false,
            },
        );
        let col2 = board.add_section_column(
            Rect2D::new(400.0, 40.0, 320.0, 560.0),
            SectionColumnData {
                title: "Act II - Escalation".to_owned(),
                beat_kind: BeatKind::ActII,
                color_hex: BeatKind::ActII.default_hex().to_owned(),
                column_order: 1,
                collapsed: false,
            },
        );
        let col3 = board.add_section_column(
            Rect2D::new(760.0, 40.0, 320.0, 560.0),
            SectionColumnData {
                title: "Climax & Outro".to_owned(),
                beat_kind: BeatKind::Climax,
                color_hex: BeatKind::Climax.default_hex().to_owned(),
                column_order: 2,
                collapsed: false,
            },
        );

        let s1 = board.add_shot_card(
            Rect2D::new(62.0, 108.0, 276.0, 196.0),
            ShotCardData {
                shot_number: "01A".to_owned(),
                scene_heading: "EXT. RAINY ROOFTOP - NIGHT".to_owned(),
                title: "Wide City Skyline".to_owned(),
                duration_sec: 4.0,
                camera_move: CameraMove::Drone,
                lens_mm: 24,
                speaker: "NARRATOR (V.O.)".to_owned(),
                dialogue_vo: "Every frame begins long before the camera rolls.".to_owned(),
                action_notes: "Slow descent through misty skyline towards illuminated studio.".to_owned(),
                vfx_cues: vec!["Atmospheric rain mist".to_owned()],
                sfx_cues: vec!["Distant thunder rumble".to_owned(), "Soft rain bed".to_owned()],
                thumbnail_ref: "sketch_01a.png".to_owned(),
                status: ShotStatus::Storyboarded,
                beat_column_id: Some(col1),
                order_index: 0,
            },
        );
        let s2 = board.add_shot_card(
            Rect2D::new(422.0, 108.0, 276.0, 196.0),
            ShotCardData {
                shot_number: "02A".to_owned(),
                scene_heading: "INT. EDIT SUITE - NIGHT".to_owned(),
                title: "Close-Up Hands on Console".to_owned(),
                duration_sec: 3.5,
                camera_move: CameraMove::DollyIn,
                lens_mm: 50,
                speaker: "MAYA".to_owned(),
                dialogue_vo: "Lock the beat sheet and push straight to the timeline.".to_owned(),
                action_notes: "Warm desk lamp catches console dials as monitor glows.".to_owned(),
                vfx_cues: vec!["Screen reflection comp".to_owned()],
                sfx_cues: vec!["Tactile dial click".to_owned()],
                thumbnail_ref: "sketch_02a.png".to_owned(),
                status: ShotStatus::InProduction,
                beat_column_id: Some(col2),
                order_index: 1,
            },
        );
        let s3 = board.add_shot_card(
            Rect2D::new(782.0, 108.0, 276.0, 196.0),
            ShotCardData {
                shot_number: "03A".to_owned(),
                scene_heading: "INT. EDIT SUITE - CONTINUOUS".to_owned(),
                title: "Timeline Reveal & Title Card".to_owned(),
                duration_sec: 4.5,
                camera_move: CameraMove::Crane,
                lens_mm: 35,
                speaker: "NARRATOR (V.O.)".to_owned(),
                dialogue_vo: "From first script line to final cut in one unified flow.".to_owned(),
                action_notes: "Camera arcs cleanly around the monitor as tracks assemble.".to_owned(),
                vfx_cues: vec!["Kinetic title reveal".to_owned()],
                sfx_cues: vec!["Sub drop impact".to_owned(), "Air tail swell".to_owned()],
                thumbnail_ref: "sketch_03a.png".to_owned(),
                status: ShotStatus::Approved,
                beat_column_id: Some(col3),
                order_index: 2,
            },
        );

        let _ = board.add_connector(s1, s2, "Cut on thunder");
        let _ = board.add_connector(s2, s3, "Match move");

        board.add_sticky_note(
            Rect2D::new(62.0, 330.0, 240.0, 130.0),
            StickyNoteData {
                title: "Lighting Continuity".to_owned(),
                body: "Keep cool steel shadows on rooftop and warm 3200K key light inside suite.".to_owned(),
                color_hex: "#3B3424".to_owned(),
                tags: vec!["lighting".to_owned(), "color".to_owned()],
            },
        );
        board.add_palette_chip(
            Rect2D::new(422.0, 330.0, 260.0, 118.0),
            PaletteChipData::default(),
        );
        board.add_reference_image(
            Rect2D::new(782.0, 330.0, 260.0, 150.0),
            ReferenceImageData {
                label: "Rainy Dusk Keyframe".to_owned(),
                asset_ref: "refs/rooftop_dusk.png".to_owned(),
                aspect_ratio: 2.39,
                caption: "2.39:1 anamorphic framing, subtle halation on practicals".to_owned(),
                accent_hex: "#33475E".to_owned(),
            },
        );

        board.undo_stack.clear();
        board.redo_stack.clear();
        board.revision = 1;
        board.rebuild_spatial_index();
        board
    }

    fn alloc_id(&mut self) -> u64 {
        let id = self.next_id.max(1);
        self.next_id = id.saturating_add(1);
        id
    }

    fn push_undo(&mut self, op: BoardOp) {
        self.redo_stack.clear();
        if self.undo_stack.len() >= MAX_UNDO_HISTORY {
            self.undo_stack.remove(0);
        }
        self.undo_stack.push(op);
        self.revision = self.revision.saturating_add(1);
    }

    /// Add any [`BoardItemKind`] at `rect` with explicit `z_index`.
    pub fn add_item(&mut self, rect: Rect2D, z_index: i32, kind: BoardItemKind) -> u64 {
        let id = self.alloc_id();
        let sanitized_kind = sanitize_item_kind(kind);
        let item = BoardItem {
            id,
            rect: Rect2D::new(rect.x, rect.y, rect.width.max(24.0), rect.height.max(24.0)),
            z_index,
            locked: false,
            kind: sanitized_kind,
        };
        self.items.insert(id, item.clone());
        if !self.spatial_dirty && !self.quadtree.try_insert(id, item.rect) {
            self.spatial_dirty = true;
        }
        self.push_undo(BoardOp::AddItem(item));
        id
    }

    pub fn add_shot_card(&mut self, rect: Rect2D, data: ShotCardData) -> u64 {
        self.add_item(rect, 10, BoardItemKind::ShotCard(data))
    }

    pub fn add_sticky_note(&mut self, rect: Rect2D, data: StickyNoteData) -> u64 {
        self.add_item(rect, 20, BoardItemKind::StickyNote(data))
    }

    pub fn add_reference_image(&mut self, rect: Rect2D, data: ReferenceImageData) -> u64 {
        self.add_item(rect, 15, BoardItemKind::ReferenceImage(data))
    }

    pub fn add_palette_chip(&mut self, rect: Rect2D, data: PaletteChipData) -> u64 {
        self.add_item(rect, 15, BoardItemKind::PaletteChip(data))
    }

    pub fn add_section_column(&mut self, rect: Rect2D, data: SectionColumnData) -> u64 {
        self.add_item(rect, -10, BoardItemKind::SectionColumn(data))
    }

    /// Fast bulk insertion for stress tests or script generation without per-item undo churn.
    pub fn bulk_insert_items_unchecked(&mut self, batch: Vec<(Rect2D, i32, BoardItemKind)>) -> Vec<u64> {
        let mut ids = Vec::with_capacity(batch.len());
        for (rect, z_index, kind) in batch {
            let id = self.alloc_id();
            let item = BoardItem {
                id,
                rect: Rect2D::new(rect.x, rect.y, rect.width.max(24.0), rect.height.max(24.0)),
                z_index,
                locked: false,
                kind: sanitize_item_kind(kind),
            };
            self.items.insert(id, item);
            ids.push(id);
        }
        self.spatial_dirty = true;
        self.revision = self.revision.saturating_add(1);
        ids
    }

    /// Replace all items, connectors, and script text as a single undoable operation.
    pub fn replace_contents_undoable(
        &mut self,
        items: BTreeMap<u64, BoardItem>,
        connectors: BTreeMap<u64, ConnectorArrow>,
        script_source: String,
    ) {
        let before_items = std::mem::replace(&mut self.items, items);
        let before_connectors = std::mem::replace(&mut self.connectors, connectors);
        let before_script = std::mem::replace(&mut self.script_source, script_source);

        let max_item_id = self.items.keys().next_back().copied().unwrap_or(0);
        let max_conn_id = self.connectors.keys().next_back().copied().unwrap_or(0);
        self.next_id = self.next_id.max(max_item_id.max(max_conn_id).saturating_add(1));
        self.spatial_dirty = true;

        self.push_undo(BoardOp::BulkReplace {
            before_items,
            before_connectors,
            before_script,
            after_items: self.items.clone(),
            after_connectors: self.connectors.clone(),
            after_script: self.script_source.clone(),
        });
    }

    /// Move or resize an existing item (recorded in undo stack).
    pub fn move_item(&mut self, id: u64, new_rect: Rect2D) -> Result<(), BoardError> {
        let Some(existing) = self.items.get(&id).cloned() else {
            return Err(BoardError::ItemNotFound(id));
        };
        let mut updated = existing.clone();
        updated.rect = Rect2D::new(new_rect.x, new_rect.y, new_rect.width.max(24.0), new_rect.height.max(24.0));
        if updated.rect == existing.rect {
            return Ok(());
        }
        self.items.insert(id, updated.clone());
        self.spatial_dirty = true;
        self.push_undo(BoardOp::ReplaceItem { before: existing, after: updated });
        Ok(())
    }

    /// Move an item without pushing an undo frame (used during continuous mouse drag; call
    /// [`Self::commit_item_edit`] on drag release).
    pub fn set_item_rect_transient(&mut self, id: u64, new_rect: Rect2D) -> bool {
        let Some(item) = self.items.get_mut(&id) else {
            return false;
        };
        item.rect = Rect2D::new(new_rect.x, new_rect.y, new_rect.width.max(24.0), new_rect.height.max(24.0));
        self.spatial_dirty = true;
        true
    }

    /// Record a completed drag/edit diff in the undo stack.
    pub fn commit_item_edit(&mut self, before: BoardItem) {
        if let Some(after) = self.items.get(&before.id).cloned()
            && after != before
        {
            self.push_undo(BoardOp::ReplaceItem { before, after });
        }
    }

    /// Replace an item's payload or metadata with full undo support.
    pub fn update_item(&mut self, updated: BoardItem) -> Result<(), BoardError> {
        let Some(before) = self.items.get(&updated.id).cloned() else {
            return Err(BoardError::ItemNotFound(updated.id));
        };
        let mut clean = updated;
        clean.rect = Rect2D::new(clean.rect.x, clean.rect.y, clean.rect.width.max(24.0), clean.rect.height.max(24.0));
        clean.kind = sanitize_item_kind(clean.kind);
        self.items.insert(clean.id, clean.clone());
        self.spatial_dirty = true;
        self.push_undo(BoardOp::ReplaceItem { before, after: clean });
        Ok(())
    }

    /// Delete an item and any connectors attached to it.
    pub fn remove_item(&mut self, id: u64) -> Result<BoardItem, BoardError> {
        let Some(item) = self.items.remove(&id) else {
            return Err(BoardError::ItemNotFound(id));
        };
        let mut removed_connectors = Vec::new();
        let conn_ids: Vec<u64> = self
            .connectors
            .iter()
            .filter_map(|(&cid, c)| if c.from_id == id || c.to_id == id { Some(cid) } else { None })
            .collect();
        for cid in conn_ids {
            if let Some(c) = self.connectors.remove(&cid) {
                removed_connectors.push(c);
            }
        }
        self.spatial_dirty = true;
        self.push_undo(BoardOp::RemoveItem { item: item.clone(), removed_connectors });
        Ok(item)
    }

    /// Create a directional connector arrow between two existing items.
    pub fn add_connector(&mut self, from_id: u64, to_id: u64, label: impl Into<String>) -> Result<u64, BoardError> {
        let style = ConnectorStyle { label: label.into(), ..ConnectorStyle::default() };
        self.add_connector_styled(from_id, to_id, style)
    }

    /// Create a styled directional connector arrow between two existing items.
    pub fn add_connector_styled(
        &mut self,
        from_id: u64,
        to_id: u64,
        style: ConnectorStyle,
    ) -> Result<u64, BoardError> {
        if from_id == to_id {
            return Err(BoardError::SelfConnection(from_id));
        }
        if !self.items.contains_key(&from_id) {
            return Err(BoardError::ItemNotFound(from_id));
        }
        if !self.items.contains_key(&to_id) {
            return Err(BoardError::ItemNotFound(to_id));
        }
        let id = self.alloc_id();
        let conn = ConnectorArrow {
            id,
            from_id,
            to_id,
            label: style.label,
            color_hex: style.color_hex,
            curved: style.curved,
            dashed: style.dashed,
        };
        self.connectors.insert(id, conn.clone());
        self.push_undo(BoardOp::AddConnector(conn));
        Ok(id)
    }

    /// Remove a connector arrow by ID.
    pub fn remove_connector(&mut self, id: u64) -> Result<ConnectorArrow, BoardError> {
        let Some(conn) = self.connectors.remove(&id) else {
            return Err(BoardError::ConnectorNotFound(id));
        };
        self.push_undo(BoardOp::RemoveConnector(conn.clone()));
        Ok(conn)
    }

    pub fn can_undo(&self) -> bool {
        !self.undo_stack.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo_stack.is_empty()
    }

    /// Undo the most recent operation. Returns `true` if state changed.
    pub fn undo(&mut self) -> bool {
        let Some(op) = self.undo_stack.pop() else {
            return false;
        };
        match &op {
            BoardOp::AddItem(item) => {
                self.items.remove(&item.id);
            }
            BoardOp::RemoveItem { item, removed_connectors } => {
                self.items.insert(item.id, item.clone());
                for conn in removed_connectors {
                    self.connectors.insert(conn.id, conn.clone());
                }
            }
            BoardOp::ReplaceItem { before, .. } => {
                self.items.insert(before.id, before.clone());
            }
            BoardOp::AddConnector(conn) => {
                self.connectors.remove(&conn.id);
            }
            BoardOp::RemoveConnector(conn) => {
                self.connectors.insert(conn.id, conn.clone());
            }
            BoardOp::BulkReplace { before_items, before_connectors, before_script, .. } => {
                self.items = before_items.clone();
                self.connectors = before_connectors.clone();
                self.script_source = before_script.clone();
            }
        }
        self.redo_stack.push(op);
        self.spatial_dirty = true;
        self.revision = self.revision.saturating_add(1);
        true
    }

    /// Redo the most recently undone operation. Returns `true` if state changed.
    pub fn redo(&mut self) -> bool {
        let Some(op) = self.redo_stack.pop() else {
            return false;
        };
        match &op {
            BoardOp::AddItem(item) => {
                self.items.insert(item.id, item.clone());
            }
            BoardOp::RemoveItem { item, removed_connectors } => {
                self.items.remove(&item.id);
                for conn in removed_connectors {
                    self.connectors.remove(&conn.id);
                }
            }
            BoardOp::ReplaceItem { after, .. } => {
                self.items.insert(after.id, after.clone());
            }
            BoardOp::AddConnector(conn) => {
                self.connectors.insert(conn.id, conn.clone());
            }
            BoardOp::RemoveConnector(conn) => {
                self.connectors.remove(&conn.id);
            }
            BoardOp::BulkReplace { after_items, after_connectors, after_script, .. } => {
                self.items = after_items.clone();
                self.connectors = after_connectors.clone();
                self.script_source = after_script.clone();
            }
        }
        self.undo_stack.push(op);
        self.spatial_dirty = true;
        self.revision = self.revision.saturating_add(1);
        true
    }

    /// Rebuild the flat-arena quadtree from all items immediately.
    pub fn rebuild_spatial_index(&mut self) {
        self.quadtree = SpatialQuadtree::build_from_iter(self.items.iter().map(|(&id, item)| (id, item.rect)));
        self.spatial_dirty = false;
    }

    /// Ensure the spatial index reflects all recent edits.
    pub fn ensure_spatial_index(&mut self) {
        if self.spatial_dirty || self.quadtree.len() != self.items.len() {
            self.rebuild_spatial_index();
        }
    }

    /// Query all item IDs intersecting `viewport` using the quadtree (auto-rebuilds if dirty).
    pub fn query_viewport(&mut self, viewport: Rect2D) -> Vec<u64> {
        self.ensure_spatial_index();
        let mut out = Vec::new();
        self.quadtree.query_rect(viewport, &mut out);
        out
    }

    /// Query all item IDs intersecting `viewport` without mutating (requires clean index;
    /// falls back gracefully if index is up to date). Ideal for repeated hot benchmarks.
    pub fn query_viewport_into(&self, viewport: Rect2D, out: &mut Vec<u64>) {
        if !self.spatial_dirty && self.quadtree.len() == self.items.len() {
            self.quadtree.query_rect(viewport, out);
        } else {
            out.clear();
            for (&id, item) in &self.items {
                if item.rect.intersects(viewport) {
                    out.push(id);
                }
            }
        }
    }

    /// Query visible items sorted by `(z_index, id)` for deterministic back-to-front painting.
    pub fn query_viewport_sorted(&mut self, viewport: Rect2D) -> Vec<u64> {
        let mut ids = self.query_viewport(viewport);
        ids.sort_by_key(|id| self.items.get(id).map_or((0, *id), |it| (it.z_index, it.id)));
        ids
    }

    /// Return connectors where at least one endpoint is in `visible_ids` or whose bounding box
    /// intersects `viewport`.
    pub fn visible_connectors(&self, visible_ids: &[u64], viewport: Rect2D) -> Vec<u64> {
        let vis_set: HashSet<u64> = visible_ids.iter().copied().collect();
        let mut out = Vec::new();
        for (&cid, conn) in &self.connectors {
            if vis_set.contains(&conn.from_id) || vis_set.contains(&conn.to_id) {
                out.push(cid);
                continue;
            }
            if let (Some(a), Some(b)) = (self.items.get(&conn.from_id), self.items.get(&conn.to_id)) {
                let (ax, ay) = a.rect.center();
                let (bx, by) = b.rect.center();
                let edge_rect = Rect2D::new(ax.min(bx), ay.min(by), (ax - bx).abs(), (ay - by).abs());
                if edge_rect.intersects(viewport) {
                    out.push(cid);
                }
            }
        }
        out
    }

    /// Find the topmost item containing world point `(x, y)` (highest `z_index`, then highest `id`).
    pub fn hit_test(&mut self, x: f64, y: f64) -> Option<u64> {
        self.ensure_spatial_index();
        let mut hits = Vec::new();
        self.quadtree.query_point(x, y, &mut hits);
        hits.into_iter()
            .filter_map(|id| self.items.get(&id).map(|it| (it.z_index, it.id)))
            .max()
            .map(|(_, id)| id)
    }

    /// Compute magnetic snap alignment guides against nearby items within `threshold` world units.
    pub fn compute_snap_guides(&mut self, moving_id: u64, candidate: Rect2D, threshold: f64) -> SnapResult {
        let thresh = sanitize_f64(threshold, 8.0).clamp(1.0, 64.0);
        let nearby = self.query_viewport(candidate.expand(thresh * 24.0));
        let cand_xs = [candidate.min_x(), candidate.x + candidate.width * 0.5, candidate.max_x()];
        let cand_ys = [candidate.min_y(), candidate.y + candidate.height * 0.5, candidate.max_y()];

        let mut best_dx: Option<(f64, f64, f64, f64)> = None;
        let mut best_dy: Option<(f64, f64, f64, f64)> = None;

        for other_id in nearby {
            if other_id == moving_id {
                continue;
            }
            let Some(other) = self.items.get(&other_id) else {
                continue;
            };
            let oxs = [other.rect.min_x(), other.rect.x + other.rect.width * 0.5, other.rect.max_x()];
            let oys = [other.rect.min_y(), other.rect.y + other.rect.height * 0.5, other.rect.max_y()];
            update_best_axis_snap(
                cand_xs,
                oxs,
                thresh,
                (candidate.min_y().min(other.rect.min_y()), candidate.max_y().max(other.rect.max_y())),
                &mut best_dx,
            );
            update_best_axis_snap(
                cand_ys,
                oys,
                thresh,
                (candidate.min_x().min(other.rect.min_x()), candidate.max_x().max(other.rect.max_x())),
                &mut best_dy,
            );
        }

        let mut snapped = candidate;
        let mut guides = Vec::new();
        if let Some((dx, gx, y_start, y_end)) = best_dx {
            snapped.x += dx;
            guides.push(SnapGuide::Vertical { x: gx, y_start, y_end });
        }
        if let Some((dy, gy, x_start, x_end)) = best_dy {
            snapped.y += dy;
            guides.push(SnapGuide::Horizontal { y: gy, x_start, x_end });
        }
        SnapResult { snapped_rect: snapped, guides }
    }

    /// World-space bounding box of all items on the board, or `None` if empty.
    pub fn content_bounds(&self) -> Option<Rect2D> {
        let mut iter = self.items.values();
        let first = iter.next()?;
        let mut acc = first.rect;
        for item in iter {
            acc = acc.union(item.rect);
        }
        Some(acc)
    }

    /// Return all `SectionColumn` items sorted by `(column_order, x, id)`.
    pub fn ordered_columns(&self) -> Vec<&BoardItem> {
        let mut cols: Vec<&BoardItem> = self
            .items
            .values()
            .filter(|it| matches!(it.kind, BoardItemKind::SectionColumn(_)))
            .collect();
        cols.sort_by(|a, b| {
            let ord_a = match &a.kind {
                BoardItemKind::SectionColumn(c) => c.column_order,
                _ => u32::MAX,
            };
            let ord_b = match &b.kind {
                BoardItemKind::SectionColumn(c) => c.column_order,
                _ => u32::MAX,
            };
            ord_a
                .cmp(&ord_b)
                .then_with(|| a.rect.x.total_cmp(&b.rect.x))
                .then_with(|| a.id.cmp(&b.id))
        });
        cols
    }

    /// Return all `ShotCard` items in deterministic production playback order:
    /// by beat column order, then `order_index`, then left-to-right / top-to-bottom position, then ID.
    pub fn ordered_shots(&self) -> Vec<&BoardItem> {
        let col_orders: BTreeMap<u64, u32> = self
            .items
            .iter()
            .filter_map(|(&id, it)| match &it.kind {
                BoardItemKind::SectionColumn(col) => Some((id, col.column_order)),
                _ => None,
            })
            .collect();

        let mut shots: Vec<&BoardItem> = self
            .items
            .values()
            .filter(|it| matches!(it.kind, BoardItemKind::ShotCard(_)))
            .collect();

        shots.sort_by(|a, b| {
            let key = |it: &BoardItem| match &it.kind {
                BoardItemKind::ShotCard(s) => {
                    let col_ord = s.beat_column_id.and_then(|cid| col_orders.get(&cid).copied()).unwrap_or(u32::MAX);
                    (col_ord, s.order_index, it.rect.x.round() as i64, it.rect.y.round() as i64, it.id)
                }
                _ => (u32::MAX, u32::MAX, 0, 0, it.id),
            };
            key(a).cmp(&key(b))
        });
        shots
    }

    /// Total estimated runtime across all `ShotCard`s in seconds.
    pub fn total_runtime_sec(&self) -> f64 {
        self.items
            .values()
            .filter_map(|it| match &it.kind {
                BoardItemKind::ShotCard(s) => Some(sanitize_duration_sec(s.duration_sec)),
                _ => None,
            })
            .sum()
    }

    /// Total number of shot cards on the board.
    pub fn shot_count(&self) -> usize {
        self.items.values().filter(|it| matches!(it.kind, BoardItemKind::ShotCard(_))).count()
    }

    /// Export a clean Markdown production shot list table with beat labels, camera/lens,
    /// dialogue/VO, VFX/SFX cues, status, and total runtime summary.
    pub fn export_shot_list_markdown(&self) -> String {
        let col_names: BTreeMap<u64, &str> = self
            .items
            .iter()
            .filter_map(|(&id, it)| match &it.kind {
                BoardItemKind::SectionColumn(c) => Some((id, c.title.as_str())),
                _ => None,
            })
            .collect();

        let shots = self.ordered_shots();
        let total_sec = self.total_runtime_sec();
        let mut md = String::with_capacity(512 + shots.len() * 140);
        md.push_str(&format!("# Shot List: {}\n\n", self.title));
        md.push_str(&format!(
            "- **Shots:** {}\n- **Estimated Runtime:** {} ({:.1}s @ {:.2} fps)\n- **Connectors:** {}\n\n",
            shots.len(),
            format_mm_ss(total_sec),
            total_sec,
            sanitize_f64(self.fps, DEFAULT_FPS),
            self.connectors.len(),
        ));
        md.push_str("| Shot | Beat | Scene | Title | Dur | Camera / Lens | Dialogue / VO | VFX / SFX Cues | Status |\n");
        md.push_str("| --- | --- | --- | --- | ---: | --- | --- | --- | --- |\n");

        for item in shots {
            let BoardItemKind::ShotCard(s) = &item.kind else {
                continue;
            };
            let beat = s.beat_column_id.and_then(|cid| col_names.get(&cid).copied()).unwrap_or("-");
            let cam = format!("{} {}mm", s.camera_move.label(), s.lens_mm);
            let vo = if s.speaker.is_empty() {
                s.dialogue_vo.clone()
            } else if s.dialogue_vo.is_empty() {
                s.speaker.clone()
            } else {
                format!("{}: {}", s.speaker, s.dialogue_vo)
            };
            let mut cues = Vec::new();
            for v in &s.vfx_cues {
                cues.push(format!("VFX: {v}"));
            }
            for fx in &s.sfx_cues {
                cues.push(format!("SFX: {fx}"));
            }
            let cues_str = if cues.is_empty() { "-".to_owned() } else { cues.join("; ") };
            md.push_str(&format!(
                "| {} | {} | {} | {} | {:.1}s | {} | {} | {} | {} |\n",
                escape_md_cell(&s.shot_number),
                escape_md_cell(beat),
                escape_md_cell(&s.scene_heading),
                escape_md_cell(&s.title),
                sanitize_duration_sec(s.duration_sec),
                escape_md_cell(&cam),
                escape_md_cell(&vo),
                escape_md_cell(&cues_str),
                s.status.label(),
            ));
        }
        md
    }

    /// Serialize deterministically to compact JSON (safe for collaborative diffing & hashing).
    pub fn to_deterministic_json(&self) -> Result<String, BoardError> {
        Ok(serde_json::to_string(self)?)
    }

    /// Serialize deterministically to pretty JSON.
    pub fn to_pretty_json(&self) -> Result<String, BoardError> {
        Ok(serde_json::to_string_pretty(self)?)
    }

    /// Serialize to a [`serde_json::Value`].
    pub fn to_value(&self) -> Result<serde_json::Value, BoardError> {
        Ok(serde_json::to_value(self)?)
    }

    /// Deserialize from a JSON string and rebuild the spatial quadtree.
    pub fn from_json(raw: &str) -> Result<Self, BoardError> {
        let mut board: Self = serde_json::from_str(raw)?;
        board.fps = sanitize_f64(board.fps, DEFAULT_FPS).clamp(1.0, 240.0);
        board.wpm = sanitize_f64(board.wpm, DEFAULT_WPM).clamp(60.0, 300.0);
        board.rebuild_spatial_index();
        Ok(board)
    }

    /// Deserialize from a [`serde_json::Value`] and rebuild the spatial quadtree.
    pub fn from_value(value: &serde_json::Value) -> Result<Self, BoardError> {
        let mut board: Self = serde_json::from_value(value.clone())?;
        board.fps = sanitize_f64(board.fps, DEFAULT_FPS).clamp(1.0, 240.0);
        board.wpm = sanitize_f64(board.wpm, DEFAULT_WPM).clamp(60.0, 300.0);
        board.rebuild_spatial_index();
        Ok(board)
    }

    /// Software-rasterize a clean Dark Studio RGBA8 overview of the storyboard for IPC previews.
    /// Guarded against `0x0` and oversized buffers (clamped to `[16, 2048]`).
    pub fn render_overview_rgba(&self, max_width: u32, max_height: u32) -> (u32, u32, Vec<u8>) {
        let w = if max_width == 0 { 640 } else { max_width.clamp(16, 2048) };
        let h = if max_height == 0 { 360 } else { max_height.clamp(16, 2048) };
        let mut pixels = vec![0u8; (w as usize).saturating_mul(h as usize).saturating_mul(4)];

        // Fill Dark Studio canvas background (#14161A)
        for chunk in pixels.chunks_exact_mut(4) {
            chunk[0] = 0x14;
            chunk[1] = 0x16;
            chunk[2] = 0x1A;
            chunk[3] = 0xFF;
        }

        let bounds = self.content_bounds().unwrap_or_else(|| Rect2D::new(0.0, 0.0, 1200.0, 720.0)).expand(48.0);
        let bw = bounds.width.max(1.0);
        let bh = bounds.height.max(1.0);
        let scale = (f64::from(w.saturating_sub(24)) / bw).min(f64::from(h.saturating_sub(24)) / bh);
        let ox = (f64::from(w) - bw * scale) * 0.5 - bounds.x * scale;
        let oy = (f64::from(h) - bh * scale) * 0.5 - bounds.y * scale;

        let mut sorted_items: Vec<&BoardItem> = self.items.values().collect();
        sorted_items.sort_by_key(|it| (it.z_index, it.id));

        for item in sorted_items {
            let x0 = ((item.rect.min_x() * scale + ox).floor() as i32).clamp(0, w as i32 - 1) as u32;
            let y0 = ((item.rect.min_y() * scale + oy).floor() as i32).clamp(0, h as i32 - 1) as u32;
            let x1 = ((item.rect.max_x() * scale + ox).ceil() as i32).clamp(x0 as i32 + 1, w as i32) as u32;
            let y1 = ((item.rect.max_y() * scale + oy).ceil() as i32).clamp(y0 as i32 + 1, h as i32) as u32;

            let (fill, accent) = match &item.kind {
                BoardItemKind::SectionColumn(c) => ([0x1B, 0x1E, 0x25], parse_hex_rgb(&c.color_hex).unwrap_or([0x4C, 0x82, 0xC9])),
                BoardItemKind::ShotCard(s) => ([0x22, 0x26, 0x30], s.status.rgb()),
                BoardItemKind::StickyNote(n) => (parse_hex_rgb(&n.color_hex).unwrap_or([0x3B, 0x34, 0x24]), [0xD4, 0x9B, 0x4B]),
                BoardItemKind::ReferenceImage(r) => ([0x25, 0x2B, 0x36], parse_hex_rgb(&r.accent_hex).unwrap_or([0x58, 0x7A, 0x9E])),
                BoardItemKind::PaletteChip(p) => (
                    [0x22, 0x25, 0x2D],
                    p.colors_hex.first().and_then(|s| parse_hex_rgb(s)).unwrap_or([0xC9, 0x9B, 0x59]),
                ),
            };
            let mut canvas = PixelSurface { buf: &mut pixels, width: w, height: h };
            canvas.fill_rect([x0, y0, x1, y1], fill);
            let bar_h = (y1.saturating_sub(y0)).clamp(1, 4);
            canvas.fill_rect([x0, y0, x1, y0.saturating_add(bar_h).min(y1)], accent);
        }

        (w, h, pixels)
    }
}

fn update_best_axis_snap(
    cand: [f64; 3],
    other: [f64; 3],
    thresh: f64,
    span: (f64, f64),
    best: &mut Option<(f64, f64, f64, f64)>,
) {
    for c in cand {
        for o in other {
            let diff = o - c;
            let abs_d = diff.abs();
            if abs_d <= thresh && best.is_none_or(|(d, _, _, _)| abs_d < d.abs()) {
                *best = Some((diff, o, span.0, span.1));
            }
        }
    }
}

struct PixelSurface<'a> {
    buf: &'a mut [u8],
    width: u32,
    height: u32,
}

impl PixelSurface<'_> {
    fn fill_rect(&mut self, rect: [u32; 4], rgb: [u8; 3]) {
        let x_end = rect[2].min(self.width);
        let y_end = rect[3].min(self.height);
        for y in rect[1]..y_end {
            let row = (y as usize).saturating_mul(self.width as usize);
            for x in rect[0]..x_end {
                let off = row.saturating_add(x as usize).saturating_mul(4);
                if let Some(px) = self.buf.get_mut(off..off + 4) {
                    px[0] = rgb[0];
                    px[1] = rgb[1];
                    px[2] = rgb[2];
                    px[3] = 0xFF;
                }
            }
        }
    }
}

fn sanitize_item_kind(mut kind: BoardItemKind) -> BoardItemKind {
    match &mut kind {
        BoardItemKind::ShotCard(s) => {
            s.duration_sec = sanitize_duration_sec(s.duration_sec);
            s.lens_mm = s.lens_mm.clamp(8, 600);
        }
        BoardItemKind::ReferenceImage(r) => {
            r.aspect_ratio = sanitize_f64(r.aspect_ratio, 16.0 / 9.0).clamp(0.25, 4.0);
        }
        BoardItemKind::StickyNote(_) | BoardItemKind::PaletteChip(_) | BoardItemKind::SectionColumn(_) => {}
    }
    kind
}

/// Parse a `#RRGGBB` or `RRGGBB` string into `[r, g, b]`.
pub fn parse_hex_rgb(raw: &str) -> Option<[u8; 3]> {
    let s = raw.trim().trim_start_matches('#');
    if s.len() != 6 || !s.is_ascii() {
        return None;
    }
    let r = u8::from_str_radix(&s[0..2], 16).ok()?;
    let g = u8::from_str_radix(&s[2..4], 16).ok()?;
    let b = u8::from_str_radix(&s[4..6], 16).ok()?;
    Some([r, g, b])
}

/// Format seconds cleanly as `MM:SS` or `H:MM:SS`.
pub fn format_mm_ss(total_sec: f64) -> String {
    let secs = sanitize_f64(total_sec, 0.0).max(0.0).round() as u64;
    let hours = secs / 3600;
    let mins = (secs % 3600) / 60;
    let rem = secs % 60;
    if hours > 0 {
        format!("{hours}:{mins:02}:{rem:02}")
    } else {
        format!("{mins:02}:{rem:02}")
    }
}

fn escape_md_cell(raw: &str) -> String {
    raw.replace('|', "\\|").replace(['\r', '\n'], " ").trim().to_owned()
}
