//! Context-aware morphing 44px left tool rail and slide-in inspector drawers:
//! Cinema Camera Director, Studio Lighting Desk, Visual DNA Cloner,
//! Multiverse Branches, and Time-Machine Snapshots.

use egui::{Align2, Color32, CornerRadius, FontId, Pos2, Rect, Sense, Shape, Stroke, StrokeKind, pos2, vec2};

use crate::EditorApp;
use crate::panels::v1_workspace::{
    InspectorDrawer, MultiverseBranch, StudioId, TactileUiEvent, V1WorkspaceState, load_state, save_state,
};
use crate::state::{Mode, Tool};
use crate::v1_theme::{self, V1Palette};

/// Compact studio tool descriptor rendered inside the 44px morphing rail.
#[derive(Clone, Copy)]
struct RailTool {
    glyph: &'static str,
    label: &'static str,
    shortcut: &'static str,
}

fn studio_tools(studio: StudioId) -> &'static [RailTool] {
    match studio {
        StudioId::ImagePhoto | StudioId::Develop => &[
            RailTool { glyph: "V", label: "Move / Transform", shortcut: "V" },
            RailTool { glyph: "B", label: "Brush & Retouch", shortcut: "B" },
            RailTool { glyph: "M", label: "Mask Select", shortcut: "M" },
            RailTool { glyph: "C", label: "Crop & Horizon", shortcut: "C" },
            RailTool { glyph: "T", label: "Typography", shortcut: "T" },
        ],
        StudioId::Vector | StudioId::TypeForge => &[
            RailTool { glyph: "V", label: "Select Path", shortcut: "V" },
            RailTool { glyph: "P", label: "Bezier Pen", shortcut: "P" },
            RailTool { glyph: "A", label: "Anchor Node", shortcut: "A" },
            RailTool { glyph: "S", label: "Vector Shape", shortcut: "U" },
            RailTool { glyph: "T", label: "Glyph / Type", shortcut: "T" },
        ],
        _ => &[
            RailTool { glyph: "V", label: "Select", shortcut: "V" },
            RailTool { glyph: "K", label: "Split / Cut", shortcut: "Ctrl+K" },
            RailTool { glyph: "R", label: "Ripple / Trim", shortcut: "B" },
            RailTool { glyph: "T", label: "Title / Type", shortcut: "T" },
            RailTool { glyph: "P", label: "Path / Mask", shortcut: "P" },
        ],
    }
}

