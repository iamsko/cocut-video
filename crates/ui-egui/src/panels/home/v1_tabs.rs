//! CoCut 2.0 Home sub-views:
//! Starter Templates (12 pro templates), Built-In Mod & Studio Store
//! (`0 MB when idle` badge + 1-click Install/Enable/Unload), clickable Asset Vault,
//! and real non-blocking Colab GPU bridge status probe (`127.0.0.1:18765/api/status`).

#[cfg(not(target_arch = "wasm32"))]
use std::io::{Read as _, Write as _};
#[cfg(not(target_arch = "wasm32"))]
use std::net::{SocketAddr, TcpStream};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use web_time::Instant;

use egui::{Rect, Ui};

use crate::EditorApp;
use crate::panels::v1_workspace::{GpuTier, StudioId, TactileUiEvent, V1WorkspaceState, load_state, save_state};
use crate::v1_theme::{self, V1Palette};

/// One curated pro starter template (zero toy naming).
#[derive(Clone, Copy)]
pub(super) struct StarterTemplate {
    pub title: &'static str,
    pub studio: StudioId,
    pub spec: &'static str,
    pub summary: &'static str,
}

/// 12 pro starter templates shipped in CoCut 2.0.
pub(super) const TEMPLATES: [StarterTemplate; 12] = [
    StarterTemplate { title: "Cinema Short 4K", studio: StudioId::Sequence, spec: "3840×2160 · 24fps", summary: "Rec.709 / ACES editorial timeline & stems" },
    StarterTemplate { title: "Documentary Essay", studio: StudioId::Sequence, spec: "1920×1080 · 24fps", summary: "Narration bed, chapters & lower-thirds" },
    StarterTemplate { title: "Product Launch 16:9", studio: StudioId::Composition, spec: "3840×2160 · 60fps", summary: "Kinetic title rig & camera sweep comps" },
    StarterTemplate { title: "Social Reel 9:16", studio: StudioId::Sequence, spec: "1080×1920 · 30fps", summary: "Safe-area guides & beat-locked cuts" },
    StarterTemplate { title: "Brand Identity System", studio: StudioId::Vector, spec: "1024×1024 · SVG", summary: "Logomark grid, wordmark & color tokens" },
    StarterTemplate { title: "Editorial Poster A3", studio: StudioId::ImagePhoto, spec: "3508×4961 · 300 DPI", summary: "Print bleed, CMYK check & type stack" },
    StarterTemplate { title: "RAW Color Study", studio: StudioId::Develop, spec: "16-bit · Catalog", summary: "Non-destructive LUT & split-tone grade" },
    StarterTemplate { title: "Isometric 3D Scene", studio: StudioId::Scene3D, spec: "2560×1440 · Rigged", summary: "Key/rim studio lighting & pedestal" },
    StarterTemplate { title: "Broadcast Podcast Mix", studio: StudioId::SoundForge, spec: "48 kHz · -16 LUFS", summary: "Voice chain, ducking & chapter markers" },
    StarterTemplate { title: "Explainer Whiteboard", studio: StudioId::Whiteboard, spec: "1920×1080 · Ink", summary: "Minimum-jerk hand-drawn diagram flow" },
    StarterTemplate { title: "Crime Scene & Data Doc", studio: StudioId::DocuForge, spec: "1920×1080 · 10 Sub-Studios", summary: "3D room fly-through, evidence desk & charts" },
    StarterTemplate { title: "Corner Room Illusion", studio: StudioId::StageMap, spec: "3840×2160 · Keystone", summary: "4-corner homography & pop-out projection" },
];

/// Procedural Asset Vault packs paired with their target studio.
const VAULT_PACKS: [(&str, &str, &str, StudioId); 6] = [
    ("16mm / 35mm Film Burns", "Overlays", "Soft organic flash & gate weave plates", StudioId::AssetVault),
    ("Halation & 35mm Grain", "Textures", "Procedural filmic grain & red halation", StudioId::Develop),
    ("Archival Paper & Tape", "Collage", "Torn fiber edges & matte mask strips", StudioId::ImagePhoto),
    ("Motion Arrows & Callouts", "Vector", "Clean documentary pointer primitives", StudioId::Vector),
    ("Editorial Lower-Thirds", "Typography", "Minimal obsidian title bands", StudioId::Composition),
    ("Foley Risers & Sub-Drops", "Audio", "48 kHz synthesized whooshes & hits", StudioId::SoundForge),
];

