//! CoCut Video launcher strip on Home: Video Edit, Hollywood FX Lab, DocuForge, and Storyboard.

use egui::{Align2, Color32, FontId, Pos2, Rect, Stroke, StrokeKind, pos2, vec2};
use serde_json::json;

use crate::EditorApp;
use crate::panels::v1_workspace::StudioId;
use crate::state::Mode;

use super::{Colors, font, hit};

/// Which inline preset drawer is currently expanded on Home.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum CreateDrawer {
    #[default]
    None,
    Photo,
    Vector,
}

/// Presets and custom form state kept across frames on Home.
#[derive(Clone, Debug)]
pub(super) struct CreateState {
    pub drawer: CreateDrawer,
    pub custom_open: bool,
    pub custom_name: String,
    pub custom_width: String,
    pub custom_height: String,
}

impl Default for CreateState {
    fn default() -> Self {
        Self {
            drawer: CreateDrawer::None,
            custom_open: false,
            custom_name: String::new(),
            custom_width: "1920".into(),
            custom_height: "1080".into(),
        }
    }
}

/// Action requested from the Home launcher strip, preset tray, or specialty studio grid.
#[derive(Clone, Debug)]
pub(super) enum CreateAction {
    VideoProject,
    MotionComp,
    HollywoodLab,
    PhotoDoc { name: String, width: u32, height: u32 },
    VectorDoc { name: String, width: u32, height: u32 },
    PhotoLibrary,
    OpenStudio(StudioId),
    OpenModStore,
}

#[derive(Clone, Copy)]
struct CanvasPreset {
    key: &'static str,
    title: &'static str,
    subtitle: &'static str,
    width: u32,
    height: u32,
}

#[allow(dead_code)]
const PHOTO_PRESETS: [CanvasPreset; 4] = [
    CanvasPreset { key: "home.preset.photo.youtube", title: "YouTube Thumbnail", subtitle: "1280 × 720 · 16:9", width: 1280, height: 720 },
    CanvasPreset { key: "home.preset.photo.instagram", title: "Instagram Post", subtitle: "1080 × 1080 · 1:1", width: 1080, height: 1080 },
    CanvasPreset { key: "home.preset.photo.poster", title: "Poster / Print", subtitle: "2480 × 3508 · A4 300 DPI", width: 2480, height: 3508 },
    CanvasPreset { key: "home.preset.photo.4k", title: "4K Canvas", subtitle: "3840 × 2160 · UHD", width: 3840, height: 2160 },
];

#[allow(dead_code)]
const VECTOR_PRESETS: [CanvasPreset; 3] = [
    CanvasPreset { key: "home.preset.vector.logo", title: "Logo / Brand", subtitle: "1024 × 1024 · Square", width: 1024, height: 1024 },
    CanvasPreset { key: "home.preset.vector.icons", title: "Icon Grid", subtitle: "512 × 512 · 24px Grid", width: 512, height: 512 },
    CanvasPreset { key: "home.preset.vector.web", title: "Web Artboards", subtitle: "1440 × 900 · Desktop", width: 1440, height: 900 },
];

/// Bundled specialty studios shown on CoCut Video Home.
const SPECIALTY_STUDIOS: [StudioId; 2] = [
    StudioId::DocuForge,
    StudioId::Storyboard,
];

