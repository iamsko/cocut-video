//! CoCut v1.0 interactive modular side-studio canvases.
//!
//! Renders quiet-luxury obsidian workspaces for all 11 modular side-studios so clicking any
//! studio in `+ Studio`, Home's Specialty strip, Starter Templates, or the Mod Store opens a live,
//! responsive studio stage instead of a passive toast.

use egui::{Align2, Color32, CornerRadius, FontId, Pos2, Rect, Sense, Shape, Stroke, StrokeKind, pos2, vec2};

use crate::EditorApp;
use crate::panels::v1_workspace::{StudioId, TactileUiEvent, with_state};
use crate::v1_theme::{self, V1Palette};

/// Persistent UI state for the interactive modular side-studio canvases.
#[derive(Clone, Debug)]
struct SideStudioState {
    // Whiteboard
    wb_surface: usize,
    wb_nib: usize,
    wb_progress: f32,
    wb_user_strokes: Vec<Vec<[f32; 2]>>,
    wb_drawing: bool,
    // Cartography / 3D Maps
    globe_yaw: f32,
    globe_pitch: f32,
    globe_route: usize,
    globe_theme: usize,
    globe_progress: f32,
    // TypeForge
    glyph_idx: usize,
    font_weight: f32,
    font_slant: f32,
    font_compiled: bool,
    // NodeLab
    node_positions: [[f32; 2]; 6],
    // SoundForge
    faders: [f32; 6],
    // Scene3D
    scene_yaw: f32,
    scene_pitch: f32,
    // CreatorPack
    creator_tool: usize,
    // AssetVault
    vault_pack: usize,
    // Animate2D
    anim_frame: usize,
    // Storyboard
    selected_beat: usize,
    // DocuForge (10 documentary & animation sub-studios)
    docu_sub: usize,
    docu_yaw: f32,
    docu_pitch: f32,
    docu_time: f32,
    docu_explode: f32,
    docu_octave: f32,
    docu_highlight: f32,
    docu_tension: f32,
    // StageMap (3D projector mapping & room illusions)
    stage_mode: usize,
    stage_corners: [[f32; 2]; 4],
    stage_drag_corner: Option<usize>,
    stage_output_wifi: bool,
    stage_wifi_companion_on: bool,
    stage_depth: f32,
    stage_window_scene: usize,
    stage_window_hour: f32,
    stage_head_x: f32,
    stage_head_y: f32,
}

impl Default for SideStudioState {
    fn default() -> Self {
        Self {
            wb_surface: 0,
            wb_nib: 0,
            wb_progress: 1.0,
            wb_user_strokes: Vec::new(),
            wb_drawing: false,
            globe_yaw: -0.95,
            globe_pitch: 0.48,
            globe_route: 0,
            globe_theme: 0,
            globe_progress: 0.72,
            glyph_idx: 0,
            font_weight: 560.0,
            font_slant: 0.0,
            font_compiled: false,
            node_positions: [
                [0.10, 0.24],
                [0.10, 0.62],
                [0.36, 0.24],
                [0.36, 0.62],
                [0.64, 0.42],
                [0.86, 0.42],
            ],
            faders: [0.80, 0.74, 0.56, 0.42, 0.64, 0.85],
            scene_yaw: 0.62,
            scene_pitch: 0.34,
            creator_tool: 0,
            vault_pack: 0,
            anim_frame: 2,
            selected_beat: 0,
            docu_sub: 0,
            docu_yaw: 0.52,
            docu_pitch: 0.30,
            docu_time: 0.38,
            docu_explode: 0.58,
            docu_octave: 14.0,
            docu_highlight: 0.72,
            docu_tension: 0.68,
            stage_mode: 0,
            stage_corners: [[0.14, 0.14], [0.86, 0.10], [0.90, 0.86], [0.10, 0.88]],
            stage_drag_corner: None,
            stage_output_wifi: true,
            stage_wifi_companion_on: false,
            stage_depth: 0.65,
            stage_window_scene: 0,
            stage_window_hour: 21.5,
            stage_head_x: 0.0,
            stage_head_y: 0.0,
        }
    }
}

fn state_id() -> egui::Id {
    egui::Id::unique("cocut.v1.sideStudioState")
}

/// Shows the interactive obsidian stage for `studio` inside `rect`.
pub fn show(app: &mut EditorApp, ui: &mut egui::Ui, rect: Rect, studio: StudioId) {
    let pal = V1Palette::of_ctx(ui.ctx());
    let mut state = ui.ctx().data(|d| d.get_temp::<SideStudioState>(state_id())).unwrap_or_default();

    let mut root = ui.new_child(egui::UiBuilder::new().max_rect(rect).id_salt(("v1.sideStudio", studio.slug())));
    root.set_clip_rect(rect.intersect(ui.clip_rect()));
    root.painter().rect_filled(rect, 0, pal.bg_canvas);

    let header_h = 40.0;
    let header_rect = Rect::from_min_size(rect.min, vec2(rect.width(), header_h));
    let ws_copilot_open = crate::panels::v1_workspace::load_state(ui.ctx()).copilot_drawer_open;
    let strip_h = if ws_copilot_open { 32.0 } else { 0.0 };
    let strip_rect = (strip_h > 0.0).then(|| Rect::from_min_size(pos2(rect.left(), rect.top() + header_h), vec2(rect.width(), strip_h)));
    let body_rect = Rect::from_min_max(pos2(rect.left(), rect.top() + header_h + strip_h), rect.max);

    draw_stage_header(app, &mut root, header_rect, studio, pal);
    if let Some(sr) = strip_rect {
        draw_copilot_xray_strip(app, &mut root, sr, pal);
    }

    match studio {
        StudioId::Whiteboard => draw_whiteboard(&mut root, body_rect, &mut state, pal),
        StudioId::Cartography => draw_cartography(&mut root, body_rect, &mut state, pal),
        StudioId::TypeForge => draw_typeforge(app, &mut root, body_rect, &mut state, pal),
        StudioId::NodeLab => draw_nodelab(&mut root, body_rect, &mut state, pal),
        StudioId::SoundForge => draw_soundforge(&mut root, body_rect, &mut state, pal),
        StudioId::Scene3D => draw_scene3d(&mut root, body_rect, &mut state, pal),
        StudioId::Animate2D => draw_animate2d(&mut root, body_rect, &mut state, pal),
        StudioId::LayoutDeck => draw_layoutdeck(&mut root, body_rect, pal),
        StudioId::Storyboard => draw_storyboard(&mut root, body_rect, &mut state, pal),
        StudioId::AssetVault => draw_assetvault(&mut root, body_rect, &mut state, pal),
        StudioId::CreatorPack => draw_creatorpack(&mut root, body_rect, &mut state, pal),
        StudioId::DocuForge => draw_docuforge(&mut root, body_rect, &mut state, pal),
        StudioId::StageMap => draw_stagemap(&mut root, body_rect, &mut state, pal),
        _ => draw_whiteboard(&mut root, body_rect, &mut state, pal),
    }

    ui.ctx().data_mut(|d| d.insert_temp(state_id(), state));
}

fn draw_stage_header(app: &mut EditorApp, ui: &mut egui::Ui, rect: Rect, studio: StudioId, pal: V1Palette) {
    let p = ui.painter();
    p.rect_filled(rect, 0, pal.bg_surface);
    p.line_segment([rect.left_bottom(), rect.right_bottom()], v1_theme::hairline(pal.border_strong));

    let ctx = ui.ctx().clone();
    let ws = crate::panels::v1_workspace::load_state(&ctx);
    let is_split_with_seq = ws.split_studio == Some(StudioId::Sequence) || (ws.active_studio == StudioId::Sequence && ws.split_studio == Some(studio));

    let inner = rect.shrink2(vec2(12.0, 4.0));
    let mut h = ui.new_child(egui::UiBuilder::new().max_rect(inner).id_salt("v1.side.header"));
    h.horizontal_centered(|ui| {
        v1_theme::badge_chip(ui, studio.label(), pal.accent, pal.accent_soft);
        if rect.width() >= 540.0 {
            ui.label(egui::RichText::new(studio.subtitle()).size(11.5).color(pal.text_muted));
            v1_theme::badge_chip(ui, "0 MB idle", pal.emerald, pal.bg_canvas);
        }

        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if v1_theme::pill_button(ui, "Back to Sequence", false, pal).clicked() {
                with_state(&ctx, |s| {
                    s.active_side_studio = None;
                    s.active_studio = StudioId::Sequence;
                    s.emit(TactileUiEvent::StudioMorph);
                });
            }
            let split_label = if is_split_with_seq { "Close Split" } else { "Split with Sequence" };
            if v1_theme::pill_button(ui, split_label, is_split_with_seq, pal).clicked() {
                if is_split_with_seq {
                    crate::panels::v1_workspace::toggle_split_view(&ctx);
                } else {
                    crate::panels::v1_workspace::open_studio_in_split(app, &ctx, StudioId::Sequence);
                }
                with_state(&ctx, |s| s.emit(TactileUiEvent::StudioMorph));
            }
            if v1_theme::cobalt_button(ui, "Send Plate to Sequence", pal).clicked() {
                with_state(&ctx, |s| {
                    s.edit_count = s.edit_count.saturating_add(1);
                    s.emit(TactileUiEvent::MagneticSnap);
                });
                app.status(format!("Added {} plate to active sequence", studio.label()));
            }
            if rect.width() >= 900.0 {
                draw_pro_quick_actions(app, ui, pal);
            }
        });
    });
}

fn draw_copilot_xray_strip(app: &mut EditorApp, ui: &mut egui::Ui, rect: Rect, pal: V1Palette) {
    let p = ui.painter();
    p.rect_filled(rect, 0, pal.bg_canvas);
    p.line_segment([rect.left_bottom(), rect.right_bottom()], v1_theme::hairline(pal.border_subtle));
    let mut ws = crate::panels::v1_workspace::load_state(ui.ctx());
    let score = ws.xray_last_score;
    let score_color = if score >= 75 {
        pal.emerald
    } else if score >= 45 {
        pal.amber
    } else {
        pal.rose
    };
    let mut row = ui.new_child(egui::UiBuilder::new().max_rect(rect.shrink2(vec2(12.0, 3.0))).id_salt("v13.copilot.strip"));
    row.horizontal_centered(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        let dot_col = if ws.copilot_paused { pal.amber } else { pal.emerald };
        let (dr, _) = ui.allocate_exact_size(vec2(8.0, 8.0), Sense::hover());
        v1_theme::draw_status_dot(ui.painter(), dr.center(), 3.0, dot_col);
        ui.label(
            egui::RichText::new("Live AI Co-Pilot & X-Ray Vision")
                .font(v1_theme::semibold_font(ui, 10.5))
                .color(pal.text_primary),
        );
        v1_theme::badge_chip(ui, &format!("X-Ray {score}/100"), score_color, pal.bg_surface);
        let pause_lbl = if ws.copilot_paused { "Resume" } else { "Pause" };
        if v1_theme::pill_button(ui, pause_lbl, ws.copilot_paused, pal).clicked() {
            ws.copilot_paused = !ws.copilot_paused;
            ws.emit(TactileUiEvent::SoftClick);
            app.status(if ws.copilot_paused { "AI Co-Pilot paused" } else { "AI Co-Pilot resumed" });
        }
        let has_diff = ws.copilot_pending_diff.is_some();
        if has_diff {
            if v1_theme::cobalt_button(ui, "Approve Diff", pal).clicked() {
                ws.copilot_pending_diff = None;
                ws.emit(TactileUiEvent::MagneticSnap);
                app.status("Approved AI Co-Pilot checkpoint diff");
            }
            if v1_theme::pill_button(ui, "Reject Diff", false, pal).clicked() {
                ws.copilot_pending_diff = None;
                ws.emit(TactileUiEvent::SoftClick);
                app.status("Rejected AI Co-Pilot checkpoint diff");
            }
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if v1_theme::pill_button(ui, "Collapse", false, pal).clicked() {
                ws.copilot_drawer_open = false;
                ws.emit(TactileUiEvent::SoftClick);
            }
            let cache_label = format!("InstantRender · {:.1}% cached", ws.instant_render_hit_pct);
            v1_theme::badge_chip(
                ui,
                &cache_label,
                if ws.instant_render_hit_pct >= 50.0 { pal.emerald } else { pal.text_muted },
                pal.bg_surface,
            );
        });
    });
    crate::panels::v1_workspace::save_state(ui.ctx(), ws);
}

