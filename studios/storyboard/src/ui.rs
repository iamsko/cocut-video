//! Pro minimalist Dark Studio `egui` infinite board UI for CoCut Storyboard.
//!
//! Features smooth pan/zoom with cursor-centered wheel zoom, quadtree frustum culling
//! with low-zoom LOD simplification, snap alignment guides, card quick-edit inspector,
//! Beat-Sheet section columns, live Fountain Script Drawer, total runtime readout,
//! interactive minimap, keyboard shortcuts, and 1-click **Build Edit Timeline**.

use egui::{
    Align, Align2, Color32, CornerRadius, FontId, Key, Layout, PointerButton, Pos2, Rect, RichText, Sense, Shape,
    Stroke, StrokeKind, Vec2, pos2, vec2,
};

use crate::canvas::{
    BeatKind, BoardItem, BoardItemKind, CameraMove, PaletteChipData, Rect2D, ReferenceImageData, SectionColumnData,
    ShotCardData, ShotStatus, SnapGuide, StickyNoteData, Storyboard, format_mm_ss, parse_hex_rgb,
    sanitize_duration_sec, sanitize_f64,
};
use crate::fountain::{
    RuntimeEstimatorConfig, SAMPLE_FOUNTAIN_SCRIPT, generate_storyboard_from_fountain, parse_fountain,
};
use crate::timeline_bridge::{EditTimelinePlan, TimelineBridgeOptions, build_edit_timeline_plan};

/// Refined Dark Studio color palette (high contrast, zero neon, consistent across CoCut).
#[derive(Clone, Copy)]
struct StudioPalette {
    canvas_bg: Color32,
    dot_grid: Color32,
    panel_bg: Color32,
    header_bg: Color32,
    card_bg: Color32,
    card_selected_bg: Color32,
    border: Color32,
    accent: Color32,
    accent_soft: Color32,
    ink: Color32,
    muted: Color32,
    guide: Color32,
}

const DARK_STUDIO: StudioPalette = StudioPalette {
    canvas_bg: Color32::from_rgb(0x14, 0x16, 0x1A),
    dot_grid: Color32::from_rgb(0x25, 0x29, 0x33),
    panel_bg: Color32::from_rgb(0x1A, 0x1D, 0x23),
    header_bg: Color32::from_rgb(0x20, 0x24, 0x2C),
    card_bg: Color32::from_rgb(0x1E, 0x22, 0x2A),
    card_selected_bg: Color32::from_rgb(0x25, 0x2B, 0x36),
    border: Color32::from_rgb(0x32, 0x37, 0x42),
    accent: Color32::from_rgb(0x4C, 0x82, 0xC9),
    accent_soft: Color32::from_rgb(0x26, 0x37, 0x4D),
    ink: Color32::from_rgb(0xE8, 0xEB, 0xF0),
    muted: Color32::from_rgb(0x95, 0x9D, 0xAB),
    guide: Color32::from_rgb(0x6E, 0xA4, 0xE8),
};

/// World-to-screen infinite canvas camera.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BoardCamera {
    pub pan_x: f64,
    pub pan_y: f64,
    pub zoom: f64,
}

impl Default for BoardCamera {
    fn default() -> Self {
        Self { pan_x: 32.0, pan_y: 28.0, zoom: 0.85 }
    }
}

impl BoardCamera {
    pub const MIN_ZOOM: f64 = 0.12;
    pub const MAX_ZOOM: f64 = 3.0;

    #[inline]
    pub fn world_to_screen(&self, canvas_origin: Pos2, wx: f64, wy: f64) -> Pos2 {
        let sx = f64::from(canvas_origin.x) + (wx + self.pan_x) * self.zoom;
        let sy = f64::from(canvas_origin.y) + (wy + self.pan_y) * self.zoom;
        pos2(sx as f32, sy as f32)
    }

    #[inline]
    pub fn screen_to_world(&self, canvas_origin: Pos2, screen_pos: Pos2) -> (f64, f64) {
        let z = self.zoom.max(Self::MIN_ZOOM);
        let wx = (f64::from(screen_pos.x - canvas_origin.x) / z) - self.pan_x;
        let wy = (f64::from(screen_pos.y - canvas_origin.y) / z) - self.pan_y;
        (sanitize_f64(wx, 0.0), sanitize_f64(wy, 0.0))
    }

    #[inline]
    pub fn world_rect_to_screen(&self, canvas_origin: Pos2, rect: Rect2D) -> Rect {
        let min = self.world_to_screen(canvas_origin, rect.min_x(), rect.min_y());
        let max = self.world_to_screen(canvas_origin, rect.max_x(), rect.max_y());
        Rect::from_min_max(min, max)
    }

    /// World-space frustum currently visible inside `canvas_rect`.
    pub fn visible_world_rect(&self, canvas_rect: Rect) -> Rect2D {
        let (x0, y0) = self.screen_to_world(canvas_rect.min, canvas_rect.min);
        let (x1, y1) = self.screen_to_world(canvas_rect.min, canvas_rect.max);
        Rect2D::new(x0.min(x1), y0.min(y1), (x1 - x0).abs(), (y1 - y0).abs())
    }

    /// Zoom smoothly while anchoring `screen_pivot` to the same world point.
    pub fn zoom_at(&mut self, canvas_origin: Pos2, screen_pivot: Pos2, factor: f64) {
        let safe_factor = sanitize_f64(factor, 1.0).clamp(0.5, 2.0);
        let (wx, wy) = self.screen_to_world(canvas_origin, screen_pivot);
        self.zoom = (self.zoom * safe_factor).clamp(Self::MIN_ZOOM, Self::MAX_ZOOM);
        self.pan_x = (f64::from(screen_pivot.x - canvas_origin.x) / self.zoom) - wx;
        self.pan_y = (f64::from(screen_pivot.y - canvas_origin.y) / self.zoom) - wy;
    }

    /// Fit all items into `canvas_size` with comfortable padding.
    pub fn fit_bounds(&mut self, bounds: Rect2D, canvas_size: Vec2) {
        let cw = f64::from(canvas_size.x).max(160.0);
        let ch = f64::from(canvas_size.y).max(120.0);
        let bw = bounds.width.max(120.0);
        let bh = bounds.height.max(120.0);
        let pad = 48.0;
        let zx = (cw - pad * 2.0).max(60.0) / bw;
        let zy = (ch - pad * 2.0).max(60.0) / bh;
        self.zoom = zx.min(zy).clamp(Self::MIN_ZOOM, 1.5);
        self.pan_x = (cw / self.zoom - bw) * 0.5 - bounds.x;
        self.pan_y = (ch / self.zoom - bh) * 0.5 - bounds.y;
    }
}

/// High-level action emitted by [`StoryboardStudioUi::show`] for the host CoCut app.
#[derive(Clone, Debug, PartialEq)]
pub enum StoryboardUiAction {
    None,
    BuildEditTimeline(EditTimelinePlan),
    ExportShotListMarkdown(String),
    SyncedFountainScript,
}

#[derive(Clone, Debug)]
struct DragSession {
    item_id: u64,
    before_item: BoardItem,
    grab_offset_x: f64,
    grab_offset_y: f64,
}

/// Interactive state for the CoCut Storyboard Studio panel.
#[derive(Clone, Debug)]
pub struct StoryboardStudioUi {
    pub board: Storyboard,
    pub camera: BoardCamera,
    pub selected_id: Option<u64>,
    pub connect_from_id: Option<u64>,
    pub connect_mode: bool,
    pub snap_enabled: bool,
    pub script_drawer_open: bool,
    pub inspector_open: bool,
    pub show_minimap: bool,
    pub script_draft: String,
    pub script_wpm: f64,
    pub active_guides: Vec<SnapGuide>,
    pub status_message: String,
    pub last_timeline_plan: Option<EditTimelinePlan>,
    pub last_visible_count: usize,
    drag_session: Option<DragSession>,
    minimap_dragging: bool,
}

impl Default for StoryboardStudioUi {
    fn default() -> Self {
        Self::new_starter()
    }
}

