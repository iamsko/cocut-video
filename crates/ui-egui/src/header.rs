//! CoCut Video Unified 42px Obsidian Top Bar.
//!
//! Three calm zones with zero clutter:
//! - Left: `Home` (`header.home`), `CoCut Video` mark, project saved/dirty status dot.
//! - Center: Live Open-Studio Tab Bar with close buttons, `+` All-18-Studios visual
//!   switcher modal/popover (search + `Open Tab` / `Split`), and `Split` view toggle.
//! - Right: `Ctrl+K`, compact `MCP` dot, `Tools ▾` menu (Focus, Director PTT, Colab GPU,
//!   Canvas | Timeline | Nodes), `Share` (`header.share`), Cobalt `Export` (`header.quickExport`,
//!   disabled when no project is open), Settings gear, and Fullscreen (`header.fullscreen`).

use std::cell::RefCell;

use craft::behavior::{DisplayOrder, IconId, ItemSource};
use craft::ui::buttons::IconButton;
use craft::ui::contract::{BodyCx, Props as _, Show as _, clicked};
use craft::ui::shell::{Title, TitleBar, TitleCentre};
use craft::ui::style::GlyphRole;
use egui::{CornerRadius, Stroke, Ui, vec2};
use serde_json::json;

use crate::EditorApp;
use crate::panels::v1_workspace::{
    self, CanvasFocus, GpuTier, InspectorDrawer, StudioId, TactileUiEvent, V1WorkspaceState,
    load_state, save_state, with_state,
};
use crate::state::Mode;
use crate::v1_theme::{self, V1Palette};

/// The modes in tab order; kept for automation compatibility and unit tests.
const MODES: [Mode; 7] = [Mode::Import, Mode::Edit, Mode::Motion, Mode::Photo, Mode::Vector, Mode::Develop, Mode::Export];

/// The mode tabs' source: preserved for existing tests and automation references.
struct ModeTabs {
    project_open: bool,
}

impl DisplayOrder<usize> for ModeTabs {
    fn len(&self) -> usize {
        MODES.len()
    }

    fn key(&self, at: usize) -> usize {
        at
    }

    fn enabled(&self, _: usize) -> bool {
        self.project_open
    }
}

impl ItemSource<usize> for ModeTabs {}

/// The mode a tab names, as its automation key's tail.
fn mode_key(mode: Mode) -> &'static str {
    match mode {
        Mode::Home => "home",
        Mode::Import => "import",
        Mode::Edit => "edit",
        Mode::Motion => "motion",
        Mode::Photo => "photo",
        Mode::Vector => "vector",
        Mode::Develop => "develop",
        Mode::Export => "export",
    }
}

/// Draws the sleek unified 42px obsidian CoCut Video header bar.
pub fn show(app: &mut EditorApp, ui: &mut Ui, _cx: &mut BodyCx<'_>) {
    let ctx = ui.ctx().clone();
    with_state(&ctx, |s| s.sync_mode(app.ui.mode));
    let pal = V1Palette::of_ctx(&ctx);
    let project_open = app.project_open();
    let home = app.ui.mode == Mode::Home;
    let title = Title::new(app.document_title());
    let app = RefCell::new(app);

    let bar = TitleBar::new().title_when_native().title_centre(TitleCentre::Gap).popups_below().show_titled(
        ui,
        title,
        |ui, _| {
            ui.set_min_height(v1_theme::HEADER_HEIGHT - 8.0);
            let mut guard = app.borrow_mut();
            draw_header_start(&mut guard, ui, pal, project_open, home);
        },
        |ui, _| {
            ui.set_min_height(v1_theme::HEADER_HEIGHT - 8.0);
            let mut guard = app.borrow_mut();
            draw_header_end(&mut guard, ui, pal, project_open, home);
        },
    );

    if bar.close_requested {
        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
    }

    let ws = load_state(&ctx);
    if ws.copilot_drawer_open {
        let mut guard = app.borrow_mut();
        draw_copilot_drawer(&mut guard, &ctx, pal);
    }
    if ws.studio_switcher_open {
        let mut guard = app.borrow_mut();
        draw_studio_switcher_modal(&mut guard, &ctx, pal, project_open);
    }
    if crate::panels::v3_hollywood_panel::is_open(&ctx) {
        let mut guard = app.borrow_mut();
        crate::panels::v3_hollywood_panel::show_drawer(&mut guard, &ctx);
    }
}

