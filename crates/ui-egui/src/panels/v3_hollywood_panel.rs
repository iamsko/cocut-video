//! CoCut Video Quiet-Luxury Obsidian **4-Tab Pro Hollywood Studio Lab** drawer.
//!
//! Tabs:
//! 1. **Powers & Chain** — All 20 mathematical Hollywood powers grouped by Wave 1
//!    (#1-#10) and Wave 2 (#11-#20), auto-generated JSON Schema controls,
//!    Multi-Power Chain Stack Builder (`hollywood.chain`), 1-click clip attachment
//!    (`hollywood.applyToClip`), and collapsible Advanced JSON / MCP section.
//! 2. **Curves & Audio Link** — Live mini-canvas Bezier/Spring curve preview painted
//!    with `egui::Painter`, interpolation selector pills, live expression input
//!    evaluated via `hollywood.evalExpression`, and audio-stem modulation binding.
//! 3. **Scopes & .cube LUT** — Live painted Waveform, RGB Parade, and BT.709
//!    Vectorscope with skin-tone I-line reticle plus 1-click `.cube` LUT baking.
//! 4. **AI Look Variants** — Goal-weighted 4-look cinema competition via
//!    `hollywood.experimentVariants` with ranked metric cards and 1-click winner apply.
//!
//! Zero emojis as UI icons, zero neon glows, zero `tl!()` calls.

use cocut_hollywood::HollywoodPowerSpec;
use cocut_hollywood::keyframe_graph::{eval_bezier_ease, eval_spring_progress};
use egui::{Color32, CornerRadius, Rect, ScrollArea, Shape, Stroke, StrokeKind, pos2, vec2};
use serde_json::{Map, Value, json};

use crate::EditorApp;
use crate::panels::v1_workspace::{TactileUiEvent, with_state};
use crate::v1_theme::{self, V1Palette};

/// Active tab inside the 4-Tab Pro Hollywood Studio Lab drawer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum StudioTab {
    PowersAndChain,
    CurvesAndAudio,
    ScopesAndLut,
    LookVariants,
}

/// Interactive interpolation preset inside Tab 2 (`Curves & Audio Link`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CurvePreset {
    Linear,
    Hold,
    EaseIn,
    EaseOut,
    EaseInOut,
    Bezier,
    Spring,
}

impl CurvePreset {
    const ALL: [Self; 7] = [
        Self::Linear,
        Self::Hold,
        Self::EaseIn,
        Self::EaseOut,
        Self::EaseInOut,
        Self::Bezier,
        Self::Spring,
    ];

    fn label(self) -> &'static str {
        match self {
            Self::Linear => "Linear",
            Self::Hold => "Hold",
            Self::EaseIn => "Ease In",
            Self::EaseOut => "Ease Out",
            Self::EaseInOut => "Ease I/O",
            Self::Bezier => "Bezier",
            Self::Spring => "Spring",
        }
    }
}

/// Cached broadcast scope payload from `hollywood.scopes`.
#[derive(Clone, Debug, Default)]
struct CachedScopesUi {
    waveform_bins: Vec<u32>,
    parade_r: Vec<u32>,
    parade_g: Vec<u32>,
    parade_b: Vec<u32>,
    vectorscope_grid: Vec<u32>,
    vectorscope_size: usize,
    skin_line_alignment_pct: f32,
    highlight_clip_pct: f32,
    shadow_crush_pct: f32,
    gamut_clip_pct: f32,
    dynamic_range_stops: f32,
    avg_luma: f32,
    contrast_rms: f32,
}

/// One ranked cinema look card returned by `hollywood.experimentVariants`.
#[derive(Clone, Debug)]
struct LookVariantUi {
    rank: usize,
    name: String,
    tag: String,
    score: f32,
    skin_line_pct: f32,
    dr_stops: f32,
    clip_pct: f32,
    contrast_rms: f32,
    steps: Vec<ChainStepUi>,
}

/// One step inside the interactive Multi-Power Chain Stack Builder.
#[derive(Clone, Debug)]
struct ChainStepUi {
    id: String,
    name: String,
    params: Value,
    bypassed: bool,
}

/// Persistent UI state for the 4-Tab Pro Hollywood Studio Lab drawer.
#[derive(Clone, Debug)]
struct HollywoodPanelState {
    open: bool,
    tab: StudioTab,
    filter: String,
    selected_id: String,
    params_map: Map<String, Value>,
    raw_params: String,
    chain: Vec<ChainStepUi>,
    // Tab 2: Curves & Audio Link
    curve_preset: CurvePreset,
    bezier_x1: f64,
    bezier_y1: f64,
    bezier_x2: f64,
    bezier_y2: f64,
    spring_stiffness: f64,
    spring_damping: f64,
    spring_mass: f64,
    expr_input: String,
    expr_time: f64,
    expr_result: String,
    expr_ok: bool,
    audio_stem: String,
    audio_gain: f64,
    audio_bias: f64,
    audio_attack: f64,
    // Tab 3: Scopes & .cube LUT
    scopes: Option<CachedScopesUi>,
    lut_size: usize,
    lut_title: String,
    lut_cube_text: String,
    lut_entry_count: usize,
    // Tab 4: AI Look Variants
    variant_goal: String,
    variants: Vec<LookVariantUi>,
    // Status footer
    last_status: String,
    last_ok: bool,
}

impl Default for HollywoodPanelState {
    fn default() -> Self {
        let mut params_map = Map::new();
        if let Some(spec) = cocut_hollywood::power_spec("depth_relight") {
            params_map = default_params_map(&spec);
        } else {
            params_map.insert("key_intensity".to_owned(), json!(0.7));
            params_map.insert("rim_intensity".to_owned(), json!(0.35));
        }
        let raw_params = serde_json::to_string_pretty(&Value::Object(params_map.clone()))
            .unwrap_or_else(|_| "{}".to_owned());
        Self {
            open: false,
            tab: StudioTab::PowersAndChain,
            filter: String::new(),
            selected_id: "depth_relight".to_owned(),
            params_map,
            raw_params,
            chain: Vec::new(),
            curve_preset: CurvePreset::Bezier,
            bezier_x1: 0.25,
            bezier_y1: 0.1,
            bezier_x2: 0.25,
            bezier_y2: 1.0,
            spring_stiffness: 180.0,
            spring_damping: 14.0,
            spring_mass: 1.0,
            expr_input: "0.5 + 0.35 * sin(t * tau) + bass * 0.2".to_owned(),
            expr_time: 0.25,
            expr_result: "Press Eval to compute".to_owned(),
            expr_ok: true,
            audio_stem: "bass".to_owned(),
            audio_gain: 0.65,
            audio_bias: 0.15,
            audio_attack: 0.35,
            scopes: None,
            lut_size: 9,
            lut_title: "CoCut Studio Look".to_owned(),
            lut_cube_text: String::new(),
            lut_entry_count: 0,
            variant_goal: "warm golden".to_owned(),
            variants: Vec::new(),
            last_status: "Select a power, curve, scope, or look variant.".to_owned(),
            last_ok: true,
        }
    }
}

fn state_id() -> egui::Id {
    egui::Id::unique("cocut.v3.hollywoodLab")
}

fn load_panel_state(ctx: &egui::Context) -> HollywoodPanelState {
    ctx.data(|d| d.get_temp(state_id())).unwrap_or_default()
}

fn save_panel_state(ctx: &egui::Context, state: HollywoodPanelState) {
    ctx.data_mut(|d| d.insert_temp(state_id(), state));
}

/// Returns whether the Hollywood Powers Lab drawer is currently open.
pub fn is_open(ctx: &egui::Context) -> bool {
    load_panel_state(ctx).open
}

/// Explicitly sets the open state of the Hollywood Powers Lab drawer.
pub fn set_open(ctx: &egui::Context, open: bool) {
    let mut st = load_panel_state(ctx);
    st.open = open;
    save_panel_state(ctx, st);
}

/// Toggles the Hollywood Powers Lab drawer open or closed.
pub fn toggle(ctx: &egui::Context) {
    let mut st = load_panel_state(ctx);
    st.open = !st.open;
    save_panel_state(ctx, st);
}

/// Formats the ready-to-paste MCP 5.0 command JSON string for a given power id & raw params.
pub fn format_mcp_command(power_id: &str, raw_params: &str) -> String {
    let parsed: Value = serde_json::from_str(raw_params).unwrap_or_else(|_| json!({}));
    let payload = match power_id {
        "stem_energy" => json!({
            "command": "hollywood.stems",
            "params": parsed,
        }),
        "dialogue_rescue" => json!({
            "command": "hollywood.dialogueRescue",
            "params": parsed,
        }),
        "ai_cinematographer" => json!({
            "command": "hollywood.cinematographer",
            "params": parsed,
        }),
        _ => json!({
            "command": "hollywood.execute",
            "params": {
                "id": power_id,
                "params": parsed,
            }
        }),
    };
    serde_json::to_string_pretty(&payload).unwrap_or_else(|_| "{}".to_owned())
}

