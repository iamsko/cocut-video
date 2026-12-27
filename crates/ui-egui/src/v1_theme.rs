//! CoCut 2.0 quiet-luxury obsidian design tokens and UI primitives.
//!
//! Deep obsidian canvas, crisp 1px hairlines, high-contrast neutral text,
//! a single restrained cobalt accent, and semantic emerald/amber/rose status dots.
//! Zero neon glow, zero decorative gradients, zero emoji icons.

use egui::{Color32, CornerRadius, FontFamily, FontId, Painter, Pos2, Rect, Stroke, StrokeKind, Vec2, pos2, vec2};

/// Deep obsidian canvas background (`#0B0D12`).
pub const BG_CANVAS: Color32 = Color32::from_rgb(0x0B, 0x0D, 0x12);
/// Primary panel and card surface (`#13161E`).
pub const BG_SURFACE: Color32 = Color32::from_rgb(0x13, 0x16, 0x1E);
/// Elevated drawer, popover, and active chip surface (`#191D28`).
pub const BG_ELEVATED: Color32 = Color32::from_rgb(0x19, 0x1D, 0x28);
/// Hover fill over obsidian surfaces (`#212736`).
pub const BG_HOVER: Color32 = Color32::from_rgb(0x21, 0x27, 0x36);
/// Subtle 1px structural divider/border (`#222735`).
pub const BORDER_SUBTLE: Color32 = Color32::from_rgb(0x22, 0x27, 0x35);
/// Stronger border for focused inputs or active popovers (`#31394D`).
pub const BORDER_STRONG: Color32 = Color32::from_rgb(0x31, 0x39, 0x4D);
/// High-contrast primary label ink (`#ECEFF4`).
pub const TEXT_PRIMARY: Color32 = Color32::from_rgb(0xEC, 0xEF, 0xF4);
/// Calm secondary/muted label ink (`#8A93A6`).
pub const TEXT_MUTED: Color32 = Color32::from_rgb(0x8A, 0x93, 0xA6);
/// Dim tertiary metadata ink (`#5D6679`).
pub const TEXT_DIM: Color32 = Color32::from_rgb(0x5D, 0x66, 0x79);
/// Single restrained cobalt brand accent (`#3B82F6`).
pub const ACCENT_COBALT: Color32 = Color32::from_rgb(0x3B, 0x82, 0xF6);
/// Hover tint for cobalt primary buttons (`#5294FF`).
pub const ACCENT_COBALT_HOVER: Color32 = Color32::from_rgb(0x52, 0x94, 0xFF);
/// Soft translucent cobalt fill for selected pills/chips.
pub const ACCENT_COBALT_SOFT: Color32 = Color32::from_rgba_premultiplied(0x0E, 0x1F, 0x3C, 0xFF);
/// Online / healthy / saved semantic emerald (`#10B981`).
pub const STATUS_EMERALD: Color32 = Color32::from_rgb(0x10, 0xB9, 0x81);
/// Warning / GPU busy / pending semantic amber (`#F59E0B`).
pub const STATUS_AMBER: Color32 = Color32::from_rgb(0xF5, 0x9E, 0x0B);
/// Error / missing media semantic rose (`#EF4444`).
pub const STATUS_ROSE: Color32 = Color32::from_rgb(0xEF, 0x44, 0x44);

/// RGB triplet for `craft::update::app::App::accent`.
pub const UPDATE_ACCENT_RGB: [u8; 3] = [0x3B, 0x82, 0xF6];

/// Standard quiet-luxury shell dimensions (logical points) for CoCut 2.0.
pub const HEADER_HEIGHT: f32 = 42.0;
pub const TOOL_RAIL_WIDTH: f32 = 44.0;
pub const STATUS_BAR_HEIGHT: f32 = 28.0;
pub const INSPECTOR_DRAWER_WIDTH: f32 = 284.0;
pub const NODES_DRAWER_HEIGHT: f32 = 236.0;
pub const STILL_TIMELINE_HEIGHT: f32 = 204.0;
pub const SPLIT_DIVIDER_WIDTH: f32 = 4.0;
pub const SPLIT_HEADER_HEIGHT: f32 = 28.0;