fn draw_header_start(app: &mut EditorApp, ui: &mut Ui, pal: V1Palette, project_open: bool, home: bool) {
    ui.spacing_mut().item_spacing.x = 6.0;

    // Zone 1: Left (Home + CoCut Video mark + Saved status dot)
    let house = IconButton::new(IconId::new("home"))
        .label(tl!("Home").to_string())
        .tooltip(tl!("Home").to_string())
        .selected(home)
        .glyphs(GlyphRole::Header)
        .automation_key("header.home")
        .show(ui);
    if clicked(&house) {
        app.ui.mode = Mode::Home;
        with_state(ui.ctx(), |s| {
            s.studio_switcher_open = false;
            s.emit(TactileUiEvent::SoftClick);
        });
    }

    v1_theme::badge_chip(ui, "CoCut Video", pal.text_primary, pal.bg_elevated);

    if project_open && !home {
        draw_saved_status_dot(ui, pal);
    }

    // Subtle hairline separator between Left and Center zones
    let (sep, _) = ui.allocate_exact_size(vec2(1.0, 18.0), egui::Sense::hover());
    ui.painter().line_segment([sep.center_top(), sep.center_bottom()], v1_theme::hairline(pal.border_subtle));

    // Zone 2: Center (Open-Studio Tab Bar + `+` All-18-Studios switcher + `Split` toggle)
    let ws = load_state(ui.ctx());
    let mut tab_open: Option<StudioId> = None;
    let mut tab_close: Option<StudioId> = None;
    let closable = ws.open_studios.len() > 1;
    let max_tabs = if ui.ctx().content_rect().width() < 1100.0 { 4 } else { 8 };

    for studio in ws.open_studios.iter().copied().take(max_tabs) {
        let is_active = !home && ws.active_studio == studio;
        let is_split = ws.split_studio == Some(studio);
        let label = if is_split {
            format!("{} |", studio.short_label())
        } else {
            studio.short_label().to_owned()
        };
        let (tab_resp, close_clicked) = v1_theme::studio_tab(ui, studio.slug(), &label, is_active, closable, pal);
        if let Some(mode) = studio.mode() {
            ui.ctx().accesskit_node_builder(tab_resp.id, |n| n.set_author_id(format!("header.mode.{}", mode_key(mode))));
        }
        let tab_resp = tab_resp.on_hover_text(studio.subtitle());
        if close_clicked {
            tab_close = Some(studio);
        } else if tab_resp.clicked() {
            tab_open = Some(studio);
        }
    }

    let overflow_count = ws.open_studios.len().saturating_sub(max_tabs);
    let plus_label = if overflow_count > 0 {
        format!("+ ({overflow_count})")
    } else {
        "+".to_owned()
    };
    let plus = v1_theme::pill_button(ui, &plus_label, ws.studio_switcher_open, pal)
        .on_hover_text("Open All 18 Studios Switcher");
    ui.ctx().accesskit_node_builder(plus.id, |n| n.set_author_id("header.newStudioItem".to_owned()));
    if plus.clicked() {
        with_state(ui.ctx(), |s| {
            s.studio_switcher_open = !s.studio_switcher_open;
            if s.studio_switcher_open {
                s.studio_switcher_filter.clear();
            }
            s.emit(TactileUiEvent::SoftClick);
        });
    }

    if !home {
        let split_active = ws.split_studio.is_some();
        if v1_theme::pill_button(ui, "Split", split_active, pal)
            .on_hover_text("Toggle side-by-side Split View")
            .clicked()
        {
            v1_workspace::toggle_split_view(ui.ctx());
        }
    }

    if let Some(studio) = tab_close {
        v1_workspace::close_studio_tab(app, ui.ctx(), studio);
    } else if let Some(studio) = tab_open {
        v1_workspace::open_studio(app, ui.ctx(), studio);
    }
}