fn matches_filter(spec: &HollywoodPowerSpec, filter_lc: &str) -> bool {
    if filter_lc.is_empty() {
        return true;
    }
    spec.id.to_ascii_lowercase().contains(filter_lc)
        || spec.name.to_ascii_lowercase().contains(filter_lc)
        || spec.category.to_ascii_lowercase().contains(filter_lc)
        || spec.summary.to_ascii_lowercase().contains(filter_lc)
        || spec.pro_equivalent.to_ascii_lowercase().contains(filter_lc)
}

fn default_params_map(spec: &HollywoodPowerSpec) -> Map<String, Value> {
    let mut map = Map::new();
    if let Some(props) = spec.params_schema.get("properties").and_then(Value::as_object) {
        for (k, v) in props {
            if let Some(def) = v.get("default") {
                map.insert(k.clone(), def.clone());
            } else if let Some(ty) = v.get("type").and_then(Value::as_str) {
                match ty {
                    "boolean" => {
                        map.insert(k.clone(), Value::Bool(false));
                    }
                    "integer" => {
                        let min_i = v.get("minimum").and_then(Value::as_i64).unwrap_or(0);
                        map.insert(k.clone(), json!(min_i));
                    }
                    "number" => {
                        let min_f = v.get("minimum").and_then(Value::as_f64).unwrap_or(0.0);
                        map.insert(k.clone(), json!(min_f));
                    }
                    "string" => {
                        if let Some(first) = v
                            .get("enum")
                            .and_then(Value::as_array)
                            .and_then(|arr| arr.first())
                            .and_then(Value::as_str)
                        {
                            map.insert(k.clone(), json!(first));
                        } else {
                            map.insert(k.clone(), json!(""));
                        }
                    }
                    _ => {}
                }
            }
        }
    }
    map
}

fn humanize_key(key: &str) -> String {
    let mut out = String::with_capacity(key.len() + 4);
    let mut cap_next = true;
    for ch in key.chars() {
        if ch == '_' || ch == '-' {
            out.push(' ');
            cap_next = true;
        } else if cap_next {
            for uc in ch.to_uppercase() {
                out.push(uc);
            }
            cap_next = false;
        } else {
            out.push(ch);
        }
    }
    out
}

fn sync_raw_from_map(st: &mut HollywoodPanelState) {
    st.raw_params = serde_json::to_string_pretty(&Value::Object(st.params_map.clone()))
        .unwrap_or_else(|_| "{}".to_owned());
}

fn chain_steps_to_json(chain: &[ChainStepUi]) -> Value {
    let items: Vec<Value> = chain
        .iter()
        .map(|step| {
            json!({
                "id": step.id,
                "params": step.params,
                "bypassed": step.bypassed,
            })
        })
        .collect();
    Value::Array(items)
}

fn sample_curve_value(st: &HollywoodPanelState, u: f64) -> f64 {
    let uc = u.clamp(0.0, 1.0);
    match st.curve_preset {
        CurvePreset::Linear => uc,
        CurvePreset::Hold => {
            if uc < 1.0 {
                0.0
            } else {
                1.0
            }
        }
        CurvePreset::EaseIn => eval_bezier_ease(uc, 0.42, 0.0, 1.0, 1.0),
        CurvePreset::EaseOut => eval_bezier_ease(uc, 0.0, 0.0, 0.58, 1.0),
        CurvePreset::EaseInOut => eval_bezier_ease(uc, 0.42, 0.0, 0.58, 1.0),
        CurvePreset::Bezier => eval_bezier_ease(uc, st.bezier_x1, st.bezier_y1, st.bezier_x2, st.bezier_y2),
        CurvePreset::Spring => eval_spring_progress(uc, st.spring_stiffness, st.spring_damping, st.spring_mass),
    }
}

fn u32_vec_from_json(v: Option<&Value>) -> Vec<u32> {
    v.and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .map(|item| item.as_u64().unwrap_or(0).min(u32::MAX as u64) as u32)
                .collect()
        })
        .unwrap_or_default()
}

fn parse_scopes_json(val: &Value) -> CachedScopesUi {
    CachedScopesUi {
        waveform_bins: u32_vec_from_json(val.get("waveform_bins")),
        parade_r: u32_vec_from_json(val.get("parade_r")),
        parade_g: u32_vec_from_json(val.get("parade_g")),
        parade_b: u32_vec_from_json(val.get("parade_b")),
        vectorscope_grid: u32_vec_from_json(val.get("vectorscope_grid")),
        vectorscope_size: val.get("vectorscope_size").and_then(Value::as_u64).unwrap_or(64) as usize,
        skin_line_alignment_pct: val.get("skin_line_alignment_pct").and_then(Value::as_f64).unwrap_or(0.0) as f32,
        highlight_clip_pct: val.get("highlight_clip_pct").and_then(Value::as_f64).unwrap_or(0.0) as f32,
        shadow_crush_pct: val.get("shadow_crush_pct").and_then(Value::as_f64).unwrap_or(0.0) as f32,
        gamut_clip_pct: val.get("gamut_clip_pct").and_then(Value::as_f64).unwrap_or(0.0) as f32,
        dynamic_range_stops: val.get("dynamic_range_stops").and_then(Value::as_f64).unwrap_or(0.0) as f32,
        avg_luma: val.get("avg_luma").and_then(Value::as_f64).unwrap_or(0.0) as f32,
        contrast_rms: val.get("contrast_rms").and_then(Value::as_f64).unwrap_or(0.0) as f32,
    }
}

fn parse_variants_json(val: &Value) -> Vec<LookVariantUi> {
    let Some(arr) = val.get("variants").and_then(Value::as_array) else {
        return Vec::new();
    };
    let mut out = Vec::with_capacity(arr.len());
    for (idx, item) in arr.iter().enumerate() {
        let metrics = item.get("metrics").unwrap_or(item);
        let hl = metrics.get("highlight_clip_pct").and_then(Value::as_f64).unwrap_or(0.0) as f32;
        let sh = metrics.get("shadow_crush_pct").and_then(Value::as_f64).unwrap_or(0.0) as f32;
        let gm = metrics.get("gamut_clip_pct").and_then(Value::as_f64).unwrap_or(0.0) as f32;
        let steps = item
            .get("steps")
            .and_then(Value::as_array)
            .map(|s_arr| {
                s_arr
                    .iter()
                    .filter_map(|step_v| {
                        let id = step_v.get("id").and_then(Value::as_str)?;
                        let name = cocut_hollywood::power_spec(id)
                            .map(|sp| sp.name.to_owned())
                            .unwrap_or_else(|| humanize_key(id));
                        Some(ChainStepUi {
                            id: id.to_owned(),
                            name,
                            params: step_v.get("params").cloned().unwrap_or_else(|| json!({})),
                            bypassed: step_v.get("bypassed").and_then(Value::as_bool).unwrap_or(false),
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();
        out.push(LookVariantUi {
            rank: item.get("rank").and_then(Value::as_u64).unwrap_or((idx + 1) as u64) as usize,
            name: item.get("name").and_then(Value::as_str).unwrap_or("Look").to_owned(),
            tag: item.get("tag").and_then(Value::as_str).unwrap_or("").to_owned(),
            score: item.get("score").and_then(Value::as_f64).unwrap_or(0.0) as f32,
            skin_line_pct: metrics.get("skin_line_alignment_pct").and_then(Value::as_f64).unwrap_or(0.0) as f32,
            dr_stops: metrics.get("dynamic_range_stops").and_then(Value::as_f64).unwrap_or(0.0) as f32,
            clip_pct: hl + sh + gm,
            contrast_rms: metrics.get("contrast_rms").and_then(Value::as_f64).unwrap_or(0.0) as f32,
            steps,
        });
    }
    out
}

/// Renders the anchored Quiet-Luxury Obsidian 4-Tab Pro Hollywood Studio Lab drawer when open.
pub fn show_drawer(app: &mut EditorApp, ctx: &egui::Context) {
    let mut st = load_panel_state(ctx);
    if !st.open {
        return;
    }
    if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
        st.open = false;
        save_panel_state(ctx, st);
        return;
    }

    let pal = V1Palette::of_ctx(ctx);
    let powers = cocut_hollywood::catalog();
    let max_h = (ctx.content_rect().height() - v1_theme::HEADER_HEIGHT - 36.0).clamp(360.0, 760.0);

    egui::Area::new(egui::Id::unique("cocut.v3.hollywoodLab.drawer"))
        .anchor(egui::Align2::RIGHT_TOP, vec2(-12.0, v1_theme::HEADER_HEIGHT + 8.0))
        .order(egui::Order::Foreground)
        .show(ctx, |ui| {
            ui.set_width(408.0);
            v1_theme::drawer_frame(pal).inner_margin(egui::Margin::same(12)).show(ui, |ui| {
                draw_header(ui, &mut st, powers.len(), pal);
                ui.add_space(6.0);
                draw_tab_bar(ui, &mut st, pal);
                ui.add_space(8.0);

                let content_h = (max_h - 108.0).clamp(240.0, 620.0);
                match st.tab {
                    StudioTab::PowersAndChain => {
                        draw_powers_and_chain_tab(app, ui, &mut st, &powers, content_h, pal);
                    }
                    StudioTab::CurvesAndAudio => {
                        ScrollArea::vertical()
                            .id_salt("cocut.v3.hollywoodLab.curvesScroll")
                            .max_height(content_h)
                            .auto_shrink([false, true])
                            .show(ui, |ui| {
                                draw_curves_and_audio_tab(app, ui, &mut st, pal);
                            });
                    }
                    StudioTab::ScopesAndLut => {
                        ScrollArea::vertical()
                            .id_salt("cocut.v3.hollywoodLab.scopesScroll")
                            .max_height(content_h)
                            .auto_shrink([false, true])
                            .show(ui, |ui| {
                                draw_scopes_and_lut_tab(app, ui, &mut st, pal);
                            });
                    }
                    StudioTab::LookVariants => {
                        ScrollArea::vertical()
                            .id_salt("cocut.v3.hollywoodLab.variantsScroll")
                            .max_height(content_h)
                            .auto_shrink([false, true])
                            .show(ui, |ui| {
                                draw_look_variants_tab(app, ui, &mut st, pal);
                            });
                    }
                }

                ui.add_space(6.0);
                let dot_color = if st.last_ok { pal.emerald } else { pal.amber };
                ui.horizontal(|ui| {
                    let (r, _) = ui.allocate_exact_size(vec2(8.0, 8.0), egui::Sense::hover());
                    v1_theme::draw_status_dot(ui.painter(), r.center(), 3.0, dot_color);
                    ui.label(egui::RichText::new(&st.last_status).size(10.5).color(pal.text_muted));
                });
            });
        });

    save_panel_state(ctx, st);
}

fn draw_header(ui: &mut egui::Ui, st: &mut HollywoodPanelState, count: usize, pal: V1Palette) {
    ui.horizontal(|ui| {
        ui.label(
            egui::RichText::new("Hollywood Studio Lab")
                .font(v1_theme::semibold_font(ui, 13.0))
                .color(pal.text_primary),
        );
        v1_theme::badge_chip(ui, &format!("{count} powers"), pal.accent, pal.bg_canvas);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if v1_theme::pill_button(ui, "Close", false, pal).clicked() {
                st.open = false;
                with_state(ui.ctx(), |w| w.emit(TactileUiEvent::SoftClick));
            }
        });
    });
}

fn draw_tab_bar(ui: &mut egui::Ui, st: &mut HollywoodPanelState, pal: V1Palette) {
    let tabs = [
        (StudioTab::PowersAndChain, "Powers & Chain"),
        (StudioTab::CurvesAndAudio, "Curves & Audio"),
        (StudioTab::ScopesAndLut, "Scopes & LUT"),
        (StudioTab::LookVariants, "AI Variants"),
    ];
    egui::Frame::NONE
        .fill(pal.bg_canvas)
        .stroke(v1_theme::hairline(pal.border_subtle))
        .corner_radius(CornerRadius::same(7))
        .inner_margin(egui::Margin::same(3))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 3.0;
                for (tab, label) in tabs {
                    let active = st.tab == tab;
                    if v1_theme::pill_button(ui, label, active, pal).clicked() {
                        st.tab = tab;
                        with_state(ui.ctx(), |w| w.emit(TactileUiEvent::SoftClick));
                    }
                }
            });
        });
}

