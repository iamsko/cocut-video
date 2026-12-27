//! CoCut v1.0 Studio Settings panel:
//! 1-click Keymap Presets (CoCut / Premiere / DaVinci / Photoshop / Blender),
//! touchpad pinch-zoom & pen pressure/tilt, Tactile UI Sound Design profile,
//! Weak-Laptop 256 MB tile budget / HW accel / auto-unload mods,
//! multi-monitor pop-out & workspace layouts, and `.cocut` file association.

use egui::Ui;

use crate::EditorApp;
use crate::panels::v1_workspace::{
    HwEncodeChoice, KeymapPreset, TactileProfile, TactileUiEvent, V1WorkspaceState, load_state, save_state,
};
use crate::v1_theme::{self, V1Palette};

/// Renders the full obsidian v1.0 Studio Settings cards inside a panel or Settings modal.
pub fn show(app: &mut EditorApp, ui: &mut Ui) {
    let pal = V1Palette::of_ctx(ui.ctx());
    let mut state = load_state(ui.ctx());

    egui::ScrollArea::vertical().id_salt("v1.settings.scroll").auto_shrink([false, false]).show(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 10.0;
        draw_ai_mcp_card(app, ui, &mut state, pal);
        draw_keymap_card(ui, &mut state, pal);
        draw_input_card(ui, &mut state, pal);
        draw_tactile_card(ui, &mut state, pal);
        draw_performance_card(ui, &mut state, pal);
        draw_monitors_and_assoc_card(app, ui, &mut state, pal);
    });

    save_state(ui.ctx(), state);
}

fn draw_ai_mcp_card(app: &mut EditorApp, ui: &mut Ui, state: &mut V1WorkspaceState, pal: V1Palette) {
    v1_theme::card_frame(pal).show(ui, |ui| {
        v1_theme::section_heading(ui, "AI Agents & MCP Server", pal);
        let enabled = app.agents.allowed(&app.session.prefs.integrations);
        let status = if enabled {
            "Active — AI agents can connect to this CoCut window"
        } else {
            "Off — open AI Integrations to turn on MCP and copy your config"
        };
        ui.label(egui::RichText::new(status).size(11.0).color(if enabled { pal.emerald } else { pal.text_muted }));
        ui.add_space(4.0);
        if v1_theme::cobalt_button(ui, "Open AI Integrations & Copy MCP Config…", pal).clicked() {
            state.settings.show_in_settings = false;
            state.emit(TactileUiEvent::SoftClick);
            let _ = crate::panels::settings::open(app, "integrations");
        }
    });
}

fn draw_keymap_card(ui: &mut Ui, state: &mut V1WorkspaceState, pal: V1Palette) {
    v1_theme::card_frame(pal).show(ui, |ui| {
        v1_theme::section_heading(ui, "Keymap Presets (1-Click)", pal);
        ui.horizontal_wrapped(|ui| {
            for preset in KeymapPreset::ALL {
                let active = state.settings.keymap == preset;
                if v1_theme::pill_button(ui, preset.label(), active, pal).clicked() {
                    state.settings.keymap = preset;
                    state.emit(TactileUiEvent::SoftClick);
                }
            }
        });
        ui.add_space(6.0);
        egui::Grid::new("v1.keymap.summary").num_columns(2).spacing([20.0, 4.0]).show(ui, |ui| {
            for (action, key) in state.settings.keymap.summary_rows() {
                ui.label(egui::RichText::new(action).size(11.0).color(pal.text_muted));
                ui.label(egui::RichText::new(key).size(11.0).monospace().color(pal.text_primary));
                ui.end_row();
            }
        });
    });
}

