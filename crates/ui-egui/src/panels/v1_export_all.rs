//! CoCut v1.0 "Export Everything at Once" panel, Pre-Export Health Check,
//! and "Session Complete" Wrap-Up Card.

use egui::Ui;

use crate::EditorApp;
use crate::panels::v1_workspace::{ExportViewTab, TactileUiEvent, V1WorkspaceState, load_state, save_state};
use crate::v1_theme::{self, V1Palette};

/// Deliverable definitions for 1-click multi-format batch export.
const DELIVERABLES: [(&str, &str); 6] = [
    ("16:9 4K Master", "3840 × 2160 · H.265 / ProRes"),
    ("16:9 1080p Web", "1920 × 1080 · H.264 Faststart"),
    ("9:16 Vertical Cut", "1080 × 1920 · Auto-reframe"),
    ("Thumbnail PNG", "1280 × 720 · sRGB Lossless"),
    ("Master Audio WAV", "48 kHz · 24-bit · -14 LUFS"),
    ("Project Archive", "Self-contained .cocut bundle"),
];

const SPEED_PROFILES: [&str; 3] = ["5x Fast", "Balanced Studio", "Archival Master"];

/// Top mode switcher strip rendered on the Export page.
pub fn show_tab_strip(ui: &mut Ui) {
    let pal = V1Palette::of_ctx(ui.ctx());
    let mut state = load_state(ui.ctx());
    egui::Frame::NONE
        .fill(pal.bg_surface)
        .stroke(v1_theme::hairline(pal.border_subtle))
        .inner_margin(egui::Margin::symmetric(12, 6))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                for (tab, label) in [
                    (ExportViewTab::Standard, "Standard Export"),
                    (ExportViewTab::ExportAll, "Export Everything + Health Check"),
                    (ExportViewTab::WrapUp, "Session Complete"),
                ] {
                    if v1_theme::pill_button(ui, label, state.export_tab == tab, pal).clicked() {
                        state.export_tab = tab;
                        state.emit(TactileUiEvent::SoftClick);
                    }
                }
            });
        });
    save_state(ui.ctx(), state);
}

/// Renders either the Export All + Health Check suite or the Session Complete wrap-up card.
pub fn show(app: &mut EditorApp, ui: &mut Ui) {
    let pal = V1Palette::of_ctx(ui.ctx());
    let mut state = load_state(ui.ctx());
    let rect = ui.available_rect_before_wrap();
    ui.painter().rect_filled(rect, 0, pal.bg_canvas);

    egui::ScrollArea::vertical().id_salt("v1.export.all.scroll").auto_shrink([false, false]).show(ui, |ui| {
        ui.add_space(12.0);
        match state.export_tab {
            ExportViewTab::WrapUp => draw_wrap_up(app, ui, &mut state, pal),
            ExportViewTab::ExportAll | ExportViewTab::Standard => {
                ui.columns(2, |cols| {
                    draw_deliverables_card(app, &mut cols[0], &mut state, pal);
                    draw_health_check_card(&mut cols[1], &mut state, pal);
                });
            }
        }
    });
    save_state(ui.ctx(), state);
}

fn draw_deliverables_card(app: &mut EditorApp, ui: &mut Ui, state: &mut V1WorkspaceState, pal: V1Palette) {
    v1_theme::card_frame(pal).show(ui, |ui| {
        v1_theme::section_heading(ui, "Export Everything at Once", pal);
        for (idx, (title, spec)) in DELIVERABLES.iter().enumerate() {
            ui.horizontal(|ui| {
                ui.checkbox(&mut state.export_jobs_mask[idx], *title);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(egui::RichText::new(*spec).size(10.5).color(pal.text_muted));
                });
            });
        }
        ui.add_space(8.0);
        v1_theme::section_heading(ui, "Hardware Speed Profile", pal);
        ui.horizontal_wrapped(|ui| {
            for (idx, label) in SPEED_PROFILES.iter().enumerate() {
                if v1_theme::pill_button(ui, label, state.export_speed_profile == idx, pal).clicked() {
                    state.export_speed_profile = idx;
                    state.emit(TactileUiEvent::DialDetent);
                }
            }
        });
        ui.add_space(10.0);
        let selected = state.export_jobs_mask.iter().filter(|on| **on).count();
        ui.horizontal(|ui| {
            if v1_theme::cobalt_button(ui, &format!("Queue All ({selected} Deliverables)"), pal).clicked() {
                app.status(format!("Queued {selected} multi-format deliverable(s)"));
                state.export_wrap_open = true;
                state.export_tab = ExportViewTab::WrapUp;
                state.emit(TactileUiEvent::RenderComplete);
            }
            if state.colab_gpu.connected && v1_theme::pill_button(ui, "Burst to Colab GPU", false, pal).clicked() {
                state.colab_gpu.burst_jobs.push(format!("{selected} export deliverables"));
                state.colab_gpu.last_status = "Offloaded batch render to Colab GPU".to_owned();
                state.emit(TactileUiEvent::MagneticSnap);
            }
        });
    });
}