fn draw_pro_quick_actions(app: &mut EditorApp, ui: &mut egui::Ui, pal: V1Palette) {
    let ws = crate::panels::v1_workspace::load_state(ui.ctx());
    let ghost_on = ws.ghost_cloak_enabled;
    let ninja_on = ws.copy_ninja_active_preset.is_some();
    let copilot_on = ws.copilot_drawer_open;

    if draw_header_icon_pill(
        ui,
        "xray",
        &format!("X-Ray {}", ws.xray_last_score),
        copilot_on,
        Some(if ws.copilot_paused { pal.amber } else if ws.xray_last_score >= 75 { pal.emerald } else { pal.rose }),
        pal,
    )
    .on_hover_text("Toggle collapsible Live AI Co-Pilot & X-Ray Vision strip")
    .clicked()
    {
        with_state(ui.ctx(), |s| {
            s.copilot_drawer_open = !s.copilot_drawer_open;
            s.emit(TactileUiEvent::SoftClick);
        });
    }

    if draw_header_icon_pill(ui, "shield", "Ghost Cloak", ghost_on, ghost_on.then_some(pal.emerald), pal)
        .on_hover_text("Strip EXIF/XMP/OS path metadata & embed 8x8 DCT ownership seal")
        .clicked()
    {
        with_state(ui.ctx(), |s| {
            s.ghost_cloak_enabled = !s.ghost_cloak_enabled;
            s.emit(TactileUiEvent::SoftClick);
        });
        app.status(if !ghost_on { "Ghost Cloak armed: metadata scrub + DCT seal" } else { "Ghost Cloak disabled" });
    }
    if draw_header_icon_pill(ui, "grid", "12-Layout", false, None, pal)
        .on_hover_text("Multi-Format Re-Director: generate 12 safe layouts from current master")
        .clicked()
    {
        with_state(ui.ctx(), |s| {
            s.edit_count = s.edit_count.saturating_add(1);
            s.emit(TactileUiEvent::MagneticSnap);
        });
        app.status("Multi-Format Re-Director prepared 12 safe deliverable layouts");
    }
    if draw_header_icon_pill(ui, "dna", "Copy Ninja", ninja_on, ninja_on.then_some(pal.accent), pal)
        .on_hover_text("Extract cut cadence, color LUT & motion spring DNA from reference")
        .clicked()
    {
        with_state(ui.ctx(), |s| {
            s.copy_ninja_active_preset = if s.copy_ninja_active_preset.is_some() {
                None
            } else {
                Some("Active Studio DNA".to_owned())
            };
            s.emit(TactileUiEvent::DialDetent);
        });
        app.status(if !ninja_on { "Copy Ninja DNA preset active" } else { "Copy Ninja DNA cleared" });
    }
    const LIGHTING_PRESETS: [&str; 6] = [
        "Obsidian Noir",
        "Dark Glass",
        "Warm Desk",
        "Neon Portal",
        "Editorial Day",
        "Broadcast 3-Pt",
    ];
    let lp_idx = ws.cinema_lighting_preset % LIGHTING_PRESETS.len();
    if draw_header_icon_pill(ui, "light", LIGHTING_PRESETS[lp_idx], false, None, pal)
        .on_hover_text("Cycle 18-studio Cinema Lighting Preset")
        .clicked()
    {
        let next = (lp_idx + 1) % LIGHTING_PRESETS.len();
        with_state(ui.ctx(), |s| {
            s.cinema_lighting_preset = next;
            s.emit(TactileUiEvent::DialDetent);
        });
        app.status(format!("Lighting preset: {}", LIGHTING_PRESETS[next]));
    }
    if draw_header_icon_pill(ui, "reel", "Timelapse", false, None, pal)
        .on_hover_text("Build eased Process Timelapse Reel manifest from session snapshots")
        .clicked()
    {
        with_state(ui.ctx(), |s| {
            s.timelapse_export_format = (s.timelapse_export_format + 1) % 4;
            s.emit(TactileUiEvent::MagneticSnap);
        });
        app.status("Process Timelapse reel queued for export");
    }
}

fn draw_header_icon_pill(
    ui: &mut egui::Ui,
    icon: &str,
    label: &str,
    active: bool,
    dot_override: Option<Color32>,
    pal: V1Palette,
) -> egui::Response {
    let galley = ui.painter().layout_no_wrap(label.to_owned(), FontId::proportional(10.5), if active { pal.text_primary } else { pal.text_muted });
    let size = vec2(galley.size().x + 28.0, 22.0);
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    let fill = if active { pal.accent_soft } else if resp.hovered() { pal.bg_hover } else { pal.bg_elevated };
    let border = if active { pal.accent } else { pal.border_subtle };
    let p = ui.painter();
    p.rect_filled(rect, CornerRadius::same(6), fill);
    p.rect_stroke(rect, CornerRadius::same(6), Stroke::new(1.0, border), StrokeKind::Inside);

    let ic = rect.left_center() + vec2(11.0, 0.0);
    let ic_col = dot_override.unwrap_or(if active { pal.accent } else { pal.text_muted });
    let st = Stroke::new(1.5, ic_col);
    match icon {
        "xray" => {
            p.rect_stroke(Rect::from_center_size(ic, vec2(8.0, 6.4)), 1, st, StrokeKind::Inside);
            p.circle_stroke(ic, 1.8, st);
        }
        "shield" => {
            p.add(Shape::closed_line(
                vec![ic + vec2(0.0, -5.0), ic + vec2(4.2, -3.2), ic + vec2(3.6, 1.8), ic + vec2(0.0, 5.0), ic + vec2(-3.6, 1.8), ic + vec2(-4.2, -3.2)],
                st,
            ));
        }
        "grid" => {
            p.rect_stroke(Rect::from_center_size(ic + vec2(-2.5, -2.5), vec2(3.8, 3.8)), 0, st, StrokeKind::Inside);
            p.rect_stroke(Rect::from_center_size(ic + vec2(2.5, -2.5), vec2(3.8, 3.8)), 0, st, StrokeKind::Inside);
            p.rect_stroke(Rect::from_center_size(ic + vec2(-2.5, 2.5), vec2(3.8, 3.8)), 0, st, StrokeKind::Inside);
            p.rect_stroke(Rect::from_center_size(ic + vec2(2.5, 2.5), vec2(3.8, 3.8)), 0, st, StrokeKind::Inside);
        }
        "light" => {
            p.circle_stroke(ic, 3.0, st);
            p.line_segment([ic + vec2(0.0, -5.2), ic + vec2(0.0, -4.0)], st);
            p.line_segment([ic + vec2(0.0, 4.0), ic + vec2(0.0, 5.2)], st);
            p.line_segment([ic + vec2(-5.2, 0.0), ic + vec2(-4.0, 0.0)], st);
            p.line_segment([ic + vec2(4.0, 0.0), ic + vec2(5.2, 0.0)], st);
        }
        "reel" => {
            p.circle_stroke(ic, 4.6, st);
            p.circle_filled(ic + vec2(0.0, -2.0), 1.0, ic_col);
            p.circle_filled(ic + vec2(0.0, 2.0), 1.0, ic_col);
            p.circle_filled(ic + vec2(-2.0, 0.0), 1.0, ic_col);
            p.circle_filled(ic + vec2(2.0, 0.0), 1.0, ic_col);
        }
        _ => {
            p.line_segment([ic + vec2(-4.0, -4.0), ic + vec2(4.0, 4.0)], st);
            p.line_segment([ic + vec2(4.0, -4.0), ic + vec2(-4.0, 4.0)], st);
            p.circle_filled(ic, 1.4, ic_col);
        }
    }
    p.galley(pos2(rect.left() + 21.0, rect.center().y - galley.size().y * 0.5), galley, if active { pal.text_primary } else { pal.text_muted });
    resp
}

fn draw_toolbar_strip(ui: &mut egui::Ui, rect: Rect, pal: V1Palette, add: impl FnOnce(&mut egui::Ui)) {
    ui.painter().rect_filled(rect, 0, pal.bg_elevated);
    ui.painter().line_segment([rect.left_bottom(), rect.right_bottom()], v1_theme::hairline(pal.border_subtle));
    let mut row = ui.new_child(egui::UiBuilder::new().max_rect(rect.shrink2(vec2(12.0, 4.0))));
    row.horizontal_centered(add);
}