/// Draws the 4 CoCut Video workspace cards (Video Edit, Hollywood FX Lab, DocuForge, Storyboard).
/// Returns `(next_y, Option<CreateAction>)`.
pub(super) fn show(
    ui: &mut egui::Ui,
    left: f32,
    right: f32,
    top: f32,
    scale: f32,
    c: Colors,
    state: &mut CreateState,
) -> (f32, Option<CreateAction>) {
    let width = (right - left).max(120.0);
    let mut action = None;
    let gap = (10.0 * scale).round();
    let card_h = (68.0 * scale).round().max(54.0);
    let cols = if width < 560.0 { 2 } else { 4 };
    let card_w = ((width - gap * (cols as f32 - 1.0)) / cols as f32).max(96.0);

    // Section heading: CoCut Video Workspaces
    ui.painter().text(
        pos2(left, top + 8.0),
        Align2::LEFT_CENTER,
        "CoCut Video Workspaces",
        font(12.5),
        c.muted,
    );
    let cards_top = top + 22.0;

    let cards: [(&str, &str, &str, &str, bool); 4] = [
        ("home.create.video", "Video Edit", "Editorial timeline & color", "video", false),
        ("home.create.hollywood", "Hollywood FX Lab", "20 powers & 9 GPU shaders", "motion", false),
        ("home.specialty.docuforge", "DocuForge", "10-in-1 documentary studio", "photo", false),
        ("home.specialty.storyboard", "Storyboard", "Visual shot board & beats", "vector", false),
    ];

    let mut max_bottom = cards_top;
    for (idx, (key, title, sub, icon_kind, active)) in cards.iter().enumerate() {
        let col = idx % cols;
        let row = idx / cols;
        let x = left + col as f32 * (card_w + gap);
        let y = cards_top + row as f32 * (card_h + gap);
        let rect = Rect::from_min_size(pos2(x, y), vec2(card_w, card_h));
        max_bottom = max_bottom.max(rect.bottom());
        let spec = CardSpec { key, title, subtitle: sub, icon_kind, active: *active };
        if draw_studio_card(ui, rect, &spec, scale, c).clicked() {
            state.drawer = CreateDrawer::None;
            match idx {
                0 => action = Some(CreateAction::VideoProject),
                1 => action = Some(CreateAction::HollywoodLab),
                2 => action = Some(CreateAction::OpenStudio(SPECIALTY_STUDIOS[0])),
                _ => action = Some(CreateAction::OpenStudio(SPECIALTY_STUDIOS[1])),
            }
        }
    }

    let _ = state.custom_open;
    (max_bottom, action)
}

struct CardSpec<'a> {
    key: &'a str,
    title: &'a str,
    subtitle: &'a str,
    icon_kind: &'a str,
    active: bool,
}

fn draw_studio_card(ui: &mut egui::Ui, r: Rect, spec: &CardSpec<'_>, scale: f32, c: Colors) -> egui::Response {
    let CardSpec { key, title, subtitle, icon_kind, active } = *spec;
    let resp = hit(ui, r, key, title, Some(active));
    let p = ui.painter().with_clip_rect(r.intersect(ui.clip_rect()));
    let hot = resp.hovered() || resp.is_pointer_button_down_on();
    let bg = if active {
        c.hover.lerp_to_gamma(c.mint, 0.14)
    } else if hot {
        c.hover
    } else {
        c.surface.lerp_to_gamma(c.hover, 0.48)
    };
    let border = if active {
        c.mint
    } else if hot {
        c.muted
    } else {
        c.line.lerp_to_gamma(c.ink, 0.14)
    };
    p.rect_filled(r, 8, bg);
    p.rect_stroke(r, 8, Stroke::new(if active { 1.5 } else { 1.0 }, border), StrokeKind::Inside);
    if resp.has_focus() {
        ui.painter().rect_stroke(r.expand(2.0), 9, Stroke::new(1.4, c.mint), StrokeKind::Outside);
    }

    let icon_center = pos2(r.left() + 24.0 * scale, r.center().y);
    draw_studio_icon(&p, icon_center, 0.88 * scale, icon_kind, if active || hot { c.mint } else { c.ink });

    let text_x = r.left() + 44.0 * scale;
    let title_size = (14.5 * scale).clamp(12.0, 15.0);
    let sub_size = (11.5 * scale).clamp(10.0, 12.5);
    let show_sub = r.height() >= 48.0 && r.width() >= 120.0;
    if show_sub {
        p.text(pos2(text_x, r.center().y - 8.5 * scale), Align2::LEFT_CENTER, title, font(title_size), c.ink);
        p.text(pos2(text_x, r.center().y + 10.0 * scale), Align2::LEFT_CENTER, subtitle, FontId::proportional(sub_size), c.muted);
    } else {
        p.text(pos2(text_x, r.center().y), Align2::LEFT_CENTER, title, font(title_size), c.ink);
    }
    resp
}