impl StoryboardStudioUi {
    /// Construct a fresh UI preloaded with a clean 3-act starter storyboard and sample script.
    pub fn new_starter() -> Self {
        let board = Storyboard::starter_template("Untitled Storyboard");
        Self {
            script_wpm: board.wpm,
            board,
            camera: BoardCamera::default(),
            selected_id: None,
            connect_from_id: None,
            connect_mode: false,
            snap_enabled: true,
            script_drawer_open: false,
            inspector_open: true,
            show_minimap: true,
            script_draft: SAMPLE_FOUNTAIN_SCRIPT.to_owned(),
            active_guides: Vec::new(),
            status_message: "Ready · Scroll to zoom, middle-drag or Space+drag to pan".to_owned(),
            last_timeline_plan: None,
            last_visible_count: 0,
            drag_session: None,
            minimap_dragging: false,
        }
    }

    /// Wrap an existing [`Storyboard`] inside the interactive UI state.
    pub fn from_board(board: Storyboard) -> Self {
        let script_draft = if board.script_source.trim().is_empty() {
            SAMPLE_FOUNTAIN_SCRIPT.to_owned()
        } else {
            board.script_source.clone()
        };
        Self {
            script_wpm: board.wpm,
            board,
            script_draft,
            ..Self::new_starter()
        }
    }

    /// Render the full Dark Studio Storyboard workspace inside `ui`.
    pub fn show(&mut self, ui: &mut egui::Ui) -> StoryboardUiAction {
        let full_rect = ui.available_rect_before_wrap();
        if full_rect.width() < 64.0 || full_rect.height() < 64.0 {
            return StoryboardUiAction::None;
        }
        ui.painter().rect_filled(full_rect, 0.0, DARK_STUDIO.canvas_bg);

        let mut action = StoryboardUiAction::None;
        let toolbar_h = 38.0;
        let status_h = 28.0;
        let toolbar_rect = Rect::from_min_max(full_rect.min, pos2(full_rect.right(), full_rect.top() + toolbar_h));
        let status_rect = Rect::from_min_max(pos2(full_rect.left(), full_rect.bottom() - status_h), full_rect.max);
        let body_rect = Rect::from_min_max(pos2(full_rect.left(), toolbar_rect.bottom()), pos2(full_rect.right(), status_rect.top()));

        self.handle_shortcuts(ui, body_rect.size());
        self.show_toolbar(ui, toolbar_rect, body_rect.size(), &mut action);
        self.show_body(ui, body_rect, &mut action);
        self.show_status_bar(ui, status_rect);
        action
    }

    fn handle_shortcuts(&mut self, ui: &egui::Ui, body_size: Vec2) {
        if ui.ctx().egui_wants_keyboard_input() {
            return;
        }
        let Some(shortcut) = detect_board_shortcut(ui) else {
            return;
        };
        match shortcut {
            BoardShortcut::Undo if self.board.undo() => {
                self.status_message = "Undid last storyboard edit".to_owned();
            }
            BoardShortcut::Redo if self.board.redo() => {
                self.status_message = "Redid storyboard edit".to_owned();
            }
            BoardShortcut::FitAll => self.fit_all(body_size),
            BoardShortcut::ToggleSnap => self.snap_enabled = !self.snap_enabled,
            BoardShortcut::ToggleConnect => {
                self.connect_mode = !self.connect_mode;
                self.connect_from_id = None;
            }
            BoardShortcut::ToggleScript => self.script_drawer_open = !self.script_drawer_open,
            BoardShortcut::AddShot => self.add_shot_at_center(body_size),
            BoardShortcut::AddNote => self.add_note_at_center(body_size),
            BoardShortcut::AddBeat => self.add_beat_at_center(body_size),
            BoardShortcut::DeleteSelected => self.delete_selected(),
            BoardShortcut::Undo | BoardShortcut::Redo => {}
        }
    }

    fn delete_selected(&mut self) {
        if let Some(id) = self.selected_id
            && self.board.remove_item(id).is_ok()
        {
            self.selected_id = None;
            self.status_message = format!("Deleted item #{id}");
        }
    }

    fn add_shot_at_center(&mut self, body_size: Vec2) {
        let rect = self.spawn_at_center(body_size, 280.0, 196.0);
        let num = format!("{:02}A", self.board.shot_count() + 1);
        let id = self.board.add_shot_card(
            rect,
            ShotCardData { shot_number: num, order_index: self.board.shot_count() as u32, ..ShotCardData::default() },
        );
        self.selected_id = Some(id);
        self.status_message = format!("Added Shot Card #{id}");
    }

    fn add_note_at_center(&mut self, body_size: Vec2) {
        let id = self.board.add_sticky_note(self.spawn_at_center(body_size, 240.0, 136.0), StickyNoteData::default());
        self.selected_id = Some(id);
        self.status_message = format!("Added Sticky Note #{id}");
    }

    fn add_beat_at_center(&mut self, body_size: Vec2) {
        let ord = self.board.ordered_columns().len() as u32;
        let id = self.board.add_section_column(
            self.spawn_at_center(body_size, 336.0, 540.0),
            SectionColumnData { column_order: ord, ..SectionColumnData::default() },
        );
        self.selected_id = Some(id);
        self.status_message = format!("Added Beat Column #{id}");
    }

    fn fit_all(&mut self, canvas_size: Vec2) {
        if let Some(bounds) = self.board.content_bounds() {
            self.camera.fit_bounds(bounds, canvas_size);
            self.status_message = "Fitted all storyboard items into view".to_owned();
        }
    }

    fn spawn_at_center(&self, canvas_size: Vec2, w: f64, h: f64) -> Rect2D {
        let cx = (f64::from(canvas_size.x) * 0.5) / self.camera.zoom.max(BoardCamera::MIN_ZOOM) - self.camera.pan_x;
        let cy = (f64::from(canvas_size.y) * 0.5) / self.camera.zoom.max(BoardCamera::MIN_ZOOM) - self.camera.pan_y;
        Rect2D::new(cx - w * 0.5, cy - h * 0.5, w, h)
    }

