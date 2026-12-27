//! CoCut 2.0 Home navigation rail:
//! Home, Projects, Starter Templates, Mod Store, Asset Vault, Colab GPU, Learn, Updates, Settings.

use egui::{Align2, Color32, CursorIcon, FontFamily, FontId, Painter, Pos2, Rect, Role, Sense, Shape, Stroke, StrokeKind, WidgetInfo, pos2, vec2};

use crate::panels::v1_workspace::HomeNavSection;
use crate::v1_theme::V1Palette;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Nav {
    Home,
    Projects,
    Templates,
    ModStore,
    AssetVault,
    ColabGpu,
    Learn,
    Updates,
    Settings,
}

impl Nav {
    pub(super) fn from_section(section: HomeNavSection) -> Self {
        match section {
            HomeNavSection::Home => Self::Home,
            HomeNavSection::Projects => Self::Projects,
            HomeNavSection::Templates => Self::Templates,
            HomeNavSection::ModStore => Self::ModStore,
            HomeNavSection::AssetVault => Self::AssetVault,
            HomeNavSection::ColabGpu => Self::ColabGpu,
            HomeNavSection::Updates => Self::Updates,
            HomeNavSection::Settings => Self::Settings,
        }
    }
}

fn semibold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(craft::ui::fonts::SEMIBOLD.into()))
}

/// Minimal geometric CoCut mark in cobalt on obsidian.
fn mark(p: &Painter, center: Pos2, scale: f32, accent: Color32, paper: Color32) {
    let r = Rect::from_center_size(center, vec2(28.0, 28.0) * scale);
    p.rect_filled(r, 7, accent);
    let s = Stroke::new(2.0 * scale, paper);
    p.line_segment([r.center() + vec2(-6.0, -5.0) * scale, r.center() + vec2(6.0, 5.0) * scale], s);
    p.line_segment([r.center() + vec2(6.0, -5.0) * scale, r.center() + vec2(-6.0, 5.0) * scale], s);
    p.circle_filled(r.center() + vec2(-6.0, 6.0) * scale, 2.3 * scale, paper);
    p.circle_filled(r.center() + vec2(6.0, 6.0) * scale, 2.3 * scale, paper);
}

fn draw_nav_glyph(p: &Painter, nav: Nav, center: Pos2, color: Color32) {
    let st = Stroke::new(1.4, color);
    let pt = |x: f32, y: f32| center + vec2(x, y);
    match nav {
        Nav::Home => {
            p.add(Shape::closed_line(vec![pt(-6., 1.), pt(0., -5.), pt(6., 1.), pt(5., 1.), pt(5., 6.), pt(-5., 6.), pt(-5., 1.)], st));
        }
        Nav::Projects => {
            p.add(Shape::closed_line(vec![pt(-6., -4.), pt(-2., -4.), pt(0., -2.), pt(6., -2.), pt(6., 5.), pt(-6., 5.)], st));
        }
        Nav::Templates => {
            p.rect_stroke(Rect::from_min_max(pt(-6., -5.), pt(-1., -1.)), 1, st, StrokeKind::Inside);
            p.rect_stroke(Rect::from_min_max(pt(1., -5.), pt(6., -1.)), 1, st, StrokeKind::Inside);
            p.rect_stroke(Rect::from_min_max(pt(-6., 1.), pt(6., 5.)), 1, st, StrokeKind::Inside);
        }
        Nav::ModStore => {
            p.rect_stroke(Rect::from_center_size(center, vec2(11., 10.)), 2, st, StrokeKind::Inside);
            p.line_segment([pt(-5., -1.), pt(5., -1.)], st);
        }
        Nav::AssetVault => {
            p.add(Shape::closed_line(vec![pt(0., -6.), pt(6., 0.), pt(0., 6.), pt(-6., 0.)], st));
        }
        Nav::ColabGpu => {
            p.rect_stroke(Rect::from_center_size(center, vec2(9., 9.)), 1, st, StrokeKind::Inside);
            for d in [-2.5, 2.5] {
                p.line_segment([pt(d, -6.5), pt(d, -4.5)], st);
                p.line_segment([pt(d, 4.5), pt(d, 6.5)], st);
            }
        }
        Nav::Learn => {
            p.rect_stroke(Rect::from_center_size(center, vec2(11., 9.)), 1, st, StrokeKind::Inside);
            p.line_segment([pt(0., -4.5), pt(0., 4.5)], st);
        }
        Nav::Updates => {
            p.circle_stroke(center, 5.2, st);
            p.line_segment([pt(0., -3.0), pt(0., 1.0)], st);
            p.line_segment([pt(0., 1.0), pt(2.5, 2.0)], st);
        }
        Nav::Settings => {
            p.circle_stroke(center, 5.2, st);
            p.circle_stroke(center, 2.0, st);
        }
    }
}