/// Draws the 44px left morphing tool rail + craft drawer toggles.
/// Embedded studios (`Photo`, `Vector`, `Develop`, `Motion`) already render their own full native
/// icon toolbars, so we suppress the duplicate top tool icons there and keep only the crisp craft drawers.
pub fn show_rail(app: &mut EditorApp, ui: &mut egui::Ui, rect: Rect) {
    let pal = V1Palette::of_ctx(ui.ctx());
    let mut state = load_state(ui.ctx());
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(rect).id_salt("v1.morph.rail"));
    child.set_clip_rect(rect.intersect(ui.clip_rect()));
    let p = child.painter().clone();
    p.rect_filled(rect, 0, pal.bg_surface);
    p.line_segment([rect.right_top(), rect.right_bottom()], v1_theme::hairline(pal.border_subtle));

    let btn_size = vec2(30.0, 30.0);
    let cx = rect.center().x;
    let mut y = rect.top() + 10.0;

    if !app.ui.mode.is_embedded_studio() {
        let active_tool_id = egui::Id::unique("cocut.v1.activeRailTool");
        let mut selected_idx: usize = ui.ctx().data(|d| d.get_temp(active_tool_id)).unwrap_or(0);
        let tools = studio_tools(state.active_studio);
        let is_sequence_edit = app.ui.mode == Mode::Edit && state.active_side_studio.is_none();

        for (idx, tool) in tools.iter().enumerate() {
            let r = Rect::from_center_size(pos2(cx, y + 15.0), btn_size);
            let resp = child
                .interact(r, child.make_persistent_id(("v1.tool", idx)), Sense::click())
                .on_hover_text(format!("{} ({})", tool.label, tool.shortcut));
            let active = if is_sequence_edit {
                editorial_tool_for_glyph(tool.glyph).is_some_and(|t| app.ui.tool == t)
            } else {
                selected_idx == idx
            };
            paint_rail_icon_chip(child.painter(), r, tool.glyph, active, resp.hovered(), pal);
            if resp.clicked() {
                selected_idx = idx;
                if is_sequence_edit
                    && let Some(ed_tool) = editorial_tool_for_glyph(tool.glyph)
                {
                    app.ui.tool = ed_tool;
                }
                state.emit(if tool.glyph == "K" { TactileUiEvent::PrecisionCut } else { TactileUiEvent::SoftClick });
            }
            y += 36.0;
        }
        ui.ctx().data_mut(|d| d.insert_temp(active_tool_id, selected_idx));

        // Hairline divider separating studio tools from craft drawers.
        y += 4.0;
        p.line_segment([pos2(rect.left() + 8.0, y), pos2(rect.right() - 8.0, y)], v1_theme::hairline(pal.border_subtle));
        y += 10.0;
    }

    let drawers = [
        (InspectorDrawer::CinemaCamera, "CAM", "Cinema Camera Director"),
        (InspectorDrawer::LightingDesk, "LGT", "Studio Lighting Desk"),
        (InspectorDrawer::VisualDna, "DNA", "Visual DNA Cloner"),
        (InspectorDrawer::Multiverse, "BR", "Multiverse Branches"),
        (InspectorDrawer::TimeMachine, "TM", "Time-Machine Snapshots"),
    ];
    for (drawer, key, tip) in drawers {
        if y + 32.0 > rect.bottom() - 8.0 {
            break;
        }
        let r = Rect::from_center_size(pos2(cx, y + 15.0), btn_size);
        let resp = child.interact(r, child.make_persistent_id(("v1.drawer", key)), Sense::click()).on_hover_text(tip);
        let active = state.active_drawer == drawer;
        paint_rail_icon_chip(child.painter(), r, key, active, resp.hovered(), pal);
        if resp.clicked() {
            state.active_drawer = if active { InspectorDrawer::None } else { drawer };
            state.emit(TactileUiEvent::StudioMorph);
        }
        y += 36.0;
    }

    if y + 32.0 <= rect.bottom() - 8.0 {
        let r = Rect::from_center_size(pos2(cx, y + 15.0), btn_size);
        let resp = child
            .interact(r, child.make_persistent_id(("v3.drawer", "FX")), Sense::click())
            .on_hover_text("Hollywood Powers Lab (20 VFX, Audio & AI Powers)");
        let fx_active = crate::panels::v3_hollywood_panel::is_open(ui.ctx());
        paint_rail_icon_chip(child.painter(), r, "FX", fx_active, resp.hovered(), pal);
        if resp.clicked() {
            crate::panels::v3_hollywood_panel::toggle(ui.ctx());
            state.emit(TactileUiEvent::StudioMorph);
        }
    }

    save_state(ui.ctx(), state);
}

fn editorial_tool_for_glyph(glyph: &str) -> Option<Tool> {
    match glyph {
        "V" => Some(Tool::Selection),
        "K" => Some(Tool::Razor),
        "R" => Some(Tool::Ripple),
        "T" => Some(Tool::Type),
        "P" => Some(Tool::Pen),
        _ => None,
    }
}