/// Resolved palette supporting both Dark Obsidian (default) and crisp Light Studio.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct V1Palette {
    pub dark: bool,
    pub bg_canvas: Color32,
    pub bg_surface: Color32,
    pub bg_elevated: Color32,
    pub bg_hover: Color32,
    pub border_subtle: Color32,
    pub border_strong: Color32,
    pub text_primary: Color32,
    pub text_muted: Color32,
    pub text_dim: Color32,
    pub accent: Color32,
    pub accent_hover: Color32,
    pub accent_soft: Color32,
    pub emerald: Color32,
    pub amber: Color32,
    pub rose: Color32,
}

impl V1Palette {
    /// Quiet-luxury obsidian dark palette.
    pub const DARK: Self = Self {
        dark: true,
        bg_canvas: BG_CANVAS,
        bg_surface: BG_SURFACE,
        bg_elevated: BG_ELEVATED,
        bg_hover: BG_HOVER,
        border_subtle: BORDER_SUBTLE,
        border_strong: BORDER_STRONG,
        text_primary: TEXT_PRIMARY,
        text_muted: TEXT_MUTED,
        text_dim: TEXT_DIM,
        accent: ACCENT_COBALT,
        accent_hover: ACCENT_COBALT_HOVER,
        accent_soft: ACCENT_COBALT_SOFT,
        emerald: STATUS_EMERALD,
        amber: STATUS_AMBER,
        rose: STATUS_ROSE,
    };

    /// Clean daylight studio companion palette.
    pub const LIGHT: Self = Self {
        dark: false,
        bg_canvas: Color32::from_rgb(0xF5, 0xF6, 0xF8),
        bg_surface: Color32::from_rgb(0xFF, 0xFF, 0xFF),
        bg_elevated: Color32::from_rgb(0xED, 0xF0, 0xF5),
        bg_hover: Color32::from_rgb(0xE2, 0xE7, 0xF0),
        border_subtle: Color32::from_rgb(0xD8, 0xDD, 0xE8),
        border_strong: Color32::from_rgb(0xB8, 0xC2, 0xD4),
        text_primary: Color32::from_rgb(0x14, 0x18, 0x21),
        text_muted: Color32::from_rgb(0x52, 0x5B, 0x6E),
        text_dim: Color32::from_rgb(0x7C, 0x85, 0x99),
        accent: Color32::from_rgb(0x25, 0x63, 0xEB),
        accent_hover: Color32::from_rgb(0x1D, 0x4E, 0xD8),
        accent_soft: Color32::from_rgb(0xDB, 0xEA, 0xFE),
        emerald: Color32::from_rgb(0x05, 0x96, 0x69),
        amber: Color32::from_rgb(0xD9, 0x77, 0x06),
        rose: Color32::from_rgb(0xDC, 0x26, 0x26),
    };

    /// Returns the dark obsidian or light studio palette.
    pub const fn for_mode(dark: bool) -> Self {
        if dark { Self::DARK } else { Self::LIGHT }
    }

    /// Detects whether the current egui context is rendering in dark mode.
    pub fn of_ctx(ctx: &egui::Context) -> Self {
        Self::for_mode(ctx.global_style().visuals.dark_mode)
    }
}