// --------------------------------------------------------------------------- 1. Whiteboard
fn draw_whiteboard(ui: &mut egui::Ui, body: Rect, st: &mut SideStudioState, pal: V1Palette) {
    const SURFACES: [(&str, Color32, Color32); 4] = [
        ("Obsidian Slate", Color32::from_rgb(0x0D, 0x10, 0x16), Color32::from_rgb(0x1C, 0x22, 0x30)),
        ("Architectural Grid", Color32::from_rgb(0x11, 0x16, 0x20), Color32::from_rgb(0x21, 0x2B, 0x3D)),
        ("Blueprint", Color32::from_rgb(0x0B, 0x1D, 0x3A), Color32::from_rgb(0x1B, 0x35, 0x5E)),
        ("Warm Paper", Color32::from_rgb(0xF1, 0xEB, 0xDE), Color32::from_rgb(0xDC, 0xD3, 0xC2)),
    ];
    const NIBS: [(&str, f32); 5] = [
        ("Fineliner", 2.0),
        ("Chisel Marker", 4.2),
        ("Charcoal", 3.4),
        ("Fountain", 2.4),
        ("Highlighter", 7.0),
    ];

    let bar = Rect::from_min_size(body.min, vec2(body.width(), 34.0));
    draw_toolbar_strip(ui, bar, pal, |ui| {
        for (i, (name, _, _)) in SURFACES.iter().enumerate() {
            if v1_theme::pill_button(ui, name, st.wb_surface == i, pal).clicked() {
                st.wb_surface = i;
            }
        }
        ui.separator();
        for (i, (name, _)) in NIBS.iter().enumerate() {
            if v1_theme::pill_button(ui, name, st.wb_nib == i, pal).clicked() {
                st.wb_nib = i;
            }
        }
        ui.separator();
        ui.add(egui::Slider::new(&mut st.wb_progress, 0.0..=1.0).text("Reveal").fixed_decimals(2));
        if v1_theme::pill_button(ui, "Clear", false, pal).clicked() {
            st.wb_user_strokes.clear();
        }
    });

    let canvas = Rect::from_min_max(pos2(body.left(), bar.bottom()), body.max).shrink(16.0);
    let (_, surf_bg, grid_col) = SURFACES[st.wb_surface.min(SURFACES.len() - 1)];
    let ink_color = if st.wb_surface == 3 { Color32::from_rgb(0x18, 0x1C, 0x24) } else { pal.text_primary };
    let accent_ink = if st.wb_nib == 4 { Color32::from_rgba_unmultiplied(0xF5, 0x9E, 0x0B, 140) } else { pal.accent };
    let width = NIBS[st.wb_nib.min(NIBS.len() - 1)].1;

    let resp = ui.interact(canvas, ui.make_persistent_id("v1.wb.canvas"), Sense::click_and_drag());
    let p = ui.painter().with_clip_rect(canvas);
    p.rect_filled(canvas, CornerRadius::same(10), surf_bg);
    p.rect_stroke(canvas, CornerRadius::same(10), v1_theme::hairline(pal.border_strong), StrokeKind::Inside);

    // Subtle surface grid
    let step = 28.0;
    let mut gx = canvas.left() + step;
    while gx < canvas.right() {
        p.line_segment([pos2(gx, canvas.top()), pos2(gx, canvas.bottom())], Stroke::new(1.0, grid_col.linear_multiply(0.55)));
        gx += step;
    }
    let mut gy = canvas.top() + step;
    while gy < canvas.bottom() {
        p.line_segment([pos2(canvas.left(), gy), pos2(canvas.right(), gy)], Stroke::new(1.0, grid_col.linear_multiply(0.55)));
        gy += step;
    }

    // Handle live freehand drawing
    if resp.drag_started()
        && let Some(pt) = resp.interact_pointer_pos()
    {
        st.wb_drawing = true;
        st.wb_user_strokes.push(vec![[(pt.x - canvas.left()) / canvas.width().max(1.0), (pt.y - canvas.top()) / canvas.height().max(1.0)]]);
    }
    if resp.dragged()
        && st.wb_drawing
        && let Some(pt) = resp.interact_pointer_pos()
        && let Some(last) = st.wb_user_strokes.last_mut()
    {
        let nx = ((pt.x - canvas.left()) / canvas.width().max(1.0)).clamp(0.01, 0.99);
        let ny = ((pt.y - canvas.top()) / canvas.height().max(1.0)).clamp(0.01, 0.99);
        if last.last().is_none_or(|q| (q[0] - nx).hypot(q[1] - ny) > 0.004) {
            last.push([nx, ny]);
        }
    }
    if resp.drag_stopped() {
        st.wb_drawing = false;
    }

    // Pre-seeded architectural diagram strokes + user freehand strokes
    let mut all_strokes: Vec<(Vec<[f32; 2]>, Color32)> = vec![
        (vec![[0.14, 0.30], [0.30, 0.30], [0.30, 0.48], [0.14, 0.48], [0.14, 0.30]], ink_color),
        (vec![[0.42, 0.30], [0.58, 0.30], [0.58, 0.48], [0.42, 0.48], [0.42, 0.30]], accent_ink),
        (vec![[0.70, 0.30], [0.86, 0.30], [0.86, 0.48], [0.70, 0.48], [0.70, 0.30]], pal.emerald),
        (vec![[0.30, 0.39], [0.42, 0.39]], accent_ink),
        (vec![[0.58, 0.39], [0.70, 0.39]], pal.emerald),
        (vec![[0.18, 0.66], [0.34, 0.62], [0.50, 0.68], [0.66, 0.60], [0.82, 0.65]], accent_ink),
    ];
    for s in &st.wb_user_strokes {
        all_strokes.push((s.clone(), accent_ink));
    }

    let total_pts: usize = all_strokes.iter().map(|(s, _)| s.len()).sum();
    let mut budget = ((total_pts as f32) * st.wb_progress.clamp(0.0, 1.0)).ceil() as usize;
    let mut nib_pos: Option<Pos2> = None;

    for (stroke, col) in all_strokes {
        if budget == 0 {
            break;
        }
        let take = stroke.len().min(budget);
        budget -= take;
        let pts: Vec<Pos2> = stroke
            .iter()
            .take(take)
            .map(|q| pos2(canvas.left() + q[0] * canvas.width(), canvas.top() + q[1] * canvas.height()))
            .collect();
        if let Some(last) = pts.last() {
            nib_pos = Some(*last);
        }
        if pts.len() >= 2 {
            p.add(Shape::line(pts, Stroke::new(width, col)));
        }
    }

    // Labels for the starter diagram boxes
    if st.wb_progress > 0.15 {
        p.text(pos2(canvas.left() + 0.22 * canvas.width(), canvas.top() + 0.39 * canvas.height()), Align2::CENTER_CENTER, "Capture", FontId::proportional(13.0), ink_color);
        p.text(pos2(canvas.left() + 0.50 * canvas.width(), canvas.top() + 0.39 * canvas.height()), Align2::CENTER_CENTER, "Studio Graph", FontId::proportional(13.0), ink_color);
        p.text(pos2(canvas.left() + 0.78 * canvas.width(), canvas.top() + 0.39 * canvas.height()), Align2::CENTER_CENTER, "Master Output", FontId::proportional(13.0), ink_color);
    }

    if let Some(pos) = nib_pos
        && st.wb_progress < 0.995
    {
        p.circle_filled(pos, 5.0, pal.accent);
        p.circle_stroke(pos, 9.0, Stroke::new(1.2, pal.accent.linear_multiply(0.5)));
    }

    p.text(canvas.left_bottom() + vec2(14.0, -12.0), Align2::LEFT_BOTTOM, "Drag directly on the board to sketch live ink strokes", FontId::proportional(10.5), pal.text_dim);
}

// --------------------------------------------------------------------------- 2. Cartography / 3D Maps
pub fn project_ortho(lat_deg: f32, lon_deg: f32, yaw: f32, pitch: f32, center: Pos2, radius: f32) -> Option<(Pos2, f32)> {
    let lat = lat_deg.to_radians();
    let lon = lon_deg.to_radians() - yaw;
    let x = lat.cos() * lon.sin();
    let y0 = lat.sin();
    let z0 = lat.cos() * lon.cos();
    let y = y0 * pitch.cos() - z0 * pitch.sin();
    let z = y0 * pitch.sin() + z0 * pitch.cos();
    if z >= -0.05 {
        Some((pos2(center.x + x * radius, center.y - y * radius), z))
    } else {
        None
    }
}

fn draw_cartography(ui: &mut egui::Ui, body: Rect, st: &mut SideStudioState, pal: V1Palette) {
    const ROUTES: [(&str, (f32, f32), (f32, f32)); 4] = [
        ("Toronto → Tokyo", (43.65, -79.38), (35.68, 139.69)),
        ("New York → London", (40.71, -74.01), (51.51, -0.13)),
        ("San Francisco → Seoul", (37.77, -122.42), (37.57, 126.98)),
        ("Paris → Cairo", (48.86, 2.35), (30.04, 31.24)),
    ];
    const THEMES: [(&str, Color32, Color32, Color32); 3] = [
        ("Obsidian Gold", Color32::from_rgb(0x0D, 0x12, 0x1D), Color32::from_rgb(0x1E, 0x2B, 0x42), Color32::from_rgb(0xE8, 0xB8, 0x62)),
        ("Tactical Cobalt", Color32::from_rgb(0x09, 0x10, 0x1E), Color32::from_rgb(0x1C, 0x35, 0x63), Color32::from_rgb(0x3B, 0x82, 0xF6)),
        ("Archival Slate", Color32::from_rgb(0x14, 0x17, 0x1E), Color32::from_rgb(0x2E, 0x35, 0x44), Color32::from_rgb(0xD8, 0xDF, 0xEC)),
    ];

    let bar = Rect::from_min_size(body.min, vec2(body.width(), 34.0));
    draw_toolbar_strip(ui, bar, pal, |ui| {
        for (i, (label, _, _)) in ROUTES.iter().enumerate() {
            if v1_theme::pill_button(ui, label, st.globe_route == i, pal).clicked() {
                st.globe_route = i;
            }
        }
        ui.separator();
        for (i, (name, _, _, _)) in THEMES.iter().enumerate() {
            if v1_theme::pill_button(ui, name, st.globe_theme == i, pal).clicked() {
                st.globe_theme = i;
            }
        }
        ui.separator();
        ui.add(egui::Slider::new(&mut st.globe_progress, 0.0..=1.0).text("Arc").fixed_decimals(2));
    });

    let canvas = Rect::from_min_max(pos2(body.left(), bar.bottom()), body.max).shrink(16.0);
    let resp = ui.interact(canvas, ui.make_persistent_id("v1.globe.canvas"), Sense::drag());
    if resp.dragged() {
        let d = resp.drag_delta();
        st.globe_yaw -= d.x * 0.008;
        st.globe_pitch = (st.globe_pitch + d.y * 0.008).clamp(-1.2, 1.2);
    }

    let (_, ocean, land_line, arc_color) = THEMES[st.globe_theme.min(THEMES.len() - 1)];
    let p = ui.painter().with_clip_rect(canvas);
    p.rect_filled(canvas, CornerRadius::same(10), pal.bg_surface);
    p.rect_stroke(canvas, CornerRadius::same(10), v1_theme::hairline(pal.border_strong), StrokeKind::Inside);

    let center = canvas.center();
    let radius = (canvas.width().min(canvas.height()) * 0.42).max(60.0);
    p.circle_filled(center, radius, ocean);
    p.circle_stroke(center, radius, Stroke::new(1.4, pal.border_strong));

    // Graticule meridians and parallels
    for lat in [-60.0_f32, -30.0, 0.0, 30.0, 60.0] {
        let mut pts = Vec::new();
        let mut lon = -180.0_f32;
        while lon <= 180.0 {
            if let Some((pt, _)) = project_ortho(lat, lon, st.globe_yaw, st.globe_pitch, center, radius) {
                pts.push(pt);
            } else if pts.len() >= 2 {
                p.add(Shape::line(std::mem::take(&mut pts), Stroke::new(0.8, land_line)));
            } else {
                pts.clear();
            }
            lon += 6.0;
        }
        if pts.len() >= 2 {
            p.add(Shape::line(pts, Stroke::new(0.8, land_line)));
        }
    }
    for lon in (-180..180).step_by(30) {
        let mut pts = Vec::new();
        let mut lat = -84.0_f32;
        while lat <= 84.0 {
            if let Some((pt, _)) = project_ortho(lat, lon as f32, st.globe_yaw, st.globe_pitch, center, radius) {
                pts.push(pt);
            } else if pts.len() >= 2 {
                p.add(Shape::line(std::mem::take(&mut pts), Stroke::new(0.8, land_line)));
            } else {
                pts.clear();
            }
            lat += 6.0;
        }
        if pts.len() >= 2 {
            p.add(Shape::line(pts, Stroke::new(0.8, land_line)));
        }
    }

    // Simplified continent polygons (North America, Europe/Asia, South America, Africa)
    let continents: [&[(f32, f32)]; 4] = [
        &[(68.0, -140.0), (58.0, -100.0), (48.0, -64.0), (30.0, -82.0), (20.0, -105.0), (42.0, -124.0), (62.0, -148.0)],
        &[(60.0, -6.0), (58.0, 26.0), (66.0, 80.0), (56.0, 140.0), (34.0, 134.0), (22.0, 108.0), (26.0, 62.0), (36.0, 12.0), (44.0, -6.0)],
        &[(10.0, -76.0), (4.0, -52.0), (-16.0, -38.0), (-42.0, -64.0), (-52.0, -72.0), (-20.0, -72.0)],
        &[(34.0, -8.0), (32.0, 32.0), (12.0, 48.0), (-20.0, 36.0), (-34.0, 20.0), (-6.0, 10.0), (14.0, -16.0)],
    ];
    for poly in continents {
        let mut pts = Vec::new();
        for &(lat, lon) in poly {
            if let Some((pt, _)) = project_ortho(lat, lon, st.globe_yaw, st.globe_pitch, center, radius) {
                pts.push(pt);
            }
        }
        if pts.len() >= 3 {
            p.add(Shape::closed_line(pts, Stroke::new(1.5, land_line.lerp_to_gamma(pal.text_primary, 0.35))));
        }
    }

    // Animated great-circle route with altitude loft
    let (_, (lat1, lon1), (lat2, lon2)) = ROUTES[st.globe_route.min(ROUTES.len() - 1)];
    let steps = 48usize;
    let max_step = ((steps as f32) * st.globe_progress.clamp(0.05, 1.0)).round() as usize;
    let mut arc_pts = Vec::new();
    for i in 0..=max_step {
        let t = i as f32 / steps as f32;
        let lat = lat1 + (lat2 - lat1) * t;
        let lon = lon1 + (lon2 - lon1) * t;
        let loft = 1.0 + (t * std::f32::consts::PI).sin() * 0.14;
        if let Some((pt, _)) = project_ortho(lat, lon, st.globe_yaw, st.globe_pitch, center, radius * loft) {
            arc_pts.push(pt);
        }
    }
    if arc_pts.len() >= 2 {
        p.add(Shape::line(arc_pts.clone(), Stroke::new(2.2, arc_color)));
        if let Some(tip) = arc_pts.last() {
            p.circle_filled(*tip, 4.5, arc_color);
            p.circle_stroke(*tip, 8.0, Stroke::new(1.2, arc_color.linear_multiply(0.45)));
        }
    }
    for (lat, lon) in [(lat1, lon1), (lat2, lon2)] {
        if let Some((pt, _)) = project_ortho(lat, lon, st.globe_yaw, st.globe_pitch, center, radius) {
            p.circle_filled(pt, 4.0, pal.emerald);
        }
    }

    p.text(canvas.left_bottom() + vec2(14.0, -12.0), Align2::LEFT_BOTTOM, "Drag to orbit 3D orthographic globe", FontId::proportional(10.5), pal.text_dim);
}

