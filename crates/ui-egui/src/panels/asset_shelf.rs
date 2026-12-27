//! Unified Asset Shelf & Reference Moodboard drawer shared across all 5 CoCut studios
//! (Edit, Motion, Photo, Vector, Develop).
//!
//! Backed directly by `Project::brand_kit` (`cocut_project::BrandKit`) so swatches, pinned assets,
//! and moodboard references persist with the project, while providing curated starter items on
//! fresh projects without dirtying empty project JSON until the user saves or promotes an item.

use std::sync::Arc;

use cocut_project::{BrandSwatch, HexColor, ItemId, MoodboardPin, SwatchRole};
use egui::{Align, Align2, Color32, CornerRadius, FontId, Layout, Margin, Rect, RichText, Sense, Stroke, StrokeKind, Vec2, vec2};

use crate::EditorApp;
use crate::state::Mode;

/// Where the Unified Asset Shelf & Moodboard drawer docks inside CoCut.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DrawerDock {
    #[default]
    Right,
    Bottom,
}

/// Active tab in the drawer.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ShelfTab {
    #[default]
    Assets,
    Moodboard,
}

/// Category filter for the Unified Asset Shelf tab.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AssetFilter {
    #[default]
    All,
    Swatches,
    Logos,
    Cutouts,
    Luts,
    Templates,
}

impl AssetFilter {
    const ALL: [Self; 6] = [Self::All, Self::Swatches, Self::Logos, Self::Cutouts, Self::Luts, Self::Templates];

    const fn label(self) -> &'static str {
        match self {
            Self::All => "All",
            Self::Swatches => "Brand Kit",
            Self::Logos => "Logos",
            Self::Cutouts => "Cutouts",
            Self::Luts => "LUTs",
            Self::Templates => "Templates",
        }
    }
}

/// A color sampled from a Reference Moodboard pin or swatch via the instant eyedropper.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SampledColor {
    pub color: HexColor,
    pub source_label: String,
}

#[derive(Clone, Copy)]
struct ShelfPalette {
    dark: bool,
    bg: Color32,
    header_bg: Color32,
    card_bg: Color32,
    border: Color32,
    ink: Color32,
    muted: Color32,
}

impl ShelfPalette {
    fn for_mode(dark: bool) -> Self {
        if dark {
            Self {
                dark: true,
                bg: Color32::from_rgb(0x1a, 0x1c, 0x21),
                header_bg: Color32::from_rgb(0x20, 0x23, 0x29),
                card_bg: Color32::from_rgb(0x23, 0x26, 0x2e),
                border: Color32::from_rgb(0x32, 0x36, 0x40),
                ink: Color32::from_rgb(0xe8, 0xeb, 0xf0),
                muted: Color32::from_rgb(0x95, 0x9d, 0xab),
            }
        } else {
            Self {
                dark: false,
                bg: Color32::from_rgb(0xf4, 0xf6, 0xf9),
                header_bg: Color32::from_rgb(0xea, 0xed, 0xf3),
                card_bg: Color32::from_rgb(0xff, 0xff, 0xff),
                border: Color32::from_rgb(0xd2, 0xd7, 0xe2),
                ink: Color32::from_rgb(0x1c, 0x20, 0x28),
                muted: Color32::from_rgb(0x5a, 0x62, 0x70),
            }
        }
    }
}

struct BuiltinLut {
    name: &'static str,
    note: &'static str,
    shadows: [u8; 3],
    highlights: [u8; 3],
}

const BUILTIN_LUTS: &[BuiltinLut] = &[
    BuiltinLut { name: "Cinema 2383 Warm", note: "Print film contrast with warm highlights", shadows: [0x1c, 0x2b, 0x36], highlights: [0xe6, 0xc3, 0x92] },
    BuiltinLut { name: "Soft 400H Cool", note: "Pastel daylight with airy cyan shadows", shadows: [0x2a, 0x3f, 0x42], highlights: [0xe5, 0xdf, 0xd1] },
    BuiltinLut { name: "Noir Silver B&W", note: "Deep silver-gelatin monochrome curve", shadows: [0x17, 0x18, 0x1b], highlights: [0xd9, 0xdc, 0xe0] },
    BuiltinLut { name: "Editorial Neutral", note: "Clean Rec.709 roll-off for skin tones", shadows: [0x26, 0x28, 0x2d], highlights: [0xdc, 0xcb, 0xb8] },
];

struct StarterTemplate {
    name: &'static str,
    dimensions: &'static str,
    studio: &'static str,
    cmd: &'static str,
    mode: Mode,
}

const STARTER_TEMPLATES: &[StarterTemplate] = &[
    StarterTemplate { name: "16:9 Cinema Frame", dimensions: "3840x2160", studio: "Motion", cmd: "file.newMotionComp", mode: Mode::Motion },
    StarterTemplate { name: "9:16 Vertical Poster", dimensions: "1080x1920", studio: "Photo", cmd: "file.newPhotoDoc", mode: Mode::Photo },
    StarterTemplate { name: "Brand Logo Sheet", dimensions: "1600x1200 pt", studio: "Vector", cmd: "file.newVectorDoc", mode: Mode::Vector },
    StarterTemplate { name: "RAW Shoot Catalog", dimensions: "Non-destructive", studio: "Develop", cmd: "file.newPhotoLibrary", mode: Mode::Develop },
];

const DEFAULT_SWATCHES: &[(&str, [u8; 3], SwatchRole)] = &[
    ("Studio Charcoal", [0x1e, 0x20, 0x26], SwatchRole::Surface),
    ("Slate Cobalt", [0x4c, 0x82, 0xc9], SwatchRole::Primary),
    ("Warm Ochre", [0xd4, 0x9b, 0x4b], SwatchRole::Accent),
    ("Sage Film", [0x58, 0x94, 0x7b], SwatchRole::Secondary),
    ("Paper White", [0xef, 0xf1, 0xf5], SwatchRole::Text),
];