/// Applies quiet-luxury obsidian visuals onto an `egui::Context`.
pub fn apply_dark_visuals(ctx: &egui::Context) {
    let mut visuals = egui::Visuals::dark();
    visuals.panel_fill = BG_SURFACE;
    visuals.window_fill = BG_ELEVATED;
    visuals.extreme_bg_color = BG_CANVAS;
    visuals.faint_bg_color = BG_ELEVATED;
    visuals.override_text_color = Some(TEXT_PRIMARY);
    visuals.selection.bg_fill = ACCENT_COBALT_SOFT;
    visuals.selection.stroke = Stroke::new(1.0, ACCENT_COBALT);
    visuals.widgets.noninteractive.bg_fill = BG_SURFACE;
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0, BORDER_SUBTLE);
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0, TEXT_MUTED);
    visuals.widgets.inactive.bg_fill = BG_ELEVATED;
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0, BORDER_SUBTLE);
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0, TEXT_PRIMARY);
    visuals.widgets.hovered.bg_fill = BG_HOVER;
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0, BORDER_STRONG);
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.0, TEXT_PRIMARY);
    visuals.widgets.active.bg_fill = ACCENT_COBALT_SOFT;
    visuals.widgets.active.bg_stroke = Stroke::new(1.0, ACCENT_COBALT);
    visuals.widgets.active.fg_stroke = Stroke::new(1.0, TEXT_PRIMARY);
    visuals.window_corner_radius = CornerRadius::same(8);
    visuals.menu_corner_radius = CornerRadius::same(8);
    visuals.window_stroke = Stroke::new(1.0, BORDER_SUBTLE);
    visuals.popup_shadow = egui::epaint::Shadow {
        offset: [0, 8],
        blur: 20,
        spread: 0,
        color: Color32::from_black_alpha(120),
    };
    ctx.set_visuals_of(egui::Theme::Dark, visuals);
    ctx.set_theme(egui::Theme::Dark);
}

/// Returns the semibold font family if loaded, falling back to proportional.
pub fn semibold_font(ui: &egui::Ui, size: f32) -> FontId {
    let semibold = FontFamily::Name(craft::ui::fonts::SEMIBOLD.into());
    let has_semi = ui.painter().fonts(|f| f.definitions().families.contains_key(&semibold));
    FontId::new(size, if has_semi { semibold } else { FontFamily::Proportional })
}

/// Returns a standard 1px hairline stroke for `color`.
pub const fn hairline(color: Color32) -> Stroke {
    Stroke { width: 1.0, color }
}

/// Paints a small semantic status dot (`emerald`, `amber`, `rose`, or muted).
pub fn draw_status_dot(painter: &Painter, center: Pos2, radius: f32, color: Color32) {
    painter.circle_filled(center, radius, color);
}

/// Draws a restrained obsidian pill button with optional active state.
pub fn pill_button(ui: &mut egui::Ui, label: &str, active: bool, pal: V1Palette) -> egui::Response {
    let fill = if active { pal.accent_soft } else { pal.bg_elevated };
    let stroke = if active { pal.accent } else { pal.border_subtle };
    let text_color = if active { pal.text_primary } else { pal.text_muted };
    let btn = egui::Button::new(egui::RichText::new(label).size(12.0).color(text_color))
        .fill(fill)
        .stroke(Stroke::new(1.0, stroke))
        .corner_radius(CornerRadius::same(6))
        .min_size(vec2(0.0, 26.0));
    ui.add(btn)
}