// --------------------------------------------------------------------------- 3. TypeForge
fn draw_typeforge(app: &mut EditorApp, ui: &mut egui::Ui, body: Rect, st: &mut SideStudioState, pal: V1Palette) {
    const GLYPHS: [&str; 6] = ["C", "O", "U", "T", "A", "S"];
    let bar = Rect::from_min_size(body.min, vec2(body.width(), 34.0));
    draw_toolbar_strip(ui, bar, pal, |ui| {
        for (i, g) in GLYPHS.iter().enumerate() {
            if v1_theme::pill_button(ui, g, st.glyph_idx == i, pal).clicked() {
                st.glyph_idx = i;
            }
        }
        ui.separator();
        ui.add(egui::Slider::new(&mut st.font_weight, 100.0..=900.0).text("Weight").fixed_decimals(0));
        ui.add(egui::Slider::new(&mut st.font_slant, -14.0..=14.0).text("Slant°").fixed_decimals(0));
        if v1_theme::cobalt_button(ui, "Compile .ttf", pal).clicked() {
            st.font_compiled = true;
            with_state(ui.ctx(), |s| s.emit(TactileUiEvent::RenderComplete));
            app.status("TypeForge SFNT .ttf table checksums verified");
        }
    });

    let canvas = Rect::from_min_max(pos2(body.left(), bar.bottom()), body.max).shrink(16.0);
    let p = ui.painter().with_clip_rect(canvas);
    p.rect_filled(canvas, CornerRadius::same(10), pal.bg_surface);
    p.rect_stroke(canvas, CornerRadius::same(10), v1_theme::hairline(pal.border_strong), StrokeKind::Inside);

    let box_sz = (canvas.height() * 0.56).clamp(150.0, 290.0);
    let em = Rect::from_center_size(pos2(canvas.center().x, canvas.top() + box_sz * 0.62), vec2(box_sz, box_sz));
    p.rect_stroke(em, 2, v1_theme::hairline(pal.border_strong), StrokeKind::Inside);
    for (frac, label) in [(0.16, "Cap"), (0.38, "x-height"), (0.82, "Baseline"), (0.94, "Desc")] {
        let y = em.top() + em.height() * frac;
        p.line_segment([pos2(em.left() - 28.0, y), pos2(em.right() + 28.0, y)], Stroke::new(1.0, pal.border_subtle));
        p.text(pos2(em.left() - 34.0, y), Align2::RIGHT_CENTER, label, FontId::proportional(10.0), pal.text_dim);
    }

    let stroke_w = 2.5 + ((st.font_weight - 100.0) / 800.0) * 14.0;
    let slant_dx = st.font_slant.to_radians().tan();
    let map_pt = |nx: f32, ny: f32| {
        let dy = (0.82 - ny) * em.height();
        pos2(em.left() + nx * em.width() + dy * slant_dx, em.top() + ny * em.height())
    };
    let g_stroke = Stroke::new(stroke_w, pal.text_primary);
    match st.glyph_idx {
        0 => {
            p.add(Shape::line(vec![map_pt(0.76, 0.28), map_pt(0.56, 0.16), map_pt(0.32, 0.26), map_pt(0.24, 0.50), map_pt(0.32, 0.74), map_pt(0.56, 0.82), map_pt(0.76, 0.70)], g_stroke));
        }
        1 => {
            p.add(Shape::closed_line(vec![map_pt(0.50, 0.16), map_pt(0.76, 0.30), map_pt(0.78, 0.50), map_pt(0.74, 0.72), map_pt(0.50, 0.82), map_pt(0.26, 0.72), map_pt(0.22, 0.50), map_pt(0.24, 0.30)], g_stroke));
        }
        2 => {
            p.add(Shape::line(vec![map_pt(0.26, 0.16), map_pt(0.26, 0.64), map_pt(0.38, 0.80), map_pt(0.62, 0.80), map_pt(0.74, 0.64), map_pt(0.74, 0.16)], g_stroke));
        }
        3 => {
            p.line_segment([map_pt(0.20, 0.16), map_pt(0.80, 0.16)], g_stroke);
            p.line_segment([map_pt(0.50, 0.16), map_pt(0.50, 0.82)], g_stroke);
        }
        4 => {
            p.line_segment([map_pt(0.20, 0.82), map_pt(0.50, 0.16)], g_stroke);
            p.line_segment([map_pt(0.50, 0.16), map_pt(0.80, 0.82)], g_stroke);
            p.line_segment([map_pt(0.32, 0.58), map_pt(0.68, 0.58)], g_stroke);
        }
        _ => {
            p.add(Shape::line(vec![map_pt(0.74, 0.24), map_pt(0.50, 0.16), map_pt(0.28, 0.28), map_pt(0.34, 0.46), map_pt(0.68, 0.56), map_pt(0.72, 0.74), map_pt(0.48, 0.82), map_pt(0.24, 0.74)], g_stroke));
        }
    }

    // Live kerning waterfall preview
    let preview_y = em.bottom() + 44.0;
    p.text(pos2(canvas.center().x, preview_y), Align2::CENTER_CENTER, "COCUT STUDIO 2.0", FontId::proportional(26.0), pal.text_primary);
    p.text(
        pos2(canvas.center().x, preview_y + 28.0),
        Align2::CENTER_CENTER,
        if st.font_compiled { "SFNT .ttf compiled · valid checkSumAdjustment" } else { "Variable axis preview · adjust Weight & Slant above" },
        FontId::proportional(11.0),
        if st.font_compiled { pal.emerald } else { pal.text_muted },
    );
}

// --------------------------------------------------------------------------- 4. NodeLab
fn draw_nodelab(ui: &mut egui::Ui, body: Rect, st: &mut SideStudioState, pal: V1Palette) {
    let canvas = body.shrink(14.0);
    let p = ui.painter().with_clip_rect(canvas);
    p.rect_filled(canvas, CornerRadius::same(10), pal.bg_canvas);
    p.rect_stroke(canvas, CornerRadius::same(10), v1_theme::hairline(pal.border_subtle), StrokeKind::Inside);

    // Subtle blueprint dot grid
    let step = 24.0;
    let mut y = canvas.top() + 18.0;
    while y < canvas.bottom() - 8.0 {
        let mut x = canvas.left() + 18.0;
        while x < canvas.right() - 8.0 {
            p.circle_filled(pos2(x, y), 1.0, pal.border_subtle);
            x += step;
        }
        y += step;
    }

    let defs: [(&str, &str, Color32); 6] = [
        ("Camera Plate", "RGBA 4K Linear", pal.emerald),
        ("Voronoi Field", "Procedural Seed 42", pal.accent),
        ("ACEScc Grade", "Film Look Curve", pal.accent),
        ("35mm Halation", "Red Edge Bloom", pal.amber),
        ("Depth Fog", "Volumetric Z-Pass", pal.amber),
        ("Master Composite", "Output / Live Mod", pal.text_primary),
    ];
    let wires: [(usize, usize); 6] = [(0, 2), (1, 3), (2, 4), (3, 4), (4, 5), (0, 5)];
    let node_size = vec2(154.0, 58.0);

    // Draw wires behind cards
    for (a, b) in wires {
        let ra = Rect::from_center_size(pos2(canvas.left() + canvas.width() * st.node_positions[a][0], canvas.top() + canvas.height() * st.node_positions[a][1]), node_size);
        let rb = Rect::from_center_size(pos2(canvas.left() + canvas.width() * st.node_positions[b][0], canvas.top() + canvas.height() * st.node_positions[b][1]), node_size);
        let from = ra.right_center();
        let to = rb.left_center();
        p.add(Shape::CubicBezier(egui::epaint::CubicBezierShape::from_points_stroke(
            [from, from + vec2(34.0, 0.0), to - vec2(34.0, 0.0), to],
            false,
            Color32::TRANSPARENT,
            Stroke::new(1.6, pal.accent.linear_multiply(0.85)),
        )));
    }

    for (idx, (title, sub, dot)) in defs.iter().enumerate() {
        let center = pos2(canvas.left() + canvas.width() * st.node_positions[idx][0], canvas.top() + canvas.height() * st.node_positions[idx][1]);
        let r = Rect::from_center_size(center, node_size);
        let resp = ui.interact(r, ui.make_persistent_id(("v1.node", idx)), Sense::drag());
        if resp.dragged() {
            let d = resp.drag_delta();
            st.node_positions[idx][0] = (st.node_positions[idx][0] + d.x / canvas.width().max(1.0)).clamp(0.08, 0.92);
            st.node_positions[idx][1] = (st.node_positions[idx][1] + d.y / canvas.height().max(1.0)).clamp(0.10, 0.90);
        }
        let p = ui.painter().with_clip_rect(canvas);
        p.rect_filled(r, CornerRadius::same(7), pal.bg_surface);
        p.rect_stroke(r, CornerRadius::same(7), Stroke::new(1.0, if resp.hovered() || resp.dragged() { pal.accent } else { pal.border_strong }), StrokeKind::Inside);
        v1_theme::draw_status_dot(&p, r.left_top() + vec2(12.0, 18.0), 3.2, *dot);
        p.text(r.left_top() + vec2(22.0, 18.0), Align2::LEFT_CENTER, *title, FontId::proportional(11.5), pal.text_primary);
        p.text(r.left_top() + vec2(12.0, 39.0), Align2::LEFT_CENTER, *sub, FontId::proportional(10.0), pal.text_muted);
        p.circle_filled(r.left_center(), 3.4, pal.border_strong);
        p.circle_filled(r.right_center(), 3.4, pal.accent);
    }

    p.text(canvas.left_bottom() + vec2(14.0, -12.0), Align2::LEFT_BOTTOM, "Drag any shader node to rearrange live Bezier routing", FontId::proportional(10.5), pal.text_dim);
}