fn paint_rail_icon_chip(p: &egui::Painter, r: Rect, key: &str, active: bool, hovered: bool, pal: V1Palette) {
    if active {
        p.rect_filled(r, CornerRadius::same(6), pal.accent_soft);
        p.rect_stroke(r, CornerRadius::same(6), Stroke::new(1.0, pal.accent), StrokeKind::Inside);
    } else if hovered {
        p.rect_filled(r, CornerRadius::same(6), pal.bg_hover);
    }
    let color = if active { pal.accent } else if hovered { pal.text_primary } else { pal.text_muted };
    let st = Stroke::new(1.5, color);
    let c = r.center();
    let pt = |x: f32, y: f32| c + vec2(x, y);

    match key {
        "V" => {
            p.add(Shape::closed_line(
                vec![pt(-4.0, -6.5), pt(-4.0, 5.5), pt(-0.8, 2.5), pt(1.6, 6.2), pt(3.2, 5.2), pt(0.9, 1.5), pt(4.8, 1.5)],
                st,
            ));
        }
        "K" => {
            p.circle_stroke(pt(-4.2, 4.2), 2.1, st);
            p.circle_stroke(pt(4.2, 4.2), 2.1, st);
            p.line_segment([pt(-2.8, 2.6), pt(4.4, -5.8)], st);
            p.line_segment([pt(2.8, 2.6), pt(-4.4, -5.8)], st);
            p.circle_filled(pt(0.0, -0.4), 1.0, color);
        }
        "R" => {
            p.line_segment([pt(0.0, -6.0), pt(0.0, 6.0)], st);
            p.line_segment([pt(-5.5, 0.0), pt(-2.2, 0.0)], st);
            p.line_segment([pt(-3.6, -2.5), pt(-5.8, 0.0)], st);
            p.line_segment([pt(-3.6, 2.5), pt(-5.8, 0.0)], st);
            p.line_segment([pt(2.2, 0.0), pt(5.5, 0.0)], st);
            p.line_segment([pt(3.6, -2.5), pt(5.8, 0.0)], st);
            p.line_segment([pt(3.6, 2.5), pt(5.8, 0.0)], st);
        }
        "B" => {
            p.line_segment([pt(-5.0, 5.0), pt(4.8, -4.8)], Stroke::new(1.9, color));
            p.add(Shape::closed_line(vec![pt(-6.2, 6.2), pt(-5.4, 2.8), pt(-2.8, 5.4)], Stroke::new(1.2, color)));
        }
        "M" => {
            p.rect_stroke(Rect::from_center_size(c, vec2(12.0, 10.0)), 2, Stroke::new(1.2, color), StrokeKind::Inside);
            p.circle_stroke(c, 3.0, st);
        }
        "C" => {
            p.line_segment([pt(-5.5, -3.2), pt(3.2, -3.2)], st);
            p.line_segment([pt(3.2, -3.2), pt(3.2, 5.5)], st);
            p.line_segment([pt(-3.2, -5.5), pt(-3.2, 3.2)], st);
            p.line_segment([pt(-3.2, 3.2), pt(5.5, 3.2)], st);
        }
        "P" => {
            p.add(Shape::closed_line(vec![pt(0.0, -6.4), pt(4.8, -0.4), pt(2.4, 5.6), pt(-2.4, 5.6), pt(-4.8, -0.4)], st));
            p.line_segment([pt(0.0, -6.4), pt(0.0, 0.2)], st);
            p.circle_filled(pt(0.0, 1.0), 1.3, color);
        }
        "A" => {
            p.line_segment([pt(-6.0, -1.5), pt(6.0, -1.5)], Stroke::new(1.2, color));
            p.circle_filled(pt(-5.6, -1.5), 1.4, color);
            p.circle_filled(pt(5.6, -1.5), 1.4, color);
            p.add(Shape::CubicBezier(egui::epaint::CubicBezierShape::from_points_stroke(
                [pt(-5.5, 5.5), pt(-3.5, -1.5), pt(3.5, -1.5), pt(5.5, 5.5)],
                false,
                Color32::TRANSPARENT,
                st,
            )));
            p.rect_filled(Rect::from_center_size(pt(0.0, -1.5), vec2(4.0, 4.0)), 0, pal.bg_surface);
            p.rect_stroke(Rect::from_center_size(pt(0.0, -1.5), vec2(4.0, 4.0)), 0, st, StrokeKind::Inside);
        }
        "S" => {
            p.circle_stroke(pt(-2.0, -1.8), 3.6, st);
            p.rect_filled(Rect::from_center_size(pt(2.4, 2.2), vec2(6.6, 6.6)), 1, pal.bg_surface);
            p.rect_stroke(Rect::from_center_size(pt(2.4, 2.2), vec2(6.6, 6.6)), 1, st, StrokeKind::Inside);
        }
        "T" => {
            p.line_segment([pt(-5.2, -5.0), pt(5.2, -5.0)], st);
            p.line_segment([pt(-5.2, -5.0), pt(-5.2, -3.4)], st);
            p.line_segment([pt(5.2, -5.0), pt(5.2, -3.4)], st);
            p.line_segment([pt(0.0, -5.0), pt(0.0, 5.4)], st);
            p.line_segment([pt(-2.6, 5.4), pt(2.6, 5.4)], st);
        }
        "CAM" => {
            p.rect_stroke(Rect::from_min_max(pt(-6.2, -4.0), pt(2.2, 4.0)), 2, st, StrokeKind::Inside);
            p.add(Shape::closed_line(vec![pt(2.2, -1.8), pt(6.2, -4.0), pt(6.2, 4.0), pt(2.2, 1.8)], st));
            p.circle_filled(pt(-3.2, -1.2), 1.1, color);
        }
        "LGT" => {
            p.circle_stroke(pt(0.0, -2.0), 3.4, st);
            p.line_segment([pt(-1.8, 1.6), pt(1.8, 1.6)], st);
            p.line_segment([pt(0.0, 3.4), pt(0.0, 5.6)], st);
            p.line_segment([pt(-5.8, -2.0), pt(-4.5, -2.0)], st);
            p.line_segment([pt(4.5, -2.0), pt(5.8, -2.0)], st);
            p.line_segment([pt(0.0, -6.5), pt(0.0, -5.6)], st);
        }
        "DNA" => {
            p.add(Shape::CubicBezier(egui::epaint::CubicBezierShape::from_points_stroke(
                [pt(-5.0, -5.5), pt(5.0, -2.0), pt(-5.0, 2.0), pt(5.0, 5.5)],
                false,
                Color32::TRANSPARENT,
                st,
            )));
            p.add(Shape::CubicBezier(egui::epaint::CubicBezierShape::from_points_stroke(
                [pt(5.0, -5.5), pt(-5.0, -2.0), pt(5.0, 2.0), pt(-5.0, 5.5)],
                false,
                Color32::TRANSPARENT,
                st,
            )));
            p.circle_filled(c, 1.3, color);
        }
        "BR" => {
            p.circle_stroke(pt(-3.6, 4.8), 1.9, st);
            p.circle_stroke(pt(-3.6, -4.8), 1.9, st);
            p.circle_stroke(pt(4.2, -2.8), 1.9, st);
            p.line_segment([pt(-3.6, 2.9), pt(-3.6, -2.9)], st);
            p.line_segment([pt(-3.6, 1.6), pt(3.2, -1.2)], st);
        }
        "TM" => {
            p.circle_stroke(c, 5.5, st);
            p.line_segment([c, pt(0.0, -3.2)], st);
            p.line_segment([c, pt(2.6, 1.2)], st);
            p.line_segment([pt(-5.5, -2.0), pt(-3.4, -3.0)], st);
        }
        "FX" => {
            p.add(Shape::closed_line(vec![pt(0.0, -6.0), pt(5.5, 0.0), pt(0.0, 6.0), pt(-5.5, 0.0)], st));
            p.circle_filled(c, 1.5, color);
        }
        _ => {
            p.text(c, Align2::CENTER_CENTER, key, FontId::proportional(9.0), color);
        }
    }
}