    fn show_toolbar(&mut self, ui: &mut egui::Ui, rect: Rect, body_size: Vec2, action: &mut StoryboardUiAction) {
        ui.painter().rect_filled(rect, 0.0, DARK_STUDIO.header_bg);
        ui.painter().hline(rect.x_range(), rect.bottom(), Stroke::new(1.0, DARK_STUDIO.border));

        let mut bar = ui.new_child(egui::UiBuilder::new().max_rect(rect.shrink2(vec2(10.0, 5.0))).id_salt("cocut.storyboard.toolbar"));
        bar.set_clip_rect(rect.intersect(ui.clip_rect()));

        let wide_title = rect.width() >= 1180.0;
        let show_undo_pills = rect.width() >= 1120.0;
        let show_toolbar_runtime = rect.width() >= 1040.0;

        bar.horizontal_centered(|ui| {
            ui.spacing_mut().item_spacing.x = 5.0;
            ui.label(RichText::new("STORYBOARD").size(11.0).color(DARK_STUDIO.accent).strong());
            if wide_title {
                ui.label(RichText::new(truncate(&self.board.title, 20)).size(12.0).color(DARK_STUDIO.ink).strong());
            }
            ui.separator();
            self.show_toolbar_creation_pills(ui, body_size);
            ui.separator();
            self.show_toolbar_view_pills(ui, body_size, show_undo_pills);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                self.show_toolbar_right_pills(ui, show_toolbar_runtime, action);
            });
        });
    }

    fn show_toolbar_creation_pills(&mut self, ui: &mut egui::Ui, body_size: Vec2) {
        if pill_button(ui, "+ Shot", false, "Add Shot Card (S) — Insert a numbered shot card at canvas center") {
            self.add_shot_at_center(body_size);
        }
        if pill_button(ui, "+ Note", false, "Add Sticky Note (N) — Drop a color-coded production note") {
            self.add_note_at_center(body_size);
        }
        if pill_button(ui, "+ Beat", false, "Add Beat Column (B) — Add Act/Hook/Climax beat-sheet header") {
            self.add_beat_at_center(body_size);
        }
        if pill_button(ui, "+ Ref", false, "Add Reference Image — Pin a visual framing reference") {
            let id = self.board.add_reference_image(self.spawn_at_center(body_size, 260.0, 160.0), ReferenceImageData::default());
            self.selected_id = Some(id);
        }
        if pill_button(ui, "+ Palette", false, "Add Color Palette Chip — Pin a continuity swatch strip") {
            let id = self.board.add_palette_chip(self.spawn_at_center(body_size, 260.0, 118.0), PaletteChipData::default());
            self.selected_id = Some(id);
        }
        if pill_button(
            ui,
            if self.connect_mode { "Connect: ON" } else { "Connect" },
            self.connect_mode,
            "Connect Mode (C) — Click source then target card to link with an arrow",
        ) {
            self.connect_mode = !self.connect_mode;
            self.connect_from_id = None;
        }
    }

    fn show_toolbar_view_pills(&mut self, ui: &mut egui::Ui, body_size: Vec2, show_undo_pills: bool) {
        if show_undo_pills {
            if pill_button(ui, "Undo", false, "Undo (Ctrl+Z) — Revert last board edit") && self.board.undo() {
                self.status_message = "Undid edit".to_owned();
            }
            if pill_button(ui, "Redo", false, "Redo (Ctrl+Y) — Reapply undone board edit") && self.board.redo() {
                self.status_message = "Redid edit".to_owned();
            }
        }
        if pill_button(
            ui,
            if self.snap_enabled { "Snap: ON" } else { "Snap" },
            self.snap_enabled,
            "Snap Guides (G) — Toggle magnetic edge and center alignment guides",
        ) {
            self.snap_enabled = !self.snap_enabled;
        }
        if pill_button(ui, "Fit", false, "Fit All (F) — Frame every card in view") {
            self.fit_all(body_size);
        }
    }

    fn show_toolbar_right_pills(
        &mut self,
        ui: &mut egui::Ui,
        show_toolbar_runtime: bool,
        action: &mut StoryboardUiAction,
    ) {
        ui.spacing_mut().item_spacing.x = 5.0;
        if primary_button(
            ui,
            "Build Edit Timeline",
            "Build Edit Timeline — Compile ordered shots, VO, VFX & SFX into a CoCut Edit blueprint",
        ) {
            let plan = build_edit_timeline_plan(&self.board, &TimelineBridgeOptions::default());
            self.status_message = format!(
                "Built Edit timeline: {} shots · {} · {} captions · {} cues",
                plan.shot_count,
                format_mm_ss(plan.total_duration_sec),
                plan.captions.len(),
                plan.audio_cues.len() + plan.vfx_handoffs.len(),
            );
            self.last_timeline_plan = Some(plan.clone());
            *action = StoryboardUiAction::BuildEditTimeline(plan);
        }
        if pill_button(
            ui,
            "Script",
            self.script_drawer_open,
            "Fountain Script Drawer (Ctrl+E) — Write or paste Fountain screenplay with live sync",
        ) {
            self.script_drawer_open = !self.script_drawer_open;
        }
        if pill_button(
            ui,
            "Shot List",
            false,
            "Export Shot List Markdown — Generate production table for handoff",
        ) {
            let md = self.board.export_shot_list_markdown();
            self.status_message = format!("Exported Markdown shot list ({} shots)", self.board.shot_count());
            *action = StoryboardUiAction::ExportShotListMarkdown(md);
        }
        if show_toolbar_runtime {
            let runtime_lbl = format!("{} · {} shots", format_mm_ss(self.board.total_runtime_sec()), self.board.shot_count());
            ui.label(RichText::new(runtime_lbl).font(FontId::monospace(11.0)).color(DARK_STUDIO.ink));
        }
    }

    fn show_body(&mut self, ui: &mut egui::Ui, body_rect: Rect, action: &mut StoryboardUiAction) {
        let script_w = if self.script_drawer_open && body_rect.width() >= 760.0 {
            (body_rect.width() * 0.27).clamp(260.0, 360.0)
        } else {
            0.0
        };
        let inspector_w = if self.inspector_open && self.selected_id.is_some() && body_rect.width() - script_w >= 640.0 {
            268.0
        } else {
            0.0
        };

        let left_rect = Rect::from_min_max(body_rect.min, pos2(body_rect.left() + script_w, body_rect.bottom()));
        let right_rect = Rect::from_min_max(pos2(body_rect.right() - inspector_w, body_rect.top()), body_rect.max);
        let canvas_rect = Rect::from_min_max(pos2(left_rect.right(), body_rect.top()), pos2(right_rect.left(), body_rect.bottom()));

        if script_w > 0.0 {
            self.show_script_drawer(ui, left_rect, canvas_rect.size(), action);
        }
        self.show_canvas(ui, canvas_rect);
        if inspector_w > 0.0 {
            self.show_inspector(ui, right_rect);
        }
    }

    fn show_script_drawer(&mut self, ui: &mut egui::Ui, rect: Rect, canvas_size: Vec2, action: &mut StoryboardUiAction) {
        ui.painter().rect_filled(rect, 0.0, DARK_STUDIO.panel_bg);
        ui.painter().vline(rect.right(), rect.y_range(), Stroke::new(1.0, DARK_STUDIO.border));

        let mut drawer = ui.new_child(egui::UiBuilder::new().max_rect(rect.shrink2(vec2(10.0, 8.0))).id_salt("cocut.storyboard.script"));
        drawer.set_clip_rect(rect.intersect(ui.clip_rect()));

        let parsed = parse_fountain(&self.script_draft, &RuntimeEstimatorConfig::with_wpm(self.script_wpm));
        drawer.horizontal(|ui| {
            ui.label(RichText::new("FOUNTAIN SCRIPT").size(10.5).color(DARK_STUDIO.muted).strong());
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.small_button("Sample").on_hover_text("Load sample Fountain screenplay").clicked() {
                    self.script_draft = SAMPLE_FOUNTAIN_SCRIPT.to_owned();
                }
            });
        });
        drawer.add_space(4.0);
        drawer.horizontal(|ui| {
            ui.label(RichText::new("WPM:").size(11.0).color(DARK_STUDIO.muted));
            let drag = egui::DragValue::new(&mut self.script_wpm).range(60.0..=300.0).speed(1.0).fixed_decimals(0);
            ui.add_sized(vec2(52.0, 18.0), drag);
            ui.label(
                RichText::new(format!(
                    "{} sc · {}w · {}",
                    parsed.scenes.len(),
                    parsed.dialogue_word_count,
                    format_mm_ss(parsed.estimated_runtime_sec),
                ))
                .font(FontId::monospace(10.5))
                .color(DARK_STUDIO.ink),
            );
        });
        drawer.add_space(6.0);
        if primary_button(&mut drawer, "Sync Script -> Storyboard", "Generate beat columns, shot cards, notes & arrows from this Fountain script") {
            let cfg = RuntimeEstimatorConfig::with_wpm(self.script_wpm);
            let summary = generate_storyboard_from_fountain(&mut self.board, &self.script_draft, &cfg, true);
            self.selected_id = None;
            self.fit_all(canvas_size);
            self.status_message = format!(
                "Synced Fountain script: {} scenes -> {} shots ({})",
                summary.scenes_count,
                summary.shots_created,
                format_mm_ss(summary.estimated_runtime_sec),
            );
            *action = StoryboardUiAction::SyncedFountainScript;
        }
        drawer.add_space(6.0);

        let editor_h = (drawer.available_height() - 4.0).max(120.0);
        egui::ScrollArea::vertical().max_height(editor_h).auto_shrink([false, false]).show(&mut drawer, |ui| {
            ui.add(
                egui::TextEdit::multiline(&mut self.script_draft)
                    .font(FontId::monospace(11.5))
                    .desired_width(f32::INFINITY)
                    .desired_rows(22),
            );
        });
    }

    fn minimap_rect(&self, canvas_rect: Rect) -> Option<Rect> {
        if !self.show_minimap || canvas_rect.width() < 360.0 || canvas_rect.height() < 240.0 {
            return None;
        }
        let map_size = vec2(164.0, 104.0);
        Some(Rect::from_min_size(
            pos2(canvas_rect.right() - map_size.x - 12.0, canvas_rect.bottom() - map_size.y - 12.0),
            map_size,
        ))
    }

    fn show_canvas(&mut self, ui: &mut egui::Ui, canvas_rect: Rect) {
        let map_rect = self.minimap_rect(canvas_rect);
        let pointer_over_map = map_rect.is_some_and(|mr| {
            ui.input(|i| i.pointer.interact_pos().or_else(|| i.pointer.hover_pos()).is_some_and(|p| mr.contains(p)))
        });

        let resp = ui.allocate_rect(canvas_rect, Sense::click_and_drag());
        let painter = ui.painter().with_clip_rect(canvas_rect);
        painter.rect_filled(canvas_rect, 0.0, DARK_STUDIO.canvas_bg);

        draw_dot_grid(&painter, canvas_rect, self.camera);
        if !self.minimap_dragging && (!pointer_over_map || self.drag_session.is_some()) {
            self.handle_canvas_input(ui, &resp, canvas_rect);
        } else if resp.drag_stopped() {
            self.minimap_dragging = false;
        }

        let visible_world = self.camera.visible_world_rect(canvas_rect);
        let visible_ids = self.board.query_viewport_sorted(visible_world);
        self.last_visible_count = visible_ids.len();
        let visible_conns = self.board.visible_connectors(&visible_ids, visible_world);

        // 1. Background section columns first
        for &id in &visible_ids {
            if let Some(item) = self.board.items.get(&id)
                && matches!(item.kind, BoardItemKind::SectionColumn(_))
            {
                draw_item(&painter, canvas_rect.min, self.camera, item, self.selected_id == Some(id));
            }
        }
        // 2. Directional connectors
        for cid in visible_conns {
            if let Some(conn) = self.board.connectors.get(&cid)
                && let (Some(a), Some(b)) = (self.board.items.get(&conn.from_id), self.board.items.get(&conn.to_id))
            {
                draw_connector(&painter, canvas_rect.min, self.camera, a, b, conn);
            }
        }
        // 3. Foreground cards (shots, notes, references, palettes)
        for &id in &visible_ids {
            if let Some(item) = self.board.items.get(&id)
                && !matches!(item.kind, BoardItemKind::SectionColumn(_))
            {
                draw_item(&painter, canvas_rect.min, self.camera, item, self.selected_id == Some(id));
            }
        }
        // 4. Live snap alignment guides
        draw_snap_guides(&painter, canvas_rect.min, self.camera, &self.active_guides);

        // 5. Floating interactive minimap (owns its own clicks/drags exclusively)
        if let Some(mr) = map_rect {
            self.show_minimap_overlay(ui, &painter, canvas_rect, mr, visible_world);
        }
    }

    fn handle_canvas_input(&mut self, ui: &egui::Ui, resp: &egui::Response, canvas_rect: Rect) {
        if self.handle_canvas_zoom_and_pan(ui, resp, canvas_rect) {
            return;
        }
        self.handle_canvas_pointer_edit(resp, canvas_rect);
    }

    fn handle_canvas_zoom_and_pan(&mut self, ui: &egui::Ui, resp: &egui::Response, canvas_rect: Rect) -> bool {
        let (scroll, pinch, space_down, hover_pos) = ui.input(|i| {
            (i.smooth_scroll_delta, i.zoom_delta(), i.key_down(Key::Space), i.pointer.hover_pos())
        });

        if resp.hovered() {
            let pivot = hover_pos.unwrap_or(canvas_rect.center());
            if (pinch - 1.0).abs() > 0.001 && pinch.is_finite() {
                self.camera.zoom_at(canvas_rect.min, pivot, f64::from(pinch));
            } else if scroll.y.abs() > 0.1 && scroll.y.is_finite() {
                let factor = (1.0 + f64::from(scroll.y) * 0.0022).clamp(0.75, 1.35);
                self.camera.zoom_at(canvas_rect.min, pivot, factor);
            }
        }

        if resp.dragged_by(PointerButton::Middle) || (space_down && resp.dragged_by(PointerButton::Primary)) {
            let delta = resp.drag_delta();
            self.camera.pan_x += f64::from(delta.x) / self.camera.zoom;
            self.camera.pan_y += f64::from(delta.y) / self.camera.zoom;
            return true;
        }
        false
    }

    fn handle_canvas_pointer_edit(&mut self, resp: &egui::Response, canvas_rect: Rect) {
        if resp.clicked_by(PointerButton::Primary)
            && let Some(pos) = resp.interact_pointer_pos()
        {
            let (wx, wy) = self.camera.screen_to_world(canvas_rect.min, pos);
            let hit = self.board.hit_test(wx, wy);
            self.handle_primary_click(hit);
        }

        if resp.drag_started_by(PointerButton::Primary)
            && let Some(pos) = resp.interact_pointer_pos()
        {
            self.begin_item_drag(canvas_rect, pos);
        }

        if resp.dragged_by(PointerButton::Primary) {
            self.continue_drag_or_pan(resp, canvas_rect);
        }

        if resp.drag_stopped() {
            if let Some(drag) = self.drag_session.take() {
                self.board.commit_item_edit(drag.before_item);
            }
            self.active_guides.clear();
        }
    }

    fn begin_item_drag(&mut self, canvas_rect: Rect, pos: Pos2) {
        let (wx, wy) = self.camera.screen_to_world(canvas_rect.min, pos);
        if let Some(hit_id) = self.board.hit_test(wx, wy)
            && let Some(item) = self.board.items.get(&hit_id).cloned()
            && !item.locked
        {
            self.selected_id = Some(hit_id);
            self.drag_session = Some(DragSession {
                item_id: hit_id,
                grab_offset_x: wx - item.rect.x,
                grab_offset_y: wy - item.rect.y,
                before_item: item,
            });
        }
    }

    fn continue_drag_or_pan(&mut self, resp: &egui::Response, canvas_rect: Rect) {
        if let Some(drag) = &self.drag_session
            && let Some(pos) = resp.interact_pointer_pos()
        {
            let (wx, wy) = self.camera.screen_to_world(canvas_rect.min, pos);
            let mut candidate = Rect2D::new(
                wx - drag.grab_offset_x,
                wy - drag.grab_offset_y,
                drag.before_item.rect.width,
                drag.before_item.rect.height,
            );
            if self.snap_enabled {
                let snap = self.board.compute_snap_guides(drag.item_id, candidate, 10.0 / self.camera.zoom.max(0.25));
                candidate = snap.snapped_rect;
                self.active_guides = snap.guides;
            } else {
                self.active_guides.clear();
            }
            self.board.set_item_rect_transient(drag.item_id, candidate);
        } else {
            let delta = resp.drag_delta();
            self.camera.pan_x += f64::from(delta.x) / self.camera.zoom;
            self.camera.pan_y += f64::from(delta.y) / self.camera.zoom;
        }
    }

    fn handle_primary_click(&mut self, hit: Option<u64>) {
        if self.connect_mode {
            match (self.connect_from_id, hit) {
                (None, Some(src)) => {
                    self.connect_from_id = Some(src);
                    self.selected_id = Some(src);
                    self.status_message = format!("Connect: picked source #{src}, click target card");
                }
                (Some(src), Some(dst)) if src != dst => {
                    match self.board.add_connector(src, dst, "") {
                        Ok(cid) => self.status_message = format!("Connected #{src} -> #{dst} (arrow #{cid})"),
                        Err(e) => self.status_message = e.to_string(),
                    }
                    self.connect_from_id = None;
                }
                _ => {
                    self.connect_from_id = None;
                }
            }
        } else {
            self.selected_id = hit;
        }
    }

    fn show_minimap_overlay(
        &mut self,
        ui: &mut egui::Ui,
        painter: &egui::Painter,
        canvas_rect: Rect,
        map_rect: Rect,
        visible_world: Rect2D,
    ) {
        painter.rect_filled(map_rect, CornerRadius::same(6), Color32::from_rgba_unmultiplied(0x18, 0x1B, 0x22, 232));
        painter.rect_stroke(map_rect, CornerRadius::same(6), Stroke::new(1.0, DARK_STUDIO.border), StrokeKind::Inside);

        let content = self.board.content_bounds().unwrap_or(visible_world).union(visible_world).expand(80.0);
        let bw = content.width.max(1.0);
        let bh = content.height.max(1.0);
        let inner = map_rect.shrink(6.0);
        let scale = (f64::from(inner.width()) / bw).min(f64::from(inner.height()) / bh);
        let to_map = |wx: f64, wy: f64| {
            pos2(
                inner.left() + ((wx - content.x) * scale) as f32,
                inner.top() + ((wy - content.y) * scale) as f32,
            )
        };

        for item in self.board.items.values().take(2000) {
            let r = Rect::from_min_max(to_map(item.rect.min_x(), item.rect.min_y()), to_map(item.rect.max_x(), item.rect.max_y()));
            let col = match &item.kind {
                BoardItemKind::SectionColumn(_) => Color32::from_rgb(0x2B, 0x31, 0x3D),
                BoardItemKind::ShotCard(s) => rgb_to_color32(s.status.rgb()),
                BoardItemKind::StickyNote(_) => Color32::from_rgb(0xD4, 0x9B, 0x4B),
                BoardItemKind::ReferenceImage(_) => Color32::from_rgb(0x63, 0x89, 0xAD),
                BoardItemKind::PaletteChip(_) => Color32::from_rgb(0x9B, 0x7A, 0xC8),
            };
            painter.rect_filled(r.expand(0.5), 1.0, col);
        }

        let vp_rect = Rect::from_min_max(
            to_map(visible_world.min_x(), visible_world.min_y()),
            to_map(visible_world.max_x(), visible_world.max_y()),
        )
        .intersect(inner);
        painter.rect_stroke(vp_rect, CornerRadius::same(2), Stroke::new(1.2, DARK_STUDIO.accent), StrokeKind::Inside);

        let map_resp = ui.interact(map_rect, ui.id().with("storyboard_minimap"), Sense::click_and_drag());
        if map_resp.drag_started() {
            self.minimap_dragging = true;
        }
        if map_resp.drag_stopped() {
            self.minimap_dragging = false;
        }
        if (map_resp.clicked() || map_resp.dragged())
            && let Some(ptr) = map_resp.interact_pointer_pos()
            && scale > 0.0
        {
            let target_wx = content.x + f64::from(ptr.x - inner.left()) / scale;
            let target_wy = content.y + f64::from(ptr.y - inner.top()) / scale;
            self.camera.pan_x = (f64::from(canvas_rect.width()) * 0.5) / self.camera.zoom - target_wx;
            self.camera.pan_y = (f64::from(canvas_rect.height()) * 0.5) / self.camera.zoom - target_wy;
        }
    }

    fn show_inspector(&mut self, ui: &mut egui::Ui, rect: Rect) {
        let Some(selected_id) = self.selected_id else {
            return;
        };
        let Some(mut item) = self.board.items.get(&selected_id).cloned() else {
            self.selected_id = None;
            return;
        };

        ui.painter().rect_filled(rect, 0.0, DARK_STUDIO.panel_bg);
        ui.painter().vline(rect.left(), rect.y_range(), Stroke::new(1.0, DARK_STUDIO.border));

        let mut panel = ui.new_child(egui::UiBuilder::new().max_rect(rect.shrink2(vec2(10.0, 8.0))).id_salt("cocut.storyboard.inspector"));
        panel.set_clip_rect(rect.intersect(ui.clip_rect()));

        let mut delete_now = false;
        let mut changed = false;

        panel.horizontal(|ui| {
            ui.label(RichText::new("INSPECTOR").size(10.5).color(DARK_STUDIO.muted).strong());
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.small_button("Delete").on_hover_text("Delete selected item (Del)").clicked() {
                    delete_now = true;
                }
            });
        });
        panel.add_space(6.0);

        egui::ScrollArea::vertical().auto_shrink([false, false]).show(&mut panel, |ui| {
            match &mut item.kind {
                BoardItemKind::ShotCard(s) => changed = edit_shot_inspector(ui, s),
                BoardItemKind::StickyNote(n) => changed = edit_note_inspector(ui, n),
                BoardItemKind::SectionColumn(c) => changed = edit_column_inspector(ui, c),
                BoardItemKind::ReferenceImage(r) => changed = edit_reference_inspector(ui, r),
                BoardItemKind::PaletteChip(p) => changed = edit_palette_inspector(ui, p),
            }
        });

        if delete_now {
            if self.board.remove_item(selected_id).is_ok() {
                self.selected_id = None;
                self.status_message = format!("Deleted item #{selected_id}");
            }
        } else if changed {
            let _ = self.board.update_item(item);
        }
    }

    fn show_status_bar(&self, ui: &mut egui::Ui, rect: Rect) {
        ui.painter().rect_filled(rect, 0.0, DARK_STUDIO.header_bg);
        ui.painter().hline(rect.x_range(), rect.top(), Stroke::new(1.0, DARK_STUDIO.border));
        let mut bar = ui.new_child(egui::UiBuilder::new().max_rect(rect.shrink2(vec2(10.0, 2.0))).id_salt("cocut.storyboard.status"));
        bar.set_clip_rect(rect.intersect(ui.clip_rect()));
        bar.horizontal_centered(|ui| {
            let stats = format!(
                "{} · {} shots  |  Zoom {:.0}%  |  Culled {}/{}  |  {} arrows",
                format_mm_ss(self.board.total_runtime_sec()),
                self.board.shot_count(),
                self.camera.zoom * 100.0,
                self.last_visible_count,
                self.board.items.len(),
                self.board.connectors.len(),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.label(RichText::new(stats).font(FontId::monospace(10.0)).color(DARK_STUDIO.muted));
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    ui.add(
                        egui::Label::new(RichText::new(&self.status_message).size(10.5).color(DARK_STUDIO.muted))
                            .truncate(),
                    );
                });
            });
        });
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum BoardShortcut {
    Undo,
    Redo,
    FitAll,
    ToggleSnap,
    ToggleConnect,
    ToggleScript,
    AddShot,
    AddNote,
    AddBeat,
    DeleteSelected,
}

