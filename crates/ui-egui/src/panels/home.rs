//! CoCut Video Home Hub with vertical scrolling so nothing ever clips on 720p/1080p laptops.
mod art;
mod create;
mod learn;
mod recent;
mod sidebar;
mod v1_tabs;

use crate::EditorApp;
use craft::ui::contract::{Politeness, announce};
use craft::ui::runtime::env::Env;
use craft::ui::runtime::open::{OpenRequest, request_open};
use egui::{Align2, Color32, FontId, Rect, Stroke, StrokeKind, pos2, vec2};
use recent::RecentAction;
use serde_json::json;

const CLOSE_DEMO: &str = "home.close";
const HIDE_DEMO: &str = "home.hideDemoProject";
/// The card that starts the demo project.
const DEMO: &str = "file.openDemoProject";

/// The card that opens a project file through the Open dialog.
const OPEN: &str = "file.open";

/// The Open Project… card's wait: the `document_epoch` at the card's click, and the pass Home last showed it.
const OPEN_WAIT: &str = "cocut.home.openProject";

/// After Open Project…, the editor shows the project the dialog opened.
fn follow_open(app: &mut EditorApp, ctx: &egui::Context) {
    let id = egui::Id::unique(OPEN_WAIT);
    let Some((epoch, seen)) = ctx.data(|d| d.get_temp::<(u64, u64)>(id)) else { return };
    let pass = ctx.cumulative_pass_nr();
    if seen + 1 < pass {
        ctx.data_mut(|d| d.remove::<(u64, u64)>(id));
        return;
    }
    if app.session.document_epoch != epoch && app.project_open() {
        app.ui.mode = crate::state::Mode::Edit;
        ctx.data_mut(|d| d.remove::<(u64, u64)>(id));
    } else {
        ctx.data_mut(|d| d.insert_temp(id, (epoch, pass)));
    }
}

/// Opens the Open dialog for the Open Project… card; [`follow_open`] shows the project it opens.
fn open_project(app: &mut EditorApp, ctx: &egui::Context) {
    let epoch = app.session.document_epoch;
    match crate::menus::invoke(app, ctx, OPEN, json!({})) {
        Ok(_) => {
            let pass = ctx.cumulative_pass_nr();
            ctx.data_mut(|d| d.insert_temp(egui::Id::unique(OPEN_WAIT), (epoch, pass)));
        }
        Err(e) => app.status(e),
    }
}

/// Closes the open project as File ▸ Close Project does.
fn close(app: &mut EditorApp, ctx: &egui::Context) {
    if let Err(e) = crate::menus::invoke(app, ctx, "file.closeProject", json!({})) {
        app.status(e);
    }
}

#[derive(Default, Clone)]
struct Library {
    learn: bool,
    pinned: bool,
    query: String,
    create: create::CreateState,
}

#[derive(Clone, Copy)]
struct Colors {
    ink: Color32,
    muted: Color32,
    line: Color32,
    mint: Color32,
    surface: Color32,
    hover: Color32,
}

fn colors(dark: bool) -> Colors {
    let pal = crate::v1_theme::V1Palette::for_mode(dark);
    Colors {
        ink: pal.text_primary,
        muted: pal.text_muted,
        line: pal.border_subtle,
        mint: pal.accent,
        surface: pal.bg_canvas,
        hover: pal.bg_hover,
    }
}

fn font(size: f32) -> FontId {
    FontId::new(size, egui::FontFamily::Name(craft::ui::fonts::SEMIBOLD.into()))
}