struct StarterPin {
    label: &'static str,
    notes: &'static str,
    palette: [[u8; 3]; 5],
}

const DEFAULT_MOODBOARD: &[StarterPin] = &[
    StarterPin {
        label: "Nocturne Editorial",
        notes: "Deep slate shadows, soft tungsten key, warm alabaster highlights",
        palette: [[0x16, 0x1b, 0x24], [0x2c, 0x3a, 0x4b], [0x6c, 0x7c, 0x8c], [0xc9, 0xa2, 0x6d], [0xeb, 0xe4, 0xd8]],
    },
    StarterPin {
        label: "Warm Analog Portrait",
        notes: "Natural skin-tone roll-off with muted olive shadows and linen tones",
        palette: [[0x2b, 0x24, 0x20], [0x5b, 0x49, 0x3b], [0xa8, 0x7c, 0x5c], [0xd8, 0xb7, 0x9b], [0xf1, 0xe7, 0xdb]],
    },
    StarterPin {
        label: "Architectural Dusk",
        notes: "Cool steel dusk sky balanced by terracotta brick accents",
        palette: [[0x1e, 0x25, 0x30], [0x3b, 0x4c, 0x61], [0x82, 0x94, 0xa6], [0xb8, 0x64, 0x49], [0xe5, 0xdc, 0xd3]],
    },
];

/// Presentation state of the Unified Asset Shelf & Reference Moodboard drawer.
#[derive(Clone, Debug)]
pub struct AssetShelfState {
    pub open: bool,
    pub dock: DrawerDock,
    pub tab: ShelfTab,
    pub filter: AssetFilter,
    pub search: String,
    pub eyedropper_armed: bool,
    pub sampled: Option<SampledColor>,
    pub adding_swatch: bool,
    pub new_swatch_name: String,
    pub new_swatch_hex: String,
    pub adding_pin: bool,
    pub new_pin_label: String,
    pub new_pin_notes: String,
    pub new_pin_palette: String,
}

impl Default for AssetShelfState {
    fn default() -> Self {
        Self {
            open: false,
            dock: DrawerDock::Right,
            tab: ShelfTab::Assets,
            filter: AssetFilter::All,
            search: String::new(),
            eyedropper_armed: false,
            sampled: None,
            adding_swatch: false,
            new_swatch_name: String::new(),
            new_swatch_hex: "#4C82C9".to_owned(),
            adding_pin: false,
            new_pin_label: String::new(),
            new_pin_notes: String::new(),
            new_pin_palette: "#1E222B, #4A5B73, #C99A5B, #E6DFD3".to_owned(),
        }
    }
}

impl AssetShelfState {
    /// Sample a color via the instant eyedropper and record its source label.
    pub fn sample_color(&mut self, color: HexColor, source_label: impl Into<String>) {
        self.sampled = Some(SampledColor { color, source_label: source_label.into() });
        self.eyedropper_armed = false;
    }

    /// Toggle drawer docking between Right rail and Bottom strip.
    pub fn toggle_dock(&mut self) {
        self.dock = match self.dock {
            DrawerDock::Right => DrawerDock::Bottom,
            DrawerDock::Bottom => DrawerDock::Right,
        };
    }
}

/// Parse a comma- or space-separated list of `#RRGGBB` hex colors.
pub fn parse_palette_hexes(input: &str) -> Vec<HexColor> {
    input
        .split(|c: char| c == ',' || c.is_whitespace() || c == ';')
        .filter(|s| !s.is_empty())
        .filter_map(HexColor::parse)
        .take(8)
        .collect()
}

/// Add a swatch to `Project::brand_kit`, seeding starter swatches first if the kit had none.
pub fn save_swatch_to_project(app: &mut EditorApp, name: String, color: HexColor, role: SwatchRole) {
    let project = Arc::make_mut(&mut app.session.project);
    if project.brand_kit.swatches.is_empty() {
        for (idx, (def_name, rgb, def_role)) in DEFAULT_SWATCHES.iter().enumerate() {
            project.brand_kit.upsert_swatch(BrandSwatch {
                id: format!("starter-{idx}"),
                name: (*def_name).to_owned(),
                color: HexColor(*rgb),
                role: *def_role,
            });
        }
    }
    let clean_name = if name.trim().is_empty() { color.hex() } else { name.trim().to_owned() };
    let id = format!("swatch-{}", color.hex().trim_start_matches('#').to_ascii_lowercase());
    project.brand_kit.upsert_swatch(BrandSwatch { id, name: clean_name.clone(), color, role });
    app.session.revision = app.session.revision.wrapping_add(1);
    app.status(format!("Saved {clean_name} ({}) to Global Brand Kit", color.hex()));
}

/// Add a custom Reference Moodboard pin to `Project::brand_kit`.
pub fn save_pin_to_project(app: &mut EditorApp, label: String, notes: String, swatches: Vec<HexColor>) {
    let project = Arc::make_mut(&mut app.session.project);
    let idx = project.brand_kit.moodboard.len() + 1;
    let clean_label = if label.trim().is_empty() { format!("Reference {idx}") } else { label.trim().to_owned() };
    let palette = if swatches.is_empty() {
        vec![HexColor([0x24, 0x29, 0x33]), HexColor([0x5c, 0x74, 0x94]), HexColor([0xd4, 0xa3, 0x62])]
    } else {
        swatches
    };
    project.brand_kit.upsert_moodboard_pin(MoodboardPin {
        id: format!("pin-{idx}-{}", clean_label.len()),
        label: clean_label.clone(),
        image_path: String::new(),
        x: 0.0,
        y: 0.0,
        scale: 1.0,
        sampled_swatches: palette,
        notes: notes.trim().to_owned(),
    });
    app.session.revision = app.session.revision.wrapping_add(1);
    app.status(format!("Pinned \"{clean_label}\" to Reference Moodboard"));
}