const PLAIN_KEY_SHORTCUTS: &[(Key, BoardShortcut)] = &[
    (Key::F, BoardShortcut::FitAll),
    (Key::G, BoardShortcut::ToggleSnap),
    (Key::C, BoardShortcut::ToggleConnect),
    (Key::S, BoardShortcut::AddShot),
    (Key::N, BoardShortcut::AddNote),
    (Key::B, BoardShortcut::AddBeat),
];

fn detect_board_shortcut(ui: &egui::Ui) -> Option<BoardShortcut> {
    ui.input(|i| {
        let cmd = i.modifiers.command || i.modifiers.ctrl;
        if cmd {
            if i.key_pressed(Key::Z) {
                return Some(if i.modifiers.shift { BoardShortcut::Redo } else { BoardShortcut::Undo });
            }
            if i.key_pressed(Key::Y) {
                return Some(BoardShortcut::Redo);
            }
            if i.key_pressed(Key::E) {
                return Some(BoardShortcut::ToggleScript);
            }
            return None;
        }
        if i.key_pressed(Key::Delete) || i.key_pressed(Key::Backspace) {
            return Some(BoardShortcut::DeleteSelected);
        }
        PLAIN_KEY_SHORTCUTS.iter().find_map(|&(key, action)| i.key_pressed(key).then_some(action))
    })
}

