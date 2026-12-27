//! Focus puts everyday actions on one row. The finder uses the same action
//! registry, including tools that do not fit the current window width.
use super::{EditorApp, IconId, Mode};
use craft::theme::Rgba;
use craft::ui::buttons::Button;
use craft::ui::style::Variant;
use crate::{dock::PanelKind as Panel, state::Tool};
use craft::ui::bars::{Bar, BarKind};
use craft::ui::contract::{Props as _, Show as _, ShowContainer as _};

#[derive(Clone, Copy)]
enum Action {
    Command(&'static str),
    Panel(Panel),
    Fit,
    Export,
}

struct Item {
    key: &'static str,
    name: &'static str,
    icon: &'static str,
    help: &'static str,
    action: Action,
    width: u16,
}

const fn item(key: &'static str, name: &'static str, icon: &'static str, help: &'static str, action: Action, width: u16) -> Item {
    Item { key, name, icon, help, action, width }
}
use Action::{Command as Cmd, Panel as ShowPanel};
const FIND_ONLY: u16 = u16::MAX;
const TOOLS: &[Item] = &[
    item("add", "Add media", "plus", "Import videos, photos or audio files", Cmd("file.import"), 0),
    item("undo", "Undo", "undo", "Undo the last edit (Ctrl+Z)", Cmd("edit.undo"), 380),
    item("redo", "Redo", "redo", "Restore an edit (Ctrl+Shift+Z)", Cmd("edit.redo"), 445),
    item("select", "Select", "selection_arrow", "Move or trim a clip by dragging its edge (V)", Cmd("tool.selection"), 510),
    item("split", "Split", "scissors", "Cut at the playhead (Ctrl+K)", Cmd("sequence.addEdit"), 320),
    item("title", "Add text", "text", "Click the preview to write a title (T)", Cmd("tool.type"), 585),
    item("captions", "Captions", "captions", "Edit subtitles and transcripts", ShowPanel(Panel::Text), 670),
    item("effects", "Effects", "wand", "Find transitions, filters and video effects", ShowPanel(Panel::Effects), 755),
    item("audio", "Audio", "audio", "Adjust dialogue, sound and music", ShowPanel(Panel::EssentialSound), 840),
    item("color", "Color", "web_colors", "Adjust light, contrast and color", ShowPanel(Panel::LumetriColor), 930),
    item("fit", "Fit timeline", "maximize_2", "Zoom to see the full sequence", Action::Fit, 1100),
    item("clip", "Clip settings", "pointer", "Select a clip to change its scale, position or rotation", ShowPanel(Panel::Properties), FIND_ONLY),
    item("speed", "Change speed", "clock", "Drag the edge of a clip to stretch or shorten it (R)", Cmd("tool.rateStretch"), FIND_ONLY),
    item("razor", "Razor", "scissors", "Click a clip where you want to cut it (C)", Cmd("tool.razor"), FIND_ONLY),
    item("media", "Media", "film", "Show the project's files and folders", ShowPanel(Panel::Project), FIND_ONLY),
    item("mix", "Mix tracks", "volume", "Balance volume across audio tracks", ShowPanel(Panel::AudioTrackMixer), FIND_ONLY),
    item("speech", "Text to speech", "audio", "Create narration or a voiceover from a script", ShowPanel(Panel::TextToSpeech), FIND_ONLY),
    item("controls", "Effect controls", "wand", "Adjust motion, opacity and keyframes", ShowPanel(Panel::EffectControls), FIND_ONLY),
    item("history", "History", "clock", "Review your edits and return to an earlier step", ShowPanel(Panel::History), FIND_ONLY),
    item("notes", "Project notes", "text", "Write notes about your edit", ShowPanel(Panel::ProjectNotes), FIND_ONLY),
    item("export", "Export video", "export", "Choose quality and save the finished movie", Action::Export, FIND_ONLY),
];

fn enabled(app: &EditorApp, action: Action) -> bool {
    match action {
        Action::Command(cmd) => crate::menus::state_of(app, cmd).0,
        Action::Fit | Action::Export => app.session.active_sequence().is_some(),
        Action::Panel(_) => true,
    }
}

fn run(app: &mut EditorApp, ctx: &egui::Context, action: Action) {
    match action {
        Action::Panel(p) => app.show_panel(p),
        Action::Fit => app.ui.timeline.fit_requested = true,
        Action::Export => app.set_mode(Mode::Export),
        Action::Command(cmd) => {
            if let Err(e) = crate::menus::invoke(app, ctx, cmd, serde_json::json!({})) {
                app.status(e);
            }
        }
    }
}

fn matches_query(item: &Item, query: &str) -> bool {
    let text = format!("{} {}", item.name, item.help).to_lowercase();
    query.split_whitespace().all(|word| text.contains(word))
}

fn finder(app: &EditorApp, ctx: &egui::Context, start: bool) -> Option<Action> {
    let id = egui::Id::unique("cocut.focus.finder");
    let mut query = if start { String::new() } else { ctx.data_mut(|d| d.remove_temp::<String>(id))? };
    let mut open = true;
    let mut chosen = None;
    let bounds = ctx.content_rect();
    let width = (bounds.width() - 52.).clamp(180., 444.);
    egui::Window::new("Find tools")
        .id(id.with("panel"))
        .open(&mut open)
        .collapsible(false)
        .resizable(false)
        .default_width(width)
        .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
        .show(ctx, |ui| {
            ui.set_width(width);
            ui.spacing_mut().item_spacing.y = 6.;
            let search = ui.add(egui::TextEdit::singleline(&mut query).desired_width(width).hint_text("Search for a tool, like split, speed or subtitles"));
            if start {
                search.request_focus();
            }
            let enter = search.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            let words = query.trim().to_lowercase();
            let mut results = 0;
            egui::ScrollArea::vertical().max_height((bounds.height() * 0.55).min(384.)).auto_shrink([false, false]).show(ui, |ui| {
                for item in TOOLS.iter().filter(|item| words.is_empty() || matches_query(item, &words)) {
                    let active = enabled(app, item.action);
                    // This is an egui window outside the dock. Use its own row IDs,
                    // so the same command in the toolbar cannot own this interaction.
                    let clicked = ui
                        .push_id(item.key, |ui| {
                            let mut button = egui::Button::new(egui::RichText::new(item.name).size(13.))
                                .min_size(egui::vec2(ui.available_width(), 36.))
                                .corner_radius(6)
                                .truncate();
                            if width >= 390. {
                                button = button.shortcut_text(egui::RichText::new(item.help).size(11.).weak());
                            }
                            ui.add_enabled(active, button).on_hover_text(item.help).clicked()
                        })
                        .inner;
                    if active && (clicked || (enter && results == 0)) {
                        chosen = Some(item.action);
                    }
                    results += 1;
                }
                if results == 0 {
                    ui.add_space(12.);
                    ui.label("No matching tools. Try a shorter search or open Menu.");
                }
            });
        });
    if open && chosen.is_none() && !ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
        ctx.data_mut(|d| d.insert_temp(id, query));
    }
    chosen
}