fn color32(c: HexColor) -> Color32 {
    let [r, g, b] = c.0;
    Color32::from_rgb(r, g, b)
}

fn contrast_ink(c: HexColor) -> Color32 {
    let [r, g, b] = c.0;
    let luma = 0.2126 * f32::from(r) + 0.7152 * f32::from(g) + 0.0722 * f32::from(b);
    if luma > 142.0 { Color32::from_rgb(0x18, 0x1a, 0x1f) } else { Color32::from_rgb(0xf2, 0xf4, 0xf8) }
}

/// Compute `(studio_body_rect, Option<drawer_rect>)` from the available body `rect`.
pub fn split_body_rect(app: &EditorApp, rect: Rect) -> (Rect, Option<Rect>) {
    if !app.asset_shelf.open {
        return (rect, None);
    }
    match app.asset_shelf.dock {
        DrawerDock::Right => {
            let drawer_w = (rect.width() * 0.26).clamp(250.0, 320.0).min((rect.width() - 240.0).max(0.0));
            if drawer_w < 180.0 {
                return (rect, None);
            }
            let main = Rect::from_min_max(rect.min, egui::pos2(rect.right() - drawer_w, rect.bottom()));
            let drawer = Rect::from_min_max(egui::pos2(rect.right() - drawer_w, rect.top()), rect.max);
            (main, Some(drawer))
        }
        DrawerDock::Bottom => {
            let drawer_h = (rect.height() * 0.30).clamp(180.0, 240.0).min((rect.height() - 180.0).max(0.0));
            if drawer_h < 140.0 {
                return (rect, None);
            }
            let main = Rect::from_min_max(rect.min, egui::pos2(rect.right(), rect.bottom() - drawer_h));
            let drawer = Rect::from_min_max(egui::pos2(rect.left(), rect.bottom() - drawer_h), rect.max);
            (main, Some(drawer))
        }
    }
}

/// Draw the docked Unified Asset Shelf & Reference Moodboard drawer inside `drawer_rect`.
pub fn show_drawer(app: &mut EditorApp, ui: &mut egui::Ui, drawer_rect: Rect) {
    let pal = ShelfPalette::for_mode(crate::appearance::is_dark(app, ui.ctx()));
    ui.painter().rect_filled(drawer_rect, 0.0, pal.bg);
    match app.asset_shelf.dock {
        DrawerDock::Right => {
            ui.painter().vline(drawer_rect.left(), drawer_rect.y_range(), Stroke::new(1.0, pal.border));
        }
        DrawerDock::Bottom => {
            ui.painter().hline(drawer_rect.x_range(), drawer_rect.top(), Stroke::new(1.0, pal.border));
        }
    }

    let mut drawer_ui = ui.new_child(egui::UiBuilder::new().max_rect(drawer_rect).id_salt("cocut.asset_shelf.drawer"));
    drawer_ui.set_clip_rect(drawer_rect.intersect(ui.clip_rect()));

    draw_drawer_header(app, &mut drawer_ui, drawer_rect.width(), pal);
    let sep = drawer_ui.allocate_exact_size(vec2(drawer_rect.width(), 1.0), Sense::hover()).0;
    drawer_ui.painter().rect_filled(sep, 0.0, pal.border);

    if app.asset_shelf.eyedropper_armed || app.asset_shelf.sampled.is_some() {
        show_eyedropper_bar(app, &mut drawer_ui, pal);
    }

    let inner_rect = drawer_ui.available_rect_before_wrap().shrink2(vec2(10.0, 6.0));
    let mut body = drawer_ui.new_child(egui::UiBuilder::new().max_rect(inner_rect));
    egui::ScrollArea::vertical().auto_shrink([false, false]).show(&mut body, |ui| match app.asset_shelf.tab {
        ShelfTab::Assets => show_assets_tab(app, ui, pal),
        ShelfTab::Moodboard => show_moodboard_tab(app, ui, pal),
    });
}

fn draw_drawer_header(app: &mut EditorApp, ui: &mut egui::Ui, width: f32, pal: ShelfPalette) {
    egui::Frame::new().fill(pal.header_bg).inner_margin(Margin::symmetric(10, 7)).show(ui, |ui| {
        ui.set_width((width - 20.0).max(120.0));
        ui.horizontal(|ui| {
            if tab_pill(ui, "Asset Shelf", app.asset_shelf.tab == ShelfTab::Assets, pal.dark) {
                app.asset_shelf.tab = ShelfTab::Assets;
            }
            if tab_pill(ui, "Moodboard", app.asset_shelf.tab == ShelfTab::Moodboard, pal.dark) {
                app.asset_shelf.tab = ShelfTab::Moodboard;
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.small_button("X").on_hover_text("Close Asset Shelf (Ctrl+Shift+B)").clicked() {
                    app.asset_shelf.open = false;
                }
                let dock_lbl = match app.asset_shelf.dock {
                    DrawerDock::Right => "Bottom",
                    DrawerDock::Bottom => "Right",
                };
                if ui.small_button(dock_lbl).on_hover_text("Toggle drawer dock between Right and Bottom").clicked() {
                    app.asset_shelf.toggle_dock();
                }
            });
        });
    });
}