/// Draws a compact tactile studio tab with optional crisp painted close (`x`) affordance.
/// Returns `(tab_response, close_clicked)`.
pub fn studio_tab(
    ui: &mut egui::Ui,
    id_salt: impl std::hash::Hash + std::fmt::Debug,
    label: &str,
    active: bool,
    closable: bool,
    pal: V1Palette,
) -> (egui::Response, bool) {
    let font = if active { semibold_font(ui, 12.0) } else { FontId::proportional(12.0) };
    let text_color = if active { pal.text_primary } else { pal.text_muted };
    let galley = ui.painter().layout_no_wrap(label.to_owned(), font, text_color);
    let close_w = if closable { 18.0 } else { 0.0 };
    let width = (galley.size().x + 20.0 + close_w).clamp(54.0, 152.0);
    let height = 27.0;
    let (rect, resp) = ui.allocate_exact_size(vec2(width, height), egui::Sense::click());
    let hovered = resp.hovered();

    let close_rect = closable.then(|| {
        Rect::from_center_size(pos2(rect.right() - 11.0, rect.center().y), vec2(14.0, 14.0))
    });
    let close_resp = close_rect.map(|cr| {
        ui.interact(cr, ui.make_persistent_id(("v2.tab.close", &id_salt)), egui::Sense::click())
            .on_hover_text("Close studio tab")
    });
    let close_hovered = close_resp.as_ref().is_some_and(egui::Response::hovered);
    let close_clicked = close_resp.as_ref().is_some_and(egui::Response::clicked);

    let fill = if active {
        pal.bg_elevated
    } else if hovered || close_hovered {
        pal.bg_hover
    } else {
        pal.bg_surface
    };
    let border = if active {
        pal.border_strong
    } else if hovered {
        pal.border_subtle
    } else {
        Color32::TRANSPARENT
    };

    let p = ui.painter();
    p.rect_filled(rect, CornerRadius::same(6), fill);
    if border != Color32::TRANSPARENT {
        p.rect_stroke(rect, CornerRadius::same(6), Stroke::new(1.0, border), StrokeKind::Inside);
    }
    if active {
        let bar = Rect::from_min_max(
            pos2(rect.left() + 8.0, rect.bottom() - 2.0),
            pos2(rect.right() - 8.0, rect.bottom()),
        );
        p.rect_filled(bar, CornerRadius::same(1), pal.accent);
    }

    let text_x = rect.left() + 10.0;
    let label_pos = pos2(text_x, rect.center().y - galley.size().y * 0.5);
    let max_text_x = if closable { rect.right() - 21.0 } else { rect.right() - 8.0 };
    p.with_clip_rect(Rect::from_min_max(rect.min, pos2(max_text_x, rect.bottom()))).galley(
        label_pos,
        galley,
        if active || hovered { pal.text_primary } else { pal.text_muted },
    );

    if let Some(cr) = close_rect {
        if close_hovered {
            p.rect_filled(cr, CornerRadius::same(3), pal.bg_canvas);
        }
        let x_col = if close_hovered { pal.text_primary } else if active || hovered { pal.text_muted } else { pal.text_dim };
        let s = Stroke::new(1.25, x_col);
        let d = 3.2;
        let c = cr.center();
        p.line_segment([c + vec2(-d, -d), c + vec2(d, d)], s);
        p.line_segment([c + vec2(-d, d), c + vec2(d, -d)], s);
    }

    let tab_resp = if close_clicked { resp.clone() } else { resp };
    (tab_resp, close_clicked)
}

/// Draws a crisp draggable vertical obsidian divider between split-view studios.
pub fn split_divider(painter: &Painter, rect: Rect, hovered: bool, dragging: bool, pal: V1Palette) {
    let fill = if dragging {
        pal.accent
    } else if hovered {
        pal.border_strong
    } else {
        pal.border_subtle
    };
    painter.rect_filled(rect, 0, fill);
    let grip_col = if dragging {
        Color32::WHITE
    } else if hovered {
        pal.text_primary
    } else {
        pal.text_dim
    };
    let c = rect.center();
    for dy in [-12.0_f32, 0.0, 12.0] {
        painter.circle_filled(pos2(c.x, c.y + dy), 1.0, grip_col);
    }
}

/// Draws the single primary cobalt CTA button (used sparingly, e.g. `Export`).
pub fn cobalt_button(ui: &mut egui::Ui, label: &str, pal: V1Palette) -> egui::Response {
    let btn = egui::Button::new(egui::RichText::new(label).size(12.0).strong().color(Color32::WHITE))
        .fill(pal.accent)
        .stroke(Stroke::NONE)
        .corner_radius(CornerRadius::same(6))
        .min_size(vec2(0.0, 26.0));
    ui.add(btn)
}

/// Draws a crisp obsidian card frame around `add_contents`.
pub fn card_frame(pal: V1Palette) -> egui::Frame {
    egui::Frame::NONE
        .fill(pal.bg_surface)
        .stroke(Stroke::new(1.0, pal.border_subtle))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(egui::Margin::same(12))
}

/// Draws a state-aware quiet-luxury card surface for interactive grids.
pub fn card_surface(pal: V1Palette, active: bool, hovered: bool) -> egui::Frame {
    let fill = if active {
        pal.accent_soft
    } else if hovered {
        pal.bg_hover
    } else {
        pal.bg_surface
    };
    let border = if active {
        pal.accent
    } else if hovered {
        pal.border_strong
    } else {
        pal.border_subtle
    };
    egui::Frame::NONE
        .fill(fill)
        .stroke(Stroke::new(1.0, border))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(egui::Margin::same(12))
}