fn draw_studio_icon(p: &egui::Painter, center: Pos2, s: f32, kind: &str, color: Color32) {
    let pt = |x: f32, y: f32| center + vec2(x, y) * s;
    let st = Stroke::new((1.6 * s).max(1.2), color);
    match kind {
        "video" => {
            p.rect_stroke(Rect::from_center_size(center, vec2(18.0, 14.0) * s), 2, st, StrokeKind::Middle);
            p.add(egui::Shape::closed_line(vec![pt(-2.5, -3.5), pt(4.5, 0.0), pt(-2.5, 3.5)], st));
        }
        "motion" => {
            p.add(egui::Shape::closed_line(vec![pt(0.0, -9.0), pt(9.0, 0.0), pt(0.0, 9.0), pt(-9.0, 0.0)], st));
            p.circle_filled(center, 2.2 * s, color);
        }
        "photo" => {
            p.rect_stroke(Rect::from_center_size(center, vec2(18.0, 14.0) * s), 2, st, StrokeKind::Middle);
            p.add(egui::Shape::line(vec![pt(-7.0, 5.0), pt(-2.0, -1.0), pt(2.0, 3.0), pt(5.0, 0.0), pt(8.0, 5.0)], st));
            p.circle_filled(pt(-4.0, -3.0), 1.6 * s, color);
        }
        "vector" => {
            p.add(egui::Shape::closed_line(vec![pt(0.0, -9.0), pt(7.0, 2.0), pt(0.0, 9.0), pt(-7.0, 2.0)], st));
            p.line_segment([pt(0.0, -9.0), pt(0.0, 1.0)], st);
            p.circle_filled(pt(0.0, 1.5), 1.8 * s, color);
        }
        _ => {
            p.circle_stroke(center, 8.0 * s, st);
            p.circle_stroke(center, 3.2 * s, st);
            for k in 0..4 {
                let a = k as f32 * std::f32::consts::FRAC_PI_2;
                p.line_segment([pt(a.cos() * 3.5, a.sin() * 3.5), pt(a.cos() * 8.0, a.sin() * 8.0)], st);
            }
        }
    }
}