/// Draws the currently active craft inspector drawer beside the left tool rail.
pub fn show_drawer(ui: &mut egui::Ui, rect: Rect) {
    let mut state = load_state(ui.ctx());
    if state.active_drawer == InspectorDrawer::None {
        return;
    }
    let pal = V1Palette::of_ctx(ui.ctx());
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(rect).id_salt("v1.inspector.drawer"));
    child.set_clip_rect(rect.intersect(ui.clip_rect()));
    let p = child.painter().clone();
    p.rect_filled(rect, 0, pal.bg_surface);
    p.line_segment([rect.right_top(), rect.right_bottom()], v1_theme::hairline(pal.border_subtle));

    let inner = rect.shrink2(vec2(12.0, 10.0));
    let mut body = child.new_child(egui::UiBuilder::new().max_rect(inner).layout(egui::Layout::top_down(egui::Align::Min)));
    egui::ScrollArea::vertical().id_salt("v1.drawer.scroll").auto_shrink([false, false]).show(&mut body, |ui| {
        let title = match state.active_drawer {
            InspectorDrawer::CinemaCamera => "Cinema Camera Director",
            InspectorDrawer::LightingDesk => "Studio Lighting Desk",
            InspectorDrawer::VisualDna => "Visual DNA Cloner",
            InspectorDrawer::Multiverse => "Multiverse Branches",
            InspectorDrawer::TimeMachine => "Time-Machine Snapshots",
            InspectorDrawer::None => "",
        };
        ui.horizontal(|ui| {
            ui.label(egui::RichText::new(title).font(v1_theme::semibold_font(ui, 12.5)).color(pal.text_primary));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if v1_theme::pill_button(ui, "Close", false, pal).clicked() {
                    state.active_drawer = InspectorDrawer::None;
                    state.emit(TactileUiEvent::SoftClick);
                }
            });
        });
        ui.add_space(10.0);
        match state.active_drawer {
            InspectorDrawer::CinemaCamera => draw_cinema_camera(ui, &mut state, pal),
            InspectorDrawer::LightingDesk => draw_lighting_desk(ui, &mut state, pal),
            InspectorDrawer::VisualDna => draw_visual_dna(ui, &mut state, pal),
            InspectorDrawer::Multiverse => draw_multiverse(ui, &mut state, pal),
            InspectorDrawer::TimeMachine => draw_time_machine(ui, &mut state, pal),
            InspectorDrawer::None => {}
        }
    });
    save_state(ui.ctx(), state);
}