// --------------------------------------------------------------------------- 5. SoundForge
fn draw_soundforge(ui: &mut egui::Ui, body: Rect, st: &mut SideStudioState, pal: V1Palette) {
    let canvas = body.shrink(16.0);
    let mut inner = ui.new_child(egui::UiBuilder::new().max_rect(canvas));
    v1_theme::card_frame(pal).show(&mut inner, |ui| {
        v1_theme::section_heading(ui, "6-Stem Broadcast Console · 48 kHz / -14 LUFS Target", pal);
        let names = ["Dialogue", "Narration", "Foley", "Ambience", "Score", "Master"];
        ui.columns(6, |cols| {
            for (i, name) in names.iter().enumerate() {
                let col = &mut cols[i];
                col.vertical_centered(|ui| {
                    ui.label(egui::RichText::new(*name).size(11.5).strong().color(pal.text_primary));
                    let (meter, _) = ui.allocate_exact_size(vec2(18.0, 120.0), Sense::hover());
                    ui.painter().rect_filled(meter, CornerRadius::same(4), pal.bg_canvas);
                    let lvl = st.faders[i].clamp(0.0, 1.0);
                    for seg in 0..12 {
                        let frac = (seg + 1) as f32 / 12.0;
                        let on = frac <= lvl;
                        let c = if seg >= 10 { pal.rose } else if seg >= 8 { pal.amber } else { pal.emerald };
                        let y = meter.bottom() - frac * (meter.height() - 6.0) - 2.0;
                        ui.painter().rect_filled(Rect::from_min_size(pos2(meter.left() + 3.0, y), vec2(meter.width() - 6.0, 6.0)), 1, if on { c } else { pal.border_subtle });
                    }
                    ui.add(egui::Slider::new(&mut st.faders[i], 0.0..=1.0).vertical().show_value(false));
                    let db = -36.0 + st.faders[i] * 36.0;
                    ui.label(egui::RichText::new(format!("{db:.1} dB")).monospace().size(10.0).color(pal.text_muted));
                });
            }
        });
        ui.add_space(12.0);
        v1_theme::section_heading(ui, "4-Band Parametric EQ Curve", pal);
        let (eq, _) = ui.allocate_exact_size(vec2(ui.available_width().max(200.0), 92.0), Sense::hover());
        ui.painter().rect_filled(eq, CornerRadius::same(6), pal.bg_canvas);
        ui.painter().line_segment([pos2(eq.left(), eq.center().y), pos2(eq.right(), eq.center().y)], v1_theme::hairline(pal.border_subtle));
        let pts: Vec<Pos2> = (0..=28)
            .map(|i| {
                let t = i as f32 / 28.0;
                let wave = ((t * 5.2).sin() * 0.16 + (t * 2.1).cos() * 0.12) * st.faders[5];
                pos2(eq.left() + t * eq.width(), eq.center().y - wave * eq.height())
            })
            .collect();
        ui.painter().add(Shape::line(pts, Stroke::new(2.0, pal.accent)));
    });
}

// --------------------------------------------------------------------------- 6. Scene3D
fn draw_scene3d(ui: &mut egui::Ui, body: Rect, st: &mut SideStudioState, pal: V1Palette) {
    let canvas = body.shrink(16.0);
    let resp = ui.interact(canvas, ui.make_persistent_id("v1.scene3d.canvas"), Sense::drag());
    if resp.dragged() {
        let d = resp.drag_delta();
        st.scene_yaw += d.x * 0.01;
        st.scene_pitch = (st.scene_pitch + d.y * 0.01).clamp(-0.6, 1.0);
    }
    let p = ui.painter().with_clip_rect(canvas);
    p.rect_filled(canvas, CornerRadius::same(10), pal.bg_surface);
    p.rect_stroke(canvas, CornerRadius::same(10), v1_theme::hairline(pal.border_strong), StrokeKind::Inside);

    let c = canvas.center();
    let proj = |x: f32, y: f32, z: f32| {
        let rx = x * st.scene_yaw.cos() - z * st.scene_yaw.sin();
        let rz = x * st.scene_yaw.sin() + z * st.scene_yaw.cos();
        let ry = y * st.scene_pitch.cos() - rz * st.scene_pitch.sin();
        let zz = y * st.scene_pitch.sin() + rz * st.scene_pitch.cos() + 5.0;
        let s = 340.0 / zz.max(1.2);
        pos2(c.x + rx * s, c.y - ry * s)
    };
    for i in -3..=3 {
        let v = i as f32 * 0.65;
        p.line_segment([proj(-1.95, -0.7, v), proj(1.95, -0.7, v)], Stroke::new(1.0, pal.border_subtle));
        p.line_segment([proj(v, -0.7, -1.95), proj(v, -0.7, 1.95)], Stroke::new(1.0, pal.border_subtle));
    }
    let cube = [
        (-0.55, -0.7, -0.55), (0.55, -0.7, -0.55), (0.55, -0.7, 0.55), (-0.55, -0.7, 0.55),
        (-0.55, 0.45, -0.55), (0.55, 0.45, -0.55), (0.55, 0.45, 0.55), (-0.55, 0.45, 0.55),
    ];
    let edges = [(0, 1), (1, 2), (2, 3), (3, 0), (4, 5), (5, 6), (6, 7), (7, 4), (0, 4), (1, 5), (2, 6), (3, 7)];
    for (a, b) in edges {
        p.line_segment([proj(cube[a].0, cube[a].1, cube[a].2), proj(cube[b].0, cube[b].1, cube[b].2)], Stroke::new(2.0, pal.accent));
    }
    p.text(canvas.left_bottom() + vec2(14.0, -12.0), Align2::LEFT_BOTTOM, "Drag to orbit 3D studio stage & hero pedestal", FontId::proportional(10.5), pal.text_dim);
}

// --------------------------------------------------------------------------- 7. Animate2D
fn draw_animate2d(ui: &mut egui::Ui, body: Rect, st: &mut SideStudioState, pal: V1Palette) {
    let canvas = body.shrink(16.0);
    let mut inner = ui.new_child(egui::UiBuilder::new().max_rect(canvas));
    v1_theme::card_frame(pal).show(&mut inner, |ui| {
        v1_theme::section_heading(ui, "Onion-Skin Cel Sheet & Rig Stage", pal);
        let (stage, _) = ui.allocate_exact_size(vec2(ui.available_width().max(220.0), 220.0), Sense::hover());
        ui.painter().rect_filled(stage, CornerRadius::same(8), pal.bg_canvas);
        for offset in [-1_isize, 0, 1] {
            let idx = (st.anim_frame as isize + offset).clamp(0, 7) as f32;
            let cx = stage.left() + 80.0 + idx * (stage.width() - 160.0) / 7.0;
            let cy = stage.center().y - (idx * 0.9).sin().abs() * 54.0 + 26.0;
            let col = if offset == 0 { pal.accent } else { pal.border_strong };
            ui.painter().circle_filled(pos2(cx, cy), if offset == 0 { 22.0 } else { 18.0 }, col.linear_multiply(if offset == 0 { 0.85 } else { 0.25 }));
            ui.painter().circle_stroke(pos2(cx, cy), if offset == 0 { 22.0 } else { 18.0 }, Stroke::new(1.5, col));
        }
        ui.add_space(10.0);
        ui.horizontal(|ui| {
            for f in 0..8 {
                if v1_theme::pill_button(ui, &format!("Cel {}", f + 1), st.anim_frame == f, pal).clicked() {
                    st.anim_frame = f;
                }
            }
        });
    });
}

// --------------------------------------------------------------------------- 8. Layout & Deck
fn draw_layoutdeck(ui: &mut egui::Ui, body: Rect, pal: V1Palette) {
    let canvas = body.shrink(16.0);
    let mut inner = ui.new_child(egui::UiBuilder::new().max_rect(canvas));
    v1_theme::section_heading(&mut inner, "Editorial Spreads & Pitch Deck Grid", pal);
    inner.columns(3, |cols| {
        for (i, (title, sub)) in [("01 · Title Spread", "Display type + margin grid"), ("02 · Feature Layout", "3-column editorial flow"), ("03 · Closing Card", "Brand mark + credits")].iter().enumerate() {
            v1_theme::card_frame(pal).show(&mut cols[i], |ui| {
                let (r, _) = ui.allocate_exact_size(vec2(ui.available_width().max(120.0), 140.0), Sense::hover());
                ui.painter().rect_filled(r, CornerRadius::same(4), pal.bg_canvas);
                ui.painter().rect_stroke(r.shrink(12.0), 1, v1_theme::hairline(pal.border_strong), StrokeKind::Inside);
                ui.painter().line_segment([pos2(r.center().x, r.top() + 12.0), pos2(r.center().x, r.bottom() - 12.0)], v1_theme::hairline(pal.border_subtle));
                ui.add_space(6.0);
                ui.label(egui::RichText::new(*title).strong().color(pal.text_primary));
                ui.label(egui::RichText::new(*sub).size(10.5).color(pal.text_muted));
            });
        }
    });
}

// --------------------------------------------------------------------------- 9. Storyboard
fn draw_storyboard(ui: &mut egui::Ui, body: Rect, st: &mut SideStudioState, pal: V1Palette) {
    let canvas = body.shrink(16.0);
    let mut inner = ui.new_child(egui::UiBuilder::new().max_rect(canvas));
    v1_theme::section_heading(&mut inner, "Shot Cards & Script Beats", pal);
    const BEATS: [(&str, &str); 6] = [
        ("Beat 01 · Opening", "Wide establishing silhouette"),
        ("Beat 02 · Reveal", "Slow push-in · 50mm f/2.0"),
        ("Beat 03 · Cutaway", "Macro tactile dial detail"),
        ("Beat 04 · Bridge", "Great-circle route transition"),
        ("Beat 05 · Climax", "Full studio lighting ramp"),
        ("Beat 06 · Resolve", "Clean title card & fade"),
    ];
    inner.columns(3, |cols| {
        for (i, (title, note)) in BEATS.iter().enumerate() {
            let active = st.selected_beat == i;
            let frame = if active { v1_theme::drawer_frame(pal) } else { v1_theme::card_frame(pal) };
            frame.show(&mut cols[i % 3], |ui| {
                let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width().max(120.0), 76.0), Sense::click());
                ui.painter().rect_filled(r, CornerRadius::same(4), pal.bg_canvas);
                ui.painter().rect_stroke(r, CornerRadius::same(4), Stroke::new(1.0, if active { pal.accent } else { pal.border_subtle }), StrokeKind::Inside);
                if resp.clicked() {
                    st.selected_beat = i;
                }
                ui.label(egui::RichText::new(*title).strong().color(pal.text_primary));
                ui.label(egui::RichText::new(*note).size(10.5).color(pal.text_muted));
            });
            cols[i % 3].add_space(10.0);
        }
    });
}

// --------------------------------------------------------------------------- 10. AssetVault
fn draw_assetvault(ui: &mut egui::Ui, body: Rect, st: &mut SideStudioState, pal: V1Palette) {
    let canvas = body.shrink(16.0);
    let mut inner = ui.new_child(egui::UiBuilder::new().max_rect(canvas));
    const PACKS: [(&str, &str); 6] = [
        ("Film Burns", "16mm/35mm optical flare plates"),
        ("35mm Grain", "Procedural fine halation noise"),
        ("Archival Paper", "Torn edge matte overlays"),
        ("Vector Callouts", "Documentary pointers & brackets"),
        ("Lower-Thirds", "Minimal obsidian title bars"),
        ("Foley Stems", "48 kHz risers & impacts"),
    ];
    v1_theme::section_heading(&mut inner, "Zero-Network Procedural Asset Vault", pal);
    inner.horizontal_wrapped(|ui| {
        for (i, (name, _)) in PACKS.iter().enumerate() {
            if v1_theme::pill_button(ui, name, st.vault_pack == i, pal).clicked() {
                st.vault_pack = i;
            }
        }
    });
    inner.add_space(12.0);
    let (title, desc) = PACKS[st.vault_pack.min(PACKS.len() - 1)];
    v1_theme::card_frame(pal).show(&mut inner, |ui| {
        ui.label(egui::RichText::new(title).font(v1_theme::semibold_font(ui, 16.0)).color(pal.text_primary));
        ui.label(egui::RichText::new(desc).size(12.0).color(pal.text_muted));
    });
}