#[allow(dead_code)]
fn show_preset_tray(
    ui: &mut egui::Ui,
    left: f32,
    right: f32,
    top: f32,
    scale: f32,
    c: Colors,
    state: &mut CreateState,
) -> (f32, Option<CreateAction>) {
    let is_photo = state.drawer == CreateDrawer::Photo;
    let presets: &[CanvasPreset] = if is_photo { &PHOTO_PRESETS } else { &VECTOR_PRESETS };
    let width = (right - left).max(160.0);
    let pad = (12.0 * scale).round();
    let gap = (8.0 * scale).round();
    let pill_h = (44.0 * scale).round().max(38.0);
    let custom_row_h = if state.custom_open { (42.0 * scale).round().max(36.0) + gap } else { 0.0 };
    let count = presets.len() + 1;
    let cols = if width < 560.0 { 2 } else { count.min(5) };
    let rows = count.div_ceil(cols);
    let tray_h = pad * 2.0 + rows as f32 * pill_h + (rows.saturating_sub(1)) as f32 * gap + custom_row_h;
    let tray = Rect::from_min_size(pos2(left, top), vec2(width, tray_h));

    let p = ui.painter();
    p.rect_filled(tray, 8, c.surface.lerp_to_gamma(c.hover, 0.55));
    p.rect_stroke(tray, 8, Stroke::new(1.0, c.line), StrokeKind::Inside);

    let inner_w = (width - pad * 2.0).max(80.0);
    let pill_w = ((inner_w - gap * (cols as f32 - 1.0)) / cols as f32).max(80.0);
    let mut action = None;

    for (idx, preset) in presets.iter().enumerate() {
        let col = idx % cols;
        let row = idx / cols;
        let r = Rect::from_min_size(
            pos2(left + pad + col as f32 * (pill_w + gap), top + pad + row as f32 * (pill_h + gap)),
            vec2(pill_w, pill_h),
        );
        if draw_preset_pill(ui, r, &PillSpec { key: preset.key, title: preset.title, subtitle: preset.subtitle, active: false }, scale, c).clicked() {
            state.drawer = CreateDrawer::None;
            action = Some(if is_photo {
                CreateAction::PhotoDoc { name: preset.title.into(), width: preset.width, height: preset.height }
            } else {
                CreateAction::VectorDoc { name: preset.title.into(), width: preset.width, height: preset.height }
            });
        }
    }

    let c_idx = presets.len();
    let c_col = c_idx % cols;
    let c_row = c_idx / cols;
    let custom_pill = Rect::from_min_size(
        pos2(left + pad + c_col as f32 * (pill_w + gap), top + pad + c_row as f32 * (pill_h + gap)),
        vec2(pill_w, pill_h),
    );
    let custom_key = if is_photo { "home.preset.photo.custom" } else { "home.preset.vector.custom" };
    if draw_preset_pill(ui, custom_pill, &PillSpec { key: custom_key, title: "Custom...", subtitle: "Set size & name", active: state.custom_open }, scale, c).clicked() {
        state.custom_open = !state.custom_open;
    }

    if state.custom_open {
        let form_y = top + pad + rows as f32 * (pill_h + gap);
        let form_h = (36.0 * scale).round().max(32.0);
        let form_rect = Rect::from_min_size(pos2(left + pad, form_y), vec2(inner_w, form_h));
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(form_rect));
        child.horizontal_centered(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            ui.label(egui::RichText::new("Name").color(c.muted).size(13.0 * scale));
            ui.add(
                egui::TextEdit::singleline(&mut state.custom_name)
                    .desired_width((inner_w * 0.28).clamp(90.0, 220.0))
                    .hint_text(if is_photo { "Photo Document" } else { "Vector Document" }),
            );
            ui.label(egui::RichText::new("W").color(c.muted).size(13.0 * scale));
            ui.add(egui::TextEdit::singleline(&mut state.custom_width).desired_width(60.0));
            ui.label(egui::RichText::new("H").color(c.muted).size(13.0 * scale));
            ui.add(egui::TextEdit::singleline(&mut state.custom_height).desired_width(60.0));
            let create_label = if is_photo { "Create Photo" } else { "Create Vector" };
            let btn = egui::Button::new(egui::RichText::new(create_label).color(Color32::WHITE).strong())
                .fill(c.mint);
            if ui.add(btn).clicked() {
                let w = state.custom_width.trim().parse::<u32>().unwrap_or(1920).clamp(16, 16384);
                let h = state.custom_height.trim().parse::<u32>().unwrap_or(1080).clamp(16, 16384);
                let name = if state.custom_name.trim().is_empty() {
                    if is_photo { "Untitled Photo".to_string() } else { "Untitled Vector".to_string() }
                } else {
                    state.custom_name.trim().to_string()
                };
                state.drawer = CreateDrawer::None;
                state.custom_open = false;
                action = Some(if is_photo {
                    CreateAction::PhotoDoc { name, width: w, height: h }
                } else {
                    CreateAction::VectorDoc { name, width: w, height: h }
                });
            }
        });
    }

    (tray.bottom(), action)
}

struct PillSpec<'a> {
    key: &'a str,
    title: &'a str,
    subtitle: &'a str,
    active: bool,
}

