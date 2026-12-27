//! A compact version panel. All notices travel inside the single executable.
use crate::EditorApp;

const NOTICES: &[(&str, &str)] = &[
    ("Notices", include_str!("../../../../NOTICE")),
    ("MIT", include_str!("../../../../LICENSE-MIT")),
    ("Apache 2.0", include_str!("../../../../LICENSE-APACHE")),
    ("Assets", include_str!("../../../../ATTRIBUTION.md")),
    ("Inter", include_str!("../../../../assets/fonts/OFL-Inter.txt")),
    ("Noto Serif", include_str!("../../../../assets/fonts/OFL-NotoSerif.txt")),
    ("JetBrains Mono", include_str!("../../../../assets/fonts/OFL-JetBrainsMono.txt")),
];

pub(crate) fn show(app: &mut EditorApp, ui: &mut egui::Ui) -> bool {
    let mut open = true;
    let mut close = false;
    egui::Window::new("About CoCut")
        .anchor(egui::Align2::CENTER_CENTER, [0., 0.])
        .collapsible(false)
        .default_width(420.)
        .open(&mut open)
        .show(ui.ctx(), |ui| {
            ui.spacing_mut().item_spacing.y = 10.;
            ui.heading(format!("CoCut {}", crate::os_window::display_version()));
            ui.label("Edit video together in real time.");
            ui.separator();
            ui.collapsing("Software licenses", |ui| {
                egui::ScrollArea::vertical().max_height(260.).show(ui, |ui| {
                    for &(name, notice) in NOTICES {
                        ui.collapsing(name, |ui| {
                            ui.add(egui::Label::new(notice).wrap().selectable(true));
                        });
                    }
                });
            });
            ui.horizontal(|ui| {
                if cfg!(windows) && ui.button("Check for updates").clicked() {
                    app.check_for_update = true;
                    close = true;
                }
                close |= ui.button("Done").clicked();
            });
        });
    open && !close && !ui.input(|i| i.key_pressed(egui::Key::Escape))
}