fn show_eyedropper_bar(app: &mut EditorApp, ui: &mut egui::Ui, pal: ShelfPalette) {
    let mut promote: Option<(String, HexColor)> = None;
    let mut copy_hex: Option<String> = None;
    egui::Frame::new()
        .fill(pal.card_bg)
        .stroke(Stroke::new(1.0, pal.border))
        .inner_margin(Margin::symmetric(10, 6))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                if let Some(sampled) = &app.asset_shelf.sampled {
                    let chip = ui.allocate_exact_size(vec2(22.0, 22.0), Sense::hover()).0;
                    ui.painter().rect_filled(chip, CornerRadius::same(4), color32(sampled.color));
                    ui.painter().rect_stroke(chip, CornerRadius::same(4), Stroke::new(1.0, pal.border), StrokeKind::Inside);
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 0.0;
                        ui.label(RichText::new(sampled.color.hex()).font(FontId::monospace(11.5)).color(pal.ink).strong());
                        let [r, g, b] = sampled.color.0;
                        ui.label(RichText::new(format!("RGB({r},{g},{b}) - {}", sampled.source_label)).size(10.0).color(pal.muted));
                    });
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.small_button("+ Brand Kit").on_hover_text("Save sampled color to Global Brand Kit").clicked() {
                            promote = Some((sampled.source_label.clone(), sampled.color));
                        }
                        if ui.small_button("Copy").on_hover_text("Copy hex code to clipboard").clicked() {
                            copy_hex = Some(sampled.color.hex());
                        }
                    });
                } else {
                    let accent = if pal.dark { Color32::from_rgb(0x9a, 0xc0, 0xe8) } else { Color32::from_rgb(0x1f, 0x4f, 0x82) };
                    ui.label(RichText::new("Eyedropper active: click any moodboard tile or swatch to sample.").size(11.0).color(accent));
                }
            });
        });
    if let Some(hex) = copy_hex {
        ui.ctx().copy_text(hex.clone());
        app.status(format!("Copied {hex} to clipboard"));
    }
    if let Some((label, color)) = promote {
        save_swatch_to_project(app, label, color, SwatchRole::Custom);
    }
}

fn show_assets_tab(app: &mut EditorApp, ui: &mut egui::Ui, pal: ShelfPalette) {
    ui.horizontal(|ui| {
        ui.add(
            egui::TextEdit::singleline(&mut app.asset_shelf.search)
                .hint_text("Filter brand kit, logos, LUTs...")
                .desired_width((ui.available_width() - 62.0).max(90.0)),
        );
        let armed = app.asset_shelf.eyedropper_armed;
        if tab_pill(ui, if armed { "Pick..." } else { "Sample" }, armed, pal.dark) {
            app.asset_shelf.eyedropper_armed = !armed;
        }
    });
    ui.add_space(4.0);
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(4.0, 4.0);
        for f in AssetFilter::ALL {
            if tab_pill(ui, f.label(), app.asset_shelf.filter == f, pal.dark) {
                app.asset_shelf.filter = f;
            }
        }
    });
    ui.add_space(6.0);

    let query = app.asset_shelf.search.trim().to_ascii_lowercase();
    let filter = app.asset_shelf.filter;
    if matches!(filter, AssetFilter::All | AssetFilter::Swatches) {
        show_swatches_section(app, ui, &query, pal);
    }
    if matches!(filter, AssetFilter::All | AssetFilter::Logos) {
        show_logos_section(app, ui, &query, pal);
    }
    if matches!(filter, AssetFilter::All | AssetFilter::Cutouts) {
        show_cutouts_section(app, ui, &query, pal);
    }
    if matches!(filter, AssetFilter::All | AssetFilter::Luts) {
        show_luts_section(app, ui, &query, pal);
    }
    if matches!(filter, AssetFilter::All | AssetFilter::Templates) {
        show_templates_section(app, ui, &query, pal);
    }
}

fn text_matches(text: &str, query: &str) -> bool {
    query.is_empty() || text.to_ascii_lowercase().contains(query)
}

fn show_swatches_section(app: &mut EditorApp, ui: &mut egui::Ui, query: &str, pal: ShelfPalette) {
    section_header(ui, "BRAND KIT SWATCHES", pal.muted, |ui| {
        if ui.small_button(if app.asset_shelf.adding_swatch { "Cancel" } else { "+ Swatch" }).clicked() {
            app.asset_shelf.adding_swatch = !app.asset_shelf.adding_swatch;
        }
    });
    if app.asset_shelf.adding_swatch {
        let mut add_now: Option<(String, HexColor)> = None;
        egui::Frame::new()
            .fill(pal.card_bg)
            .stroke(Stroke::new(1.0, pal.border))
            .corner_radius(CornerRadius::same(6))
            .inner_margin(Margin::same(8))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.add(egui::TextEdit::singleline(&mut app.asset_shelf.new_swatch_name).hint_text("Name").desired_width(110.0));
                    ui.add(egui::TextEdit::singleline(&mut app.asset_shelf.new_swatch_hex).hint_text("#RRGGBB").desired_width(72.0));
                    if ui.small_button("Add").clicked() {
                        if let Some(c) = HexColor::parse(app.asset_shelf.new_swatch_hex.trim()) {
                            add_now = Some((app.asset_shelf.new_swatch_name.clone(), c));
                        } else {
                            app.status("Enter a valid 6-digit hex color like #4C82C9");
                        }
                    }
                });
            });
        if let Some((name, c)) = add_now {
            save_swatch_to_project(app, name, c, SwatchRole::Custom);
            app.asset_shelf.new_swatch_name.clear();
            app.asset_shelf.adding_swatch = false;
        }
        ui.add_space(4.0);
    }

    let swatches: Vec<(String, HexColor)> = if app.session.project.brand_kit.swatches.is_empty() {
        DEFAULT_SWATCHES.iter().map(|(n, rgb, _)| ((*n).to_owned(), HexColor(*rgb))).collect()
    } else {
        app.session.project.brand_kit.swatches.iter().map(|s| (s.name.clone(), s.color)).collect()
    };

    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
        for (name, hex_col) in swatches {
            if !text_matches(&name, query) && !text_matches(&hex_col.hex(), query) {
                continue;
            }
            let (rect, resp) = ui.allocate_exact_size(vec2(76.0, 44.0), Sense::click());
            ui.painter().rect_filled(rect, CornerRadius::same(6), color32(hex_col));
            ui.painter().rect_stroke(
                rect,
                CornerRadius::same(6),
                Stroke::new(if resp.hovered() { 1.5 } else { 1.0 }, if resp.hovered() { pal.ink } else { pal.border }),
                StrokeKind::Inside,
            );
            let fg = contrast_ink(hex_col);
            ui.painter().text(egui::pos2(rect.left() + 6.0, rect.top() + 13.0), Align2::LEFT_CENTER, truncate_label(&name, 10), FontId::proportional(10.0), fg);
            ui.painter().text(egui::pos2(rect.left() + 6.0, rect.bottom() - 11.0), Align2::LEFT_CENTER, hex_col.hex(), FontId::monospace(9.5), fg);
            if resp.on_hover_text(format!("{name} ({}) — Click to sample & copy hex", hex_col.hex())).clicked() {
                let hex = hex_col.hex();
                ui.ctx().copy_text(hex.clone());
                app.asset_shelf.sample_color(hex_col, name.clone());
                app.status(format!("Sampled {name} ({hex}) — copied to clipboard"));
            }
        }
    });
    ui.add_space(10.0);
}