fn draw_powers_and_chain_tab(
    app: &mut EditorApp,
    ui: &mut egui::Ui,
    st: &mut HollywoodPanelState,
    powers: &[HollywoodPowerSpec],
    content_h: f32,
    pal: V1Palette,
) {
    draw_search_box(ui, st, pal);
    ui.add_space(6.0);

    let list_h = (content_h * 0.34).clamp(115.0, 210.0);
    draw_power_list(ui, st, powers, list_h, pal);

    ui.add_space(6.0);
    ui.separator();
    ui.add_space(6.0);

    let body_h = (content_h * 0.56).clamp(150.0, 400.0);
    ScrollArea::vertical()
        .id_salt("cocut.v3.hollywoodLab.inspectorScroll")
        .max_height(body_h)
        .auto_shrink([false, true])
        .show(ui, |ui| {
            draw_inspector(app, ui, st, powers, pal);
            ui.add_space(8.0);
            ui.separator();
            ui.add_space(6.0);
            draw_chain_builder(app, ui, st, pal);
        });
}

fn draw_search_box(ui: &mut egui::Ui, st: &mut HollywoodPanelState, pal: V1Palette) {
    egui::Frame::NONE
        .fill(pal.bg_canvas)
        .stroke(v1_theme::hairline(pal.border_subtle))
        .corner_radius(CornerRadius::same(6))
        .inner_margin(egui::Margin::symmetric(8, 5))
        .show(ui, |ui| {
            ui.add(
                egui::TextEdit::singleline(&mut st.filter)
                    .id(egui::Id::unique("cocut.v3.hollywoodLab.search"))
                    .frame(egui::Frame::NONE)
                    .desired_width(f32::INFINITY)
                    .hint_text("Search 20 powers, category, or pro tool..."),
            );
        });
}

fn draw_power_list(
    ui: &mut egui::Ui,
    st: &mut HollywoodPanelState,
    powers: &[HollywoodPowerSpec],
    max_height: f32,
    pal: V1Palette,
) {
    let filter_lc = st.filter.trim().to_ascii_lowercase();
    let wave1: Vec<&HollywoodPowerSpec> = powers
        .iter()
        .filter(|p| p.number <= 10 && matches_filter(p, &filter_lc))
        .collect();
    let wave2: Vec<&HollywoodPowerSpec> = powers
        .iter()
        .filter(|p| p.number > 10 && matches_filter(p, &filter_lc))
        .collect();

    ScrollArea::vertical()
        .id_salt("cocut.v3.hollywoodLab.scroll")
        .max_height(max_height)
        .auto_shrink([false, false])
        .show(ui, |ui| {
            if wave1.is_empty() && wave2.is_empty() {
                ui.label(
                    egui::RichText::new("No Hollywood powers match that filter.")
                        .size(11.5)
                        .color(pal.text_muted),
                );
                return;
            }
            if !wave1.is_empty() {
                v1_theme::section_heading(ui, "Wave 1 · Core Cinema & AI (1-10)", pal);
                for spec in wave1 {
                    draw_power_row(ui, st, spec, pal);
                }
                ui.add_space(6.0);
            }
            if !wave2.is_empty() {
                v1_theme::section_heading(ui, "Wave 2 · VFX, Color & Restoration (11-20)", pal);
                for spec in wave2 {
                    draw_power_row(ui, st, spec, pal);
                }
            }
        });
}

fn draw_power_row(
    ui: &mut egui::Ui,
    st: &mut HollywoodPanelState,
    spec: &HollywoodPowerSpec,
    pal: V1Palette,
) {
    let active = st.selected_id == spec.id;
    let _resp = v1_theme::card_surface(pal, active, false)
        .inner_margin(egui::Margin::symmetric(8, 5))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(
                    egui::RichText::new(format!("#{:02}", spec.number))
                        .monospace()
                        .size(10.5)
                        .color(if active { pal.accent } else { pal.text_dim }),
                );
                ui.vertical(|ui| {
                    ui.label(
                        egui::RichText::new(spec.name)
                            .font(v1_theme::semibold_font(ui, 11.5))
                            .color(pal.text_primary),
                    );
                    ui.label(egui::RichText::new(spec.category).size(10.0).color(pal.text_muted));
                });
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if v1_theme::pill_button(ui, if active { "Selected" } else { "Config" }, active, pal).clicked() {
                        st.selected_id = spec.id.to_owned();
                        st.params_map = default_params_map(spec);
                        sync_raw_from_map(st);
                        st.last_status = format!("Configured {} ({})", spec.name, spec.id);
                        st.last_ok = true;
                        with_state(ui.ctx(), |w| w.emit(TactileUiEvent::SoftClick));
                    }
                });
            });
        });
    ui.add_space(4.0);
}