fn draw_dot_grid(painter: &egui::Painter, canvas_rect: Rect, camera: BoardCamera) {
    let base_step = 40.0;
    let screen_step = (base_step * camera.zoom) as f32;
    if screen_step < 10.0 {
        return;
    }
    let world = camera.visible_world_rect(canvas_rect);
    let start_x = (world.min_x() / base_step).floor() * base_step;
    let start_y = (world.min_y() / base_step).floor() * base_step;
    let max_cols = ((world.width / base_step).ceil() as usize).min(120);
    let max_rows = ((world.height / base_step).ceil() as usize).min(90);

    for gx in 0..=max_cols {
        let wx = start_x + (gx as f64) * base_step;
        for gy in 0..=max_rows {
            let wy = start_y + (gy as f64) * base_step;
            let p = camera.world_to_screen(canvas_rect.min, wx, wy);
            if canvas_rect.contains(p) {
                painter.circle_filled(p, 1.15, DARK_STUDIO.dot_grid);
            }
        }
    }
}

fn draw_snap_guides(painter: &egui::Painter, origin: Pos2, camera: BoardCamera, guides: &[SnapGuide]) {
    let stroke = Stroke::new(1.0, DARK_STUDIO.guide);
    for &guide in guides {
        match guide {
            SnapGuide::Vertical { x, y_start, y_end } => {
                let a = camera.world_to_screen(origin, x, y_start - 24.0);
                let b = camera.world_to_screen(origin, x, y_end + 24.0);
                painter.line_segment([a, b], stroke);
            }
            SnapGuide::Horizontal { y, x_start, x_end } => {
                let a = camera.world_to_screen(origin, x_start - 24.0, y);
                let b = camera.world_to_screen(origin, x_end + 24.0, y);
                painter.line_segment([a, b], stroke);
            }
        }
    }
}