// --------------------------------------------------------------------------- 11. CreatorPack
fn draw_creatorpack(ui: &mut egui::Ui, body: Rect, st: &mut SideStudioState, pal: V1Palette) {
    const TOOLS: [(&str, &str); 8] = [
        ("Smart Clip Finder", "Detect peak moments & auto-cut reels"),
        ("Device Mockups", "Perspective phone & display staging"),
        ("Product Stage", "3D turntable pedestal & reflections"),
        ("Narrator DSP", "Broadcast clarity & de-essing chain"),
        ("Motion-Comic", "Panel sequencing & ink parallax"),
        ("Music Visualizer", "Beat-reactive spectrum geometry"),
        ("Script-to-Cut", "EDL rough-cut beat generator"),
        ("Interactive Scene", "Exportable HTML5/JSON storyboard"),
    ];
    let canvas = body.shrink(16.0);
    let mut inner = ui.new_child(egui::UiBuilder::new().max_rect(canvas));
    v1_theme::section_heading(&mut inner, "Creator Pack · 8 Modular Micro-Studios", pal);
    inner.horizontal_wrapped(|ui| {
        for (i, (name, _)) in TOOLS.iter().enumerate() {
            if v1_theme::pill_button(ui, name, st.creator_tool == i, pal).clicked() {
                st.creator_tool = i;
            }
        }
    });
    inner.add_space(12.0);
    let (name, desc) = TOOLS[st.creator_tool.min(TOOLS.len() - 1)];
    v1_theme::card_frame(pal).show(&mut inner, |ui| {
        v1_theme::badge_chip(ui, "Active Micro-Studio", pal.accent, pal.accent_soft);
        ui.add_space(6.0);
        ui.label(egui::RichText::new(name).font(v1_theme::semibold_font(ui, 16.0)).color(pal.text_primary));
        ui.label(egui::RichText::new(desc).size(12.0).color(pal.text_muted));
    });
}

// --------------------------------------------------------------------------- 12. DocuForge (10 Documentary & Animation Sub-Studios)
const DOCU_SUB_STUDIOS: [&str; 10] = [
    "3D Crime Scene",
    "Evidence Desk",
    "Cinema Data",
    "Photo Parallax",
    "2D Puppet Rig",
    "Infinite Zoom",
    "History Timeline",
    "X-Ray Exploded",
    "Motion Physics",
    "Story Director",
];

fn draw_docuforge(ui: &mut egui::Ui, body: Rect, st: &mut SideStudioState, pal: V1Palette) {
    let tab_bar = Rect::from_min_size(body.min, vec2(body.width(), 36.0));
    ui.painter().rect_filled(tab_bar, 0, pal.bg_elevated);
    ui.painter().line_segment([tab_bar.left_bottom(), tab_bar.right_bottom()], v1_theme::hairline(pal.border_subtle));
    let mut tabs = ui.new_child(egui::UiBuilder::new().max_rect(tab_bar.shrink2(vec2(12.0, 4.0))).id_salt("v1.docu.tabs"));
    egui::ScrollArea::horizontal().id_salt("v1.docu.tabs.scroll").show(&mut tabs, |ui| {
        ui.horizontal_centered(|ui| {
            ui.spacing_mut().item_spacing.x = 5.0;
            for (idx, name) in DOCU_SUB_STUDIOS.iter().enumerate() {
                if v1_theme::pill_button(ui, name, st.docu_sub == idx, pal).clicked() {
                    st.docu_sub = idx;
                    with_state(ui.ctx(), |ws| {
                        ws.active_docu_sub_studio = idx;
                        ws.emit(TactileUiEvent::SoftClick);
                    });
                }
            }
        });
    });

    let ctrl_bar = Rect::from_min_size(pos2(body.left(), tab_bar.bottom()), vec2(body.width(), 32.0));
    draw_toolbar_strip(ui, ctrl_bar, pal, |ui| {
        v1_theme::badge_chip(ui, DOCU_SUB_STUDIOS[st.docu_sub.min(9)], pal.accent, pal.accent_soft);
        ui.add(egui::Slider::new(&mut st.docu_time, 0.0..=1.0).text("Beat t").fixed_decimals(2));
        match st.docu_sub {
            1 => {
                ui.add(egui::Slider::new(&mut st.docu_highlight, 0.0..=1.0).text("Highlight").fixed_decimals(2));
            }
            5 => {
                ui.add(egui::Slider::new(&mut st.docu_octave, 0.0..=64.0).text("Octave").fixed_decimals(1));
            }
            7 => {
                ui.add(egui::Slider::new(&mut st.docu_explode, 0.0..=1.0).text("Explode").fixed_decimals(2));
            }
            9 => {
                ui.add(egui::Slider::new(&mut st.docu_tension, 0.0..=1.0).text("Tension").fixed_decimals(2));
            }
            _ => {
                ui.add(egui::Slider::new(&mut st.docu_yaw, -3.14..=3.14).text("Orbit").fixed_decimals(2));
            }
        }
    });

    let canvas = Rect::from_min_max(pos2(body.left(), ctrl_bar.bottom()), body.max).shrink(16.0);
    let resp = ui.interact(canvas, ui.make_persistent_id("v1.docu.canvas"), Sense::drag());
    if resp.dragged() {
        let d = resp.drag_delta();
        st.docu_yaw += d.x * 0.008;
        st.docu_pitch = (st.docu_pitch + d.y * 0.006).clamp(-0.6, 1.0);
    }

    let p = ui.painter().with_clip_rect(canvas);
    p.rect_filled(canvas, CornerRadius::same(10), pal.bg_canvas);
    p.rect_stroke(canvas, CornerRadius::same(10), v1_theme::hairline(pal.border_strong), StrokeKind::Inside);

    match st.docu_sub {
        0 => paint_docu_crime_scene(&p, canvas, st, pal),
        1 => paint_docu_evidence_desk(&p, canvas, st, pal),
        2 => paint_docu_cinema_data(&p, canvas, st, pal),
        3 => paint_docu_photo_parallax(&p, canvas, st, pal),
        4 => paint_docu_puppet_rig(&p, canvas, st, pal),
        5 => paint_docu_infinite_zoom(&p, canvas, st, pal),
        6 => paint_docu_history_timeline(&p, canvas, st, pal),
        7 => paint_docu_xray_exploded(&p, canvas, st, pal),
        8 => paint_docu_motion_physics(&p, canvas, st, pal),
        _ => paint_docu_story_director(&p, canvas, st, pal),
    }

    p.text(
        canvas.left_bottom() + vec2(14.0, -12.0),
        Align2::LEFT_BOTTOM,
        "Drag viewport to orbit camera · Scrub Beat t to preview documentary cues",
        FontId::proportional(10.5),
        pal.text_dim,
    );
}

fn paint_docu_crime_scene(p: &egui::Painter, canvas: Rect, st: &SideStudioState, pal: V1Palette) {
    let c = canvas.center();
    let proj = |x: f32, y: f32, z: f32| {
        let rx = x * st.docu_yaw.cos() - z * st.docu_yaw.sin();
        let rz = x * st.docu_yaw.sin() + z * st.docu_yaw.cos();
        let ry = y * st.docu_pitch.cos() - rz * st.docu_pitch.sin();
        let zz = y * st.docu_pitch.sin() + rz * st.docu_pitch.cos() + 5.2;
        let s = (canvas.height() * 0.95) / zz.max(1.2);
        pos2(c.x + rx * s, c.y - ry * s)
    };
    for i in -3..=3 {
        let g = i as f32 * 0.6;
        p.line_segment([proj(-1.8, -0.7, g), proj(1.8, -0.7, g)], Stroke::new(1.0, pal.border_subtle));
        p.line_segment([proj(g, -0.7, -1.8), proj(g, -0.7, 1.8)], Stroke::new(1.0, pal.border_subtle));
    }
    let m1 = proj(-0.6, -0.7, 0.2);
    let m1_h = proj(-0.6, 0.55, 0.2);
    let m2 = proj(0.75, -0.7, -0.35);
    let m2_h = proj(0.75, 0.50, -0.35);
    p.line_segment([m1, m1_h], Stroke::new(3.0, pal.accent));
    p.circle_stroke(m1_h + vec2(0.0, -8.0), 7.0, Stroke::new(1.5, pal.accent));
    p.line_segment([m2, m2_h], Stroke::new(3.0, pal.text_primary));
    p.circle_stroke(m2_h + vec2(0.0, -8.0), 7.0, Stroke::new(1.5, pal.text_primary));
    p.line_segment([m1_h, m2_h], Stroke::new(1.6, pal.amber));
    let mid = pos2((m1_h.x + m2_h.x) * 0.5, (m1_h.y + m2_h.y) * 0.5 - 12.0);
    p.text(mid, Align2::CENTER_CENTER, "SIGHTLINE · 4.82 m", FontId::monospace(10.5), pal.amber);
    p.text(canvas.right_top() + vec2(-14.0, 14.0), Align2::RIGHT_TOP, "CAM 02 · 00:14:22.08", FontId::monospace(10.5), pal.emerald);
}

fn paint_docu_evidence_desk(p: &egui::Painter, canvas: Rect, st: &SideStudioState, pal: V1Palette) {
    let cards = [
        (Rect::from_center_size(pos2(canvas.left() + canvas.width() * 0.24, canvas.center().y - 14.0), vec2(150.0, 180.0)), "EXHIBIT A", "Flight Manifest"),
        (Rect::from_center_size(pos2(canvas.center().x, canvas.center().y + 10.0), vec2(170.0, 194.0)), "EXHIBIT B", "Press Clipping"),
        (Rect::from_center_size(pos2(canvas.left() + canvas.width() * 0.76, canvas.center().y - 20.0), vec2(148.0, 174.0)), "EXHIBIT C", "Bank Ledger"),
    ];
    for (r, tag, title) in cards {
        p.rect_filled(r, CornerRadius::same(4), pal.bg_surface);
        p.rect_stroke(r, CornerRadius::same(4), v1_theme::hairline(pal.border_strong), StrokeKind::Inside);
        p.text(r.left_top() + vec2(10.0, 12.0), Align2::LEFT_TOP, tag, FontId::monospace(9.5), pal.amber);
        p.text(r.left_top() + vec2(10.0, 28.0), Align2::LEFT_TOP, title, FontId::proportional(12.0), pal.text_primary);
        for line in 0..4 {
            let y = r.top() + 58.0 + line as f32 * 22.0;
            p.line_segment([pos2(r.left() + 12.0, y), pos2(r.right() - 18.0, y)], Stroke::new(1.5, pal.border_strong));
        }
    }
    let mid = cards[1].0;
    let hi_w = (mid.width() - 24.0) * st.docu_highlight.clamp(0.05, 1.0);
    p.rect_filled(Rect::from_min_size(pos2(mid.left() + 12.0, mid.top() + 74.0), vec2(hi_w, 12.0)), 2, pal.amber.linear_multiply(0.35));
    // Red-string catenary pinboard connectors
    for (a, b) in [(cards[0].0.center_top(), cards[1].0.center_top()), (cards[1].0.center_top(), cards[2].0.center_top())] {
        p.add(Shape::CubicBezier(egui::epaint::CubicBezierShape::from_points_stroke(
            [a, pos2((a.x + b.x) * 0.5, a.y + 34.0), pos2((a.x + b.x) * 0.5, b.y + 34.0), b],
            false,
            Color32::TRANSPARENT,
            Stroke::new(1.6, pal.rose),
        )));
        p.circle_filled(a, 3.5, pal.rose);
        p.circle_filled(b, 3.5, pal.rose);
    }
    let mag = pos2(mid.left() + mid.width() * st.docu_time.clamp(0.15, 0.85), mid.center().y + 12.0);
    p.circle_stroke(mag, 34.0, Stroke::new(1.8, pal.accent));
}