fn draw_schema_controls(
    ui: &mut egui::Ui,
    st: &mut HollywoodPanelState,
    spec: &HollywoodPowerSpec,
    pal: V1Palette,
) {
    let Some(props) = spec.params_schema.get("properties").and_then(Value::as_object) else {
        ui.label(egui::RichText::new("No configurable parameters.").size(10.5).color(pal.text_dim));
        return;
    };

    let mut keys: Vec<&String> = props.keys().collect();
    keys.sort();
    let mut changed = false;

    for key in keys {
        let Some(schema) = props.get(key) else {
            continue;
        };
        let label = humanize_key(key);
        let ty = schema.get("type").and_then(Value::as_str).unwrap_or("string");

        match ty {
            "boolean" => {
                let mut cur = st
                    .params_map
                    .get(key)
                    .and_then(Value::as_bool)
                    .or_else(|| schema.get("default").and_then(Value::as_bool))
                    .unwrap_or(false);
                if ui.checkbox(&mut cur, egui::RichText::new(&label).size(11.0).color(pal.text_primary)).changed() {
                    st.params_map.insert(key.clone(), Value::Bool(cur));
                    changed = true;
                }
            }
            "integer" => {
                if let Some(opts) = schema.get("enum").and_then(Value::as_array) {
                    let cur_i = st
                        .params_map
                        .get(key)
                        .and_then(Value::as_i64)
                        .or_else(|| schema.get("default").and_then(Value::as_i64))
                        .unwrap_or(0);
                    ui.label(egui::RichText::new(&label).size(10.5).color(pal.text_dim));
                    ui.horizontal_wrapped(|ui| {
                        for opt in opts {
                            if let Some(val_i) = opt.as_i64() {
                                let text = val_i.to_string();
                                if v1_theme::pill_button(ui, &text, val_i == cur_i, pal).clicked() {
                                    st.params_map.insert(key.clone(), json!(val_i));
                                    changed = true;
                                }
                            }
                        }
                    });
                } else {
                    let min_i = schema.get("minimum").and_then(Value::as_i64).unwrap_or(0);
                    let max_i = schema.get("maximum").and_then(Value::as_i64).unwrap_or(100).max(min_i);
                    let mut cur_i = st
                        .params_map
                        .get(key)
                        .and_then(Value::as_i64)
                        .or_else(|| schema.get("default").and_then(Value::as_i64))
                        .unwrap_or(min_i)
                        .clamp(min_i, max_i);
                    ui.horizontal(|ui| {
                        ui.label(egui::RichText::new(&label).size(10.5).color(pal.text_dim));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.add(egui::Slider::new(&mut cur_i, min_i..=max_i)).changed() {
                                st.params_map.insert(key.clone(), json!(cur_i));
                                changed = true;
                            }
                        });
                    });
                }
            }
            "number" => {
                let min_f = schema.get("minimum").and_then(Value::as_f64).unwrap_or(0.0);
                let max_f = schema.get("maximum").and_then(Value::as_f64).unwrap_or(2.0).max(min_f);
                let mut cur_f = st
                    .params_map
                    .get(key)
                    .and_then(Value::as_f64)
                    .or_else(|| schema.get("default").and_then(Value::as_f64))
                    .unwrap_or(min_f)
                    .clamp(min_f, max_f);
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new(&label).size(10.5).color(pal.text_dim));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.add(egui::Slider::new(&mut cur_f, min_f..=max_f).fixed_decimals(2)).changed() {
                            let rounded = (cur_f * 1000.0).round() / 1000.0;
                            st.params_map.insert(key.clone(), json!(rounded));
                            changed = true;
                        }
                    });
                });
            }
            "string" => {
                if let Some(opts) = schema.get("enum").and_then(Value::as_array) {
                    let cur_s = st
                        .params_map
                        .get(key)
                        .and_then(Value::as_str)
                        .or_else(|| schema.get("default").and_then(Value::as_str))
                        .unwrap_or("")
                        .to_owned();
                    ui.label(egui::RichText::new(&label).size(10.5).color(pal.text_dim));
                    ui.horizontal_wrapped(|ui| {
                        for opt in opts {
                            if let Some(val_s) = opt.as_str() {
                                let opt_label = humanize_key(val_s);
                                if v1_theme::pill_button(ui, &opt_label, val_s == cur_s.as_str(), pal).clicked() {
                                    st.params_map.insert(key.clone(), json!(val_s));
                                    changed = true;
                                }
                            }
                        }
                    });
                } else {
                    let mut cur_s = st
                        .params_map
                        .get(key)
                        .and_then(Value::as_str)
                        .or_else(|| schema.get("default").and_then(Value::as_str))
                        .unwrap_or("")
                        .to_owned();
                    ui.label(egui::RichText::new(&label).size(10.5).color(pal.text_dim));
                    egui::Frame::NONE
                        .fill(pal.bg_canvas)
                        .stroke(v1_theme::hairline(pal.border_subtle))
                        .corner_radius(CornerRadius::same(5))
                        .inner_margin(egui::Margin::symmetric(6, 3))
                        .show(ui, |ui| {
                            if ui
                                .add(
                                    egui::TextEdit::singleline(&mut cur_s)
                                        .frame(egui::Frame::NONE)
                                        .desired_width(f32::INFINITY),
                                )
                                .changed()
                            {
                                st.params_map.insert(key.clone(), json!(cur_s));
                                changed = true;
                            }
                        });
                }
            }
            _ => {}
        }
        ui.add_space(3.0);
    }

    if changed {
        sync_raw_from_map(st);
    }
}

fn draw_inspector(
    app: &mut EditorApp,
    ui: &mut egui::Ui,
    st: &mut HollywoodPanelState,
    powers: &[HollywoodPowerSpec],
    pal: V1Palette,
) {
    let selected = powers.iter().find(|p| p.id == st.selected_id).or_else(|| powers.first());
    let Some(spec) = selected else {
        return;
    };

    ui.horizontal(|ui| {
        ui.label(
            egui::RichText::new(format!("#{:02} {}", spec.number, spec.name))
                .font(v1_theme::semibold_font(ui, 12.0))
                .color(pal.text_primary),
        );
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.label(egui::RichText::new(spec.pro_equivalent).size(10.0).color(pal.text_dim));
        });
    });
    ui.label(egui::RichText::new(spec.summary).size(10.5).color(pal.text_muted));
    ui.add_space(6.0);

    draw_schema_controls(ui, st, spec, pal);

    ui.add_space(6.0);
    ui.horizontal_wrapped(|ui| {
        if v1_theme::cobalt_button(ui, "Apply / Preview", pal).clicked() {
            execute_preview(app, st, ui.ctx(), spec.id);
        }
        if v1_theme::pill_button(ui, "Add to Selected Clip", false, pal).clicked() {
            apply_to_selected_clip(app, st, ui.ctx(), spec.id);
        }
        if v1_theme::pill_button(ui, "+ Add to Chain", false, pal).clicked() {
            st.chain.push(ChainStepUi {
                id: spec.id.to_owned(),
                name: spec.name.to_owned(),
                params: Value::Object(st.params_map.clone()),
                bypassed: false,
            });
            st.last_ok = true;
            st.last_status = format!("Added `{}` to chain ({} steps)", spec.id, st.chain.len());
            with_state(ui.ctx(), |w| w.emit(TactileUiEvent::SoftClick));
        }
    });

    ui.add_space(6.0);
    egui::CollapsingHeader::new(
        egui::RichText::new("Advanced JSON / MCP")
            .size(10.5)
            .color(pal.text_dim),
    )
    .id_salt("cocut.v3.hollywoodLab.advanced")
    .default_open(false)
    .show(ui, |ui| {
        egui::Frame::NONE
            .fill(pal.bg_canvas)
            .stroke(v1_theme::hairline(pal.border_subtle))
            .corner_radius(CornerRadius::same(6))
            .inner_margin(egui::Margin::same(6))
            .show(ui, |ui| {
                ui.add(
                    egui::TextEdit::multiline(&mut st.raw_params)
                        .id(egui::Id::unique("cocut.v3.hollywoodLab.params"))
                        .code_editor()
                        .frame(egui::Frame::NONE)
                        .desired_rows(4)
                        .desired_width(f32::INFINITY),
                );
            });
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            if v1_theme::pill_button(ui, "Sync JSON", false, pal).clicked() {
                match serde_json::from_str::<Value>(&st.raw_params) {
                    Ok(Value::Object(map)) => {
                        st.params_map = map;
                        st.last_ok = true;
                        st.last_status = "Synced interactive controls from JSON.".to_owned();
                    }
                    Ok(_) => {
                        st.last_ok = false;
                        st.last_status = "Params JSON must be a JSON object.".to_owned();
                    }
                    Err(e) => {
                        st.last_ok = false;
                        st.last_status = format!("Invalid JSON: {e}");
                    }
                }
            }
            if v1_theme::pill_button(ui, "Copy MCP Command", false, pal).clicked() {
                let cmd = format_mcp_command(spec.id, &st.raw_params);
                ui.ctx().copy_text(cmd);
                st.last_status = format!("Copied MCP 5.0 command for `{}`", spec.id);
                st.last_ok = true;
                app.status(st.last_status.clone());
                with_state(ui.ctx(), |w| w.emit(TactileUiEvent::SoftClick));
            }
        });
    });
}