fn draw_input_card(ui: &mut Ui, state: &mut V1WorkspaceState, pal: V1Palette) {
    v1_theme::card_frame(pal).show(ui, |ui| {
        v1_theme::section_heading(ui, "Touchpad & Pen Input", pal);
        ui.checkbox(&mut state.settings.pinch_zoom, "Touchpad pinch-zoom on canvas & timeline");
        if state.settings.pinch_zoom {
            ui.add(egui::Slider::new(&mut state.settings.pinch_sensitivity, 0.5..=2.0).text("Pinch sensitivity").fixed_decimals(2));
        }
        ui.checkbox(&mut state.settings.pen_pressure, "Pen pressure curve (brush width & opacity)");
        ui.checkbox(&mut state.settings.pen_tilt, "Pen tilt dynamics (calligraphy & chalk nibs)");
    });
}

fn draw_tactile_card(ui: &mut Ui, state: &mut V1WorkspaceState, pal: V1Palette) {
    v1_theme::card_frame(pal).show(ui, |ui| {
        v1_theme::section_heading(ui, "Tactile UI Sound Design", pal);
        ui.horizontal_wrapped(|ui| {
            for profile in TactileProfile::ALL {
                let active = state.settings.tactile_profile == profile;
                if v1_theme::pill_button(ui, profile.label(), active, pal).clicked() {
                    state.settings.tactile_profile = profile;
                    state.emit(TactileUiEvent::DialDetent);
                }
            }
        });
        ui.add_space(4.0);
        ui.add(egui::Slider::new(&mut state.settings.tactile_gain_db, -36.0..=-12.0).text("Master gain (dBFS)").fixed_decimals(0));
        ui.horizontal(|ui| {
            if v1_theme::pill_button(ui, "Test Detent", false, pal).clicked() {
                state.emit(TactileUiEvent::DialDetent);
            }
            if v1_theme::pill_button(ui, "Test Snap", false, pal).clicked() {
                state.emit(TactileUiEvent::MagneticSnap);
            }
            if v1_theme::pill_button(ui, "Test Complete Chime", false, pal).clicked() {
                state.emit(TactileUiEvent::RenderComplete);
            }
        });
    });
}

fn cached_hw_caps() -> &'static cocut_export::hw_accel::HwDeviceCapabilities {
    static CAPS: std::sync::OnceLock<cocut_export::hw_accel::HwDeviceCapabilities> = std::sync::OnceLock::new();
    CAPS.get_or_init(cocut_export::hw_accel::HwDeviceCapabilities::probe)
}

fn draw_performance_card(ui: &mut Ui, state: &mut V1WorkspaceState, pal: V1Palette) {
    let caps = cached_hw_caps();
    v1_theme::card_frame(pal).show(ui, |ui| {
        v1_theme::section_heading(ui, "Weak-Laptop Performance & Hardware Accel", pal);
        ui.horizontal_wrapped(|ui| {
            ui.label(egui::RichText::new("Detected encoder:").size(11.0).color(pal.text_muted));
            let badge_color = if caps.recommended.is_hardware() { pal.emerald } else { pal.text_muted };
            v1_theme::badge_chip(ui, caps.recommended.display_name(), badge_color, pal.bg_canvas);
            ui.label(egui::RichText::new(format!("{} · {} threads", caps.platform, caps.logical_cpus)).size(11.0).color(pal.text_muted));
        });
        if !caps.available_backends.is_empty() {
            ui.horizontal_wrapped(|ui| {
                ui.label(egui::RichText::new("Probed backends:").size(10.5).color(pal.text_muted));
                for backend in &caps.available_backends {
                    let col = if backend.is_hardware() { pal.accent } else { pal.text_muted };
                    v1_theme::badge_chip(ui, backend.display_name(), col, pal.bg_canvas);
                }
            });
        }
        for note in &caps.notes {
            ui.label(egui::RichText::new(note).size(10.5).color(pal.text_dim));
        }
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            ui.label(egui::RichText::new("Tile memory budget:").size(11.0).color(pal.text_muted));
            for mb in [128_u32, 256, 512, 1024] {
                let label = if mb >= 1024 { "1 GB".to_owned() } else { format!("{mb} MB") };
                if v1_theme::pill_button(ui, &label, state.settings.tile_budget_mb == mb, pal).clicked() {
                    state.settings.tile_budget_mb = mb;
                    state.emit(TactileUiEvent::SoftClick);
                }
            }
        });
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            ui.label(egui::RichText::new("Hardware encode:").size(11.0).color(pal.text_muted));
            for hw in HwEncodeChoice::ALL {
                if v1_theme::pill_button(ui, hw.label(), state.settings.hw_encode == hw, pal).clicked() {
                    state.settings.hw_encode = hw;
                    state.emit(TactileUiEvent::SoftClick);
                }
            }
        });
        ui.add_space(4.0);
        ui.checkbox(&mut state.settings.auto_unload_mods, "Auto-unload idle studio mods (0 MB when idle)");
        if state.settings.auto_unload_mods {
            ui.add(egui::Slider::new(&mut state.settings.idle_unload_secs, 30..=600).text("Idle unload (s)"));
        }
        ui.checkbox(&mut state.settings.frame_deadline_60fps, "Cooperative 60 fps frame deadline (16.6 ms)");
    });
}