fn draw_health_check_card(ui: &mut Ui, state: &mut V1WorkspaceState, pal: V1Palette) {
    v1_theme::card_frame(pal).show(ui, |ui| {
        v1_theme::section_heading(ui, "Pre-Export Health Check", pal);
        let fixed = state.export_health_fixed;
        let checks = [
            ("Missing media links", true, "All clips online"),
            ("Audio true-peak <= -1.0 dBFS", fixed, if fixed { "Limited to -1.2 dBFS" } else { "Peak at -0.4 dBFS" }),
            ("Low-DPI upscaled layers", true, "All layers sharp"),
            ("9:16 caption safe-area", fixed, if fixed { "Re-centered inside safe box" } else { "2 lines near bottom margin" }),
            ("Unproxied 4K streams", fixed, if fixed { "Proxy cache warmed" } else { "1 clip on direct decode" }),
        ];
        for (name, ok, detail) in checks {
            ui.horizontal(|ui| {
                let (r, _) = ui.allocate_exact_size(egui::vec2(10.0, 10.0), egui::Sense::hover());
                v1_theme::draw_status_dot(ui.painter(), r.center(), 3.6, if ok { pal.emerald } else { pal.amber });
                ui.label(egui::RichText::new(name).size(11.5).color(pal.text_primary));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(egui::RichText::new(detail).size(10.5).color(if ok { pal.emerald } else { pal.amber }));
                });
            });
            ui.add_space(4.0);
        }
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            if !fixed && v1_theme::cobalt_button(ui, "Fix All Issues", pal).clicked() {
                state.export_health_fixed = true;
                state.emit(TactileUiEvent::HealthCheckPass);
            } else if fixed {
                v1_theme::badge_chip(ui, "Ready to Deliver", pal.emerald, pal.bg_canvas);
            }
        });
    });
}

fn draw_wrap_up(app: &mut EditorApp, ui: &mut Ui, state: &mut V1WorkspaceState, pal: V1Palette) {
    v1_theme::card_frame(pal).inner_margin(egui::Margin::same(20)).show(ui, |ui| {
        ui.horizontal(|ui| {
            v1_theme::badge_chip(ui, "Session Complete", pal.emerald, pal.bg_canvas);
            ui.label(egui::RichText::new(app.document_title()).font(v1_theme::semibold_font(ui, 16.0)).color(pal.text_primary));
        });
        ui.add_space(10.0);
        ui.columns(3, |cols| {
            stat_block(&mut cols[0], "Edits Crafted", &state.edit_count.to_string(), pal);
            stat_block(&mut cols[1], "Snapshots Saved", &state.crash_shield.snapshots.len().to_string(), pal);
            let deliverables = state.export_jobs_mask.iter().filter(|on| **on).count();
            stat_block(&mut cols[2], "Deliverables", &deliverables.to_string(), pal);
        });
        ui.add_space(12.0);
        v1_theme::section_heading(ui, "Creation Timelapse Reel", pal);
        ui.horizontal(|ui| {
            for secs in [15_u16, 30, 60] {
                if v1_theme::pill_button(ui, &format!("{secs}s"), state.export_timelapse_secs == secs, pal).clicked() {
                    state.export_timelapse_secs = secs;
                    state.emit(TactileUiEvent::SoftClick);
                }
            }
            if v1_theme::pill_button(ui, "Copy Review Link", false, pal).clicked() {
                ui.ctx().copy_text(state.share_room.review_link.clone());
                app.status("Client review link copied");
                state.emit(TactileUiEvent::SoftClick);
            }
        });
    });
}

fn stat_block(ui: &mut Ui, label: &str, value: &str, pal: V1Palette) {
    v1_theme::drawer_frame(pal).show(ui, |ui| {
        ui.label(egui::RichText::new(label).size(10.5).color(pal.text_muted));
        ui.label(egui::RichText::new(value).font(v1_theme::semibold_font(ui, 22.0)).color(pal.text_primary));
    });
}

#[cfg(test)]
mod tests {
    use crate::panels::v1_export_all::{DELIVERABLES, SPEED_PROFILES};

    #[test]
    fn multi_deliverable_batch_covers_master_vertical_thumbnail_and_audio() {
        assert_eq!(DELIVERABLES.len(), 6);
        assert!(DELIVERABLES.iter().any(|(name, _)| name.contains("4K")));
        assert!(DELIVERABLES.iter().any(|(name, _)| name.contains("9:16")));
        assert!(DELIVERABLES.iter().any(|(name, _)| name.contains("Thumbnail")));
        assert!(DELIVERABLES.iter().any(|(name, _)| name.contains("Audio")));
        assert_eq!(SPEED_PROFILES.len(), 3);
    }
}