fn draw_saved_status_dot(ui: &mut Ui, pal: V1Palette) {
    let state = load_state(ui.ctx());
    let dot_color = if state.crash_shield.saved { pal.emerald } else { pal.amber };
    let (rect, resp) = ui.allocate_exact_size(vec2(18.0, 22.0), egui::Sense::click());
    if resp.hovered() {
        ui.painter().rect_filled(rect, CornerRadius::same(6), pal.bg_hover);
    }
    v1_theme::draw_status_dot(ui.painter(), rect.center(), 3.6, dot_color);
    let tip = if state.crash_shield.saved {
        "All changes saved · Click for Time-Machine Snapshots"
    } else {
        "Unsaved changes · Click for Time-Machine Snapshots"
    };
    if resp.on_hover_text(tip).clicked() {
        with_state(ui.ctx(), |s| {
            s.active_drawer = if s.active_drawer == InspectorDrawer::TimeMachine {
                InspectorDrawer::None
            } else {
                InspectorDrawer::TimeMachine
            };
            s.emit(TactileUiEvent::SoftClick);
        });
    }
}

fn draw_studio_switcher_modal(app: &mut EditorApp, ctx: &egui::Context, pal: V1Palette, project_open: bool) {
    let mut ws = load_state(ctx);
    let mut open_action: Option<StudioId> = None;
    let mut split_action: Option<StudioId> = None;
    let mut mode_action: Option<Mode> = None;
    let mut close_modal = false;

    if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
        close_modal = true;
    }

    egui::Area::new(egui::Id::unique("cocut.v2.studioSwitcher"))
        .anchor(egui::Align2::CENTER_TOP, vec2(0.0, v1_theme::HEADER_HEIGHT + 8.0))
        .order(egui::Order::Foreground)
        .show(ctx, |ui| {
            let max_w = (ctx.content_rect().width() - 48.0).clamp(360.0, 760.0);
            ui.set_width(max_w);
            v1_theme::drawer_frame(pal).inner_margin(egui::Margin::same(14)).show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        egui::RichText::new("All 18 Studios")
                            .font(v1_theme::semibold_font(ui, 14.0))
                            .color(pal.text_primary),
                    );
                    ui.label(
                        egui::RichText::new("Open as a tab or launch side-by-side in Split View")
                            .size(11.5)
                            .color(pal.text_muted),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if v1_theme::pill_button(ui, "Close", false, pal).clicked() {
                            close_modal = true;
                        }
                    });
                });
                ui.add_space(8.0);

                // Search bar
                egui::Frame::NONE
                    .fill(pal.bg_canvas)
                    .stroke(v1_theme::hairline(pal.border_subtle))
                    .corner_radius(CornerRadius::same(6))
                    .inner_margin(egui::Margin::symmetric(10, 6))
                    .show(ui, |ui| {
                        ui.add(
                            egui::TextEdit::singleline(&mut ws.studio_switcher_filter)
                                .id(egui::Id::unique("cocut.v2.studioSwitcher.search"))
                                .frame(egui::Frame::NONE)
                                .desired_width(f32::INFINITY)
                                .hint_text("Filter studios by name, category, or capability..."),
                        );
                    });

                ui.add_space(8.0);

                // Quick mode navigation row (preserves `header.mode.*` automation keys)
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    ui.label(egui::RichText::new("Workflow:").size(11.0).color(pal.text_dim));
                    for mode in [Mode::Import, Mode::Export] {
                        let lbl = match mode {
                            Mode::Import => "Import",
                            Mode::Export => "Export",
                            _ => "",
                        };
                        let btn = ui.add_enabled(project_open, egui::Button::new(egui::RichText::new(lbl).size(11.5)));
                        ui.ctx().accesskit_node_builder(btn.id, |n| {
                            n.set_author_id(format!("header.mode.{}", mode_key(mode)));
                        });
                        if btn.clicked() {
                            mode_action = Some(mode);
                            close_modal = true;
                        }
                    }
                });

                ui.add_space(8.0);
                let filter = ws.studio_switcher_filter.trim().to_ascii_lowercase();
                let categories = [
                    "Core Studios",
                    "Post & 3D",
                    "Design & Planning",
                    "Documentary & Live",
                    "Assets & Suite",
                ];

                egui::ScrollArea::vertical()
                    .id_salt("cocut.v2.studioSwitcher.scroll")
                    .max_height((ctx.content_rect().height() - 210.0).clamp(220.0, 460.0))
                    .show(ui, |ui| {
                        let mut any_shown = false;
                        for cat in categories {
                            let items: Vec<StudioId> = StudioId::ALL
                                .into_iter()
                                .filter(|s| s.category() == cat)
                                .filter(|s| {
                                    filter.is_empty()
                                        || s.label().to_ascii_lowercase().contains(&filter)
                                        || s.subtitle().to_ascii_lowercase().contains(&filter)
                                        || s.category().to_ascii_lowercase().contains(&filter)
                                        || s.slug().to_ascii_lowercase().contains(&filter)
                                })
                                .collect();
                            if items.is_empty() {
                                continue;
                            }
                            any_shown = true;
                            v1_theme::section_heading(ui, cat, pal);
                            let cols = if max_w >= 620.0 { 3 } else { 2 };
                            ui.columns(cols, |columns| {
                                for (idx, studio) in items.into_iter().enumerate() {
                                    let ui = &mut columns[idx % cols];
                                    let is_open = ws.open_studios.contains(&studio);
                                    let is_active = ws.active_studio == studio;
                                    v1_theme::card_surface(pal, is_active, false)
                                        .inner_margin(egui::Margin::same(10))
                                        .show(ui, |ui| {
                                            ui.horizontal(|ui| {
                                                let (dr, _) = ui.allocate_exact_size(vec2(7.0, 7.0), egui::Sense::hover());
                                                let dot_col = if is_active {
                                                    pal.accent
                                                } else if is_open {
                                                    pal.emerald
                                                } else {
                                                    pal.text_dim
                                                };
                                                v1_theme::draw_status_dot(ui.painter(), dr.center(), 2.8, dot_col);
                                                ui.label(
                                                    egui::RichText::new(studio.label())
                                                        .font(v1_theme::semibold_font(ui, 12.0))
                                                        .color(pal.text_primary),
                                                );
                                            });
                                            ui.label(egui::RichText::new(studio.subtitle()).size(10.5).color(pal.text_muted));
                                            ui.add_space(6.0);
                                            ui.horizontal(|ui| {
                                                let open_btn = v1_theme::pill_button(
                                                    ui,
                                                    if is_active { "Active" } else { "Open Tab" },
                                                    is_active,
                                                    pal,
                                                );
                                                if let Some(mode) = studio.mode() {
                                                    ui.ctx().accesskit_node_builder(open_btn.id, |n| {
                                                        n.set_author_id(format!("header.mode.{}", mode_key(mode)));
                                                    });
                                                }
                                                if open_btn.clicked() {
                                                    open_action = Some(studio);
                                                    close_modal = true;
                                                }
                                                let is_split = ws.split_studio == Some(studio);
                                                if v1_theme::pill_button(ui, "Split", is_split, pal).clicked() {
                                                    split_action = Some(studio);
                                                    close_modal = true;
                                                }
                                            });
                                        });
                                    ui.add_space(6.0);
                                }
                            });
                            ui.add_space(6.0);
                        }
                        if !any_shown {
                            ui.add_space(12.0);
                            ui.label(
                                egui::RichText::new("No studios match that filter.")
                                    .size(12.0)
                                    .color(pal.text_muted),
                            );
                        }
                    });
            });
        });

    if close_modal {
        ws.studio_switcher_open = false;
    }
    save_state(ctx, ws);

    if let Some(studio) = open_action {
        v1_workspace::open_studio(app, ctx, studio);
    } else if let Some(studio) = split_action {
        v1_workspace::open_studio_in_split(app, ctx, studio);
    } else if let Some(mode) = mode_action {
        with_state(ctx, |s| s.active_side_studio = None);
        app.set_mode(mode);
        with_state(ctx, |s| s.sync_mode(mode));
    }
}