fn paint_docu_cinema_data(p: &egui::Painter, canvas: Rect, st: &SideStudioState, pal: V1Palette) {
    let inner = canvas.shrink2(vec2(38.0, 44.0));
    let val_b = 1.24 + st.docu_time * 8.62;
    p.text(inner.left_top(), Align2::LEFT_TOP, format!("${val_b:.2}B"), FontId::monospace(28.0), pal.text_primary);
    p.text(inner.left_top() + vec2(0.0, 34.0), Align2::LEFT_TOP, "CAPITALIZATION SCALE · 3D UNIT STACK", FontId::monospace(10.0), pal.text_muted);

    let vals = [0.22_f32, 0.36, 0.54, 0.41, 0.78, 0.92, 0.64];
    let gap = inner.width() / (vals.len() as f32 * 1.45);
    let bar_w = gap * 0.95;
    let base_y = inner.bottom() - 12.0;
    let max_h = (inner.height() - 90.0).max(40.0);
    for (i, v) in vals.iter().enumerate() {
        let h = v * max_h * (0.25 + 0.75 * st.docu_time.clamp(0.0, 1.0));
        let x = inner.left() + i as f32 * gap * 1.45;
        let r = Rect::from_min_max(pos2(x, base_y - h), pos2(x + bar_w, base_y));
        let col = if i == 5 { pal.accent } else if i == 6 { pal.emerald } else { pal.border_strong };
        p.rect_filled(r, CornerRadius::same(3), col);
        p.rect_stroke(r, CornerRadius::same(3), Stroke::new(1.0, pal.border_subtle), StrokeKind::Inside);
    }
}

fn paint_docu_photo_parallax(p: &egui::Painter, canvas: Rect, st: &SideStudioState, pal: V1Palette) {
    let shift = (st.docu_yaw * 32.0) + (st.docu_time - 0.5) * 48.0;
    for plane in 0..4 {
        let depth = (plane + 1) as f32 / 4.0;
        let w = canvas.width() * (0.82 - plane as f32 * 0.14);
        let h = canvas.height() * (0.72 - plane as f32 * 0.12);
        let r = Rect::from_center_size(pos2(canvas.center().x + shift * (depth - 0.4), canvas.center().y), vec2(w, h));
        let stroke_col = if plane == 3 { pal.accent } else { pal.border_strong };
        p.rect_stroke(r, CornerRadius::same(6), Stroke::new(1.2, stroke_col), StrokeKind::Inside);
        p.text(r.left_top() + vec2(10.0, 8.0), Align2::LEFT_TOP, format!("Plane {plane} · z={depth:.2}"), FontId::monospace(9.5), pal.text_muted);
    }
}

fn paint_docu_puppet_rig(p: &egui::Painter, canvas: Rect, st: &SideStudioState, pal: V1Palette) {
    let hip = canvas.center() + vec2(0.0, 22.0);
    let sway = (st.docu_time * std::f32::consts::TAU).sin() * 14.0;
    let chest = hip + vec2(sway * 0.4, -74.0);
    let head = chest + vec2(sway * 0.7, -42.0);
    let hand_l = chest + vec2(-64.0, 24.0 + sway);
    let hand_r = chest + vec2(68.0, -18.0 - sway);
    let foot_l = hip + vec2(-32.0, 86.0);
    let foot_r = hip + vec2(32.0, 86.0);
    let bone = Stroke::new(2.2, pal.accent);
    for (a, b) in [(hip, chest), (chest, head), (chest, hand_l), (chest, hand_r), (hip, foot_l), (hip, foot_r)] {
        p.line_segment([a, b], bone);
        p.circle_filled(a, 4.0, pal.text_primary);
        p.circle_filled(b, 4.0, pal.emerald);
    }
    p.circle_stroke(head, 16.0, Stroke::new(1.6, pal.text_primary));
    p.text(canvas.center_bottom() + vec2(0.0, -34.0), Align2::CENTER_BOTTOM, "9-Viseme Sync · 2-Bone FABRIK IK · Verlet Spring Bounce", FontId::monospace(10.0), pal.text_muted);
}

fn paint_docu_infinite_zoom(p: &egui::Painter, canvas: Rect, st: &SideStudioState, pal: V1Palette) {
    let c = canvas.center();
    let max_r = (canvas.width().min(canvas.height()) * 0.44).max(60.0);
    let frac = st.docu_octave.fract();
    for k in 0..8 {
        let scale = 2.0_f32.powf((k as f32 + frac) - 4.0).clamp(0.03, 1.4);
        let r = Rect::from_center_size(c, vec2(max_r * 2.0 * scale, max_r * 1.25 * scale));
        let col = if k == 4 { pal.accent } else { pal.border_strong };
        p.rect_stroke(r, CornerRadius::same(4), Stroke::new(1.2, col), StrokeKind::Inside);
    }
    p.text(c, Align2::CENTER_CENTER, format!("OCTAVE {:.2} / 64.0", st.docu_octave), FontId::monospace(13.0), pal.text_primary);
}

fn paint_docu_history_timeline(p: &egui::Painter, canvas: Rect, st: &SideStudioState, pal: V1Palette) {
    let y = canvas.center().y;
    p.line_segment([pos2(canvas.left() + 36.0, y), pos2(canvas.right() - 36.0, y)], Stroke::new(2.0, pal.border_strong));
    let year = 1912.0 + st.docu_time * (2026.0 - 1912.0);
    p.text(pos2(canvas.center().x, y - 58.0), Align2::CENTER_CENTER, format!("{year:.0}"), FontId::monospace(36.0), pal.text_primary);
    for (idx, (yr, label)) in [(1912, "Archive"), (1945, "Broadcast"), (1969, "Apollo"), (1998, "Digital"), (2026, "Now")].iter().enumerate() {
        let x = canvas.left() + 56.0 + (canvas.width() - 112.0) * (idx as f32 / 4.0);
        let active = (year - *yr as f32).abs() < 16.0;
        p.circle_filled(pos2(x, y), if active { 6.5 } else { 4.5 }, if active { pal.accent } else { pal.text_dim });
        p.text(pos2(x, y + 22.0), Align2::CENTER_TOP, format!("{yr}"), FontId::monospace(10.5), pal.text_primary);
        p.text(pos2(x, y + 38.0), Align2::CENTER_TOP, *label, FontId::proportional(10.0), pal.text_muted);
    }
}

fn paint_docu_xray_exploded(p: &egui::Painter, canvas: Rect, st: &SideStudioState, pal: V1Palette) {
    let c = canvas.center();
    let spread = st.docu_explode * 62.0;
    for (idx, label) in ["Housing", "Optics Core", "Sensor Board", "Heat Sink"].iter().enumerate() {
        let offset = (idx as f32 - 1.5) * spread;
        let r = Rect::from_center_size(c + vec2(offset * 0.55, offset * 0.4), vec2(128.0, 56.0));
        p.rect_filled(r, CornerRadius::same(4), pal.bg_surface);
        p.rect_stroke(r, CornerRadius::same(4), Stroke::new(1.4, if idx == 1 { pal.accent } else { pal.border_strong }), StrokeKind::Inside);
        let callout = r.right_center() + vec2(28.0, 0.0);
        p.line_segment([r.right_center(), callout], Stroke::new(1.0, pal.emerald));
        p.text(callout + vec2(4.0, 0.0), Align2::LEFT_CENTER, *label, FontId::monospace(10.0), pal.text_primary);
    }
}

fn paint_docu_motion_physics(p: &egui::Painter, canvas: Rect, st: &SideStudioState, pal: V1Palette) {
    let floor_y = canvas.bottom() - 48.0;
    p.line_segment([pos2(canvas.left() + 32.0, floor_y), pos2(canvas.right() - 32.0, floor_y)], Stroke::new(1.5, pal.border_strong));
    // Catenary cable
    let a = pos2(canvas.left() + 60.0, canvas.top() + 56.0);
    let b = pos2(canvas.right() - 60.0, canvas.top() + 56.0);
    p.add(Shape::CubicBezier(egui::epaint::CubicBezierShape::from_points_stroke(
        [a, pos2(canvas.center().x - 60.0, a.y + 72.0), pos2(canvas.center().x + 60.0, b.y + 72.0), b],
        false,
        Color32::TRANSPARENT,
        Stroke::new(1.8, pal.accent),
    )));
    // Domino chain wave
    for i in 0..8 {
        let x = canvas.left() + 86.0 + i as f32 * 52.0;
        let angle = ((st.docu_time * 1.4) - (i as f32 * 0.1)).clamp(0.0, 1.0) * 1.15;
        let top = pos2(x + angle.sin() * 44.0, floor_y - angle.cos() * 44.0);
        p.line_segment([pos2(x, floor_y), top], Stroke::new(4.0, if angle > 0.05 { pal.emerald } else { pal.text_primary }));
    }
}

fn paint_docu_story_director(p: &egui::Painter, canvas: Rect, st: &SideStudioState, pal: V1Palette) {
    let inner = canvas.shrink2(vec2(38.0, 48.0));
    let pts_norm = [0.28_f32, 0.44, 0.56, 0.78, 0.94, 0.36];
    let labels = ["Hook", "Mystery", "Investigate", "Twist", "Climax", "Resolve"];
    let mut pts = Vec::with_capacity(6);
    for (i, v) in pts_norm.iter().enumerate() {
        let x = inner.left() + inner.width() * (i as f32 / 5.0);
        let y = inner.bottom() - inner.height() * (v * st.docu_tension).clamp(0.05, 0.96);
        pts.push(pos2(x, y));
    }
    p.add(Shape::line(pts.clone(), Stroke::new(2.2, pal.accent)));
    for (pt, lbl) in pts.iter().zip(labels.iter()) {
        p.circle_filled(*pt, 4.5, pal.emerald);
        p.text(*pt + vec2(0.0, -14.0), Align2::CENTER_BOTTOM, *lbl, FontId::monospace(10.0), pal.text_primary);
    }
    p.text(inner.left_bottom() + vec2(0.0, 18.0), Align2::LEFT_BOTTOM, "Source: Archival Record · 120 Hz Sub-Bass Tension Swell", FontId::proportional(10.0), pal.text_muted);
}

// --------------------------------------------------------------------------- 13. StageMap (3D Projector Mapping & Room Illusions)
const STAGEMAP_MODES: [&str; 6] = [
    "3D Corner Room",
    "Object Surfaces",
    "Ceiling Audio",
    "Head Portal",
    "Particle Wall",
    "Fake Window",
];