fn draw_monitors_and_assoc_card(app: &mut EditorApp, ui: &mut Ui, state: &mut V1WorkspaceState, pal: V1Palette) {
    v1_theme::card_frame(pal).show(ui, |ui| {
        v1_theme::section_heading(ui, "Multi-Monitor Layouts & .cocut File Association", pal);
        ui.checkbox(&mut state.settings.multi_monitor_popout, "Enable secondary monitor pop-out windows");
        ui.horizontal_wrapped(|ui| {
            for layout in ["Editorial", "Still Canvas", "Color Suite", "Focus"] {
                if v1_theme::pill_button(ui, layout, app.ui.workspace == layout, pal).clicked() {
                    app.set_workspace(layout);
                    state.emit(TactileUiEvent::StudioMorph);
                }
            }
        });
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            v1_theme::badge_chip(ui, &state.settings.file_assoc_note, pal.emerald, pal.bg_canvas);
            if v1_theme::pill_button(ui, "Copy Windows .reg", false, pal).clicked() {
                ui.ctx().copy_text(cocut_windows_reg_snippet());
                state.settings.file_assoc_note = ".reg copied".to_owned();
                state.emit(TactileUiEvent::SoftClick);
            }
            if v1_theme::pill_button(ui, "Copy Linux .desktop", false, pal).clicked() {
                ui.ctx().copy_text(cocut_linux_desktop_snippet());
                state.settings.file_assoc_note = ".desktop copied".to_owned();
                state.emit(TactileUiEvent::SoftClick);
            }
        });
    });
}

fn cocut_windows_reg_snippet() -> String {
    [
        "Windows Registry Editor Version 5.00",
        "",
        "[HKEY_CURRENT_USER\\Software\\Classes\\.cocut]",
        "@=\"CoCut.Project\"",
        "[HKEY_CURRENT_USER\\Software\\Classes\\CoCut.Project]",
        "@=\"CoCut Studio Project\"",
    ]
    .join("\n")
}

fn cocut_linux_desktop_snippet() -> String {
    [
        "[Desktop Entry]",
        "Name=CoCut",
        "Comment=Unified creative studio",
        "Exec=cocut %f",
        "MimeType=application/x-cocut-project;",
        "Type=Application",
    ]
    .join("\n")
}

#[cfg(test)]
mod tests {
    use crate::panels::v1_settings::{cocut_linux_desktop_snippet, cocut_windows_reg_snippet};
    use crate::panels::v1_workspace::KeymapPreset;

    #[test]
    fn all_five_keymap_presets_have_summary_rows() {
        assert_eq!(KeymapPreset::ALL.len(), 5);
        for preset in KeymapPreset::ALL {
            assert_eq!(preset.summary_rows().len(), 4);
            assert!(!preset.label().is_empty());
        }
    }

    #[test]
    fn file_association_snippets_target_cocut_extension() {
        assert!(cocut_windows_reg_snippet().contains(".cocut"));
        assert!(cocut_linux_desktop_snippet().contains("application/x-cocut-project"));
    }
}