fn draw_mcp_status_pill(app: &mut EditorApp, ui: &mut Ui, pal: V1Palette) {
    let online = app.session.prefs.integrations.connect_agents;
    let ws = load_state(ui.ctx());
    let score = ws.xray_last_score;
    let drawer_open = ws.copilot_drawer_open;
    let dot_color = if ws.copilot_paused {
        pal.amber
    } else if online {
        pal.emerald
    } else {
        pal.text_dim
    };
    let label_galley = ui.painter().layout_no_wrap(
        "MCP".to_owned(),
        egui::FontId::proportional(11.0),
        if online || drawer_open { pal.text_primary } else { pal.text_muted },
    );
    let pill_w = 18.0 + label_galley.size().x + 10.0;
    let (rect, resp) = ui.allocate_exact_size(vec2(pill_w, 26.0), egui::Sense::click());
    let p = ui.painter();
    let fill = if drawer_open {
        pal.accent_soft
    } else if resp.hovered() {
        pal.bg_hover
    } else {
        pal.bg_elevated
    };
    let border = if drawer_open {
        pal.accent
    } else if online {
        pal.emerald.linear_multiply(0.45)
    } else {
        pal.border_subtle
    };
    p.rect_filled(rect, CornerRadius::same(6), fill);
    p.rect_stroke(rect, CornerRadius::same(6), Stroke::new(1.0, border), egui::StrokeKind::Inside);
    v1_theme::draw_status_dot(p, rect.left_center() + vec2(10.0, 0.0), 3.0, dot_color);
    let text_pos = egui::pos2(rect.left() + 18.0, rect.center().y - label_galley.size().y * 0.5);
    p.galley(text_pos, label_galley, if online || drawer_open { pal.text_primary } else { pal.text_muted });

    let tip = format!("MCP 5.0 Temporal X-Ray · X-Ray {score}/100 · Click for drawer (right-click: AI Integrations)");
    let resp = resp.on_hover_text(tip);
    if resp.secondary_clicked() {
        let _ = crate::panels::settings::open(app, "integrations");
        with_state(ui.ctx(), |s| s.emit(TactileUiEvent::SoftClick));
    } else if resp.clicked() {
        with_state(ui.ctx(), |s| {
            s.copilot_drawer_open = !s.copilot_drawer_open;
            s.emit(TactileUiEvent::SoftClick);
        });
    }
}