fn hit(ui: &mut egui::Ui, area: Rect, key: &str, name: &str, selected: Option<bool>) -> egui::Response {
    let response = ui.interact(area, ui.make_persistent_id(key), egui::Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
    response.widget_info(|| {
        if let Some(value) = selected {
            egui::WidgetInfo::selected(egui::Role::Button, response.enabled(), value, name)
        } else {
            egui::WidgetInfo::labeled(egui::Role::Button, response.enabled(), name)
        }
    });
    ui.ctx().accesskit_node_builder(response.id, |n| n.set_author_id(key.to_owned()));
    response
}

fn action(ui: &mut egui::Ui, r: Rect, key: &str, name: &str, kind: &str, primary: bool, c: Colors) -> egui::Response {
    let out = hit(ui, r, key, name, None);
    let p = ui.painter();
    let hot = out.hovered() || out.is_pointer_button_down_on();
    let accent = c.mint;
    let ink = if primary { Color32::WHITE } else { c.ink };
    if primary {
        p.rect_filled(r, 6, if !hot { accent } else { Color32::from_rgb(0x52, 0x94, 0xFF) });
    } else {
        p.rect_filled(r, 6, if hot { c.hover } else { c.surface });
        p.rect_stroke(r, 6, Stroke::new(1., if hot { c.muted } else { c.line.lerp_to_gamma(c.ink, 0.22) }), StrokeKind::Inside);
    }
    if out.has_focus() {
        p.rect_stroke(r.expand(2.), 7, Stroke::new(1.4, c.mint), StrokeKind::Outside);
    }
    let size = (r.height() * 0.405).clamp(13., 16.);
    let label = p.layout_no_wrap(name.to_owned(), if primary { font(size) } else { FontId::proportional(size) }, ink);
    let show_icon = !kind.is_empty() && r.width() > label.size().x + 34.;
    let offset = if show_icon { size * 1.77 } else { 0. };
    let start = r.center().x - (label.size().x + offset) * 0.5;
    let center = pos2(start + size * 0.55, r.center().y);
    let pt = |x: f32, y: f32| center + vec2(x, y) * size / 18.;
    let stroke = Stroke::new(1.65, ink);
    if show_icon {
        match kind {
            "folder" => {
                p.add(egui::Shape::closed_line(vec![pt(-10., -7.), pt(-3., -7.), pt(0., -4.), pt(10., -4.), pt(10., 8.), pt(-10., 8.)], stroke));
            }
            "plus" => {
                p.line_segment([pt(-9., 0.), pt(9., 0.)], stroke);
                p.line_segment([pt(0., -9.), pt(0., 9.)], stroke);
            }
            _ => {
                p.add(egui::Shape::closed_line(vec![pt(-6., -8.), pt(8., 0.), pt(-6., 8.)], stroke));
            }
        }
    }
    p.galley(pos2(start + offset, r.center().y - label.size().y / 2.), label, ink);
    out
}

/// Keep document actions on the standard command path, including dirty-project prompts.
pub fn show(app: &mut EditorApp, ui: &mut egui::Ui) {
    let ctx = ui.ctx().clone();
    follow_open(app, &ctx);
    let open = app.project_open();
    let demo_open = open && app.session.demo_open();
    let open_path = if open { app.session.path.clone() } else { None };
    let mut card_action = None;
    let mut create_action = None;
    let mut recent_action = None;
    let mut close_action = false;
    let mut hide_action = false;
    let env = Env::of(ui);
    let style = craft::ui::style::StyleCx::of_env(&ctx, &env);
    let dark = style.color(style.tokens.color.surface.panel).egui().r() < 140;
    let c = colors(dark);
    let id = egui::Id::unique("cocut.library.state");
    let mut state = ctx.data(|d| d.get_temp::<Library>(id)).unwrap_or_default();
    let whole = ui.available_rect_before_wrap();
    let side = if whole.width() < 840. { 64. } else { (whole.width() * 0.146).clamp(176., 236.) };
    let margin = (whole.width() * 0.032).clamp(16., 52.);
    let top_pad = (whole.height() * 0.035).clamp(14., 36.);
    let left = whole.left() + side + margin;
    let right = whole.right() - margin;
    let area = Rect::from_min_max(pos2(left, whole.top() + top_pad), pos2(right, whole.bottom() - 10.));
    let p = ui.painter().clone();
    p.rect_filled(whole, 0, c.surface);
    let rail = Rect::from_min_size(whole.min, vec2(side, whole.height()));
    let mut nav_section = crate::panels::v1_workspace::load_state(&ctx).home_nav;
    let active_nav = if state.learn { sidebar::Nav::Learn } else { sidebar::Nav::from_section(nav_section) };
    match sidebar::show(ui, rail, dark, active_nav) {
        Some(sidebar::Nav::Home) => {
            state.learn = false;
            nav_section = crate::panels::v1_workspace::HomeNavSection::Home;
        }
        Some(sidebar::Nav::Projects) => {
            state.learn = false;
            nav_section = crate::panels::v1_workspace::HomeNavSection::Projects;
        }
        Some(sidebar::Nav::Templates) => {
            state.learn = false;
            nav_section = crate::panels::v1_workspace::HomeNavSection::Templates;
        }
        Some(sidebar::Nav::ModStore) => {
            state.learn = false;
            nav_section = crate::panels::v1_workspace::HomeNavSection::ModStore;
        }
        Some(sidebar::Nav::AssetVault) => {
            state.learn = false;
            nav_section = crate::panels::v1_workspace::HomeNavSection::AssetVault;
        }
        Some(sidebar::Nav::ColabGpu) => {
            state.learn = false;
            nav_section = crate::panels::v1_workspace::HomeNavSection::ColabGpu;
        }
        Some(sidebar::Nav::Learn) => state.learn = true,
        Some(sidebar::Nav::Updates) => {
            state.learn = false;
            nav_section = crate::panels::v1_workspace::HomeNavSection::Updates;
            app.check_for_update = true;
        }
        Some(sidebar::Nav::Settings) => {
            if let Err(e) = crate::panels::settings::open(app, "general") {
                app.status(e);
            }
        }
        None => {}
    }
    crate::panels::v1_workspace::with_state(&ctx, |s| s.home_nav = nav_section);

    if state.learn {
        if learn::show(ui, area, dark, demo_open) {
            card_action = Some(DEMO);
        }
    } else if nav_section == crate::panels::v1_workspace::HomeNavSection::Templates {
        v1_tabs::show_templates(app, ui, area);
    } else if nav_section == crate::panels::v1_workspace::HomeNavSection::ModStore {
        v1_tabs::show_mod_store(app, ui, area);
    } else if nav_section == crate::panels::v1_workspace::HomeNavSection::AssetVault {
        v1_tabs::show_asset_vault(app, ui, area);
    } else if nav_section == crate::panels::v1_workspace::HomeNavSection::ColabGpu {
        v1_tabs::show_colab_gpu(ui, area);
    } else if nav_section == crate::panels::v1_workspace::HomeNavSection::Updates {
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(area).id_salt("v1.home.updates"));
        child.set_clip_rect(area.intersect(ui.clip_rect()));
        egui::ScrollArea::vertical().id_salt("v1.home.updates.scroll").auto_shrink([false, false]).show(&mut child, |ui| {
            crate::updates_ui::show_panel(app, ui);
        });
    } else {
        // Wrap the entire Home / Projects hub in a clean vertical ScrollArea so nothing ever clips on 720p/1080p laptops.
        let scroll_area_rect = Rect::from_min_max(pos2(left, whole.top()), pos2(whole.right(), whole.bottom()));
        let mut scroll_child = ui.new_child(egui::UiBuilder::new().max_rect(scroll_area_rect).id_salt("v2.home.hub"));
        scroll_child.set_clip_rect(scroll_area_rect.intersect(ui.clip_rect()));
        egui::ScrollArea::vertical()
            .id_salt("v2.home.hub.scroll")
            .auto_shrink([false, false])
            .show(&mut scroll_child, |ui| {
                let width = (area.width() - 8.0).max(260.0);
                let l = ui.min_rect().left();
                let r = l + width;
                let small = width < 800. || whole.height() < 680.;
                let stacked = width < 458.;
                let scale = if small { 0.84_f32 } else { (width / 1190.).clamp(0.88, 1.) };
                let row = (42. * scale).round();
                let top_origin = ui.cursor().top() + top_pad;

                // Header band + New / Open buttons
                let p = ui.painter();
                let heading = if nav_section == crate::panels::v1_workspace::HomeNavSection::Home {
                    "CoCut Video"
                } else {
                    "Projects"
                };
                p.text(pos2(l, top_origin + row * 0.5), Align2::LEFT_CENTER, heading, font(30. * scale), c.ink);
                let by = if stacked { top_origin + row + 12. } else { top_origin };
                let w = (176. * scale).min((width - 12.) / 2.);
                let add = Rect::from_min_size(pos2(r - w, by), vec2(w, row));
                let load = add.translate(vec2(-w - 12. * scale, 0.));
                if action(ui, add, "home.file.newProject", "New project", "plus", true, c).clicked() {
                    card_action = Some("file.newProject");
                }
                if action(ui, load, "home.file.open", "Open project", "folder", false, c).clicked() {
                    card_action = Some(OPEN);
                }

                let mut cursor_y = by + row + if small { 14. } else { 20. };

                // Active project resume/close bar
                if open {
                    let resume_r = Rect::from_min_size(pos2(l, cursor_y), vec2(156. * scale + 20., row - 2.));
                    if action(ui, resume_r, "home.resume", "Continue editing", "play", false, c).clicked() {
                        app.set_mode(crate::state::Mode::Edit);
                    }
                    let end = Rect::from_min_size(pos2(r - 138. * scale, cursor_y), vec2(138. * scale, row - 2.));
                    if action(ui, end, CLOSE_DEMO, "Close project", "", false, c).clicked() {
                        close_action = true;
                    }
                    let label = Rect::from_min_max(pos2(resume_r.right() + 14., cursor_y), pos2(end.left() - 14., resume_r.bottom()));
                    if label.width() > 80. {
                        ui.painter().with_clip_rect(label.intersect(ui.clip_rect())).text(
                            label.left_center(),
                            Align2::LEFT_CENTER,
                            app.document_title(),
                            FontId::proportional(14.5 * scale),
                            c.muted,
                        );
                    }
                    cursor_y = resume_r.bottom() + 18.;
                }

                // 5 Core Studio cards + preset tray + All 13 Specialty Studios responsive grid
                let (after_create, chosen) = create::show(ui, l, r, cursor_y, scale, c, &mut state.create);
                if matches!(chosen, Some(create::CreateAction::OpenModStore)) {
                    nav_section = crate::panels::v1_workspace::HomeNavSection::ModStore;
                    crate::panels::v1_workspace::with_state(&ctx, |s| s.home_nav = nav_section);
                } else {
                    create_action = chosen;
                }
                cursor_y = after_create + 22.;

                // Recent / Pinned tab header + search bar
                let line = cursor_y + 46. * scale;
                ui.painter().line_segment([pos2(l, line), pos2(r, line)], Stroke::new(1., c.line));
                for (pin, name, key, x) in [(false, "Recent", "home.recentTab", 0.), (true, "Pinned", "home.pinnedTab", 116.)] {
                    let tab_r = Rect::from_min_size(pos2(l + x * scale, cursor_y), vec2(92., 46.) * scale);
                    let active = state.pinned == pin;
                    let resp = hit(ui, tab_r, key, name, Some(active));
                    if resp.clicked() {
                        state.pinned = pin;
                        state.query.clear();
                    }
                    if active {
                        ui.painter().rect_filled(Rect::from_min_size(pos2(tab_r.left(), line - 3.), vec2(tab_r.width(), 3.)), 0, c.mint);
                    }
                    if resp.has_focus() {
                        ui.painter().rect_stroke(tab_r.shrink(2.), 5, Stroke::new(1., c.mint), StrokeKind::Inside);
                    }
                    ui.painter().text(
                        tab_r.center() - vec2(0., 3. * scale),
                        Align2::CENTER_CENTER,
                        name,
                        if active { font(18. * scale) } else { FontId::proportional(18. * scale) },
                        if active || resp.hovered() { c.ink } else { c.muted },
                    );
                }

                let search_w = (width * 0.34).clamp(150., 380.);
                let search = Rect::from_min_size(pos2(r - search_w, cursor_y + 1.), vec2(search_w, 38. * scale));
                if search.left() > l + 210. * scale {
                    let input = Rect::from_min_max(search.min + vec2(40. * scale, 1.), search.max - vec2(8., 1.));
                    let icon = Rect::from_min_max(search.min, pos2(input.left(), search.bottom()));
                    let focus = ui.interact(icon, ui.make_persistent_id("home.search.icon"), egui::Sense::click())
                        .on_hover_cursor(egui::CursorIcon::Text)
                        .clicked();
                    let field = ui.put(
                        input,
                        egui::TextEdit::singleline(&mut state.query)
                            .id(egui::Id::unique("home.search.field"))
                            .frame(egui::Frame::NONE)
                            .desired_width(input.width())
                            .vertical_align(egui::Align::Center)
                            .font(FontId::proportional(14.5 * scale))
                            .text_color(c.ink)
                            .hint_text(egui::RichText::new("Search projects").size(14.5 * scale).color(c.muted)),
                    );
                    if focus || field.clicked() {
                        field.request_focus();
                    }
                    ui.ctx().accesskit_node_builder(field.id, |n| {
                        n.set_author_id("home.search".to_string());
                        n.set_label("Search projects");
                    });
                    ui.painter().rect_stroke(search, 6, Stroke::new(1., if field.has_focus() { c.mint } else { c.line.lerp_to_gamma(c.ink, 0.12) }), StrokeKind::Inside);
                    let at = search.left_center() + vec2(20. * scale, -1.);
                    ui.painter().circle_stroke(at, 6.2 * scale, Stroke::new(1.5, c.muted));
                    ui.painter().line_segment([at + vec2(4.5, 4.5) * scale, at + vec2(10., 10.) * scale], Stroke::new(1.5, c.muted));
                } else {
                    state.query.clear();
                }

                // Generous Recent / Pinned project table height inside the vertical ScrollArea
                let recent_count = app.session.prefs.general.recent_projects.len().max(1);
                let table_h = ((recent_count as f32 * 82.0) + 48.0).clamp(240.0, 440.0);
                let table = Rect::from_min_size(pos2(l, line + 4.), vec2(width, table_h));
                recent_action = recent::library(app, ui, table, state.pinned, &state.query, dark);
                let mut total_bottom = table.bottom() + 12.;

                // Demo project card cleanly below Recent list
                if !app.session.prefs.general.hide_demo_project {
                    let demo_h = 104. * scale;
                    let bottom = total_bottom;
                    ui.painter().line_segment([pos2(l, bottom), pos2(r, bottom)], Stroke::new(1., c.line));
                    let mid = bottom + demo_h * 0.5;
                    let thumb = Rect::from_center_size(pos2(l + demo_h * 0.64, mid), vec2(1.24, 0.64) * demo_h);
                    art::poster(ui, thumb);
                    let anchor = thumb.right() + 20. * scale;
                    let btn_r = Rect::from_min_size(pos2(r - 178. * scale, mid - row * 0.5), vec2(178. * scale, row));
                    if btn_r.left() - anchor > 100. {
                        let sub = btn_r.left() - anchor > 280. * scale;
                        ui.painter().text(pos2(anchor, mid - if sub { 12. * scale } else { 0. }), Align2::LEFT_CENTER, "CoCut demo", font(18. * scale), c.ink);
                        if sub {
                            ui.painter().text(
                                pos2(anchor, mid + 13. * scale),
                                Align2::LEFT_CENTER,
                                "Practice on a ready-made timeline",
                                FontId::proportional(14. * scale),
                                c.muted,
                            );
                        }
                    }
                    let button = action(ui, btn_r, "home.file.openDemoProject", if demo_open { "Return to demo" } else { "Open demo" }, "play", false, c);
                    if button.clicked() {
                        card_action = Some(DEMO);
                    }
                    button.context_menu(|ui| {
                        if demo_open && ui.button("Close project").clicked() {
                            close_action = true;
                            ui.close();
                        }
                        if ui.button("Hide demo from Projects").clicked() {
                            hide_action = true;
                            ui.close();
                        }
                    });
                    total_bottom = bottom + demo_h + 24.;
                }

                // Inform the ScrollArea of the exact vertical height used by absolute-positioned cards.
                let needed_h = (total_bottom - ui.min_rect().top()).max(200.0);
                ui.allocate_space(vec2(width + margin, needed_h));
            });
    }

    ctx.data_mut(|d| d.insert_temp(id, state));

    if close_action {
        close(app, &ctx);
    }
    if hide_action {
        match crate::menus::invoke(app, &ctx, HIDE_DEMO, json!({})) {
            Ok(reply) if reply.get("saved").and_then(serde_json::Value::as_bool) == Some(false) => {
                announce(&ctx, tl!("Demo project hidden for this session only"), Politeness::Polite)
            }
            Ok(_) => announce(&ctx, tl!("Demo project hidden"), Politeness::Polite),
            Err(e) => app.status(e),
        }
    }
    if let Some(action) = create_action {
        create::run_action(app, &ctx, action);
    }
    if card_action == Some(OPEN) {
        open_project(app, &ctx);
    } else if let Some(cmd) = card_action {
        let started = if cmd == DEMO && demo_open { Ok(serde_json::Value::Null) } else { crate::menus::invoke(app, &ctx, cmd, json!({})) };
        match started {
            Ok(reply) if reply.get("dialog").is_some() => {}
            Ok(_) => app.ui.mode = crate::state::Mode::Edit,
            Err(e) => app.status(e),
        }
    }
    match recent_action {
        Some(RecentAction::Open(path)) if open_path.as_deref() == Some(path.as_str()) => app.ui.mode = crate::state::Mode::Edit,
        Some(RecentAction::Close) => close(app, &ctx),
        Some(RecentAction::Open(path)) => {
            if super::save_prompts::ask_before_open(app, &ctx, &path, true, Vec::new()).is_none() {
                match crate::menus::invoke(app, &ctx, "file.open", json!({"path": path})) {
                    Ok(_) => app.ui.mode = crate::state::Mode::Edit,
                    Err(e) => app.status(e),
                }
            }
        }
        Some(RecentAction::Remove(path)) => {
            let name = std::path::Path::new(&path).file_stem().and_then(|x| x.to_str()).unwrap_or(&path);
            match crate::menus::invoke(app, &ctx, "file.removeRecent", json!({"path": path})) {
                Ok(_) => announce(&ctx, tlf!("{name} removed from Recent Files", name), Politeness::Polite),
                Err(e) => app.status(e),
            }
        }
        Some(RecentAction::Clear) => {
            if let Err(e) = crate::menus::invoke(app, &ctx, "file.clearRecent", json!({})) {
                app.status(e);
            }
        }
        Some(RecentAction::Reveal(path)) => request_open(&ctx, OpenRequest::Reveal(path.into())),
        None => {}
    }
}