/// Renders the Starter Templates tab.
pub(super) fn show_templates(app: &mut EditorApp, ui: &mut Ui, area: Rect) {
    let pal = V1Palette::of_ctx(ui.ctx());
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(area).id_salt("v1.home.templates"));
    child.set_clip_rect(area.intersect(ui.clip_rect()));
    let mut chosen: Option<(&'static str, StudioId)> = None;
    egui::ScrollArea::vertical().id_salt("v1.home.templates.scroll").auto_shrink([false, false]).show(&mut child, |ui| {
        ui.label(egui::RichText::new("Starter Templates").font(v1_theme::semibold_font(ui, 24.0)).color(pal.text_primary));
        ui.label(egui::RichText::new("12 production-ready starting points across video, documentary, projection, still, vector, audio, and 3D studios").size(12.5).color(pal.text_muted));
        ui.add_space(14.0);
        let cols = if area.width() >= 900.0 { 3 } else if area.width() >= 580.0 { 2 } else { 1 };
        ui.columns(cols, |columns| {
            for (idx, tpl) in TEMPLATES.iter().enumerate() {
                let ui = &mut columns[idx % cols];
                v1_theme::card_frame(pal).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        v1_theme::badge_chip(ui, tpl.studio.label(), pal.accent, pal.accent_soft);
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.label(egui::RichText::new(tpl.spec).size(10.5).color(pal.text_dim));
                        });
                    });
                    ui.add_space(6.0);
                    ui.label(egui::RichText::new(tpl.title).font(v1_theme::semibold_font(ui, 13.5)).color(pal.text_primary));
                    ui.label(egui::RichText::new(tpl.summary).size(11.5).color(pal.text_muted));
                    ui.add_space(8.0);
                    if v1_theme::pill_button(ui, "Open Template", false, pal).clicked() {
                        chosen = Some((tpl.title, tpl.studio));
                    }
                });
                ui.add_space(10.0);
            }
        });
    });
    if let Some((title, studio)) = chosen {
        crate::panels::v1_workspace::open_studio(app, ui.ctx(), studio);
        app.status(format!("Loaded template: {title}"));
    }
}