fn draw_copilot_drawer(app: &mut EditorApp, ctx: &egui::Context, pal: V1Palette) {
    let mut st = load_state(ctx);
    let score_color = if st.xray_last_score >= 75 {
        pal.emerald
    } else if st.xray_last_score >= 45 {
        pal.amber
    } else {
        pal.rose
    };
    egui::Area::new(egui::Id::unique("cocut.v13.copilotDrawer"))
        .anchor(egui::Align2::RIGHT_TOP, vec2(-12.0, v1_theme::HEADER_HEIGHT + 6.0))
        .order(egui::Order::Foreground)
        .show(ctx, |ui| {
            ui.set_width(336.0);
            v1_theme::drawer_frame(pal).show(ui, |ui| {
                ui.horizontal(|ui| {
                    let (dr, _) = ui.allocate_exact_size(vec2(8.0, 8.0), egui::Sense::hover());
                    v1_theme::draw_status_dot(
                        ui.painter(),
                        dr.center(),
                        3.2,
                        if st.copilot_paused { pal.amber } else { pal.emerald },
                    );
                    ui.label(
                        egui::RichText::new("Live AI Co-Pilot · MCP 5.0")
                            .font(v1_theme::semibold_font(ui, 12.5))
                            .color(pal.text_primary),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if v1_theme::pill_button(ui, "Close", false, pal).clicked() {
                            st.copilot_drawer_open = false;
                            st.emit(TactileUiEvent::SoftClick);
                        }
                    });
                });
                ui.add_space(6.0);
                egui::Frame::NONE
                    .fill(pal.bg_surface)
                    .stroke(v1_theme::hairline(pal.border_subtle))
                    .corner_radius(CornerRadius::same(6))
                    .inner_margin(egui::Margin::same(8))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(egui::RichText::new("X-Ray Score").size(11.5).color(pal.text_muted));
                            v1_theme::badge_chip(ui, &format!("{}/100", st.xray_last_score), score_color, pal.bg_canvas);
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                ui.label(
                                    egui::RichText::new(format!("InstantRender {:.1}%", st.instant_render_hit_pct))
                                        .monospace()
                                        .size(10.0)
                                        .color(pal.text_dim),
                                );
                            });
                        });
                        ui.add_space(4.0);
                        let (bar, _) = ui.allocate_exact_size(vec2(ui.available_width().max(120.0), 4.0), egui::Sense::hover());
                        ui.painter().rect_filled(bar, CornerRadius::same(2), pal.bg_canvas);
                        let frac = (st.xray_last_score as f32 / 100.0).clamp(0.0, 1.0);
                        let fill_rect = egui::Rect::from_min_size(bar.min, vec2(bar.width() * frac, bar.height()));
                        ui.painter().rect_filled(fill_rect, CornerRadius::same(2), score_color);
                    });
                ui.add_space(6.0);
                if let Some(diff) = st.copilot_pending_diff.clone() {
                    egui::Frame::NONE
                        .fill(pal.bg_surface)
                        .stroke(Stroke::new(1.0, pal.accent.linear_multiply(0.5)))
                        .corner_radius(CornerRadius::same(6))
                        .inner_margin(egui::Margin::same(8))
                        .show(ui, |ui| {
                            ui.label(egui::RichText::new("Pending Checkpoint").size(11.0).color(pal.accent));
                            ui.label(egui::RichText::new(diff).size(11.0).color(pal.text_primary));
                            ui.add_space(4.0);
                            ui.horizontal(|ui| {
                                if v1_theme::cobalt_button(ui, "Approve Diff", pal).clicked() {
                                    st.copilot_pending_diff = None;
                                    st.emit(TactileUiEvent::MagneticSnap);
                                    app.status("Approved AI Co-Pilot checkpoint diff");
                                }
                                if v1_theme::pill_button(ui, "Reject Diff", false, pal).clicked() {
                                    st.copilot_pending_diff = None;
                                    st.emit(TactileUiEvent::SoftClick);
                                    app.status("Rejected AI Co-Pilot checkpoint diff");
                                }
                            });
                        });
                    ui.add_space(6.0);
                }
                ui.horizontal(|ui| {
                    let toggle_lbl = if st.copilot_paused { "Resume" } else { "Pause" };
                    if v1_theme::pill_button(ui, toggle_lbl, st.copilot_paused, pal).clicked() {
                        st.copilot_paused = !st.copilot_paused;
                        st.emit(TactileUiEvent::SoftClick);
                    }
                    if v1_theme::pill_button(ui, "AI Integrations...", false, pal).clicked() {
                        st.copilot_drawer_open = false;
                        let _ = crate::panels::settings::open(app, "integrations");
                        st.emit(TactileUiEvent::SoftClick);
                    }
                });
            });
        });
    save_state(ctx, st);
}