fn draw_preset_pill(ui: &mut egui::Ui, r: Rect, spec: &PillSpec<'_>, scale: f32, c: Colors) -> egui::Response {
    let PillSpec { key, title, subtitle, active } = *spec;
    let resp = hit(ui, r, key, title, Some(active));
    let p = ui.painter().with_clip_rect(r.intersect(ui.clip_rect()));
    let hot = resp.hovered() || resp.is_pointer_button_down_on();
    p.rect_filled(r, 6, if active || hot { c.hover } else { c.surface });
    p.rect_stroke(r, 6, Stroke::new(1.0, if active { c.mint } else if hot { c.muted } else { c.line }), StrokeKind::Inside);
    let pad_x = 10.0 * scale;
    p.text(pos2(r.left() + pad_x, r.center().y - 7.0 * scale), Align2::LEFT_CENTER, title, font((13.0 * scale).clamp(11.0, 14.0)), c.ink);
    p.text(
        pos2(r.left() + pad_x, r.center().y + 8.5 * scale),
        Align2::LEFT_CENTER,
        subtitle,
        FontId::proportional((11.0 * scale).clamp(9.5, 11.5)),
        c.muted,
    );
    resp
}

/// Runs a Creative Suite creation action requested from Home.
pub(super) fn run_action(app: &mut EditorApp, ctx: &egui::Context, action: CreateAction) {
    let ensure_project = |app: &mut EditorApp, default_name: &str| -> Result<(), String> {
        if !app.project_open() {
            app.session
                .execute("file.newProject", json!({"name": default_name, "force": true}))
                .map_err(|e| e.to_string())?;
        }
        Ok(())
    };
    match action {
        CreateAction::VideoProject => {
            if let Err(e) = crate::menus::invoke(app, ctx, "file.newProject", json!({})) {
                app.status(e);
            }
        }
        CreateAction::HollywoodLab => {
            if !app.project_open() {
                let _ = ensure_project(app, "CoCut Video Project");
            }
            app.set_mode(Mode::Edit);
            crate::panels::v3_hollywood_panel::toggle(ctx);
        }
        CreateAction::MotionComp => {
            if let Err(e) = ensure_project(app, "Motion Project") {
                app.status(e);
                return;
            }
            match app.session.execute("file.newMotionComp", json!({})) {
                Ok(res) => {
                    if let Some(comp) = res.get("comp").and_then(serde_json::Value::as_u64) {
                        app.pending_motion_comp = Some(comp);
                    }
                    app.set_mode(Mode::Motion);
                }
                Err(e) => app.status(e.to_string()),
            }
        }
        CreateAction::PhotoDoc { name, width, height } => {
            if let Err(e) = ensure_project(app, &name) {
                app.status(e);
                return;
            }
            match app.session.execute("file.newPhotoDoc", json!({"name": name, "width": width, "height": height, "place": false})) {
                Ok(res) => {
                    if let Some(doc) = res
                        .get("doc")
                        .or_else(|| res.get("item"))
                        .and_then(serde_json::Value::as_u64)
                    {
                        app.pending_photo_doc = Some(cocut_project::ItemId(doc));
                    }
                    app.set_mode(Mode::Photo);
                }
                Err(e) => app.status(e.to_string()),
            }
        }
        CreateAction::VectorDoc { name, width, height } => {
            if let Err(e) = ensure_project(app, &name) {
                app.status(e);
                return;
            }
            match app.session.execute("file.newVectorDoc", json!({"name": name, "width": width, "height": height, "place": false})) {
                Ok(res) => {
                    if let Some(doc) = res
                        .get("doc")
                        .or_else(|| res.get("item"))
                        .and_then(serde_json::Value::as_u64)
                    {
                        app.pending_vector_doc = Some(cocut_project::ItemId(doc));
                    }
                    app.set_mode(Mode::Vector);
                }
                Err(e) => app.status(e.to_string()),
            }
        }
        CreateAction::PhotoLibrary => {
            if let Err(e) = ensure_project(app, "Photo Library") {
                app.status(e);
                return;
            }
            match app.session.execute("file.newPhotoLibrary", json!({})) {
                Ok(_) => app.set_mode(Mode::Develop),
                Err(e) => app.status(e.to_string()),
            }
        }
        CreateAction::OpenStudio(studio) => {
            crate::panels::v1_workspace::open_studio(app, ctx, studio);
        }
        CreateAction::OpenModStore => {}
    }
}