/// Renders the Built-In Mod & Studio Store (`0 MB when idle` badge + 1-click controls).
pub(super) fn show_mod_store(app: &mut EditorApp, ui: &mut Ui, area: Rect) {
    let pal = V1Palette::of_ctx(ui.ctx());
    let mut state = load_state(ui.ctx());
    let mut open_slug: Option<&'static str> = None;
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(area).id_salt("v1.home.modstore"));
    child.set_clip_rect(area.intersect(ui.clip_rect()));
    egui::ScrollArea::vertical().id_salt("v1.home.modstore.scroll").auto_shrink([false, false]).show(&mut child, |ui| {
        ui.horizontal(|ui| {
            ui.label(egui::RichText::new("Mod & Studio Store").font(v1_theme::semibold_font(ui, 24.0)).color(pal.text_primary));
            v1_theme::badge_chip(ui, "0 MB when idle", pal.emerald, pal.bg_surface);
        });
        ui.label(egui::RichText::new("Install optional side-studios on demand. Idle modules stay completely unloaded from RAM.").size(12.5).color(pal.text_muted));
        ui.add_space(10.0);
        ui.horizontal(|ui| {
            ui.label(egui::RichText::new("Filter").size(12.0).color(pal.text_muted));
            ui.add(
                egui::TextEdit::singleline(&mut state.mod_filter)
                    .id(egui::Id::unique("v1.modstore.filter"))
                    .frame(egui::Frame::NONE)
                    .desired_width(240.0)
                    .hint_text("Search studios or FX packs..."),
            );
        });
        ui.add_space(12.0);
        let q = state.mod_filter.trim().to_ascii_lowercase();
        let cols = if area.width() >= 900.0 { 3 } else if area.width() >= 580.0 { 2 } else { 1 };
        let mut emitted = false;
        let filtered_indices: Vec<usize> = state
            .mod_store
            .iter()
            .enumerate()
            .filter(|(_, m)| q.is_empty() || m.name.to_ascii_lowercase().contains(&q) || m.category.to_ascii_lowercase().contains(&q))
            .map(|(i, _)| i)
            .collect();

        ui.columns(cols, |columns| {
            for (pos, idx) in filtered_indices.into_iter().enumerate() {
                let ui = &mut columns[pos % cols];
                let m = &mut state.mod_store[idx];
                v1_theme::card_frame(pal).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(egui::RichText::new(m.name).font(v1_theme::semibold_font(ui, 13.5)).color(pal.text_primary));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            v1_theme::badge_chip(ui, if m.loaded { "Loaded" } else { "0 MB idle" }, if m.loaded { pal.amber } else { pal.emerald }, pal.bg_canvas);
                        });
                    });
                    ui.label(egui::RichText::new(format!("{} · {:.1} MB disk · {} MB active", m.category, m.disk_mb, m.active_ram_mb)).size(10.5).color(pal.text_dim));
                    ui.add_space(4.0);
                    ui.label(egui::RichText::new(m.summary).size(11.5).color(pal.text_muted));
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        if !m.installed {
                            if v1_theme::cobalt_button(ui, "Install", pal).clicked() {
                                m.installed = true;
                                m.enabled = true;
                                emitted = true;
                            }
                        } else {
                            if v1_theme::pill_button(ui, if m.enabled { "Enabled" } else { "Enable" }, m.enabled, pal).clicked() {
                                m.enabled = !m.enabled;
                                if !m.enabled {
                                    m.loaded = false;
                                }
                                emitted = true;
                            }
                            if v1_theme::pill_button(ui, if m.loaded { "Unload" } else { "Load" }, m.loaded, pal).clicked() {
                                m.loaded = !m.loaded;
                                emitted = true;
                            }
                            if m.enabled && v1_theme::cobalt_button(ui, "Open Studio", pal).clicked() {
                                open_slug = Some(m.slug);
                            }
                        }
                    });
                });
                ui.add_space(10.0);
            }
        });
        if emitted {
            state.emit(TactileUiEvent::SoftClick);
        }
    });
    save_state(ui.ctx(), state);
    if let Some(slug) = open_slug
        && let Some(studio) = StudioId::ALL.into_iter().find(|s| s.slug() == slug)
    {
        crate::panels::v1_workspace::open_studio(app, ui.ctx(), studio);
    }
}

/// Renders the built-in zero-network Asset Vault tab with clickable cards.
pub(super) fn show_asset_vault(app: &mut EditorApp, ui: &mut Ui, area: Rect) {
    let pal = V1Palette::of_ctx(ui.ctx());
    let mut chosen: Option<(&'static str, StudioId)> = None;
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(area).id_salt("v1.home.vault"));
    child.set_clip_rect(area.intersect(ui.clip_rect()));
    egui::ScrollArea::vertical().id_salt("v1.home.vault.scroll").auto_shrink([false, false]).show(&mut child, |ui| {
        ui.label(egui::RichText::new("Asset Vault").font(v1_theme::semibold_font(ui, 24.0)).color(pal.text_primary));
        ui.label(egui::RichText::new("Zero-network procedural overlays, grain plates, vector callouts & 48 kHz foley stems").size(12.5).color(pal.text_muted));
        ui.add_space(14.0);
        let cols = if area.width() >= 900.0 { 3 } else { 2 };
        ui.columns(cols, |columns| {
            for (idx, (title, cat, desc, target_studio)) in VAULT_PACKS.iter().enumerate() {
                let ui = &mut columns[idx % cols];
                let card = v1_theme::card_frame(pal).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        v1_theme::badge_chip(ui, cat, pal.accent, pal.accent_soft);
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.label(egui::RichText::new(target_studio.short_label()).size(10.5).color(pal.text_dim));
                        });
                    });
                    ui.add_space(6.0);
                    ui.label(egui::RichText::new(*title).font(v1_theme::semibold_font(ui, 13.5)).color(pal.text_primary));
                    ui.label(egui::RichText::new(*desc).size(11.5).color(pal.text_muted));
                    ui.add_space(8.0);
                    if v1_theme::pill_button(ui, "Open Pack", false, pal).clicked() {
                        chosen = Some((*title, *target_studio));
                    }
                });
                let click_resp = ui.interact(card.response.rect, ui.make_persistent_id(("v2.vault.card", idx)), egui::Sense::click())
                    .on_hover_cursor(egui::CursorIcon::PointingHand);
                if click_resp.clicked() && chosen.is_none() {
                    chosen = Some((*title, *target_studio));
                }
                ui.add_space(10.0);
            }
        });
    });
    if let Some((title, studio)) = chosen {
        crate::panels::v1_workspace::open_studio(app, ui.ctx(), studio);
        app.status(format!("Opened {title} pack in {}", studio.label()));
    }
}