pub(crate) fn focus_tools(app: &mut EditorApp, ui: &mut egui::Ui, rect: egui::Rect) -> f32 {
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(rect).id_salt("focus.actions"));
    let mut picked = None;
    let mut open_finder = false;
    let wide = rect.width() >= 1010.;
    Bar::new("Editing tools", BarKind::Tool)
        .automation_key("focus.tools")
        .trailing(|ui, _| {
            open_finder =
                Button::new("Find tools").icon(IconId::new("search")).automation_key("focus.find").tooltip("Search by task or tool name").show(ui).clicked();
        })
        .show(&mut child, |ui, _| {
            for item in TOOLS.iter().filter(|item| item.width != FIND_ONLY && rect.width() >= item.width as f32) {
                if wide && matches!(item.key, "undo" | "select" | "title" | "fit") {
                    ui.add_space(7.);
                    ui.separator();
                    ui.add_space(7.);
                }
                let on = matches!((item.key, app.ui.tool), ("select", Tool::Selection) | ("title", Tool::Type));
                let mut b = Button::new(item.name)
                    .enabled(enabled(app, item.action))
                    .variant(if on { Variant::SECONDARY } else { Variant::GHOST })
                    .tooltip(item.help)
                    .automation_key(format!("focus.{}", item.key));
                if wide || item.key == "add" {
                    b = b.icon(IconId::new(item.icon));
                }
                if item.key == "add" {
                    b = b.tint(Rgba([154, 235, 206, 255]));
                }
                if b.show(ui).clicked() {
                    picked = Some(item.action);
                }
            }
        });
    if let Some(action) = picked.or_else(|| finder(app, ui.ctx(), open_finder)) {
        run(app, ui.ctx(), action);
    }
    child.min_rect().bottom().clamp(rect.top() + 30.0, rect.bottom() - 180.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn focus_tool_catalogue_is_searchable_and_has_stable_unique_keys() {
        for (i, tool) in TOOLS.iter().enumerate() {
            assert!(!TOOLS[..i].iter().any(|t| t.key == tool.key));
            assert!(matches_query(tool, &tool.name.to_lowercase()));
        }
        assert!(TOOLS.iter().any(|t| t.key == "captions" && matches_query(t, "subtitles")));
        assert!(TOOLS.iter().any(|t| t.key == "effects" && matches_query(t, "video filt")));
    }
}