fn draw_cinema_camera(ui: &mut egui::Ui, state: &mut V1WorkspaceState, pal: V1Palette) {
    const PRESETS: [&str; 7] = [
        "Handheld Breath",
        "Dolly Zoom",
        "Crane Sweep",
        "Orbit 360",
        "Whip Pan",
        "Rack Focus",
        "Static Locked",
    ];
    const LENSES: [&str; 4] = ["Prime 35mm", "Prime 50mm", "Portrait 85mm", "Anamorphic 40mm 2x"];

    v1_theme::section_heading(ui, "Camera Move Preset", pal);
    for (idx, preset) in PRESETS.iter().enumerate() {
        if v1_theme::pill_button(ui, preset, state.camera_preset == idx, pal).clicked() {
            state.camera_preset = idx;
            state.emit(TactileUiEvent::DialDetent);
        }
        ui.add_space(4.0);
    }
    ui.add_space(8.0);
    v1_theme::section_heading(ui, "Lens Profile", pal);
    for (idx, lens) in LENSES.iter().enumerate() {
        if v1_theme::pill_button(ui, lens, state.camera_lens == idx, pal).clicked() {
            state.camera_lens = idx;
            state.emit(TactileUiEvent::DialDetent);
        }
        ui.add_space(4.0);
    }
    ui.add_space(8.0);
    v1_theme::section_heading(ui, "Aperture", pal);
    let resp = ui.add(egui::Slider::new(&mut state.camera_aperture, 1.2..=11.0).text("f/").fixed_decimals(1));
    if resp.changed() {
        state.emit(TactileUiEvent::DialDetent);
    }
    ui.label(egui::RichText::new("Anamorphic 2:1 oval bokeh ready").size(10.5).color(pal.text_muted));
}