fn draw_chain_builder(
    app: &mut EditorApp,
    ui: &mut egui::Ui,
    st: &mut HollywoodPanelState,
    pal: V1Palette,
) {
    ui.horizontal(|ui| {
        v1_theme::section_heading(ui, "Multi-Power Chain Stack", pal);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            v1_theme::badge_chip(ui, &format!("{} steps", st.chain.len()), pal.text_muted, pal.bg_canvas);
        });
    });

    if st.chain.is_empty() {
        ui.label(
            egui::RichText::new("Use `+ Add to Chain` above to stack powers with shared depth cache.")
                .size(10.5)
                .color(pal.text_dim),
        );
        return;
    }

    let mut swap_pair: Option<(usize, usize)> = None;
    let mut remove_idx: Option<usize> = None;
    let chain_len = st.chain.len();

    for (idx, step) in st.chain.iter_mut().enumerate() {
        v1_theme::card_surface(pal, !step.bypassed, false)
            .inner_margin(egui::Margin::symmetric(8, 4))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        egui::RichText::new(format!("{:02}", idx + 1))
                            .monospace()
                            .size(10.0)
                            .color(if step.bypassed { pal.text_dim } else { pal.accent }),
                    );
                    let title_color = if step.bypassed { pal.text_dim } else { pal.text_primary };
                    ui.label(egui::RichText::new(&step.name).size(10.5).color(title_color));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if v1_theme::pill_button(ui, "x", false, pal).clicked() {
                            remove_idx = Some(idx);
                        }
                        if idx + 1 < chain_len && v1_theme::pill_button(ui, "v", false, pal).clicked() {
                            swap_pair = Some((idx, idx + 1));
                        }
                        if idx > 0 && v1_theme::pill_button(ui, "^", false, pal).clicked() {
                            swap_pair = Some((idx - 1, idx));
                        }
                        let bypass_label = if step.bypassed { "Off" } else { "On" };
                        if v1_theme::pill_button(ui, bypass_label, !step.bypassed, pal).clicked() {
                            step.bypassed = !step.bypassed;
                        }
                    });
                });
            });
        ui.add_space(3.0);
    }

    if let Some((a, b)) = swap_pair {
        st.chain.swap(a, b);
    }
    if let Some(idx) = remove_idx
        && idx < st.chain.len()
    {
        st.chain.remove(idx);
    }

    ui.add_space(4.0);
    ui.horizontal(|ui| {
        if v1_theme::cobalt_button(ui, "Run Chain", pal).clicked() {
            execute_chain_preview(app, st, ui.ctx());
        }
        if v1_theme::pill_button(ui, "Clear", false, pal).clicked() {
            st.chain.clear();
            st.last_ok = true;
            st.last_status = "Cleared Hollywood power chain.".to_owned();
        }
    });
}

// ---------------------------------------------------------------------------
// Tab 2: Curves & Audio Link
// ---------------------------------------------------------------------------

fn draw_curves_and_audio_tab(
    app: &mut EditorApp,
    ui: &mut egui::Ui,
    st: &mut HollywoodPanelState,
    pal: V1Palette,
) {
    v1_theme::section_heading(ui, "Interpolation Curve", pal);
    ui.horizontal_wrapped(|ui| {
        for preset in CurvePreset::ALL {
            if v1_theme::pill_button(ui, preset.label(), st.curve_preset == preset, pal).clicked() {
                st.curve_preset = preset;
                with_state(ui.ctx(), |w| w.emit(TactileUiEvent::SoftClick));
            }
        }
    });

    ui.add_space(6.0);
    draw_curve_canvas(ui, st, pal);
    ui.add_space(6.0);

    match st.curve_preset {
        CurvePreset::Bezier => {
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new("X1").size(10.0).color(pal.text_dim));
                ui.add(egui::Slider::new(&mut st.bezier_x1, 0.0..=1.0).fixed_decimals(2));
                ui.label(egui::RichText::new("Y1").size(10.0).color(pal.text_dim));
                ui.add(egui::Slider::new(&mut st.bezier_y1, -0.4..=1.4).fixed_decimals(2));
            });
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new("X2").size(10.0).color(pal.text_dim));
                ui.add(egui::Slider::new(&mut st.bezier_x2, 0.0..=1.0).fixed_decimals(2));
                ui.label(egui::RichText::new("Y2").size(10.0).color(pal.text_dim));
                ui.add(egui::Slider::new(&mut st.bezier_y2, -0.4..=1.4).fixed_decimals(2));
            });
        }
        CurvePreset::Spring => {
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new("Stiffness").size(10.5).color(pal.text_dim));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.add(egui::Slider::new(&mut st.spring_stiffness, 20.0..=500.0).fixed_decimals(0));
                });
            });
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new("Damping").size(10.5).color(pal.text_dim));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.add(egui::Slider::new(&mut st.spring_damping, 1.0..=60.0).fixed_decimals(1));
                });
            });
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new("Mass").size(10.5).color(pal.text_dim));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.add(egui::Slider::new(&mut st.spring_mass, 0.2..=4.0).fixed_decimals(2));
                });
            });
        }
        _ => {}
    }

    ui.add_space(8.0);
    ui.separator();
    ui.add_space(6.0);
    v1_theme::section_heading(ui, "Expression Evaluator", pal);
    egui::Frame::NONE
        .fill(pal.bg_canvas)
        .stroke(v1_theme::hairline(pal.border_subtle))
        .corner_radius(CornerRadius::same(6))
        .inner_margin(egui::Margin::symmetric(8, 5))
        .show(ui, |ui| {
            ui.add(
                egui::TextEdit::singleline(&mut st.expr_input)
                    .id(egui::Id::unique("cocut.v3.hollywoodLab.exprInput"))
                    .code_editor()
                    .frame(egui::Frame::NONE)
                    .desired_width(f32::INFINITY)
                    .hint_text("e.g. clamp(0.5 + wiggle(2, 0.25) + bass * 0.4, 0, 1)"),
            );
        });
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        ui.label(egui::RichText::new("t (sec)").size(10.0).color(pal.text_dim));
        ui.add(egui::Slider::new(&mut st.expr_time, 0.0..=10.0).fixed_decimals(2));
        if v1_theme::cobalt_button(ui, "Eval", pal).clicked() {
            evaluate_expression_ui(app, st, ui.ctx());
        }
    });
    let res_color = if st.expr_ok { pal.text_primary } else { pal.amber };
    ui.label(egui::RichText::new(&st.expr_result).monospace().size(10.5).color(res_color));

    ui.add_space(8.0);
    ui.separator();
    ui.add_space(6.0);
    v1_theme::section_heading(ui, "Audio-Stem Modulation Binding", pal);
    ui.horizontal_wrapped(|ui| {
        for stem in ["vocal", "bass", "drums", "beat", "energy"] {
            if v1_theme::pill_button(ui, stem, st.audio_stem == stem, pal).clicked() {
                st.audio_stem = stem.to_owned();
                with_state(ui.ctx(), |w| w.emit(TactileUiEvent::SoftClick));
            }
        }
    });
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        ui.label(egui::RichText::new("Gain").size(10.5).color(pal.text_dim));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.add(egui::Slider::new(&mut st.audio_gain, -2.0..=2.0).fixed_decimals(2));
        });
    });
    ui.horizontal(|ui| {
        ui.label(egui::RichText::new("Bias").size(10.5).color(pal.text_dim));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.add(egui::Slider::new(&mut st.audio_bias, -1.0..=1.0).fixed_decimals(2));
        });
    });
    ui.horizontal(|ui| {
        ui.label(egui::RichText::new("Attack Smooth").size(10.5).color(pal.text_dim));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.add(egui::Slider::new(&mut st.audio_attack, 0.0..=0.98).fixed_decimals(2));
        });
    });
    ui.label(
        egui::RichText::new(format!(
            "Binding: {} -> gain {:.2}, bias {:.2}, smooth {:.2}",
            st.audio_stem, st.audio_gain, st.audio_bias, st.audio_attack
        ))
        .monospace()
        .size(10.0)
        .color(pal.text_muted),
    );
}

fn draw_curve_canvas(ui: &mut egui::Ui, st: &HollywoodPanelState, pal: V1Palette) {
    let desired = vec2(ui.available_width().max(220.0), 126.0);
    let (rect, _resp) = ui.allocate_exact_size(desired, egui::Sense::hover());
    let p = ui.painter();
    p.rect_filled(rect, CornerRadius::same(6), pal.bg_canvas);
    p.rect_stroke(rect, CornerRadius::same(6), v1_theme::hairline(pal.border_subtle), StrokeKind::Inside);

    let inner = rect.shrink2(vec2(14.0, 18.0));
    let grid_stroke = Stroke::new(1.0, Color32::from_rgba_unmultiplied(0x5D, 0x66, 0x79, 44));
    for i in 0..=4 {
        let f = i as f32 / 4.0;
        let x = egui::lerp(inner.left()..=inner.right(), f);
        let y = egui::lerp(inner.bottom()..=inner.top(), f);
        p.line_segment([pos2(x, inner.top()), pos2(x, inner.bottom())], grid_stroke);
        p.line_segment([pos2(inner.left(), y), pos2(inner.right(), y)], grid_stroke);
    }

    // Subtle linear diagonal reference.
    p.line_segment(
        [pos2(inner.left(), inner.bottom()), pos2(inner.right(), inner.top())],
        Stroke::new(1.0, Color32::from_rgba_unmultiplied(0x8A, 0x93, 0xA6, 52)),
    );

    let mut pts = Vec::with_capacity(65);
    for i in 0..=64 {
        let u = i as f64 / 64.0;
        let y_val = sample_curve_value(st, u).clamp(-0.3, 1.35) as f32;
        let x = egui::lerp(inner.left()..=inner.right(), u as f32);
        let y = egui::lerp(inner.bottom()..=inner.top(), y_val);
        pts.push(pos2(x, y));
    }
    p.add(Shape::line(pts, Stroke::new(2.0, pal.accent)));

    // Endpoint markers.
    p.circle_filled(pos2(inner.left(), inner.bottom()), 3.5, pal.text_primary);
    p.circle_filled(pos2(inner.right(), inner.top()), 3.5, pal.accent);
}