fn show_logos_section(app: &mut EditorApp, ui: &mut egui::Ui, query: &str, pal: ShelfPalette) {
    let mut open_vector: Option<ItemId> = None;
    let mut create_vector = false;
    section_header(ui, "LOGOS & VECTOR MARKS", pal.muted, |ui| {
        if ui.small_button("+ Vector").clicked() {
            create_vector = true;
        }
    });
    let vector_docs: Vec<(ItemId, String)> = app
        .session
        .project
        .vector_docs
        .iter()
        .map(|(id, env)| (*id, if env.name.is_empty() { format!("Vector #{}", id.0) } else { env.name.clone() }))
        .filter(|(_, name)| text_matches(name, query))
        .collect();
    if vector_docs.is_empty() {
        ui.label(RichText::new("No vector marks in project yet. Click + Vector to create one.").size(11.0).color(pal.muted));
    } else {
        for (id, name) in vector_docs {
            if asset_row(ui, &name, "VECTOR", pal) {
                open_vector = Some(id);
            }
        }
    }
    if let Some(id) = open_vector {
        app.pending_vector_doc = Some(id);
        app.set_mode(Mode::Vector);
    } else if create_vector && app.project_open() && let Ok(res) = app.session.execute("file.newVectorDoc", serde_json::json!({})) {
        if let Some(id) = res.get("item").and_then(serde_json::Value::as_u64) {
            app.pending_vector_doc = Some(ItemId(id));
        }
        app.set_mode(Mode::Vector);
    }
    ui.add_space(10.0);
}

fn show_cutouts_section(app: &mut EditorApp, ui: &mut egui::Ui, query: &str, pal: ShelfPalette) {
    let mut open_photo: Option<ItemId> = None;
    let mut create_photo = false;
    section_header(ui, "CUTOUTS & PHOTO DOCS", pal.muted, |ui| {
        if ui.small_button("+ Photo").clicked() {
            create_photo = true;
        }
    });
    let photo_docs: Vec<(ItemId, String, u32, u32)> = app
        .session
        .project
        .photo_docs
        .iter()
        .map(|(id, env)| {
            let name = if env.name.is_empty() { format!("Photo #{}", id.0) } else { env.name.clone() };
            (*id, name, env.width, env.height)
        })
        .filter(|(_, name, _, _)| text_matches(name, query))
        .collect();
    if photo_docs.is_empty() {
        ui.label(RichText::new("No layered photo docs yet. Click + Photo to start a cutout.").size(11.0).color(pal.muted));
    } else {
        for (id, name, w, h) in photo_docs {
            if asset_row(ui, &name, &format!("{w}x{h}"), pal) {
                open_photo = Some(id);
            }
        }
    }
    if let Some(id) = open_photo {
        app.pending_photo_doc = Some(id);
        app.set_mode(Mode::Photo);
    } else if create_photo && app.project_open() && let Ok(res) = app.session.execute("file.newPhotoDoc", serde_json::json!({})) {
        if let Some(id) = res.get("item").and_then(serde_json::Value::as_u64) {
            app.pending_photo_doc = Some(ItemId(id));
        }
        app.set_mode(Mode::Photo);
    }
    ui.add_space(10.0);
}

