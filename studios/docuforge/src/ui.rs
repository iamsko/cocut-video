//! Quiet-luxury Obsidian `egui 0.37` workbench for CoCut DocuForge.

use egui::{
    Color32, ColorImage, CornerRadius, Margin, RichText, Stroke, TextureOptions, Ui, vec2,
};

use crate::commands::{DocuForgeSession, DocuSubStudio, render_preview_rgba};

const BG_CANVAS: Color32 = Color32::from_rgb(0x0B, 0x0D, 0x12);
const BG_PANEL: Color32 = Color32::from_rgb(0x13, 0x16, 0x1E);
const BORDER: Color32 = Color32::from_rgb(0x22, 0x27, 0x35);
const INK: Color32 = Color32::from_rgb(0xEC, 0xEF, 0xF4);
const MUTED: Color32 = Color32::from_rgb(0x8C, 0x96, 0xA8);
const ACCENT: Color32 = Color32::from_rgb(0x38, 0xBD, 0xF8);

/// Render the standalone DocuForge 10-in-1 workbench inside any `egui::Ui`.
pub fn show_docuforge_studio(ui: &mut Ui, session: &mut DocuForgeSession) {
    let (pw, ph, rgba) = render_preview_rgba(session, 480, 270);
    let image = ColorImage::from_rgba_unmultiplied([pw as usize, ph as usize], &rgba);
    let tex = ui.ctx().load_texture("docuforge_preview", image, TextureOptions::LINEAR);

    egui::Frame::new()
        .fill(BG_CANVAS)
        .inner_margin(Margin::same(10))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new("DOCUFORGE").strong().size(14.0).color(INK));
                ui.label(RichText::new(session.active_studio.label()).size(12.0).color(ACCENT));
            });
            ui.add_space(6.0);
            show_studio_strip(ui, session);
            ui.add_space(8.0);
            egui::Frame::new()
                .fill(BG_PANEL)
                .corner_radius(CornerRadius::same(6))
                .stroke(Stroke::new(1.0, BORDER))
                .inner_margin(Margin::same(4))
                .show(ui, |ui| {
                    let w = ui.available_width().min(480.0);
                    ui.image((tex.id(), vec2(w, w * 9.0 / 16.0)));
                });
            ui.add_space(6.0);
            show_active_metrics(ui, session);
        });
}

fn show_studio_strip(ui: &mut Ui, session: &mut DocuForgeSession) {
    egui::Frame::new()
        .fill(BG_PANEL)
        .corner_radius(CornerRadius::same(6))
        .stroke(Stroke::new(1.0, BORDER))
        .inner_margin(Margin::same(6))
        .show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                for studio in DocuSubStudio::ALL {
                    let active = session.active_studio == studio;
                    if ui.selectable_label(active, studio.label()).clicked() {
                        session.active_studio = studio;
                    }
                }
            });
        });
}

fn show_active_metrics(ui: &mut Ui, session: &mut DocuForgeSession) {
    let summary = match session.active_studio {
        DocuSubStudio::CrimeScene3d => format!(
            "Room: {} | Mannequins: {} | Sightlines: {}",
            session.crime3d.room.label,
            session.crime3d.mannequins.len(),
            session.crime3d.sightlines.len()
        ),
        DocuSubStudio::EvidenceDesk => format!(
            "Docs: {} | Highlights: {} | Links: {}",
            session.evidence.documents.len(),
            session.evidence.highlights.len(),
            session.evidence.links.len()
        ),
        DocuSubStudio::CinemaData => format!(
            "Chart pts: {} | Stacks: {} | Nodes: {}",
            session.data.chart.values.len(),
            session.data.stacks.len(),
            session.data.nodes.len()
        ),
        DocuSubStudio::PhotoParallax => format!(
            "Planes: {} | Atmosphere: {:?}",
            session.parallax.plane_count, session.parallax.atmosphere
        ),
        DocuSubStudio::PuppetRig2d => format!(
            "Bones: {} | Visemes: {}",
            session.puppet.bones.len(),
            session.puppet.visemes.len()
        ),
        DocuSubStudio::InfiniteZoom => format!(
            "Layers: {} | Octave: {:.2}",
            session.zoom.layers.len(),
            session.zoom.camera.octave
        ),
        DocuSubStudio::HistoryTimeline => format!(
            "Events: {} | Year: {:.1}",
            session.history.events.len(),
            session.history.current_year
        ),
        DocuSubStudio::XrayExploded => format!(
            "Parts: {} | Explode: {:.0}%",
            session.xray.parts.len(),
            session.xray.explode_t * 100.0
        ),
        DocuSubStudio::MotionPhysics => format!(
            "Bodies: {} | Cables: {} | Substeps: {}",
            session.physics.bodies.len(),
            session.physics.cables.len(),
            session.physics.total_substeps
        ),
        DocuSubStudio::StoryDirector => format!(
            "Beats: {} | Chapters: {} | Citations: {}",
            session.story.beats.len(),
            session.story.chapters.len(),
            session.story.citations.len()
        ),
    };
    ui.horizontal(|ui| {
        ui.label(RichText::new(summary).size(11.0).color(MUTED));
        if ui.small_button("Trim Caches").clicked() {
            session.trim_caches();
        }
    });
}