fn draw_connector(
    painter: &egui::Painter,
    origin: Pos2,
    camera: BoardCamera,
    from: &BoardItem,
    to: &BoardItem,
    conn: &crate::canvas::ConnectorArrow,
) {
    let (ax, ay) = from.rect.center();
    let (bx, by) = to.rect.center();
    let start = if bx >= ax {
        camera.world_to_screen(origin, from.rect.max_x(), ay)
    } else {
        camera.world_to_screen(origin, from.rect.min_x(), ay)
    };
    let end = if bx >= ax {
        camera.world_to_screen(origin, to.rect.min_x(), by)
    } else {
        camera.world_to_screen(origin, to.rect.max_x(), by)
    };
    let color = parse_hex_rgb(&conn.color_hex).map_or(DARK_STUDIO.accent, rgb_to_color32);
    let stroke = Stroke::new((1.6 * camera.zoom as f32).clamp(1.0, 3.0), color);

    let mut pts = Vec::with_capacity(14);
    if conn.curved {
        let span = ((end.x - start.x).abs() * 0.42).clamp(24.0, 140.0);
        let c1 = pos2(start.x + if end.x >= start.x { span } else { -span }, start.y);
        let c2 = pos2(end.x - if end.x >= start.x { span } else { -span }, end.y);
        for step in 0..=12 {
            let t = step as f32 / 12.0;
            pts.push(cubic_bezier(start, c1, c2, end, t));
        }
    } else {
        pts.push(start);
        pts.push(end);
    }

    painter.add(Shape::line(pts.clone(), stroke));
    if let (Some(&prev), Some(&tip)) = (pts.get(pts.len().saturating_sub(2)), pts.last()) {
        let dir = (tip - prev).normalized();
        if dir.length_sq() > 0.01 {
            let sz = (7.0 * camera.zoom as f32).clamp(4.0, 10.0);
            let side = dir.rot90() * (sz * 0.55);
            let head = vec![tip, tip - dir * sz + side, tip - dir * sz - side];
            painter.add(Shape::convex_polygon(head, color, Stroke::NONE));
        }
    }
}

fn cubic_bezier(p0: Pos2, p1: Pos2, p2: Pos2, p3: Pos2, t: f32) -> Pos2 {
    let u = 1.0 - t;
    let tt = t * t;
    let uu = u * u;
    let uuu = uu * u;
    let ttt = tt * t;
    let x = uuu * p0.x + 3.0 * uu * t * p1.x + 3.0 * u * tt * p2.x + ttt * p3.x;
    let y = uuu * p0.y + 3.0 * uu * t * p1.y + 3.0 * u * tt * p2.y + ttt * p3.y;
    pos2(x, y)
}

fn draw_item(painter: &egui::Painter, origin: Pos2, camera: BoardCamera, item: &BoardItem, selected: bool) {
    let rect = camera.world_rect_to_screen(origin, item.rect);
    if rect.width() < 2.0 || rect.height() < 2.0 {
        return;
    }

    // Low-zoom LOD simplification for smooth 60fps rendering of 10,000+ cards
    if camera.zoom < 0.32 {
        let lod_col = match &item.kind {
            BoardItemKind::SectionColumn(c) => parse_hex_rgb(&c.color_hex).map_or(DARK_STUDIO.header_bg, rgb_to_color32).gamma_multiply(0.35),
            BoardItemKind::ShotCard(s) => rgb_to_color32(s.status.rgb()),
            BoardItemKind::StickyNote(_) => Color32::from_rgb(0xC2, 0x93, 0x47),
            BoardItemKind::ReferenceImage(_) => Color32::from_rgb(0x4D, 0x6F, 0x91),
            BoardItemKind::PaletteChip(_) => Color32::from_rgb(0x88, 0x6C, 0xB3),
        };
        painter.rect_filled(rect, CornerRadius::same(2), lod_col);
        return;
    }

    match &item.kind {
        BoardItemKind::SectionColumn(c) => draw_section_column(painter, rect, camera.zoom as f32, c, selected),
        BoardItemKind::ShotCard(s) => draw_shot_card(painter, rect, camera.zoom as f32, s, selected),
        BoardItemKind::StickyNote(n) => draw_sticky_note(painter, rect, camera.zoom as f32, n, selected),
        BoardItemKind::ReferenceImage(r) => draw_reference_image(painter, rect, camera.zoom as f32, r, selected),
        BoardItemKind::PaletteChip(p) => draw_palette_chip(painter, rect, camera.zoom as f32, p, selected),
    }
}

fn draw_section_column(painter: &egui::Painter, rect: Rect, z: f32, col: &SectionColumnData, selected: bool) {
    let accent = parse_hex_rgb(&col.color_hex).map_or(DARK_STUDIO.accent, rgb_to_color32);
    painter.rect_filled(rect, CornerRadius::same(8), Color32::from_rgba_unmultiplied(0x19, 0x1C, 0x23, 215));
    let header_h = (42.0 * z).clamp(22.0, 56.0);
    let header_rect = Rect::from_min_max(rect.min, pos2(rect.right(), (rect.top() + header_h).min(rect.bottom())));
    painter.rect_filled(header_rect, CornerRadius { nw: 8, ne: 8, sw: 0, se: 0 }, Color32::from_rgb(0x21, 0x25, 0x2E));
    painter.rect_filled(Rect::from_min_size(header_rect.min, vec2(header_rect.width(), (3.0 * z).max(2.0))), 0.0, accent);
    let border_col = if selected { DARK_STUDIO.accent } else { DARK_STUDIO.border };
    painter.rect_stroke(rect, CornerRadius::same(8), Stroke::new(if selected { 1.8 } else { 1.0 }, border_col), StrokeKind::Inside);

    painter.text(
        pos2(header_rect.left() + 12.0 * z, header_rect.center().y + 1.0),
        Align2::LEFT_CENTER,
        truncate(&col.title, 28),
        FontId::proportional((12.5 * z).clamp(9.0, 16.0)),
        DARK_STUDIO.ink,
    );
}