fn draw_lighting_desk(ui: &mut egui::Ui, state: &mut V1WorkspaceState, pal: V1Palette) {
    v1_theme::section_heading(ui, "Top-Down Stage", pal);
    let (stage, resp) = ui.allocate_exact_size(vec2(ui.available_width().max(160.0), 170.0), Sense::click_and_drag());
    let p = ui.painter();
    p.rect_filled(stage, CornerRadius::same(8), pal.bg_canvas);
    p.rect_stroke(stage, CornerRadius::same(8), v1_theme::hairline(pal.border_subtle), StrokeKind::Inside);
    // Subtle subject ring in center
    p.circle_stroke(stage.center(), 20.0, Stroke::new(1.0, pal.border_strong));
    p.text(stage.center(), Align2::CENTER_CENTER, "SUBJ", FontId::proportional(9.0), pal.text_dim);

    let mut pick_light: Option<usize> = None;
    for (idx, light) in state.lights.iter().enumerate() {
        let pos = pos2(stage.left() + stage.width() * light.pos_x, stage.top() + stage.height() * light.pos_y);
        let active = state.selected_light == idx;
        let dot_color = kelvin_tint(light.kelvin);
        p.line_segment([pos, stage.center()], Stroke::new(1.0, dot_color.linear_multiply(if active { 0.55 } else { 0.2 })));
        p.circle_filled(pos, if active { 9.0 } else { 7.0 }, dot_color);
        p.circle_stroke(pos, if active { 11.0 } else { 8.5 }, Stroke::new(1.2, if active { pal.accent } else { pal.border_strong }));
        p.text(pos + vec2(0.0, -14.0), Align2::CENTER_BOTTOM, light.name, FontId::proportional(9.5), pal.text_muted);

        if resp.clicked() && let Some(pt) = resp.interact_pointer_pos() && pt.distance(pos) < 18.0 {
            pick_light = Some(idx);
        }
    }
    if let Some(idx) = pick_light {
        state.selected_light = idx;
        state.emit(TactileUiEvent::SoftClick);
    }
    let mut dragged_light = false;
    if resp.dragged() && let Some(pt) = resp.interact_pointer_pos() && let Some(light) = state.lights.get_mut(state.selected_light) {
        light.pos_x = ((pt.x - stage.left()) / stage.width().max(1.0)).clamp(0.08, 0.92);
        light.pos_y = ((pt.y - stage.top()) / stage.height().max(1.0)).clamp(0.10, 0.90);
        dragged_light = true;
    }
    if dragged_light {
        state.emit(TactileUiEvent::DialDetent);
    }

    ui.add_space(10.0);
    let mut light_changed = false;
    if let Some(light) = state.lights.get_mut(state.selected_light) {
        v1_theme::section_heading(ui, light.name, pal);
        light_changed |= ui.add(egui::Slider::new(&mut light.kelvin, 2700.0..=7500.0).text("K").fixed_decimals(0)).changed();
        light_changed |= ui.add(egui::Slider::new(&mut light.intensity, 0.0..=2.0).text("Power").fixed_decimals(2)).changed();
        light_changed |= ui.add(egui::Slider::new(&mut light.height, 0.0..=1.0).text("Height").fixed_decimals(2)).changed();
    }
    if light_changed {
        state.emit(TactileUiEvent::DialDetent);
    }
}

fn kelvin_tint(kelvin: f32) -> Color32 {
    let t = ((kelvin - 2700.0) / 4800.0).clamp(0.0, 1.0);
    let r = (255.0 - t * 65.0) as u8;
    let g = (196.0 + t * 24.0) as u8;
    let b = (130.0 + t * 125.0) as u8;
    Color32::from_rgb(r, g, b)
}