fn show_luts_section(app: &mut EditorApp, ui: &mut egui::Ui, query: &str, pal: ShelfPalette) {
    section_header(ui, "STUDIO LUTS & FILM LOOKS", pal.muted, |_| {});
    let project_luts: Vec<String> = app.session.project.luts.iter().map(|l| l.name.clone()).filter(|n| text_matches(n, query)).collect();
    for name in project_luts {
        if asset_row(ui, &name, "PROJECT LUT", pal) {
            app.set_mode(Mode::Develop);
            app.status(format!("Selected project LUT: {name}"));
        }
    }
    for lut in BUILTIN_LUTS {
        if !text_matches(lut.name, query) && !text_matches(lut.note, query) {
            continue;
        }
        let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width().max(160.0), 38.0), Sense::click());
        let fill = if resp.hovered() { pal.card_bg.lerp_to_gamma(pal.ink, 0.08) } else { pal.card_bg };
        ui.painter().rect_filled(rect, CornerRadius::same(6), fill);
        ui.painter().rect_stroke(rect, CornerRadius::same(6), Stroke::new(1.0, pal.border), StrokeKind::Inside);

        let sh = Rect::from_min_size(egui::pos2(rect.left() + 8.0, rect.center().y - 10.0), vec2(12.0, 20.0));
        let hi = Rect::from_min_size(egui::pos2(sh.right(), sh.top()), vec2(12.0, 20.0));
        ui.painter().rect_filled(sh, CornerRadius { nw: 4, sw: 4, ne: 0, se: 0 }, color32(HexColor(lut.shadows)));
        ui.painter().rect_filled(hi, CornerRadius { nw: 0, sw: 0, ne: 4, se: 4 }, color32(HexColor(lut.highlights)));
        let text_left = hi.right() + 8.0;
        let text_clip = Rect::from_min_max(
            egui::pos2(text_left, rect.top()),
            egui::pos2((rect.right() - 8.0).max(text_left), rect.bottom()),
        )
        .intersect(ui.clip_rect());
        let text_painter = ui.painter().with_clip_rect(text_clip);
        text_painter.text(egui::pos2(text_left, rect.top() + 12.0), Align2::LEFT_CENTER, lut.name, FontId::proportional(11.5), pal.ink);
        text_painter.text(egui::pos2(text_left, rect.bottom() - 10.0), Align2::LEFT_CENTER, lut.note, FontId::proportional(10.0), pal.muted);

        if resp.clicked() {
            if app.asset_shelf.eyedropper_armed {
                let c = HexColor(lut.highlights);
                ui.ctx().copy_text(c.hex());
                app.asset_shelf.sample_color(c, lut.name);
            } else if app.project_open() {
                app.set_mode(Mode::Develop);
                app.pending_studio_command = Some((Mode::Develop, "light.filmEmulate".into(), serde_json::json!({ "preset": lut.name })));
                app.status(format!("Develop Studio -> {}", lut.name));
            }
        }
        ui.add_space(4.0);
    }
    ui.add_space(6.0);
}

fn show_templates_section(app: &mut EditorApp, ui: &mut egui::Ui, query: &str, pal: ShelfPalette) {
    section_header(ui, "CROSS-STUDIO TEMPLATES", pal.muted, |_| {});
    let mut launch: Option<(&'static str, Mode)> = None;
    for tpl in STARTER_TEMPLATES {
        if !text_matches(tpl.name, query) && !text_matches(tpl.studio, query) {
            continue;
        }
        if asset_row(ui, tpl.name, &format!("{} - {}", tpl.studio, tpl.dimensions), pal) {
            launch = Some((tpl.cmd, tpl.mode));
        }
    }
    if let Some((cmd, mode)) = launch {
        if app.project_open() {
            if let Ok(res) = app.session.execute(cmd, serde_json::json!({})) {
                if mode == Mode::Motion
                    && let Some(comp) = res.get("comp").and_then(serde_json::Value::as_u64)
                {
                    app.pending_motion_comp = Some(comp);
                } else if mode == Mode::Photo
                    && let Some(id) = res.get("item").and_then(serde_json::Value::as_u64)
                {
                    app.pending_photo_doc = Some(ItemId(id));
                } else if mode == Mode::Vector
                    && let Some(id) = res.get("item").and_then(serde_json::Value::as_u64)
                {
                    app.pending_vector_doc = Some(ItemId(id));
                }
                app.set_mode(mode);
            }
        } else {
            app.status("Open or create a project first to launch a template.");
        }
    }
}

fn show_moodboard_tab(app: &mut EditorApp, ui: &mut egui::Ui, pal: ShelfPalette) {
    ui.horizontal(|ui| {
        let armed = app.asset_shelf.eyedropper_armed;
        if tab_pill(ui, if armed { "Eyedropper ON" } else { "Eyedropper" }, armed, pal.dark) {
            app.asset_shelf.eyedropper_armed = !armed;
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if ui.small_button(if app.asset_shelf.adding_pin { "Cancel" } else { "+ Pin Ref" }).clicked() {
                app.asset_shelf.adding_pin = !app.asset_shelf.adding_pin;
            }
        });
    });
    ui.label(RichText::new("Click any color tile on a pin to sample its hex and save to Brand Kit.").size(10.5).color(pal.muted));
    ui.add_space(6.0);

    if app.asset_shelf.adding_pin {
        show_add_pin_form(app, ui, pal);
    }

    let pins: Vec<(String, String, Vec<HexColor>)> = if app.session.project.brand_kit.moodboard.is_empty() {
        DEFAULT_MOODBOARD
            .iter()
            .map(|p| (p.label.to_owned(), p.notes.to_owned(), p.palette.into_iter().map(HexColor).collect()))
            .collect()
    } else {
        app.session
            .project
            .brand_kit
            .moodboard
            .iter()
            .map(|p| (p.label.clone(), p.notes.clone(), p.sampled_swatches.clone()))
            .collect()
    };

    for (label, notes, swatches) in pins {
        show_moodboard_card(app, ui, &label, &notes, &swatches, pal);
    }
}