// ---------------------------------------------------------------------------
// Tab 3: Scopes & .cube LUT
// ---------------------------------------------------------------------------

fn draw_scopes_and_lut_tab(
    app: &mut EditorApp,
    ui: &mut egui::Ui,
    st: &mut HollywoodPanelState,
    pal: V1Palette,
) {
    ui.horizontal(|ui| {
        v1_theme::section_heading(ui, "Broadcast Scopes", pal);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if v1_theme::cobalt_button(ui, "Refresh Scopes", pal).clicked() {
                refresh_scopes_ui(app, st, ui.ctx());
            }
        });
    });

    if let Some(sc) = &st.scopes {
        draw_waveform_plot(ui, &sc.waveform_bins, pal);
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            let half = ((ui.available_width() - 6.0) * 0.5).max(120.0);
            ui.vertical(|ui| {
                ui.set_width(half);
                draw_parade_plot(ui, &sc.parade_r, &sc.parade_g, &sc.parade_b, half, pal);
            });
            ui.vertical(|ui| {
                ui.set_width(half);
                draw_vectorscope_plot(ui, &sc.vectorscope_grid, sc.vectorscope_size, half, pal);
            });
        });
        ui.add_space(6.0);
        v1_theme::card_frame(pal).inner_margin(egui::Margin::same(8)).show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                scope_metric(ui, "Skin I-Line", &format!("{:.1}%", sc.skin_line_alignment_pct), pal.text_primary, pal);
                scope_metric(ui, "DR", &format!("{:.2} st", sc.dynamic_range_stops), pal.text_primary, pal);
                scope_metric(ui, "Avg Y", &format!("{:.2}", sc.avg_luma), pal.text_primary, pal);
                scope_metric(ui, "RMS", &format!("{:.2}", sc.contrast_rms), pal.text_primary, pal);
            });
            ui.add_space(3.0);
            ui.horizontal_wrapped(|ui| {
                let hi_col = if sc.highlight_clip_pct > 2.0 { pal.amber } else { pal.emerald };
                let sh_col = if sc.shadow_crush_pct > 2.0 { pal.amber } else { pal.emerald };
                let gm_col = if sc.gamut_clip_pct > 1.5 { pal.rose } else { pal.emerald };
                scope_metric(ui, "Hi Clip", &format!("{:.1}%", sc.highlight_clip_pct), hi_col, pal);
                scope_metric(ui, "Sh Crush", &format!("{:.1}%", sc.shadow_crush_pct), sh_col, pal);
                scope_metric(ui, "Gamut", &format!("{:.1}%", sc.gamut_clip_pct), gm_col, pal);
            });
        });
    } else {
        v1_theme::card_frame(pal).inner_margin(egui::Margin::same(10)).show(ui, |ui| {
            ui.label(
                egui::RichText::new("Press Refresh Scopes to sample Waveform, RGB Parade, and BT.709 Vectorscope.")
                    .size(10.5)
                    .color(pal.text_muted),
            );
        });
    }

    ui.add_space(8.0);
    ui.separator();
    ui.add_space(6.0);
    v1_theme::section_heading(ui, "3D .cube LUT Baker", pal);
    ui.horizontal(|ui| {
        ui.label(egui::RichText::new("Grid").size(10.5).color(pal.text_dim));
        for sz in [5usize, 9, 17, 33] {
            let lbl = format!("{sz}");
            if v1_theme::pill_button(ui, &lbl, st.lut_size == sz, pal).clicked() {
                st.lut_size = sz;
                with_state(ui.ctx(), |w| w.emit(TactileUiEvent::SoftClick));
            }
        }
    });
    ui.add_space(4.0);
    egui::Frame::NONE
        .fill(pal.bg_canvas)
        .stroke(v1_theme::hairline(pal.border_subtle))
        .corner_radius(CornerRadius::same(5))
        .inner_margin(egui::Margin::symmetric(6, 4))
        .show(ui, |ui| {
            ui.add(
                egui::TextEdit::singleline(&mut st.lut_title)
                    .id(egui::Id::unique("cocut.v3.hollywoodLab.lutTitle"))
                    .frame(egui::Frame::NONE)
                    .desired_width(f32::INFINITY)
                    .hint_text("LUT Title"),
            );
        });
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        if v1_theme::cobalt_button(ui, "Bake .cube LUT", pal).clicked() {
            bake_cube_lut_ui(app, st, ui.ctx());
        }
        if !st.lut_cube_text.is_empty() && v1_theme::pill_button(ui, "Copy .cube", false, pal).clicked() {
            ui.ctx().copy_text(st.lut_cube_text.clone());
            st.last_ok = true;
            st.last_status = format!("Copied {}^3 .cube LUT ({} entries)", st.lut_size, st.lut_entry_count);
            app.status(st.last_status.clone());
            with_state(ui.ctx(), |w| w.emit(TactileUiEvent::SoftClick));
        }
    });
    if !st.lut_cube_text.is_empty() {
        let preview: String = st.lut_cube_text.lines().take(12).collect::<Vec<_>>().join("\n");
        ui.add_space(4.0);
        egui::Frame::NONE
            .fill(pal.bg_canvas)
            .stroke(v1_theme::hairline(pal.border_subtle))
            .corner_radius(CornerRadius::same(6))
            .inner_margin(egui::Margin::same(6))
            .show(ui, |ui| {
                ui.label(egui::RichText::new(preview).monospace().size(9.5).color(pal.text_muted));
            });
    }
}

fn scope_metric(ui: &mut egui::Ui, label: &str, value: &str, value_color: Color32, pal: V1Palette) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 3.0;
        ui.label(egui::RichText::new(label).size(9.5).color(pal.text_dim));
        ui.label(egui::RichText::new(value).monospace().size(10.0).color(value_color));
    });
}

fn draw_waveform_plot(ui: &mut egui::Ui, bins: &[u32], pal: V1Palette) {
    let w = ui.available_width().max(220.0);
    let (rect, _) = ui.allocate_exact_size(vec2(w, 78.0), egui::Sense::hover());
    let p = ui.painter();
    p.rect_filled(rect, CornerRadius::same(6), pal.bg_canvas);
    p.rect_stroke(rect, CornerRadius::same(6), v1_theme::hairline(pal.border_subtle), StrokeKind::Inside);

    let inner = rect.shrink2(vec2(4.0, 4.0));
    let cols = 64usize;
    let rows = 32usize;
    if bins.len() < cols * rows {
        return;
    }
    let max_hit = bins.iter().copied().max().unwrap_or(1).max(1) as f32;
    let cw = inner.width() / cols as f32;
    let rh = inner.height() / rows as f32;
    for r in 0..rows {
        for c in 0..cols {
            let count = bins.get(r * cols + c).copied().unwrap_or(0);
            if count == 0 {
                continue;
            }
            let alpha = ((count as f32 / max_hit).sqrt() * 215.0).clamp(24.0, 225.0) as u8;
            let cell = Rect::from_min_size(
                pos2(inner.left() + c as f32 * cw, inner.bottom() - (r + 1) as f32 * rh),
                vec2(cw.max(1.0), rh.max(1.0)),
            );
            p.rect_filled(cell, CornerRadius::ZERO, Color32::from_rgba_unmultiplied(0xEC, 0xEF, 0xF4, alpha));
        }
    }
}

fn draw_parade_plot(
    ui: &mut egui::Ui,
    pr: &[u32],
    pg: &[u32],
    pb: &[u32],
    width: f32,
    pal: V1Palette,
) {
    let (rect, _) = ui.allocate_exact_size(vec2(width, 96.0), egui::Sense::hover());
    let p = ui.painter();
    p.rect_filled(rect, CornerRadius::same(6), pal.bg_canvas);
    p.rect_stroke(rect, CornerRadius::same(6), v1_theme::hairline(pal.border_subtle), StrokeKind::Inside);

    let inner = rect.shrink2(vec2(4.0, 4.0));
    let seg_w = inner.width() / 3.0;
    let cols = 64usize;
    let rows = 32usize;
    let channels: [(&[u32], [u8; 3]); 3] = [
        (pr, [0xD9, 0x6B, 0x6B]),
        (pg, [0x5E, 0xB8, 0x8A]),
        (pb, [0x5A, 0x91, 0xE6]),
    ];
    for (ci, (data, rgb)) in channels.iter().enumerate() {
        if data.len() < cols * rows {
            continue;
        }
        let max_hit = data.iter().copied().max().unwrap_or(1).max(1) as f32;
        let x0 = inner.left() + ci as f32 * seg_w;
        let cw = seg_w / cols as f32;
        let rh = inner.height() / rows as f32;
        for r in 0..rows {
            for c in 0..cols {
                let count = data.get(r * cols + c).copied().unwrap_or(0);
                if count == 0 {
                    continue;
                }
                let alpha = ((count as f32 / max_hit).sqrt() * 210.0).clamp(24.0, 220.0) as u8;
                let cell = Rect::from_min_size(
                    pos2(x0 + c as f32 * cw, inner.bottom() - (r + 1) as f32 * rh),
                    vec2(cw.max(1.0), rh.max(1.0)),
                );
                p.rect_filled(cell, CornerRadius::ZERO, Color32::from_rgba_unmultiplied(rgb[0], rgb[1], rgb[2], alpha));
            }
        }
    }
}