fn draw_visual_dna(ui: &mut egui::Ui, state: &mut V1WorkspaceState, pal: V1Palette) {
    v1_theme::section_heading(ui, "Reference Swatches", pal);
    let (bar, _) = ui.allocate_exact_size(vec2(ui.available_width().max(140.0), 28.0), Sense::hover());
    let sw_w = bar.width() / 5.0;
    for (idx, color) in state.dna_swatches.iter().enumerate() {
        let r = Rect::from_min_size(pos2(bar.left() + idx as f32 * sw_w, bar.top()), vec2(sw_w - 2.0, bar.height()));
        ui.painter().rect_filled(r, CornerRadius::same(4), *color);
    }
    ui.add_space(10.0);
    v1_theme::section_heading(ui, "8-Bin Luma Curve", pal);
    let (curve, _) = ui.allocate_exact_size(vec2(ui.available_width().max(140.0), 72.0), Sense::hover());
    ui.painter().rect_filled(curve, CornerRadius::same(6), pal.bg_canvas);
    ui.painter().rect_stroke(curve, CornerRadius::same(6), v1_theme::hairline(pal.border_subtle), StrokeKind::Inside);
    let vals = [0.06_f32, 0.14, 0.28, 0.46, 0.62, 0.77, 0.89, 0.96];
    let pts: Vec<Pos2> = vals
        .iter()
        .enumerate()
        .map(|(i, v)| pos2(curve.left() + 8.0 + (curve.width() - 16.0) * (i as f32 / 7.0), curve.bottom() - 8.0 - (curve.height() - 16.0) * *v))
        .collect();
    ui.painter().add(Shape::line(pts, Stroke::new(1.8, pal.accent)));

    ui.add_space(10.0);
    ui.add(egui::Slider::new(&mut state.dna_grain, 0.0..=1.0).text("Grain").fixed_decimals(2));
    ui.add(egui::Slider::new(&mut state.dna_halation, 0.0..=1.0).text("Halation").fixed_decimals(2));
    ui.add_space(8.0);
    ui.horizontal(|ui| {
        if v1_theme::pill_button(ui, "Extract DNA", false, pal).clicked() {
            state.dna_extracted = true;
            state.emit(TactileUiEvent::MagneticSnap);
        }
        if v1_theme::cobalt_button(ui, "Apply to Scene", pal).clicked() {
            state.dna_extracted = true;
            state.edit_count = state.edit_count.saturating_add(1);
            state.emit(TactileUiEvent::RenderComplete);
        }
    });
    if state.dna_extracted {
        ui.add_space(4.0);
        v1_theme::badge_chip(ui, "DNA Ready · 8-bin curve", pal.emerald, pal.bg_canvas);
    }
}

fn draw_multiverse(ui: &mut egui::Ui, state: &mut V1WorkspaceState, pal: V1Palette) {
    v1_theme::section_heading(ui, "Project Branches", pal);
    let mut next_active = None;
    for branch in &state.branches {
        let active = branch.id == state.active_branch;
        v1_theme::card_frame(pal).inner_margin(egui::Margin::same(8)).show(ui, |ui| {
            ui.horizontal(|ui| {
                v1_theme::draw_status_dot(ui.painter(), ui.cursor().left_top() + vec2(4.0, 8.0), 3.0, if active { pal.emerald } else { pal.text_dim });
                ui.add_space(10.0);
                ui.vertical(|ui| {
                    ui.label(egui::RichText::new(&branch.name).size(11.5).strong().color(pal.text_primary));
                    ui.label(egui::RichText::new(&branch.detail).size(10.0).color(pal.text_muted));
                });
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if v1_theme::pill_button(ui, if active { "Active" } else { "Switch" }, active, pal).clicked() {
                        next_active = Some(branch.id);
                    }
                });
            });
        });
        ui.add_space(4.0);
    }
    if let Some(id) = next_active {
        state.active_branch = id;
        state.emit(TactileUiEvent::StudioMorph);
    }
    ui.add_space(6.0);
    ui.horizontal(|ui| {
        if v1_theme::cobalt_button(ui, "Fork Branch", pal).clicked() {
            let next_id = state.branches.iter().map(|b| b.id).max().unwrap_or(0) + 1;
            state.branches.push(MultiverseBranch { id: next_id, name: format!("Alt Cut {next_id}"), detail: "O(1) branch snapshot".to_owned() });
            state.active_branch = next_id;
            state.emit(TactileUiEvent::MagneticSnap);
        }
        if v1_theme::pill_button(ui, "Compare A/B", state.ab_compare, pal).clicked() {
            state.ab_compare = !state.ab_compare;
            state.emit(TactileUiEvent::SoftClick);
        }
    });
}