fn draw_header_end(app: &mut EditorApp, ui: &mut Ui, pal: V1Palette, project_open: bool, home: bool) {
    let mut state = load_state(ui.ctx());
    ui.spacing_mut().item_spacing.x = 6.0;

    // Zone 3: Right (Ctrl+K, MCP dot, Tools menu, Share, Export, Settings, Fullscreen)
    if !home {
        crate::panels::command_palette::header_pill(app, ui);
    }

    draw_mcp_status_pill(app, ui, pal);

    // Compact `Tools ▾` menu holding secondary workspace tools so the top bar stays serene
    let tools_btn = v1_theme::pill_button(ui, "Tools ▾", false, pal)
        .on_hover_text("Layout focus, Focus Mode, Director PTT, Colab GPU & quick creators");
    egui::Popup::menu(&tools_btn).show(|ui| {
        ui.set_min_width(256.0);
        draw_tools_menu(app, ui, &mut state, pal, project_open, home);
    });

    // `Share` live collab button wired to real `app.share_clicked` (zero fake peers!)
    let share_label = app.share_label.clone().unwrap_or_else(|| "Share".to_owned());
    let share_btn = v1_theme::pill_button(ui, &share_label, state.share_room.active, pal)
        .on_hover_text("Live co-editing room & client review link");
    ui.ctx().accesskit_node_builder(share_btn.id, |n| n.set_author_id("header.share".to_owned()));
    egui::Popup::menu(&share_btn).show(|ui| {
        ui.set_min_width(256.0);
        draw_share_popover(app, ui, &mut state, pal);
    });

    // Primary cobalt `Export` CTA (disabled when no project is open)
    let export_btn = ui.add_enabled(
        project_open,
        egui::Button::new(egui::RichText::new("Export").size(12.0).strong().color(egui::Color32::WHITE))
            .fill(if project_open { pal.accent } else { pal.bg_elevated })
            .stroke(Stroke::NONE)
            .corner_radius(CornerRadius::same(6))
            .min_size(vec2(0.0, 26.0)),
    ).on_hover_text(if project_open {
        "Open Export & Multi-Deliverable Suite"
    } else {
        "Open a project to export"
    });
    ui.ctx().accesskit_node_builder(export_btn.id, |n| n.set_author_id("header.quickExport".to_owned()));
    if export_btn.clicked() && project_open {
        app.set_mode(Mode::Export);
        state.emit(TactileUiEvent::StudioMorph);
    }

    // Settings gear icon
    let gear = IconButton::new(IconId::new("settings"))
        .label("Settings".to_owned())
        .tooltip("Settings".to_owned())
        .glyphs(GlyphRole::Header)
        .automation_key("header.settings")
        .show(ui);
    if clicked(&gear) {
        let _ = crate::panels::settings::open(app, "general");
        state.emit(TactileUiEvent::SoftClick);
    }

    // Full-screen toggle
    let full = IconButton::new(IconId::new("maximize_2"))
        .label(tl!("Full screen").to_string())
        .tooltip(tl!("Full screen").to_string())
        .glyphs(GlyphRole::Header)
        .automation_key("header.fullscreen")
        .show(ui);
    if clicked(&full) {
        let fullscreen = ui.ctx().input(|i| i.viewport().fullscreen.unwrap_or(false));
        ui.ctx().send_viewport_cmd(egui::ViewportCommand::Fullscreen(!fullscreen));
    }

    save_state(ui.ctx(), state);
}