pub(super) fn show(ui: &mut egui::Ui, area: Rect, dark: bool, active_nav: Nav) -> Option<Nav> {
    if !area.is_positive() {
        return None;
    }
    let pal = V1Palette::for_mode(dark);
    let update_available = crate::updates_ui::has_available_update(ui.ctx());
    let p = ui.painter().with_clip_rect(area);
    p.rect_filled(area, 0, pal.bg_surface);

    let compact = area.width() < 128.0;
    let brand_y = area.top() + 34.0;
    if compact {
        mark(&p, pos2(area.center().x, brand_y), 0.9, pal.accent, Color32::WHITE);
    } else {
        mark(&p, pos2(area.left() + 28.0, brand_y), 0.9, pal.accent, Color32::WHITE);
        p.text(pos2(area.left() + 48.0, brand_y), Align2::LEFT_CENTER, "CoCut", semibold(18.0), pal.text_primary);
        p.text(pos2(area.left() + 106.0, brand_y + 1.0), Align2::LEFT_CENTER, "Video", FontId::proportional(11.5), pal.accent);
    }

    let primary: [(Nav, &str, &str); 6] = [
        (Nav::Home, "home.nav.home", "Home"),
        (Nav::Projects, "home.projects", "Projects"),
        (Nav::Templates, "home.templates", "Starter Templates"),
        (Nav::ModStore, "home.modStore", "Mod Store"),
        (Nav::AssetVault, "home.assetVault", "Asset Vault"),
        (Nav::ColabGpu, "home.colabGpu", "Colab GPU"),
    ];
    let secondary: [(Nav, &str, &str); 3] = [
        (Nav::Learn, "home.learn", "Learn"),
        (Nav::Updates, "header.updates", "Updates"),
        (Nav::Settings, "home.settings", "Settings"),
    ];

    let row_h = 35.0;
    let mut y = area.top() + 68.0;
    let mut result = None;

    for (nav, key, label) in primary {
        let item = NavItem { y, row_h, nav, key, label, active: active_nav == nav, compact, dot: false };
        if let Some(hit) = draw_row(ui, &p, area, item, pal) {
            result = Some(hit);
        }
        y += row_h + 2.0;
    }

    let mut bottom_y = (area.bottom() - (row_h + 2.0) * 3.0 - 16.0).max(y + 16.0);
    p.line_segment([pos2(area.left() + 12.0, bottom_y - 8.0), pos2(area.right() - 12.0, bottom_y - 8.0)], Stroke::new(1.0, pal.border_subtle));
    for (nav, key, label) in secondary {
        let item = NavItem {
            y: bottom_y,
            row_h,
            nav,
            key,
            label,
            active: active_nav == nav,
            compact,
            dot: nav == Nav::Updates && update_available,
        };
        if let Some(hit) = draw_row(ui, &p, area, item, pal) {
            result = Some(hit);
        }
        bottom_y += row_h + 2.0;
    }

    let edge = area.right() - 0.5;
    p.line_segment([pos2(edge, area.top()), pos2(edge, area.bottom())], Stroke::new(1.0, pal.border_subtle));
    result
}

struct NavItem<'a> {
    y: f32,
    row_h: f32,
    nav: Nav,
    key: &'a str,
    label: &'a str,
    active: bool,
    compact: bool,
    dot: bool,
}

fn draw_row(ui: &mut egui::Ui, p: &Painter, area: Rect, item: NavItem<'_>, pal: V1Palette) -> Option<Nav> {
    let NavItem { y, row_h, nav, key, label, active, compact, dot } = item;
    let rect = Rect::from_min_size(pos2(area.left() + 8.0, y), vec2((area.width() - 16.0).max(24.0), row_h));
    let id = ui.make_persistent_id(key);
    let resp = ui.interact(rect, id, Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
    resp.widget_info(|| WidgetInfo::selected(Role::Button, resp.enabled(), active, label));
    ui.ctx().accesskit_node_builder(resp.id, |node| node.set_author_id(key.to_owned()));

    let hot = resp.hovered() || resp.is_pointer_button_down_on();
    if active {
        p.rect_filled(rect, 6, pal.bg_elevated);
        p.rect_stroke(rect, 6, Stroke::new(1.0, pal.border_subtle), StrokeKind::Inside);
        p.rect_filled(Rect::from_min_size(pos2(rect.left() + 2.0, rect.top() + 8.0), vec2(2.5, rect.height() - 16.0)), 1, pal.accent);
    } else if hot {
        p.rect_filled(rect, 6, pal.bg_hover);
    }
    let icon_color = if active { pal.accent } else if hot { pal.text_primary } else { pal.text_muted };
    let icon_x = if compact { rect.center().x } else { rect.left() + 18.0 };
    draw_nav_glyph(p, nav, pos2(icon_x, rect.center().y), icon_color);
    if !compact {
        p.text(
            pos2(rect.left() + 34.0, rect.center().y),
            Align2::LEFT_CENTER,
            label,
            if active { semibold(12.5) } else { FontId::proportional(12.5) },
            if active || hot { pal.text_primary } else { pal.text_muted },
        );
        if dot {
            crate::v1_theme::draw_status_dot(p, pos2(rect.right() - 12.0, rect.center().y), 3.6, pal.accent);
        }
    } else {
        if dot {
            crate::v1_theme::draw_status_dot(p, pos2(rect.right() - 8.0, rect.top() + 9.0), 3.2, pal.accent);
        }
        let tip = if dot { format!("{label} (Update available)") } else { label.to_owned() };
        resp.clone().on_hover_text(tip);
    }
    resp.clicked().then_some(nav)
}