fn show_add_pin_form(app: &mut EditorApp, ui: &mut egui::Ui, pal: ShelfPalette) {
    let mut add_pin: Option<(String, String, Vec<HexColor>)> = None;
    egui::Frame::new()
        .fill(pal.card_bg)
        .stroke(Stroke::new(1.0, pal.border))
        .corner_radius(CornerRadius::same(6))
        .inner_margin(Margin::same(8))
        .show(ui, |ui| {
            ui.add(egui::TextEdit::singleline(&mut app.asset_shelf.new_pin_label).hint_text("Moodboard title").desired_width(ui.available_width()));
            ui.add_space(4.0);
            ui.add(egui::TextEdit::singleline(&mut app.asset_shelf.new_pin_notes).hint_text("Lighting / framing notes").desired_width(ui.available_width()));
            ui.add_space(4.0);
            ui.add(
                egui::TextEdit::singleline(&mut app.asset_shelf.new_pin_palette)
                    .hint_text("#1E222B, #4A5B73, #C99A5B")
                    .desired_width(ui.available_width()),
            );
            ui.add_space(4.0);
            if ui.small_button("Pin to Moodboard").clicked() {
                let cols = parse_palette_hexes(&app.asset_shelf.new_pin_palette);
                add_pin = Some((app.asset_shelf.new_pin_label.clone(), app.asset_shelf.new_pin_notes.clone(), cols));
            }
        });
    if let Some((label, notes, cols)) = add_pin {
        save_pin_to_project(app, label, notes, cols);
        app.asset_shelf.new_pin_label.clear();
        app.asset_shelf.new_pin_notes.clear();
        app.asset_shelf.adding_pin = false;
    }
    ui.add_space(8.0);
}

fn show_moodboard_card(app: &mut EditorApp, ui: &mut egui::Ui, label: &str, notes: &str, swatches: &[HexColor], pal: ShelfPalette) {
    egui::Frame::new()
        .fill(pal.card_bg)
        .stroke(Stroke::new(1.0, pal.border))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin::same(8))
        .show(ui, |ui| {
            ui.set_width(ui.available_width().max(160.0));
            ui.label(RichText::new(label).size(12.0).color(pal.ink).strong());
            if !notes.is_empty() {
                ui.label(RichText::new(notes).size(10.5).color(pal.muted));
            }
            ui.add_space(6.0);
            if !swatches.is_empty() {
                let count = swatches.len().max(1);
                let avail = ui.available_width().max(120.0);
                let tile_w = ((avail - (count.saturating_sub(1) as f32) * 3.0) / count as f32).max(24.0);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 3.0;
                    for (idx, col) in swatches.iter().copied().enumerate() {
                        let (rect, resp) = ui.allocate_exact_size(vec2(tile_w, 34.0), Sense::click());
                        ui.painter().rect_filled(rect, CornerRadius::same(4), color32(col));
                        ui.painter().rect_stroke(
                            rect,
                            CornerRadius::same(4),
                            Stroke::new(if resp.hovered() { 1.5 } else { 0.8 }, if resp.hovered() { pal.ink } else { pal.border }),
                            StrokeKind::Inside,
                        );
                        if tile_w >= 46.0 {
                            ui.painter().text(rect.center(), Align2::CENTER_CENTER, col.hex(), FontId::monospace(8.5), contrast_ink(col));
                        }
                        let tip = format!("Sample {} from {label} (click to copy & inspect)", col.hex());
                        if resp.on_hover_text(tip).clicked() {
                            let hex = col.hex();
                            ui.ctx().copy_text(hex.clone());
                            app.asset_shelf.sample_color(col, format!("{label} #{}", idx + 1));
                            app.status(format!("Eyedropper sampled {hex} from {label}"));
                        }
                    }
                });
            }
        });
    ui.add_space(6.0);
}

fn section_header(ui: &mut egui::Ui, title: &str, muted: Color32, trailing: impl FnOnce(&mut egui::Ui)) {
    ui.horizontal(|ui| {
        ui.label(RichText::new(title).size(10.5).color(muted).strong());
        ui.with_layout(Layout::right_to_left(Align::Center), trailing);
    });
    ui.add_space(3.0);
}

fn asset_row(ui: &mut egui::Ui, title: &str, badge: &str, pal: ShelfPalette) -> bool {
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width().max(150.0), 30.0), Sense::click());
    let fill = if resp.hovered() { pal.card_bg.lerp_to_gamma(pal.ink, 0.08) } else { pal.card_bg };
    let clip = rect.intersect(ui.clip_rect());
    let painter = ui.painter().with_clip_rect(clip);
    painter.rect_filled(rect, CornerRadius::same(5), fill);
    painter.rect_stroke(rect, CornerRadius::same(5), Stroke::new(1.0, pal.border), StrokeKind::Inside);

    let badge_galley = painter.layout_no_wrap(badge.to_owned(), FontId::monospace(9.5), pal.muted);
    let badge_x = (rect.right() - 8.0 - badge_galley.size().x).max(rect.left() + 8.0);
    painter.galley(egui::pos2(badge_x, rect.center().y - badge_galley.size().y * 0.5), badge_galley, pal.muted);

    let title_left = rect.left() + 8.0;
    let title_right = (badge_x - 8.0).max(title_left);
    let title_clip = Rect::from_min_max(egui::pos2(title_left, rect.top()), egui::pos2(title_right, rect.bottom())).intersect(clip);
    ui.painter()
        .with_clip_rect(title_clip)
        .text(egui::pos2(title_left, rect.center().y), Align2::LEFT_CENTER, title, FontId::proportional(11.5), pal.ink);
    ui.add_space(3.0);
    resp.clicked()
}