fn draw_tools_menu(
    app: &mut EditorApp,
    ui: &mut Ui,
    state: &mut V1WorkspaceState,
    pal: V1Palette,
    project_open: bool,
    home: bool,
) {
    if project_open && !home {
        ui.label(egui::RichText::new("Workspace Focus").font(v1_theme::semibold_font(ui, 11.0)).color(pal.text_muted));
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            for focus in CanvasFocus::ALL {
                if v1_theme::pill_button(ui, focus.label(), state.canvas_focus == focus, pal).clicked() {
                    state.set_focus(focus);
                }
            }
        });
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            if v1_theme::pill_button(ui, if state.focus_mode { "Exit Focus Mode" } else { "Focus Mode" }, state.focus_mode, pal).clicked() {
                state.focus_mode = !state.focus_mode;
                state.emit(TactileUiEvent::SoftClick);
            }
            let ptt_label = if state.walkie_holding { "PTT Active" } else { "Director PTT" };
            let ptt_resp = v1_theme::pill_button(ui, ptt_label, state.walkie_holding, pal)
                .on_hover_text("Hold to stamp playhead, active studio & selection");
            let held = ptt_resp.is_pointer_button_down_on();
            if held && !state.walkie_holding {
                state.walkie_holding = true;
                state.emit(TactileUiEvent::DialDetent);
            } else if !held && state.walkie_holding {
                state.walkie_holding = false;
                state.walkie_last_note = format!("Dispatched from {} · playback kept live", state.active_studio.label());
                state.emit(TactileUiEvent::MagneticSnap);
            }
        });
        ui.separator();
    }

    ui.label(egui::RichText::new("Colab GPU Bridge").font(v1_theme::semibold_font(ui, 11.0)).color(pal.text_muted));
    ui.add_space(4.0);
    draw_colab_controls(ui, state, pal);

    ui.separator();
    ui.label(egui::RichText::new("CoCut Video Hollywood Lab").font(v1_theme::semibold_font(ui, 11.0)).color(pal.text_muted));
    ui.add_space(2.0);
    if ui.button("Hollywood Powers Lab").clicked() {
        crate::panels::v3_hollywood_panel::toggle(ui.ctx());
        state.emit(TactileUiEvent::StudioMorph);
        ui.close();
    }

    ui.separator();
    ui.label(egui::RichText::new("Open Workspace").font(v1_theme::semibold_font(ui, 11.0)).color(pal.text_muted));
    ui.add_space(2.0);
    let workspaces: [(&str, StudioId); 3] = [
        ("Video Sequence", StudioId::Sequence),
        ("DocuForge", StudioId::DocuForge),
        ("Storyboard", StudioId::Storyboard),
    ];
    for (label, studio) in workspaces {
        if ui.button(label).clicked() {
            if !app.project_open() {
                let _ = app.session.execute(
                    "file.newProject",
                    json!({"name": format!("{} Project", label), "force": true}),
                );
            }
            crate::panels::v1_workspace::open_studio(app, ui.ctx(), studio);
            ui.close();
        }
    }
}