/// Draws an elevated popover/drawer frame.
pub fn drawer_frame(pal: V1Palette) -> egui::Frame {
    egui::Frame::NONE
        .fill(pal.bg_elevated)
        .stroke(Stroke::new(1.0, pal.border_subtle))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(egui::Margin::same(12))
}

/// Paints a small monochrome badge pill (e.g. `"0 MB when idle"`, `"L4 GPU"`).
pub fn badge_chip(ui: &mut egui::Ui, text: &str, color: Color32, bg: Color32) -> egui::Response {
    let font = FontId::proportional(10.5);
    let galley = ui.painter().layout_no_wrap(text.to_owned(), font, color);
    let size: Vec2 = galley.size() + vec2(12.0, 6.0);
    let (rect, resp) = ui.allocate_exact_size(size, egui::Sense::hover());
    ui.painter().rect_filled(rect, CornerRadius::same(4), bg);
    ui.painter().rect_stroke(rect, CornerRadius::same(4), Stroke::new(1.0, color.linear_multiply(0.3)), StrokeKind::Inside);
    ui.painter().galley(rect.center() - galley.size() * 0.5, galley, color);
    resp
}

/// Draws a subtle section heading inside inspector drawers and settings cards.
pub fn section_heading(ui: &mut egui::Ui, title: &str, pal: V1Palette) {
    ui.label(egui::RichText::new(title).font(semibold_font(ui, 12.5)).color(pal.text_primary));
    let rect = ui.available_rect_before_wrap();
    let y = rect.top();
    ui.painter().line_segment([Pos2::new(rect.left(), y), Pos2::new(rect.right(), y)], hairline(pal.border_subtle));
    ui.add_space(6.0);
}

#[cfg(test)]
mod tests {
    use egui::Color32;

    use crate::v1_theme::{
        ACCENT_COBALT, BG_CANVAS, BG_ELEVATED, BG_SURFACE, BORDER_SUBTLE, HEADER_HEIGHT,
        SPLIT_DIVIDER_WIDTH, STATUS_AMBER, STATUS_EMERALD, TEXT_MUTED, TEXT_PRIMARY, TOOL_RAIL_WIDTH,
        UPDATE_ACCENT_RGB, V1Palette,
    };

    #[test]
    fn obsidian_tokens_match_blueprint_hex_values() {
        assert_eq!(BG_CANVAS, Color32::from_rgb(0x0B, 0x0D, 0x12));
        assert_eq!(BG_SURFACE, Color32::from_rgb(0x13, 0x16, 0x1E));
        assert_eq!(BG_ELEVATED, Color32::from_rgb(0x19, 0x1D, 0x28));
        assert_eq!(BORDER_SUBTLE, Color32::from_rgb(0x22, 0x27, 0x35));
        assert_eq!(TEXT_PRIMARY, Color32::from_rgb(0xEC, 0xEF, 0xF4));
        assert_eq!(TEXT_MUTED, Color32::from_rgb(0x8A, 0x93, 0xA6));
        assert_eq!(ACCENT_COBALT, Color32::from_rgb(0x3B, 0x82, 0xF6));
        assert_eq!(STATUS_EMERALD, Color32::from_rgb(0x10, 0xB9, 0x81));
        assert_eq!(STATUS_AMBER, Color32::from_rgb(0xF5, 0x9E, 0x0B));
        assert_eq!(UPDATE_ACCENT_RGB, [0x3B, 0x82, 0xF6]);
    }

    #[test]
    fn palette_mode_switch_keeps_high_contrast() {
        let dark = V1Palette::for_mode(true);
        let light = V1Palette::for_mode(false);
        assert!(dark.dark);
        assert!(!light.dark);
        assert!(dark.bg_canvas.r() < 20);
        assert!(dark.text_primary.r() > 220);
        assert!(light.bg_canvas.r() > 235);
        assert!(light.text_primary.r() < 35);
    }

    #[test]
    fn chrome_dimensions_match_calm_hierarchy() {
        assert!((38.0..=44.0).contains(&HEADER_HEIGHT));
        assert!((40.0..=48.0).contains(&TOOL_RAIL_WIDTH));
        assert!((3.0..=6.0).contains(&SPLIT_DIVIDER_WIDTH));
    }
}