fn draw_shot_card(painter: &egui::Painter, rect: Rect, z: f32, shot: &ShotCardData, selected: bool) {
    let status_col = rgb_to_color32(shot.status.rgb());
    let bg = if selected { DARK_STUDIO.card_selected_bg } else { DARK_STUDIO.card_bg };
    let border = if selected { DARK_STUDIO.accent } else { DARK_STUDIO.border };

    painter.rect_filled(rect, CornerRadius::same(7), bg);
    painter.rect_stroke(rect, CornerRadius::same(7), Stroke::new(if selected { 2.0 } else { 1.0 }, border), StrokeKind::Inside);

    let top_h = (28.0 * z).clamp(16.0, 36.0);
    let header = Rect::from_min_max(rect.min, pos2(rect.right(), (rect.top() + top_h).min(rect.bottom())));
    painter.rect_filled(header, CornerRadius { nw: 7, ne: 7, sw: 0, se: 0 }, DARK_STUDIO.header_bg);
    painter.circle_filled(pos2(header.left() + 10.0 * z, header.center().y), (4.0 * z).clamp(2.5, 5.5), status_col);

    painter.text(
        pos2(header.left() + 20.0 * z, header.center().y),
        Align2::LEFT_CENTER,
        format!("{} · {}", shot.shot_number, truncate(&shot.title, 22)),
        FontId::proportional((11.5 * z).clamp(8.5, 14.5)),
        DARK_STUDIO.ink,
    );
    painter.text(
        pos2(header.right() - 8.0 * z, header.center().y),
        Align2::RIGHT_CENTER,
        format!("{:.1}s", sanitize_duration_sec(shot.duration_sec)),
        FontId::monospace((10.0 * z).clamp(8.0, 13.0)),
        DARK_STUDIO.muted,
    );

    // Storyboard thumbnail / sketch frame placeholder
    let frame_rect = Rect::from_min_max(
        pos2(rect.left() + 8.0 * z, header.bottom() + 6.0 * z),
        pos2(rect.right() - 8.0 * z, (header.bottom() + 74.0 * z).min(rect.bottom() - 32.0 * z)),
    );
    if frame_rect.height() > 14.0 {
        painter.rect_filled(frame_rect, CornerRadius::same(4), Color32::from_rgb(0x15, 0x18, 0x1E));
        painter.rect_stroke(frame_rect, CornerRadius::same(4), Stroke::new(0.8, DARK_STUDIO.border), StrokeKind::Inside);
        let cam_label = format!("{} · {}mm", shot.camera_move.label(), shot.lens_mm);
        painter.text(
            pos2(frame_rect.left() + 6.0 * z, frame_rect.top() + 11.0 * z),
            Align2::LEFT_CENTER,
            cam_label,
            FontId::monospace((9.5 * z).clamp(7.5, 12.0)),
            DARK_STUDIO.accent,
        );
        if !shot.scene_heading.is_empty() {
            painter.text(
                pos2(frame_rect.left() + 6.0 * z, frame_rect.bottom() - 10.0 * z),
                Align2::LEFT_CENTER,
                truncate(&shot.scene_heading, 30),
                FontId::proportional((9.5 * z).clamp(7.5, 11.5)),
                DARK_STUDIO.muted,
            );
        }
    }

    // Dialogue / VO excerpt & VFX/SFX badge strip
    let text_y = frame_rect.bottom() + 12.0 * z;
    if text_y + 12.0 * z < rect.bottom() {
        let line = if !shot.dialogue_vo.is_empty() {
            format!("\"{}\"", truncate(&shot.dialogue_vo, 36))
        } else {
            truncate(&shot.action_notes, 38)
        };
        painter.text(
            pos2(rect.left() + 10.0 * z, text_y),
            Align2::LEFT_CENTER,
            line,
            FontId::proportional((10.0 * z).clamp(8.0, 12.5)),
            DARK_STUDIO.ink,
        );
    }

    let badge_y = rect.bottom() - 12.0 * z;
    if badge_y > text_y + 10.0 * z {
        let badges = format!(
            "{}  ·  VFX:{}  SFX:{}",
            shot.status.label(),
            shot.vfx_cues.len(),
            shot.sfx_cues.len(),
        );
        painter.text(
            pos2(rect.left() + 10.0 * z, badge_y),
            Align2::LEFT_CENTER,
            badges,
            FontId::monospace((9.0 * z).clamp(7.5, 11.5)),
            DARK_STUDIO.muted,
        );
    }
}

fn draw_sticky_note(painter: &egui::Painter, rect: Rect, z: f32, note: &StickyNoteData, selected: bool) {
    let fill = parse_hex_rgb(&note.color_hex).map_or(Color32::from_rgb(0x3B, 0x34, 0x24), rgb_to_color32);
    let border = if selected { DARK_STUDIO.accent } else { Color32::from_rgb(0x5E, 0x52, 0x38) };
    painter.rect_filled(rect, CornerRadius::same(6), fill);
    painter.rect_stroke(rect, CornerRadius::same(6), Stroke::new(if selected { 2.0 } else { 1.0 }, border), StrokeKind::Inside);

    painter.text(
        pos2(rect.left() + 10.0 * z, rect.top() + 16.0 * z),
        Align2::LEFT_CENTER,
        truncate(&note.title, 26),
        FontId::proportional((11.5 * z).clamp(8.5, 14.0)),
        DARK_STUDIO.ink,
    );
    if rect.height() > 36.0 * z {
        painter.text(
            pos2(rect.left() + 10.0 * z, rect.top() + 36.0 * z),
            Align2::LEFT_CENTER,
            truncate(&note.body, 36),
            FontId::proportional((10.0 * z).clamp(8.0, 12.5)),
            Color32::from_rgb(0xD8, 0xD2, 0xC4),
        );
    }
}

fn draw_reference_image(painter: &egui::Painter, rect: Rect, z: f32, img: &ReferenceImageData, selected: bool) {
    let accent = parse_hex_rgb(&img.accent_hex).map_or(DARK_STUDIO.accent, rgb_to_color32);
    let border = if selected { DARK_STUDIO.accent } else { DARK_STUDIO.border };
    painter.rect_filled(rect, CornerRadius::same(7), DARK_STUDIO.card_bg);
    painter.rect_stroke(rect, CornerRadius::same(7), Stroke::new(if selected { 2.0 } else { 1.0 }, border), StrokeKind::Inside);

    let preview = Rect::from_min_max(
        pos2(rect.left() + 6.0 * z, rect.top() + 6.0 * z),
        pos2(rect.right() - 6.0 * z, (rect.bottom() - 36.0 * z).max(rect.top() + 20.0 * z)),
    );
    painter.rect_filled(preview, CornerRadius::same(4), accent.gamma_multiply(0.55));
    painter.text(
        preview.center(),
        Align2::CENTER_CENTER,
        format!("REF {:.2}:1", img.aspect_ratio),
        FontId::monospace((10.5 * z).clamp(8.0, 13.0)),
        DARK_STUDIO.ink,
    );
    painter.text(
        pos2(rect.left() + 10.0 * z, rect.bottom() - 18.0 * z),
        Align2::LEFT_CENTER,
        truncate(&img.label, 28),
        FontId::proportional((11.0 * z).clamp(8.5, 13.5)),
        DARK_STUDIO.ink,
    );
}

fn draw_palette_chip(painter: &egui::Painter, rect: Rect, z: f32, pal: &PaletteChipData, selected: bool) {
    let border = if selected { DARK_STUDIO.accent } else { DARK_STUDIO.border };
    painter.rect_filled(rect, CornerRadius::same(7), DARK_STUDIO.card_bg);
    painter.rect_stroke(rect, CornerRadius::same(7), Stroke::new(if selected { 2.0 } else { 1.0 }, border), StrokeKind::Inside);

    painter.text(
        pos2(rect.left() + 10.0 * z, rect.top() + 15.0 * z),
        Align2::LEFT_CENTER,
        truncate(&pal.name, 26),
        FontId::proportional((11.0 * z).clamp(8.5, 13.5)),
        DARK_STUDIO.ink,
    );

    let count = pal.colors_hex.len().clamp(1, 8);
    let strip = Rect::from_min_max(
        pos2(rect.left() + 8.0 * z, rect.top() + 28.0 * z),
        pos2(rect.right() - 8.0 * z, (rect.bottom() - 22.0 * z).max(rect.top() + 44.0 * z)),
    );
    let sw = strip.width() / count as f32;
    for (idx, hex) in pal.colors_hex.iter().take(8).enumerate() {
        let sr = Rect::from_min_size(pos2(strip.left() + sw * idx as f32, strip.top()), vec2((sw - 2.0).max(2.0), strip.height()));
        let col = parse_hex_rgb(hex).map_or(DARK_STUDIO.header_bg, rgb_to_color32);
        painter.rect_filled(sr, CornerRadius::same(3), col);
    }
    if !pal.mood_note.is_empty() {
        painter.text(
            pos2(rect.left() + 10.0 * z, rect.bottom() - 10.0 * z),
            Align2::LEFT_CENTER,
            truncate(&pal.mood_note, 34),
            FontId::proportional((9.5 * z).clamp(7.5, 11.5)),
            DARK_STUDIO.muted,
        );
    }
}