#[derive(Clone, Debug)]
struct ColabProbeState {
    in_flight: bool,
    last_checked: Option<Instant>,
    online: bool,
    status_line: String,
    latency_ms: Option<u32>,
}

impl Default for ColabProbeState {
    fn default() -> Self {
        Self {
            in_flight: false,
            last_checked: None,
            online: false,
            status_line: "Not probed yet — click Refresh Status to check 127.0.0.1:18765".to_owned(),
            latency_ms: None,
        }
    }
}

fn trigger_colab_probe(ctx: &egui::Context, shared: Arc<Mutex<ColabProbeState>>) {
    #[cfg(not(target_arch = "wasm32"))]
    {
        if let Ok(mut guard) = shared.lock() {
            if guard.in_flight {
                return;
            }
            guard.in_flight = true;
            guard.status_line = "Probing http://127.0.0.1:18765/api/status...".to_owned();
        }
        let ctx_clone = ctx.clone();
        let _ = std::thread::Builder::new().name("cocut-colab-probe".into()).spawn(move || {
            let started = Instant::now();
            let result = probe_bridge_http();
            let elapsed_ms = started.elapsed().as_millis().min(u32::MAX as u128) as u32;
            if let Ok(mut guard) = shared.lock() {
                guard.in_flight = false;
                guard.last_checked = Some(Instant::now());
                match result {
                    Ok(summary) => {
                        guard.online = true;
                        guard.latency_ms = Some(elapsed_ms);
                        guard.status_line = format!("Bridge online ({elapsed_ms} ms) · {summary}");
                    }
                    Err(reason) => {
                        guard.online = false;
                        guard.latency_ms = None;
                        guard.status_line = format!("Bridge offline · {reason}");
                    }
                }
            }
            ctx_clone.request_repaint();
        });
    }
    #[cfg(target_arch = "wasm32")]
    {
        let _ = ctx;
        if let Ok(mut guard) = shared.lock() {
            guard.online = false;
            guard.in_flight = false;
            guard.last_checked = Some(Instant::now());
            guard.status_line = "Local bridge probing is unavailable in the web build.".to_owned();
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn probe_bridge_http() -> Result<String, String> {
    let addr: SocketAddr = "127.0.0.1:18765".parse().map_err(|_| "invalid bridge address".to_owned())?;
    let mut stream = TcpStream::connect_timeout(&addr, Duration::from_millis(350))
        .map_err(|e| format!("no listener on 127.0.0.1:18765 ({})", e.kind()))?;
    let _ = stream.set_read_timeout(Some(Duration::from_millis(500)));
    let _ = stream.set_write_timeout(Some(Duration::from_millis(350)));
    stream
        .write_all(b"GET /api/status HTTP/1.1\r\nHost: 127.0.0.1:18765\r\nConnection: close\r\n\r\n")
        .map_err(|e| e.to_string())?;
    let mut buf = [0u8; 512];
    let n = stream.read(&mut buf).map_err(|e| e.to_string())?;
    if n == 0 {
        return Err("empty HTTP response".to_owned());
    }
    let text = String::from_utf8_lossy(&buf[..n]);
    let first_line = text.lines().next().unwrap_or("HTTP response");
    if first_line.contains("200") {
        Ok("HTTP 200 OK".to_owned())
    } else {
        Err(format!("unexpected status: {first_line}"))
    }
}

/// Renders the Colab GPU burst dashboard on Home with a real non-blocking HTTP probe.
pub(super) fn show_colab_gpu(ui: &mut Ui, area: Rect) {
    let pal = V1Palette::of_ctx(ui.ctx());
    let mut state = load_state(ui.ctx());
    let probe_id = egui::Id::unique("cocut.v2.colabProbe");
    let shared = ui
        .ctx()
        .data_mut(|d| d.get_temp_mut_or_default::<Arc<Mutex<ColabProbeState>>>(probe_id).clone());

    let (should_auto_probe, snapshot) = if let Ok(guard) = shared.lock() {
        let stale = guard.last_checked.is_none_or(|t| t.elapsed() >= Duration::from_secs(15));
        (!guard.in_flight && stale, guard.clone())
    } else {
        (false, ColabProbeState::default())
    };
    if should_auto_probe {
        trigger_colab_probe(ui.ctx(), shared.clone());
    }

    // Reflect honest real probe status into workspace state.
    state.colab_gpu.connected = snapshot.online;
    state.colab_gpu.last_status = snapshot.status_line.clone();

    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(area).id_salt("v1.home.colab"));
    child.set_clip_rect(area.intersect(ui.clip_rect()));
    draw_colab_body(&mut child, &mut state, &snapshot, pal, &shared);
    save_state(ui.ctx(), state);
}

fn draw_colab_body(
    ui: &mut Ui,
    state: &mut V1WorkspaceState,
    probe: &ColabProbeState,
    pal: V1Palette,
    shared: &Arc<Mutex<ColabProbeState>>,
) {
    ui.label(egui::RichText::new("Colab GPU Burst").font(v1_theme::semibold_font(ui, 24.0)).color(pal.text_primary));
    ui.label(egui::RichText::new("Offload heavy renders and 4K/8K batches when your local Colab bridge is running").size(12.5).color(pal.text_muted));
    ui.add_space(14.0);
    v1_theme::card_frame(pal).show(ui, |ui| {
        ui.horizontal(|ui| {
            let (badge_txt, badge_col) = if probe.in_flight {
                ("Probing...", pal.amber)
            } else if probe.online {
                ("Online", pal.emerald)
            } else {
                ("Offline", pal.text_muted)
            };
            v1_theme::badge_chip(ui, badge_txt, badge_col, pal.bg_canvas);
            ui.label(egui::RichText::new(&state.colab_gpu.endpoint).monospace().size(11.5).color(pal.text_primary));
            if let Some(ms) = probe.latency_ms {
                ui.label(egui::RichText::new(format!("{ms} ms")).monospace().size(10.5).color(pal.emerald));
            }
        });
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            ui.label(egui::RichText::new("Target Tier:").size(12.0).color(pal.text_muted));
            for tier in GpuTier::ALL {
                if v1_theme::pill_button(ui, tier.label(), state.colab_gpu.tier == tier, pal).clicked() {
                    state.colab_gpu.tier = tier;
                    state.colab_gpu.vram_total_gb = match tier {
                        GpuTier::L4 => 24.0,
                        GpuTier::A100 => 80.0,
                        GpuTier::LocalFallback => 0.0,
                    };
                    state.emit(TactileUiEvent::DialDetent);
                }
            }
        });
        ui.add_space(10.0);
        ui.horizontal(|ui| {
            if v1_theme::cobalt_button(ui, "Refresh Status", pal).clicked() {
                trigger_colab_probe(ui.ctx(), shared.clone());
                state.emit(TactileUiEvent::SoftClick);
            }
            if probe.online && v1_theme::pill_button(ui, "Queue Burst Probe", false, pal).clicked() {
                state.colab_gpu.burst_jobs.push(format!("{} job #{}", state.colab_gpu.tier.label(), state.colab_gpu.burst_jobs.len() + 1));
                state.emit(TactileUiEvent::RenderComplete);
            }
        });
        ui.add_space(8.0);
        ui.label(egui::RichText::new(&probe.status_line).size(11.5).color(pal.text_muted));
        if !probe.online {
            ui.add_space(4.0);
            ui.label(
                egui::RichText::new("Start your local Colab bridge on port 18765 to enable remote GPU offload. CoCut runs locally when offline.")
                    .size(11.0)
                    .color(pal.text_dim),
            );
        }
    });
}