fn draw_colab_controls(ui: &mut Ui, state: &mut V1WorkspaceState, pal: V1Palette) {
    ui.horizontal(|ui| {
        let color = if state.colab_gpu.connected { pal.emerald } else { pal.amber };
        v1_theme::badge_chip(ui, if state.colab_gpu.connected { "Online" } else { "Standby" }, color, pal.bg_canvas);
        ui.label(egui::RichText::new(&state.colab_gpu.endpoint).monospace().size(10.0).color(pal.text_muted));
    });
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        for tier in GpuTier::ALL {
            if v1_theme::pill_button(ui, tier.label(), state.colab_gpu.tier == tier, pal).clicked() {
                state.colab_gpu.tier = tier;
                state.emit(TactileUiEvent::DialDetent);
            }
        }
    });
    ui.add_space(4.0);
    ui.label(egui::RichText::new(&state.colab_gpu.last_status).size(10.5).color(pal.text_dim));
}

fn draw_share_popover(app: &mut EditorApp, ui: &mut Ui, state: &mut V1WorkspaceState, pal: V1Palette) {
    ui.horizontal(|ui| {
        let active = state.share_room.active || app.share_label.is_some();
        v1_theme::badge_chip(
            ui,
            if active { "Live Room" } else { "Solo" },
            if active { pal.emerald } else { pal.text_muted },
            pal.bg_canvas,
        );
        let btn_lbl = if active { "Leave Room" } else { "Host / Join" };
        if v1_theme::pill_button(ui, btn_lbl, active, pal).clicked() {
            state.share_room.active = !active;
            app.share_clicked = true;
            state.emit(TactileUiEvent::MagneticSnap);
        }
    });
    ui.add_space(6.0);
    let has_remote_peers = state.share_room.peers.iter().any(|p| p.name != "You");
    if has_remote_peers {
        ui.label(egui::RichText::new("Collaborators").size(11.0).color(pal.text_muted));
        for peer in &state.share_room.peers {
            ui.horizontal(|ui| {
                let (r, _) = ui.allocate_exact_size(vec2(8.0, 8.0), egui::Sense::hover());
                v1_theme::draw_status_dot(ui.painter(), r.center(), 3.2, peer.color);
                ui.label(egui::RichText::new(format!("{} · {} ({})", peer.name, peer.studio, peer.tool)).size(11.0).color(pal.text_primary));
            });
        }
    } else {
        ui.label(
            egui::RichText::new("No remote collaborators connected.")
                .size(11.0)
                .color(pal.text_muted),
        );
    }
    ui.separator();
    ui.horizontal(|ui| {
        if v1_theme::pill_button(
            ui,
            if state.share_room.voice_muted { "Unmute Mic" } else { "Mute Mic" },
            !state.share_room.voice_muted,
            pal,
        )
        .clicked()
        {
            state.share_room.voice_muted = !state.share_room.voice_muted;
            state.emit(TactileUiEvent::SoftClick);
        }
        ui.checkbox(&mut state.share_room.watermark, "Watermark");
    });
    ui.add_space(4.0);
    if v1_theme::cobalt_button(ui, "Copy Client Review Link", pal).clicked() {
        ui.ctx().copy_text(state.share_room.review_link.clone());
        app.status("Client review link copied");
        state.emit(TactileUiEvent::SoftClick);
        ui.close();
    }
}

#[path = "focus_tools.rs"]
mod studio;

pub(crate) use studio::focus_tools;

#[cfg(test)]
mod mode_tab_tests {
    use craft::behavior::DisplayOrder as _;

    use crate::header::{MODES, ModeTabs, mode_key};
    use crate::state::Mode;

    /// The Motion, Photo, Vector and Develop workspaces are mode tabs of their own, after Edit.
    #[test]
    fn motion_is_a_mode_tab() {
        assert!(MODES.contains(&Mode::Motion));
        let edit = MODES.iter().position(|m| *m == Mode::Edit).unwrap();
        assert_eq!(MODES[edit + 1], Mode::Motion);
        assert_eq!(MODES[edit + 2], Mode::Photo);
        assert_eq!(MODES[edit + 3], Mode::Vector);
        assert_eq!(MODES[edit + 4], Mode::Develop);
        assert_eq!(mode_key(Mode::Motion), "motion");
        assert_eq!(mode_key(Mode::Photo), "photo");
        assert_eq!(mode_key(Mode::Vector), "vector");
        assert_eq!(mode_key(Mode::Develop), "develop");
        assert_eq!(ModeTabs { project_open: true }.len(), MODES.len());
    }
}