fn draw_vectorscope_plot(
    ui: &mut egui::Ui,
    grid: &[u32],
    size: usize,
    width: f32,
    pal: V1Palette,
) {
    let (rect, _) = ui.allocate_exact_size(vec2(width, 96.0), egui::Sense::hover());
    let p = ui.painter();
    p.rect_filled(rect, CornerRadius::same(6), pal.bg_canvas);
    p.rect_stroke(rect, CornerRadius::same(6), v1_theme::hairline(pal.border_subtle), StrokeKind::Inside);

    let center = rect.center();
    let radius = (rect.width().min(rect.height()) * 0.42).max(16.0);
    let reticle = Stroke::new(1.0, Color32::from_rgba_unmultiplied(0x5D, 0x66, 0x79, 80));
    p.circle_stroke(center, radius, reticle);
    p.circle_stroke(center, radius * 0.5, reticle);
    p.line_segment([pos2(center.x - radius, center.y), pos2(center.x + radius, center.y)], reticle);
    p.line_segment([pos2(center.x, center.y - radius), pos2(center.x, center.y + radius)], reticle);

    // BT.709 skin-tone I-line reticle (~123 deg in Cb/Cr plane).
    let rad = 123.0_f32.to_radians();
    let skin_end = pos2(center.x + rad.cos() * radius, center.y - rad.sin() * radius);
    p.line_segment([center, skin_end], Stroke::new(1.0, Color32::from_rgba_unmultiplied(0xE0, 0xA8, 0x78, 128)));

    if size == 0 || grid.len() < size * size {
        return;
    }
    let max_hit = grid.iter().copied().max().unwrap_or(1).max(1) as f32;
    let inv = 2.0 / size as f32;
    for y in 0..size {
        for x in 0..size {
            let count = grid.get(y * size + x).copied().unwrap_or(0);
            if count == 0 {
                continue;
            }
            let nx = (x as f32 + 0.5) * inv - 1.0;
            let ny = 1.0 - (y as f32 + 0.5) * inv;
            let alpha = ((count as f32 / max_hit).sqrt() * 225.0).clamp(32.0, 230.0) as u8;
            let pt = pos2(center.x + nx * radius, center.y - ny * radius);
            p.circle_filled(pt, 1.3, Color32::from_rgba_unmultiplied(0xEC, 0xEF, 0xF4, alpha));
        }
    }
}

// ---------------------------------------------------------------------------
// Tab 4: AI Look Variants
// ---------------------------------------------------------------------------

fn draw_look_variants_tab(
    app: &mut EditorApp,
    ui: &mut egui::Ui,
    st: &mut HollywoodPanelState,
    pal: V1Palette,
) {
    v1_theme::section_heading(ui, "Goal-Weighted Look Lab", pal);
    egui::Frame::NONE
        .fill(pal.bg_canvas)
        .stroke(v1_theme::hairline(pal.border_subtle))
        .corner_radius(CornerRadius::same(6))
        .inner_margin(egui::Margin::symmetric(8, 5))
        .show(ui, |ui| {
            ui.add(
                egui::TextEdit::singleline(&mut st.variant_goal)
                    .id(egui::Id::unique("cocut.v3.hollywoodLab.variantGoal"))
                    .frame(egui::Frame::NONE)
                    .desired_width(f32::INFINITY)
                    .hint_text("Goal: warm golden, noir, neon, documentary..."),
            );
        });
    ui.add_space(6.0);
    ui.horizontal(|ui| {
        if v1_theme::cobalt_button(ui, "Compare 4 Looks", pal).clicked() {
            compare_look_variants_ui(app, st, ui.ctx());
        }
        if let Some(winner) = st.variants.first()
            && v1_theme::pill_button(ui, "Apply Winner to Chain", false, pal).clicked()
        {
            st.chain = winner.steps.clone();
            st.tab = StudioTab::PowersAndChain;
            st.last_ok = true;
            st.last_status = format!("Applied winning look `{}` to Chain ({} steps)", winner.name, st.chain.len());
            app.status(st.last_status.clone());
            with_state(ui.ctx(), |w| w.emit(TactileUiEvent::RenderComplete));
        }
    });

    ui.add_space(8.0);
    if st.variants.is_empty() {
        v1_theme::card_frame(pal).inner_margin(egui::Margin::same(10)).show(ui, |ui| {
            ui.label(
                egui::RichText::new("Runs Obsidian Noir, CineStill Neon, Kodak Golden, and Clean Documentary against live Broadcast Scopes.")
                    .size(10.5)
                    .color(pal.text_muted),
            );
        });
        return;
    }

    for v in &st.variants {
        let is_winner = v.rank == 1;
        v1_theme::card_surface(pal, is_winner, false)
            .inner_margin(egui::Margin::symmetric(9, 7))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        egui::RichText::new(format!("#{}", v.rank))
                            .monospace()
                            .size(11.0)
                            .color(if is_winner { pal.accent } else { pal.text_dim }),
                    );
                    ui.label(
                        egui::RichText::new(&v.name)
                            .font(v1_theme::semibold_font(ui, 11.5))
                            .color(pal.text_primary),
                    );
                    if is_winner {
                        v1_theme::badge_chip(ui, "WINNER", pal.emerald, pal.bg_canvas);
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(
                            egui::RichText::new(format!("{:.1}", v.score))
                                .monospace()
                                .size(11.0)
                                .color(if is_winner { pal.accent } else { pal.text_primary }),
                        );
                    });
                });
                ui.add_space(3.0);
                ui.horizontal_wrapped(|ui| {
                    scope_metric(ui, "Tag", &v.tag, pal.text_muted, pal);
                    scope_metric(ui, "Skin", &format!("{:.1}%", v.skin_line_pct), pal.text_primary, pal);
                    scope_metric(ui, "DR", &format!("{:.2} st", v.dr_stops), pal.text_primary, pal);
                    scope_metric(ui, "Clip", &format!("{:.1}%", v.clip_pct), if v.clip_pct > 4.0 { pal.amber } else { pal.emerald }, pal);
                    scope_metric(ui, "RMS", &format!("{:.2}", v.contrast_rms), pal.text_primary, pal);
                });
            });
        ui.add_space(5.0);
    }
}

// ---------------------------------------------------------------------------
// Engine command dispatch helpers
// ---------------------------------------------------------------------------

fn execute_preview(app: &mut EditorApp, st: &mut HollywoodPanelState, ctx: &egui::Context, power_id: &str) {
    let parsed = Value::Object(st.params_map.clone());
    let result = match power_id {
        "stem_energy" => app.session.execute("hollywood.stems", parsed),
        "dialogue_rescue" => app.session.execute("hollywood.dialogueRescue", parsed),
        "ai_cinematographer" => app.session.execute("hollywood.cinematographer", parsed),
        _ => app.session.execute(
            "hollywood.execute",
            json!({"id": power_id, "params": parsed, "width": 64, "height": 36}),
        ),
    };
    match result {
        Ok(val) => {
            let summary = val
                .get("report")
                .and_then(|r| r.get("summary"))
                .and_then(Value::as_str)
                .map(str::to_owned)
                .unwrap_or_else(|| format!("Executed `{power_id}` OK"));
            st.last_ok = true;
            st.last_status = summary.clone();
            app.status(summary);
            with_state(ctx, |w| w.emit(TactileUiEvent::RenderComplete));
        }
        Err(e) => {
            st.last_ok = false;
            st.last_status = format!("Error: {e}");
            app.status(st.last_status.clone());
        }
    }
}

fn apply_to_selected_clip(app: &mut EditorApp, st: &mut HollywoodPanelState, ctx: &egui::Context, power_id: &str) {
    let parsed = Value::Object(st.params_map.clone());
    match app.session.execute(
        "hollywood.applyToClip",
        json!({"id": power_id, "params": parsed}),
    ) {
        Ok(val) => {
            let count = val
                .get("applied")
                .and_then(Value::as_array)
                .map_or(0, Vec::len);
            let msg = format!("Attached `hollywood_{power_id}` to {count} clip(s)");
            st.last_ok = true;
            st.last_status = msg.clone();
            app.status(msg);
            with_state(ctx, |w| w.emit(TactileUiEvent::RenderComplete));
        }
        Err(e) => {
            st.last_ok = false;
            st.last_status = format!("Clip apply failed: {e}");
            app.status(st.last_status.clone());
        }
    }
}