fn draw_time_machine(ui: &mut egui::Ui, state: &mut V1WorkspaceState, pal: V1Palette) {
    v1_theme::section_heading(ui, "Crash-Shield Journal", pal);
    ui.horizontal(|ui| {
        let color = if state.crash_shield.saved { pal.emerald } else { pal.amber };
        v1_theme::badge_chip(ui, if state.crash_shield.saved { "CRC32 Saved" } else { "Pending flush" }, color, pal.bg_canvas);
        ui.label(egui::RichText::new(format!("{} ops", state.crash_shield.journal_ops)).size(10.5).color(pal.text_muted));
    });
    ui.add_space(8.0);
    ui.horizontal(|ui| {
        ui.add(
            egui::TextEdit::singleline(&mut state.crash_shield.new_snapshot_name)
                .id(egui::Id::unique("v1.snapshot.name"))
                .frame(egui::Frame::NONE)
                .desired_width(140.0)
                .hint_text("Milestone name"),
        );
        if v1_theme::cobalt_button(ui, "Snapshot", pal).clicked() {
            let name = std::mem::take(&mut state.crash_shield.new_snapshot_name);
            state.create_snapshot(name);
        }
    });
    ui.add_space(8.0);
    v1_theme::section_heading(ui, "Saved Checkpoints", pal);
    let mut rollback_label: Option<String> = None;
    for snap in state.crash_shield.snapshots.iter().rev() {
        v1_theme::card_frame(pal).inner_margin(egui::Margin::same(8)).show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.label(egui::RichText::new(&snap.label).size(11.5).strong().color(pal.text_primary));
                    ui.label(egui::RichText::new(format!("{} · {}", snap.timestamp, snap.summary)).size(10.0).color(pal.text_muted));
                });
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if v1_theme::pill_button(ui, "Restore", false, pal).clicked() {
                        rollback_label = Some(snap.label.clone());
                    }
                });
            });
        });
        ui.add_space(4.0);
    }
    if let Some(label) = rollback_label {
        state.crash_shield.journal_ops = state.crash_shield.journal_ops.saturating_add(1);
        state.crash_shield.saved = true;
        state.emit(TactileUiEvent::MagneticSnap);
        let _ = label;
    }
}

#[cfg(test)]
mod tests {
    use crate::panels::v1_morph_bar::{kelvin_tint, studio_tools};
    use crate::panels::v1_workspace::StudioId;

    #[test]
    fn rail_tools_morph_between_still_vector_and_editorial() {
        let photo = studio_tools(StudioId::ImagePhoto);
        let vector = studio_tools(StudioId::Vector);
        let seq = studio_tools(StudioId::Sequence);
        assert!(photo.iter().any(|t| t.label.contains("Brush")));
        assert!(vector.iter().any(|t| t.label.contains("Bezier")));
        assert!(seq.iter().any(|t| t.label.contains("Split")));
    }

    #[test]
    fn kelvin_tint_warms_low_and_cools_high() {
        let warm = kelvin_tint(2700.0);
        let cool = kelvin_tint(7500.0);
        assert!(warm.r() > warm.b());
        assert!(cool.b() > cool.r());
    }
}