fn tab_pill(ui: &mut egui::Ui, label: &str, active: bool, dark: bool) -> bool {
    let fill = if active {
        if dark { Color32::from_rgb(0x33, 0x42, 0x57) } else { Color32::from_rgb(0xd4, 0xe2, 0xf5) }
    } else if dark {
        Color32::from_rgb(0x26, 0x29, 0x31)
    } else {
        Color32::from_rgb(0xe3, 0xe7, 0xef)
    };
    let fg = if active {
        if dark { Color32::from_rgb(0xf0, 0xf4, 0xfa) } else { Color32::from_rgb(0x16, 0x35, 0x5c) }
    } else if dark {
        Color32::from_rgb(0xb2, 0xb9, 0xc6)
    } else {
        Color32::from_rgb(0x44, 0x4b, 0x57)
    };
    let galley = ui.painter().layout_no_wrap(label.to_owned(), FontId::proportional(11.0), fg);
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(galley.size().x + 14.0, 21.0), Sense::click());
    ui.painter().rect_filled(rect, CornerRadius::same(5), fill);
    ui.painter().galley(
        egui::pos2(rect.center().x - galley.size().x * 0.5, rect.center().y - galley.size().y * 0.5),
        galley,
        fg,
    );
    resp.clicked()
}

fn truncate_label(s: &str, max_chars: usize) -> String {
    let mut out = String::new();
    for (idx, ch) in s.chars().enumerate() {
        if idx >= max_chars {
            out.push('.');
            break;
        }
        out.push(ch);
    }
    out
}

/// Compact header toggle button for the Unified Asset Shelf & Moodboard drawer.
pub fn header_toggle(app: &mut EditorApp, ui: &mut egui::Ui) {
    let dark = crate::appearance::is_dark(app, ui.ctx());
    let active = app.asset_shelf.open;
    let fill = if active {
        if dark { Color32::from_rgb(0x32, 0x41, 0x56) } else { Color32::from_rgb(0xd4, 0xe2, 0xf5) }
    } else if dark {
        Color32::from_rgb(0x25, 0x28, 0x30)
    } else {
        Color32::from_rgb(0xe8, 0xeb, 0xf1)
    };
    let border = if dark { Color32::from_rgb(0x38, 0x3c, 0x48) } else { Color32::from_rgb(0xc8, 0xce, 0xda) };
    let fg = if active {
        if dark { Color32::from_rgb(0xf0, 0xf4, 0xfa) } else { Color32::from_rgb(0x16, 0x35, 0x5c) }
    } else if dark {
        Color32::from_rgb(0xc0, 0xc6, 0xd2)
    } else {
        Color32::from_rgb(0x3c, 0x42, 0x4e)
    };
    let (rect, resp) = ui.allocate_exact_size(vec2(58.0, 22.0), Sense::click());
    let bg = if resp.hovered() && !active { fill.lerp_to_gamma(fg, 0.08) } else { fill };
    ui.painter().rect_filled(rect, CornerRadius::same(6), bg);
    ui.painter().rect_stroke(rect, CornerRadius::same(6), Stroke::new(1.0, border), StrokeKind::Inside);
    ui.painter().text(rect.center(), Align2::CENTER_CENTER, "Assets", FontId::proportional(11.0), fg);
    if resp.on_hover_text("Unified Asset Shelf & Reference Moodboard (Ctrl+Shift+B)").clicked() {
        app.asset_shelf.open = !app.asset_shelf.open;
    }
}

#[cfg(test)]
mod tests {
    use cocut_project::HexColor;
    use egui::{Rect, vec2};

    use super::{AssetShelfState, DrawerDock, parse_palette_hexes, split_body_rect};
    use crate::EditorApp;

    #[test]
    fn parse_palette_hexes_handles_mixed_delimiters_and_rejects_bad_tokens() {
        let cols = parse_palette_hexes("#1E222B, 4A5B73; #C99A5B bad #ZZ0000 #E6DFD3");
        assert_eq!(cols.len(), 4);
        assert_eq!(cols[0], HexColor([0x1e, 0x22, 0x2b]));
        assert_eq!(cols[1], HexColor([0x4a, 0x5b, 0x73]));
        assert_eq!(cols[2], HexColor([0xc9, 0x9a, 0x5b]));
        assert_eq!(cols[3], HexColor([0xe6, 0xdf, 0xd3]));
    }

    #[test]
    fn eyedropper_sample_and_dock_toggle_update_state() {
        let mut st = AssetShelfState::default();
        assert!(!st.open);
        assert_eq!(st.dock, DrawerDock::Right);
        st.eyedropper_armed = true;
        st.sample_color(HexColor([0xd4, 0x9b, 0x4b]), "Nocturne Editorial #4");
        assert!(!st.eyedropper_armed);
        assert_eq!(st.sampled.as_ref().map(|s| s.color.hex()), Some("#D49B4B".to_owned()));
        st.toggle_dock();
        assert_eq!(st.dock, DrawerDock::Bottom);
        st.toggle_dock();
        assert_eq!(st.dock, DrawerDock::Right);
    }

    #[test]
    fn split_body_rect_reserves_clean_drawer_room() {
        let ctx = egui::Context::default();
        let mut app = EditorApp::new(cocut_engine::Session::default(), &ctx);
        let full = Rect::from_min_size(egui::pos2(0.0, 0.0), vec2(1280.0, 720.0));
        let (main, drawer) = split_body_rect(&app, full);
        assert_eq!(main, full);
        assert!(drawer.is_none());

        app.asset_shelf.open = true;
        app.asset_shelf.dock = DrawerDock::Right;
        let (main_r, drawer_r) = split_body_rect(&app, full);
        let dr = drawer_r.expect("right drawer rect");
        assert!((main_r.width() + dr.width() - full.width()).abs() < 0.01);
        assert!(dr.width() >= 250.0 && dr.width() <= 320.0);

        app.asset_shelf.dock = DrawerDock::Bottom;
        let (main_b, drawer_b) = split_body_rect(&app, full);
        let db = drawer_b.expect("bottom drawer rect");
        assert!((main_b.height() + db.height() - full.height()).abs() < 0.01);
        assert!(db.height() >= 180.0 && db.height() <= 240.0);
    }
}