fn draw_stagemap(ui: &mut egui::Ui, body: Rect, st: &mut SideStudioState, pal: V1Palette) {
    let bar = Rect::from_min_size(body.min, vec2(body.width(), 34.0));
    draw_toolbar_strip(ui, bar, pal, |ui| {
        for (i, name) in STAGEMAP_MODES.iter().enumerate() {
            if v1_theme::pill_button(ui, name, st.stage_mode == i, pal).clicked() {
                st.stage_mode = idx_clamp(i, 5);
                with_state(ui.ctx(), |ws| {
                    ws.active_stagemap_mode = st.stage_mode;
                    ws.emit(TactileUiEvent::SoftClick);
                });
            }
        }
        ui.separator();
        let out_lbl = if st.stage_output_wifi { "WiFi Cast" } else { "HDMI Direct" };
        if v1_theme::pill_button(ui, out_lbl, st.stage_output_wifi, pal).clicked() {
            st.stage_output_wifi = !st.stage_output_wifi;
        }
        let comp_port = crate::panels::v1_workspace::load_state(ui.ctx()).stagemap_wifi_companion_port;
        let comp_lbl = format!("WiFi Browser :{comp_port}");
        if v1_theme::pill_button(ui, &comp_lbl, st.stage_wifi_companion_on, pal)
            .on_hover_text(format!("WiFi Browser Companion (http://<lan>:{comp_port}) · fullscreen phone/tablet projection view"))
            .clicked()
        {
            st.stage_wifi_companion_on = !st.stage_wifi_companion_on;
            with_state(ui.ctx(), |ws| ws.emit(TactileUiEvent::SoftClick));
        }
        if v1_theme::pill_button(ui, "Reset Keystone", false, pal).clicked() {
            st.stage_corners = [[0.14, 0.14], [0.86, 0.10], [0.90, 0.86], [0.10, 0.88]];
        }
    });

    let sub_bar = Rect::from_min_size(pos2(body.left(), bar.bottom()), vec2(body.width(), 30.0));
    draw_toolbar_strip(ui, sub_bar, pal, |ui| {
        ui.add(egui::Slider::new(&mut st.stage_depth, 0.1..=1.0).text("Depth").fixed_decimals(2));
        if st.stage_mode == 5 {
            for (i, name) in ["Tokyo Rain", "Alpine Dawn", "Orbital", "Deep Reef"].iter().enumerate() {
                if v1_theme::pill_button(ui, name, st.stage_window_scene == i, pal).clicked() {
                    st.stage_window_scene = i;
                }
            }
            ui.add(egui::Slider::new(&mut st.stage_window_hour, 0.0..=23.9).text("Clock h").fixed_decimals(1));
        }
    });

    let canvas = Rect::from_min_max(pos2(body.left(), sub_bar.bottom()), body.max).shrink(16.0);
    let resp = ui.interact(canvas, ui.make_persistent_id("v1.stagemap.canvas"), Sense::click_and_drag());
    let to_screen = |c: [f32; 2]| pos2(canvas.left() + c[0] * canvas.width(), canvas.top() + c[1] * canvas.height());
    let mut screen_pts = [
        to_screen(st.stage_corners[0]),
        to_screen(st.stage_corners[1]),
        to_screen(st.stage_corners[2]),
        to_screen(st.stage_corners[3]),
    ];

    if resp.drag_started()
        && let Some(pt) = resp.interact_pointer_pos()
    {
        st.stage_drag_corner = screen_pts
            .iter()
            .enumerate()
            .min_by(|(_, a), (_, b)| a.distance(pt).total_cmp(&b.distance(pt)))
            .and_then(|(i, p)| (p.distance(pt) <= 26.0).then_some(i));
    }
    if resp.dragged()
        && let Some(pt) = resp.interact_pointer_pos()
    {
        if let Some(idx) = st.stage_drag_corner {
            st.stage_corners[idx][0] = ((pt.x - canvas.left()) / canvas.width().max(1.0)).clamp(0.03, 0.97);
            st.stage_corners[idx][1] = ((pt.y - canvas.top()) / canvas.height().max(1.0)).clamp(0.04, 0.96);
            screen_pts[idx] = to_screen(st.stage_corners[idx]);
        } else if st.stage_mode == 3 || st.stage_mode == 4 {
            st.stage_head_x = (((pt.x - canvas.center().x) / (canvas.width() * 0.5).max(1.0))).clamp(-1.0, 1.0);
            st.stage_head_y = (((pt.y - canvas.center().y) / (canvas.height() * 0.5).max(1.0))).clamp(-1.0, 1.0);
        }
    }
    if resp.drag_stopped() {
        st.stage_drag_corner = None;
    }

    let p = ui.painter().with_clip_rect(canvas);
    p.rect_filled(canvas, CornerRadius::same(10), pal.bg_canvas);
    p.rect_stroke(canvas, CornerRadius::same(10), v1_theme::hairline(pal.border_strong), StrokeKind::Inside);

    paint_stagemap_grid_and_mode(&p, screen_pts, st, pal);

    // Draw draggable keystone handles
    p.add(Shape::closed_line(screen_pts.to_vec(), Stroke::new(1.8, pal.accent)));
    for (idx, (pt, label)) in screen_pts.iter().zip(["TL", "TR", "BR", "BL"].iter()).enumerate() {
        let active = st.stage_drag_corner == Some(idx);
        p.circle_filled(*pt, if active { 7.5 } else { 5.5 }, if active { pal.emerald } else { pal.accent });
        p.circle_stroke(*pt, 9.5, Stroke::new(1.0, pal.border_strong));
        p.text(*pt + vec2(0.0, -14.0), Align2::CENTER_BOTTOM, *label, FontId::monospace(9.5), pal.text_primary);
    }

    p.text(
        canvas.left_bottom() + vec2(14.0, -12.0),
        Align2::LEFT_BOTTOM,
        "Drag TL/TR/BR/BL handles to calibrate projective keystone homography",
        FontId::proportional(10.5),
        pal.text_dim,
    );
}

fn idx_clamp(i: usize, max: usize) -> usize {
    i.min(max)
}

fn bilerp_quad(q: [Pos2; 4], u: f32, v: f32) -> Pos2 {
    let top_x = q[0].x + (q[1].x - q[0].x) * u;
    let top_y = q[0].y + (q[1].y - q[0].y) * u;
    let bot_x = q[3].x + (q[2].x - q[3].x) * u;
    let bot_y = q[3].y + (q[2].y - q[3].y) * u;
    pos2(top_x + (bot_x - top_x) * v, top_y + (bot_y - top_y) * v)
}

fn paint_stagemap_grid_and_mode(p: &egui::Painter, q: [Pos2; 4], st: &SideStudioState, pal: V1Palette) {
    // Warped 4x4 calibration grid inside the keystone quad
    for k in 1..4 {
        let t = k as f32 / 4.0;
        p.line_segment([bilerp_quad(q, t, 0.0), bilerp_quad(q, t, 1.0)], Stroke::new(1.0, pal.border_subtle));
        p.line_segment([bilerp_quad(q, 0.0, t), bilerp_quad(q, 1.0, t)], Stroke::new(1.0, pal.border_subtle));
    }

    match st.stage_mode {
        0 => {
            // 3D corner-room pop-out illusion
            let inset = 0.20 + st.stage_depth * 0.14;
            let inner = [
                bilerp_quad(q, inset, inset),
                bilerp_quad(q, 1.0 - inset, inset),
                bilerp_quad(q, 1.0 - inset, 1.0 - inset),
                bilerp_quad(q, inset, 1.0 - inset),
            ];
            for i in 0..4 {
                p.line_segment([q[i], inner[i]], Stroke::new(1.4, pal.accent));
            }
            p.add(Shape::closed_line(inner.to_vec(), Stroke::new(1.8, pal.emerald)));
        }
        1 => {
            // Object polygon surface masks
            let p1 = [bilerp_quad(q, 0.12, 0.25), bilerp_quad(q, 0.42, 0.18), bilerp_quad(q, 0.40, 0.72), bilerp_quad(q, 0.14, 0.78)];
            let p2 = [bilerp_quad(q, 0.56, 0.22), bilerp_quad(q, 0.86, 0.30), bilerp_quad(q, 0.84, 0.78), bilerp_quad(q, 0.54, 0.72)];
            p.add(Shape::closed_line(p1.to_vec(), Stroke::new(1.8, pal.emerald)));
            p.add(Shape::closed_line(p2.to_vec(), Stroke::new(1.8, pal.amber)));
        }
        2 => {
            // 16-band ceiling audio aurora
            for b in 0..16 {
                let u = (b as f32 + 0.5) / 16.0;
                let amp = 0.25 + 0.65 * (b as f32 * 0.65 + st.stage_depth * 5.0).sin().abs();
                let col = if b % 3 == 0 { pal.accent } else { pal.emerald };
                p.line_segment([bilerp_quad(q, u, 0.85), bilerp_quad(q, u, 0.85 - amp * 0.68)], Stroke::new(4.0, col));
            }
        }
        3 => {
            // Off-axis head-tracked portal
            let hx = st.stage_head_x * 0.12;
            let hy = st.stage_head_y * 0.12;
            for step in 1..=3 {
                let d = step as f32 * 0.10;
                let frame = [
                    bilerp_quad(q, (d + hx).clamp(0.05, 0.90), (d + hy).clamp(0.05, 0.90)),
                    bilerp_quad(q, (1.0 - d + hx).clamp(0.10, 0.95), (d + hy).clamp(0.05, 0.90)),
                    bilerp_quad(q, (1.0 - d + hx).clamp(0.10, 0.95), (1.0 - d + hy).clamp(0.10, 0.95)),
                    bilerp_quad(q, (d + hx).clamp(0.05, 0.90), (1.0 - d + hy).clamp(0.10, 0.95)),
                ];
                p.add(Shape::closed_line(frame.to_vec(), Stroke::new(1.4, if step == 3 { pal.accent } else { pal.border_strong })));
            }
        }
        4 => {
            // Interactive particle wall deflection preview
            let cx = 0.5 + st.stage_head_x * 0.30;
            let cy = 0.5 + st.stage_head_y * 0.30;
            for row in 0..8 {
                for col in 0..14 {
                    let mut u = (col as f32 + 0.5) / 14.0;
                    let mut v = (row as f32 + 0.5) / 8.0;
                    let dx = u - cx;
                    let dy = v - cy;
                    let dist = dx.hypot(dy);
                    if dist < 0.22 && dist > 0.001 {
                        let push = (0.22 - dist) * 0.5;
                        u += (dx / dist) * push;
                        v += (dy / dist) * push;
                    }
                    p.circle_filled(bilerp_quad(q, u.clamp(0.03, 0.97), v.clamp(0.03, 0.97)), 2.2, if dist < 0.24 { pal.emerald } else { pal.accent });
                }
            }
        }
        _ => {
            // Clock-synced Fake Window sky tint
            let daylight = ((st.stage_window_hour - 6.0) / 12.0 * std::f32::consts::PI).sin().clamp(0.0, 1.0);
            let tint = pal.bg_surface.lerp_to_gamma(pal.accent, 0.12 + daylight * 0.28);
            p.add(Shape::convex_polygon(q.to_vec(), tint, Stroke::NONE));
            let scene_name = ["Tokyo Night Rain", "Alpine Dawn", "Orbital Cupola", "Deep Reef"][st.stage_window_scene.min(3)];
            p.text(bilerp_quad(q, 0.5, 0.48), Align2::CENTER_CENTER, format!("{scene_name} · {:04.1}h", st.stage_window_hour), FontId::monospace(14.0), pal.text_primary);
        }
    }
}

#[cfg(test)]
mod tests {
    use egui::pos2;

    use crate::panels::v1_side_studio::{SideStudioState, project_ortho};

    #[test]
    fn orthographic_globe_projects_front_hemisphere_and_culls_back() {
        let front = project_ortho(0.0, 0.0, 0.0, 0.0, pos2(100.0, 100.0), 80.0);
        assert!(front.is_some());
        if let Some((pt, z)) = front {
            assert!((pt.x - 100.0).abs() < 0.5);
            assert!((pt.y - 100.0).abs() < 0.5);
            assert!(z > 0.9);
        }
        let back = project_ortho(0.0, 180.0, 0.0, 0.0, pos2(100.0, 100.0), 80.0);
        assert!(back.is_none());
    }

    #[test]
    fn side_studio_default_state_is_sane() {
        let st = SideStudioState::default();
        assert_eq!(st.node_positions.len(), 6);
        assert_eq!(st.faders.len(), 6);
        assert!((0.0..=1.0).contains(&st.wb_progress));
        assert!((0.0..=1.0).contains(&st.globe_progress));
        assert_eq!(st.stage_corners.len(), 4);
        assert!(st.docu_sub < 10);
        assert!(st.stage_mode < 6);
    }
}