fn execute_chain_preview(app: &mut EditorApp, st: &mut HollywoodPanelState, ctx: &egui::Context) {
    let steps = chain_steps_to_json(&st.chain);
    match app.session.execute(
        "hollywood.chain",
        json!({"steps": steps, "width": 64, "height": 36}),
    ) {
        Ok(val) => {
            let applied = val
                .get("report")
                .and_then(|r| r.get("steps_applied"))
                .and_then(Value::as_u64)
                .unwrap_or(0);
            let skipped = val
                .get("report")
                .and_then(|r| r.get("steps_skipped"))
                .and_then(Value::as_u64)
                .unwrap_or(0);
            let reused = val
                .get("report")
                .and_then(|r| r.get("depth_cache_reused"))
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let msg = format!("Chain OK: {applied} applied, {skipped} skipped (depth_cache_reused={reused})");
            st.last_ok = true;
            st.last_status = msg.clone();
            app.status(msg);
            with_state(ctx, |w| w.emit(TactileUiEvent::RenderComplete));
        }
        Err(e) => {
            st.last_ok = false;
            st.last_status = format!("Chain error: {e}");
            app.status(st.last_status.clone());
        }
    }
}

fn evaluate_expression_ui(app: &mut EditorApp, st: &mut HollywoodPanelState, ctx: &egui::Context) {
    let payload = json!({
        "expr": st.expr_input,
        "ctx": {
            "t": st.expr_time,
            "time": st.expr_time,
            "fps": 24.0,
            "duration": 10.0,
            "value": 0.5,
            "bass": st.audio_bias + st.audio_gain * 0.5,
            "vocal": 0.4,
            "drums": 0.35,
            "beat": 1.0,
            "energy": 0.6,
        }
    });
    match app.session.execute("hollywood.evalExpression", payload) {
        Ok(val) => {
            let num = val.get("value").and_then(Value::as_f64).unwrap_or(0.0);
            st.expr_ok = true;
            st.expr_result = format!("Result @ t={:.2}s: {num:.5}", st.expr_time);
            st.last_ok = true;
            st.last_status = st.expr_result.clone();
            with_state(ctx, |w| w.emit(TactileUiEvent::SoftClick));
        }
        Err(e) => {
            st.expr_ok = false;
            st.expr_result = format!("Expr error: {e}");
            st.last_ok = false;
            st.last_status = st.expr_result.clone();
        }
    }
}

fn refresh_scopes_ui(app: &mut EditorApp, st: &mut HollywoodPanelState, ctx: &egui::Context) {
    match app.session.execute("hollywood.scopes", json!({})) {
        Ok(val) => {
            let sc = parse_scopes_json(&val);
            st.last_ok = true;
            st.last_status = format!(
                "Scopes {}x{} | skin {:.1}% | DR {:.2} st",
                val.get("width").and_then(Value::as_u64).unwrap_or(0),
                val.get("height").and_then(Value::as_u64).unwrap_or(0),
                sc.skin_line_alignment_pct,
                sc.dynamic_range_stops
            );
            st.scopes = Some(sc);
            with_state(ctx, |w| w.emit(TactileUiEvent::SoftClick));
        }
        Err(e) => {
            st.last_ok = false;
            st.last_status = format!("Scopes error: {e}");
        }
    }
}

fn bake_cube_lut_ui(app: &mut EditorApp, st: &mut HollywoodPanelState, ctx: &egui::Context) {
    let steps = if st.chain.is_empty() {
        json!([{"id": st.selected_id, "params": Value::Object(st.params_map.clone()), "bypassed": false}])
    } else {
        chain_steps_to_json(&st.chain)
    };
    match app.session.execute(
        "hollywood.bakeCubeLut",
        json!({"steps": steps, "size": st.lut_size, "title": st.lut_title}),
    ) {
        Ok(val) => {
            st.lut_cube_text = val.get("cube_text").and_then(Value::as_str).unwrap_or("").to_owned();
            st.lut_entry_count = val.get("entry_count").and_then(Value::as_u64).unwrap_or(0) as usize;
            st.last_ok = true;
            st.last_status = format!("Baked {}^3 .cube LUT ({} entries)", st.lut_size, st.lut_entry_count);
            app.status(st.last_status.clone());
            with_state(ctx, |w| w.emit(TactileUiEvent::RenderComplete));
        }
        Err(e) => {
            st.last_ok = false;
            st.last_status = format!("Bake LUT error: {e}");
        }
    }
}

fn compare_look_variants_ui(app: &mut EditorApp, st: &mut HollywoodPanelState, ctx: &egui::Context) {
    match app.session.execute(
        "hollywood.experimentVariants",
        json!({"goal": st.variant_goal}),
    ) {
        Ok(val) => {
            st.variants = parse_variants_json(&val);
            let winner_name = st.variants.first().map(|w| w.name.as_str()).unwrap_or("none");
            st.last_ok = true;
            st.last_status = format!("Compared {} looks — winner: {winner_name}", st.variants.len());
            app.status(st.last_status.clone());
            with_state(ctx, |w| w.emit(TactileUiEvent::RenderComplete));
        }
        Err(e) => {
            st.last_ok = false;
            st.last_status = format!("Variant lab error: {e}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{
        ChainStepUi, CurvePreset, HollywoodPanelState, StudioTab, chain_steps_to_json,
        default_params_map, format_mcp_command, humanize_key, is_open, matches_filter,
        parse_variants_json, sample_curve_value, set_open, toggle,
    };
    use serde_json::json;

    #[test]
    fn drawer_state_toggles_cleanly() {
        let ctx = egui::Context::default();
        assert!(!is_open(&ctx));
        toggle(&ctx);
        assert!(is_open(&ctx));
        set_open(&ctx, false);
        assert!(!is_open(&ctx));
    }

    #[test]
    fn wave_groups_cover_all_20_powers() {
        let powers = cocut_hollywood::catalog();
        assert_eq!(powers.len(), 20);
        let w1 = powers.iter().filter(|p| p.number <= 10).count();
        let w2 = powers.iter().filter(|p| p.number > 10).count();
        assert_eq!(w1, 10);
        assert_eq!(w2, 10);
        assert!(powers.iter().any(|p| matches_filter(p, "relight")));
    }

    #[test]
    fn format_mcp_command_routes_audio_and_vfx_correctly() {
        let stem_cmd = format_mcp_command("stem_energy", "{}");
        assert!(stem_cmd.contains("hollywood.stems"));
        let rescue_cmd = format_mcp_command("dialogue_rescue", "{}");
        assert!(rescue_cmd.contains("hollywood.dialogueRescue"));
        let cine_cmd = format_mcp_command("ai_cinematographer", "{}");
        assert!(cine_cmd.contains("hollywood.cinematographer"));
        let vfx_cmd = format_mcp_command("optical_film", "{\"halation\":0.5}");
        assert!(vfx_cmd.contains("hollywood.execute"));
        assert!(vfx_cmd.contains("optical_film"));
    }

    #[test]
    fn schema_defaults_humanize_and_chain_serialization() {
        assert_eq!(humanize_key("key_intensity"), "Key Intensity");
        let spec = cocut_hollywood::power_spec("depth_relight").expect("depth_relight spec");
        let defaults = default_params_map(&spec);
        assert!(!defaults.is_empty());

        let chain = vec![
            ChainStepUi {
                id: "depth_relight".to_owned(),
                name: "Depth Relight".to_owned(),
                params: json!({"key_intensity": 0.7}),
                bypassed: false,
            },
            ChainStepUi {
                id: "film_stocks".to_owned(),
                name: "Film Stocks".to_owned(),
                params: json!({"stock": "cinestill_800t"}),
                bypassed: true,
            },
        ];
        let payload = chain_steps_to_json(&chain);
        assert_eq!(payload[0]["id"], "depth_relight");
        assert_eq!(payload[1]["bypassed"], true);
    }

    #[test]
    fn four_tab_curves_and_variant_parser() {
        let mut st = HollywoodPanelState::default();
        assert_eq!(st.tab, StudioTab::PowersAndChain);
        st.curve_preset = CurvePreset::Bezier;
        assert!((sample_curve_value(&st, 0.0) - 0.0).abs() < 1e-4);
        assert!((sample_curve_value(&st, 1.0) - 1.0).abs() < 1e-4);
        st.curve_preset = CurvePreset::Spring;
        assert!(sample_curve_value(&st, 0.5).is_finite());

        let parsed = parse_variants_json(&json!({
            "variants": [
                {
                    "rank": 1,
                    "name": "Kodak Golden",
                    "tag": "warm",
                    "score": 88.5,
                    "metrics": {
                        "skin_line_alignment_pct": 82.0,
                        "dynamic_range_stops": 6.4,
                        "highlight_clip_pct": 0.2,
                        "shadow_crush_pct": 0.1,
                        "gamut_clip_pct": 0.0,
                        "contrast_rms": 0.22
                    },
                    "steps": [{"id": "film_stocks", "params": {"stock": "kodak_2383"}, "bypassed": false}]
                }
            ]
        }));
        assert_eq!(parsed.len(), 1);
        assert_eq!(parsed[0].name, "Kodak Golden");
        assert_eq!(parsed[0].steps.len(), 1);
    }
}