fn edit_shot_inspector(ui: &mut egui::Ui, s: &mut ShotCardData) -> bool {
    let mut changed = false;
    ui.label(RichText::new("Shot Number & Title").size(10.5).color(DARK_STUDIO.muted));
    ui.horizontal(|ui| {
        changed |= ui.add(egui::TextEdit::singleline(&mut s.shot_number).desired_width(54.0)).changed();
        changed |= ui.add(egui::TextEdit::singleline(&mut s.title).desired_width(ui.available_width())).changed();
    });
    ui.add_space(4.0);
    ui.label(RichText::new("Scene Heading").size(10.5).color(DARK_STUDIO.muted));
    changed |= ui.add(egui::TextEdit::singleline(&mut s.scene_heading).desired_width(f32::INFINITY)).changed();
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        ui.label(RichText::new("Dur:").size(10.5).color(DARK_STUDIO.muted));
        changed |= ui.add(egui::DragValue::new(&mut s.duration_sec).range(0.1..=600.0).speed(0.1).suffix("s")).changed();
        ui.label(RichText::new("Lens:").size(10.5).color(DARK_STUDIO.muted));
        changed |= ui.add(egui::DragValue::new(&mut s.lens_mm).range(8..=600).speed(1).suffix("mm")).changed();
    });
    ui.add_space(6.0);
    ui.label(RichText::new("Status").size(10.5).color(DARK_STUDIO.muted));
    ui.horizontal_wrapped(|ui| {
        for st in ShotStatus::ALL {
            if pill_button(ui, st.label(), s.status == st, "Set shot production status") {
                s.status = st;
                changed = true;
            }
        }
    });
    ui.add_space(6.0);
    ui.label(RichText::new("Camera Move").size(10.5).color(DARK_STUDIO.muted));
    ui.horizontal_wrapped(|ui| {
        for mv in CameraMove::ALL {
            if pill_button(ui, mv.label(), s.camera_move == mv, "Set camera movement") {
                s.camera_move = mv;
                changed = true;
            }
        }
    });
    ui.add_space(6.0);
    ui.label(RichText::new("Speaker & Dialogue / VO").size(10.5).color(DARK_STUDIO.muted));
    changed |= ui.add(egui::TextEdit::singleline(&mut s.speaker).hint_text("Speaker").desired_width(f32::INFINITY)).changed();
    changed |= ui.add(egui::TextEdit::multiline(&mut s.dialogue_vo).desired_rows(3).desired_width(f32::INFINITY)).changed();
    ui.add_space(4.0);
    ui.label(RichText::new("Action Notes").size(10.5).color(DARK_STUDIO.muted));
    changed |= ui.add(egui::TextEdit::multiline(&mut s.action_notes).desired_rows(2).desired_width(f32::INFINITY)).changed();
    changed
}

fn edit_note_inspector(ui: &mut egui::Ui, n: &mut StickyNoteData) -> bool {
    let mut changed = false;
    ui.label(RichText::new("Note Title").size(10.5).color(DARK_STUDIO.muted));
    changed |= ui.add(egui::TextEdit::singleline(&mut n.title).desired_width(f32::INFINITY)).changed();
    ui.add_space(4.0);
    ui.label(RichText::new("Body").size(10.5).color(DARK_STUDIO.muted));
    changed |= ui.add(egui::TextEdit::multiline(&mut n.body).desired_rows(6).desired_width(f32::INFINITY)).changed();
    changed
}

fn edit_column_inspector(ui: &mut egui::Ui, c: &mut SectionColumnData) -> bool {
    let mut changed = false;
    ui.label(RichText::new("Beat Section Title").size(10.5).color(DARK_STUDIO.muted));
    changed |= ui.add(egui::TextEdit::singleline(&mut c.title).desired_width(f32::INFINITY)).changed();
    ui.add_space(6.0);
    ui.label(RichText::new("Beat Role").size(10.5).color(DARK_STUDIO.muted));
    ui.horizontal_wrapped(|ui| {
        for bk in BeatKind::ALL {
            if pill_button(ui, bk.label(), c.beat_kind == bk, "Assign structural beat role") {
                c.beat_kind = bk;
                c.color_hex = bk.default_hex().to_owned();
                changed = true;
            }
        }
    });
    changed
}

fn edit_reference_inspector(ui: &mut egui::Ui, r: &mut ReferenceImageData) -> bool {
    let mut changed = false;
    ui.label(RichText::new("Reference Label").size(10.5).color(DARK_STUDIO.muted));
    changed |= ui.add(egui::TextEdit::singleline(&mut r.label).desired_width(f32::INFINITY)).changed();
    ui.add_space(4.0);
    ui.label(RichText::new("Asset Path / Ref").size(10.5).color(DARK_STUDIO.muted));
    changed |= ui.add(egui::TextEdit::singleline(&mut r.asset_ref).desired_width(f32::INFINITY)).changed();
    ui.add_space(4.0);
    ui.label(RichText::new("Caption").size(10.5).color(DARK_STUDIO.muted));
    changed |= ui.add(egui::TextEdit::multiline(&mut r.caption).desired_rows(3).desired_width(f32::INFINITY)).changed();
    changed
}

fn edit_palette_inspector(ui: &mut egui::Ui, p: &mut PaletteChipData) -> bool {
    let mut changed = false;
    ui.label(RichText::new("Palette Name").size(10.5).color(DARK_STUDIO.muted));
    changed |= ui.add(egui::TextEdit::singleline(&mut p.name).desired_width(f32::INFINITY)).changed();
    ui.add_space(4.0);
    ui.label(RichText::new("Mood Note").size(10.5).color(DARK_STUDIO.muted));
    changed |= ui.add(egui::TextEdit::multiline(&mut p.mood_note).desired_rows(3).desired_width(f32::INFINITY)).changed();
    changed
}

fn pill_button(ui: &mut egui::Ui, label: &str, active: bool, tooltip: &str) -> bool {
    let bg = if active { DARK_STUDIO.accent_soft } else { DARK_STUDIO.card_bg };
    let border = if active { DARK_STUDIO.accent } else { DARK_STUDIO.border };
    let fg = if active { DARK_STUDIO.ink } else { DARK_STUDIO.muted };
    let btn = egui::Button::new(RichText::new(label).size(11.0).color(fg))
        .fill(bg)
        .stroke(Stroke::new(1.0, border))
        .corner_radius(CornerRadius::same(5));
    ui.add(btn).on_hover_text(tooltip).clicked()
}

fn primary_button(ui: &mut egui::Ui, label: &str, tooltip: &str) -> bool {
    let btn = egui::Button::new(RichText::new(label).size(11.0).color(Color32::from_rgb(0xF5, 0xF7, 0xFA)).strong())
        .fill(DARK_STUDIO.accent)
        .stroke(Stroke::new(1.0, Color32::from_rgb(0x6C, 0x9F, 0xDF)))
        .corner_radius(CornerRadius::same(5));
    ui.add(btn).on_hover_text(tooltip).clicked()
}

fn rgb_to_color32(rgb: [u8; 3]) -> Color32 {
    Color32::from_rgb(rgb[0], rgb[1], rgb[2])
}

fn truncate(s: &str, max_chars: usize) -> String {
    if s.chars().count() <= max_chars {
        return s.to_owned();
    }
    let head: String = s.chars().take(max_chars.saturating_sub(1)).collect();
    format!("{head}…")
}
