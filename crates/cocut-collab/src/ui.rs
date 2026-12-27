//! The Collaborate window and its button.

use crate::{Collab, Role, saved};
use cocut_engine::Session;
use eframe::egui::{self, Color32, RichText};
use std::path::{Path, PathBuf};
use std::time::Instant;

pub struct CollabUi {
    pub open: bool,
    name: String,
    receive: bool,
    remember_host: bool,
    remember_invite: bool,
    loaded: Option<(u64, Option<String>)>,
    host_file: Option<PathBuf>,
    invites: Vec<(PathBuf, String)>,
    join_text: String,
    copied: Option<Instant>,
}

fn data_dir() -> std::path::PathBuf {
    let home = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")).map(std::path::PathBuf::from).unwrap_or_else(std::env::temp_dir);
    home.join(".cocut")
}

/// The name collaborators see: `COCUT_USER`, else the saved one, else the OS user name.
pub fn saved_name() -> String {
    if let Ok(n) = std::env::var("COCUT_USER")
        && !n.trim().is_empty()
    {
        return n.trim().to_string();
    }
    std::fs::read_to_string(data_dir().join("user.txt"))
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .or_else(|| std::env::var("USERNAME").or_else(|_| std::env::var("USER")).ok())
        .unwrap_or_else(|| "Me".into())
}

fn save_name(n: &str) {
    let d = data_dir();
    let _ = std::fs::create_dir_all(&d);
    let _ = std::fs::write(d.join("user.txt"), n);
}

/// A colour per person, the same on every machine.
pub fn person_color(name: &str) -> Color32 {
    const C: [Color32; 6] = [
        Color32::from_rgb(139, 92, 246),
        Color32::from_rgb(34, 211, 238),
        Color32::from_rgb(244, 114, 182),
        Color32::from_rgb(250, 204, 21),
        Color32::from_rgb(52, 211, 153),
        Color32::from_rgb(251, 146, 60),
    ];
    let h = name.bytes().fold(7u32, |a, b| a.wrapping_mul(31).wrapping_add(u32::from(b)));
    C[(h % C.len() as u32) as usize]
}

impl Default for CollabUi {
    fn default() -> Self {
        Self {
            open: false,
            name: saved_name(),
            receive: false,
            remember_host: false,
            remember_invite: false,
            loaded: None,
            host_file: None,
            invites: vec![],
            join_text: String::new(),
            copied: None,
        }
    }
}

fn fmt_time(secs: f64) -> String {
    let s = secs.max(0.0);
    format!("{:02}:{:02}:{:02}", (s / 3600.0) as u64, ((s / 60.0) as u64) % 60, (s as u64) % 60)
}

fn primary(ui: &mut egui::Ui, label: &str, enabled: bool) -> bool {
    let mut button = egui::Button::new(RichText::new(label).strong()).min_size(egui::vec2(ui.available_width(), 34.0)).corner_radius(7);
    if enabled {
        button = egui::Button::new(RichText::new(label).strong().color(Color32::WHITE))
            .min_size(egui::vec2(ui.available_width(), 34.0))
            .corner_radius(7)
            .fill(Color32::from_rgb(103, 70, 208));
    }
    ui.add_enabled(enabled, button).clicked()
}

fn hint(ui: &mut egui::Ui, text: &str) {
    ui.add(egui::Label::new(RichText::new(text).size(12.5).weak()).wrap());
}

fn access_choice(ui: &mut egui::Ui, c: &mut Collab) {
    ui.horizontal_wrapped(|ui| {
        ui.label("New guests");
        ui.radio_value(&mut c.guests_edit, true, "can edit");
        ui.radio_value(&mut c.guests_edit, false, "can only watch");
    });
}

impl CollabUi {
    pub fn name(&self) -> &str {
        &self.name
    }

    /// The only entry point to the panel lives in the editor's header.
    pub fn show(&mut self, ctx: &egui::Context, c: &mut Collab, s: &mut Session, editing: bool) {
        if !self.open || c.role != Role::Solo {
            self.loaded = None;
        }
        if !self.open {
            self.copied = None;
            return;
        }
        let mut open = true;
        let screen = ctx.content_rect();
        let width = (screen.width() - 60.0).clamp(230., 392.);
        egui::Window::new(RichText::new("Live editing").strong())
            .id(egui::Id::unique("cocut.collab"))
            .open(&mut open)
            .default_width(width)
            .resizable(false)
            .collapsible(false)
            .anchor(egui::Align2::RIGHT_TOP, [-14.0, 52.0])
            .show(ctx, |ui| {
                ui.set_width(width);
                egui::ScrollArea::vertical().max_height((screen.height() - 120.).max(140.)).show(ui, |ui| {
                    egui::Frame::NONE.inner_margin(9).show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.spacing_mut().item_spacing.y = 9.;
                        ui.spacing_mut().button_padding = egui::vec2(9., 5.);
                        self.window(ui, c, s, editing);
                    });
                });
            });
        self.open &= open;
    }

    pub fn button_label(c: &Collab) -> String {
        match c.role {
            Role::Solo => "Share".into(),
            Role::Joining => "Joining…".into(),
            Role::Hosting | Role::Guest => format!("Share · {}", c.peers.len()),
        }
    }

    fn window(&mut self, ui: &mut egui::Ui, c: &mut Collab, s: &mut Session, editing: bool) {
        match c.role {
            Role::Solo => self.solo(ui, c, s, editing),
            Role::Joining => {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label("Connecting to your friend…");
                });
                if ui.button("Cancel").clicked() {
                    c.leave(s);
                }
            }
            Role::Hosting | Role::Guest => self.live(ui, c, s),
        }
        if let Some(e) = c.error.as_deref() {
            ui.add(egui::Label::new(RichText::new(e).strong()).wrap());
            if ui.small_button("Dismiss").clicked() {
                c.error = None;
            }
        }
        if !c.log.is_empty() {
            ui.collapsing("Activity", |ui| {
                for line in c.log.iter().rev().take(6) {
                    ui.add(egui::Label::new(RichText::new(line).size(12.5)).wrap());
                }
            });
        }
    }

    fn reload(&mut self, c: &mut Collab, s: &Session) {
        self.invites = saved::entries();
        self.invites.sort_by_cached_key(|(_, name)| name.to_lowercase());
        self.host_file = s.path.as_deref().and_then(|p| Path::new(p).canonicalize().ok()).and_then(|p| saved::host_path(&p).ok()).filter(|p| p.is_file());
        self.loaded = Some((s.document_epoch, s.path.clone()));
        self.remember_host = false;
        self.remember_invite = false;
        self.copied = None;
        if self.host_file.is_some() {
            c.guests_edit = false;
        }
    }

    fn solo(&mut self, ui: &mut egui::Ui, c: &mut Collab, s: &mut Session, editing: bool) {
        if self.loaded.as_ref().is_none_or(|(epoch, path)| *epoch != s.document_epoch || path != &s.path) {
            self.reload(c, s);
        }
        ui.horizontal(|ui| {
            let width = (ui.available_width() - ui.spacing().item_spacing.x) * 0.5;
            for (receive, label) in [(false, "Share"), (true, "Receive")] {
                let selected = self.receive == receive;
                let button = egui::Button::new(RichText::new(label).strong()).selected(selected).corner_radius(7);
                if ui.add_sized([width, 34.], button).clicked() && !selected {
                    self.receive = receive;
                    c.error = None;
                    // Refresh on tab changes so invites saved by another window are visible.
                    self.reload(c, s);
                }
            }
        });
        ui.add_space(1.);
        if self.receive {
            self.receive_ui(ui, c, s);
        } else if editing {
            self.share_ui(ui, c, s);
        } else {
            ui.label(RichText::new("Open a project to share it").strong().size(16.));
            ui.label("Have a link from a friend? Choose Receive above.");
        }
        ui.separator();
        ui.horizontal(|ui| {
            ui.label("Your name");
            let field = egui::TextEdit::singleline(&mut self.name).desired_width(f32::INFINITY).margin(5);
            if ui.add(field).changed() && !self.name.trim().is_empty() {
                save_name(self.name.trim());
            }
        });
        if c.role == Role::Solo && !self.name.trim().is_empty() {
            c.me = self.name.trim().to_string();
        }
        hint(ui, concat!("Both of you need CoCut ", env!("CARGO_PKG_VERSION"), "."));
    }

    fn receive_ui(&mut self, ui: &mut egui::Ui, c: &mut Collab, s: &mut Session) {
        ui.label(RichText::new("Join a friend").strong().size(16.));
        let field = ui.add(egui::TextEdit::singleline(&mut self.join_text).hint_text("Paste your friend’s invite link").desired_width(f32::INFINITY).margin(8));
        let enter = field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        if field.changed() {
            c.error = None;
        }
        if cfg!(windows) {
            ui.checkbox(&mut self.remember_invite, "Remember this invite on this PC");
        }
        let clean = !s.is_dirty();
        if !clean {
            ui.label("Save your changes before joining another project.");
        }
        let ready = clean && !self.join_text.trim().is_empty();
        if (primary(ui, "Join project", ready) || enter) && ready {
            c.error = None;
            match c.join_with(s, self.join_text.trim(), self.remember_invite) {
                Ok(()) => self.join_text.clear(),
                Err(e) => c.error = Some(e),
            }
        }
        if self.invites.is_empty() {
            return;
        }
        ui.separator();
        ui.label(RichText::new("Saved projects").strong());
        hint(ui, "Ask your friend to resume sharing first.");
        for (file, name) in &self.invites {
            ui.push_id(file, |ui| {
                ui.horizontal(|ui| {
                    let width = (ui.available_width() - 166.).max(48.);
                    let title = if name.trim().is_empty() { "Shared project" } else { name.as_str() };
                    ui.add_sized([width, 24.], egui::Label::new(title).truncate()).on_hover_text(title);
                    if ui.add_enabled(clean, egui::Button::new("Reconnect")).clicked() {
                        c.error = None;
                        match saved::load(file) {
                            Ok(saved::Record::Invite { link, .. }) => {
                                // Restore the current link format. Both peers still verify the version.
                                if let Err(e) = c.join(s, &link.to_string()) {
                                    c.error = Some(e);
                                }
                            }
                            _ => {
                                c.error = Some("Could not open this invite. Ask your friend for a new link.".into());
                                self.loaded = None;
                            }
                        }
                    }
                    if ui.small_button("Forget").on_hover_text("Remove this invite from this PC").clicked() {
                        if std::fs::remove_file(file).is_err() {
                            c.error = Some("Could not forget this invite.".into());
                        }
                        self.loaded = None;
                    }
                });
            });
        }
    }

    fn share_ui(&mut self, ui: &mut egui::Ui, c: &mut Collab, s: &mut Session) {
        ui.label(RichText::new("Share this project").strong().size(16.));
        ui.add(egui::Label::new(s.project.name.as_str()).truncate()).on_hover_text(&s.project.name);
        access_choice(ui, c);
        if let Some(file) = &self.host_file {
            hint(ui, "Anyone with your saved link can reconnect when you resume.");
            if primary(ui, "Resume sharing", true) {
                if let Err(e) = c.saved_room(s, true) {
                    c.leave(s);
                    c.error = Some(e);
                    self.loaded = None;
                }
            }
            ui.collapsing("Manage link", |ui| {
                hint(ui, "Revoke the old link to start fresh with a new one.");
                if ui.button("Revoke saved link").clicked() {
                    if std::fs::remove_file(file).is_err() {
                        c.error = Some("Could not revoke this link.".into());
                    }
                    self.loaded = None;
                }
            });
            return;
        }
        if cfg!(windows) {
            if s.path.is_some() {
                ui.checkbox(&mut self.remember_host, "Remember this project on this PC");
                if self.remember_host {
                    hint(ui, "Next time, open this project and choose Resume sharing.");
                }
            } else {
                hint(ui, "Save the project first if you want to reuse this link later.");
            }
        }
        if primary(ui, "Create & copy link", true) {
            let result = if self.remember_host { c.saved_room(s, false) } else { c.host(s, Some("127.0.0.1")).and_then(|_| c.share_online()) };
            match result {
                Ok(link) => {
                    ui.ctx().copy_text(link);
                    self.copied = Some(Instant::now());
                }
                Err(e) => {
                    c.leave(s);
                    c.error = Some(e);
                    self.loaded = None;
                }
            }
        }
        hint(ui, "Anyone with the link can join while you share. Send it privately.");
    }

    fn live(&mut self, ui: &mut egui::Ui, c: &mut Collab, s: &mut Session) {
        let hosting = c.role == Role::Hosting;
        let title = if hosting {
            "You're sharing this project"
        } else if c.can_edit() {
            "Editing together"
        } else {
            "Watching live"
        };
        ui.label(RichText::new(title).strong().size(16.));
        if hosting {
            if let Some(link) = c.invite() {
                if primary(ui, "Copy invite link", true) {
                    ui.ctx().copy_text(link.clone());
                    self.copied = Some(Instant::now());
                }
                if self.copied.is_some_and(|t| t.elapsed().as_secs_f32() < 4.) {
                    ui.label("Link copied. Send it privately to your friend.");
                } else {
                    hint(ui, "Keep CoCut open while your friend is connected.");
                }
                ui.collapsing("Invite link", |ui| {
                    hint(ui, "Anyone with this link can join while you share.");
                    ui.add(egui::Label::new(RichText::new(link).monospace().size(12.)).wrap().selectable(true));
                });
            }
            access_choice(ui, c);
        } else if !c.can_edit() {
            ui.label("Only the host can give you editing access.");
        } else if c.pending() > 0 {
            ui.label("Sending your changes…");
        } else {
            hint(ui, "Undo and Redo only affect your edits.");
        }
        ui.separator();
        ui.label(RichText::new(format!("People ({})", c.peers.len())).strong());
        for p in c.peers() {
            ui.push_id(&p.name, |ui| {
                ui.horizontal(|ui| {
                    let (r, _) = ui.allocate_exact_size(egui::vec2(9., 9.), egui::Sense::hover());
                    ui.painter().circle_filled(r.center(), 4.5, person_color(&p.name));
                    let me = p.name == c.me;
                    let label = if me { format!("{} (you)", p.name) } else { p.name.clone() };
                    let width = (ui.available_width() - if hosting && !me { 160. } else { 0. }).max(50.);
                    let name = egui::Label::new(RichText::new(label).strong()).truncate();
                    let info = ui.add_sized([width, 22.], name);
                    info.on_hover_ui(|ui| {
                        ui.label(&p.name);
                        ui.monospace(fmt_time(p.playhead));
                        if p.selected > 0 {
                            ui.label(format!("{} selected", p.selected));
                        }
                        if !p.doing.is_empty() {
                            ui.label(&p.doing);
                        }
                    });
                    if hosting && !me {
                        let mut can = c.may_edit(&p.name);
                        if ui.checkbox(&mut can, "Can edit").changed() {
                            c.set_can_edit(&p.name, can);
                        }
                        if ui.small_button("Remove").on_hover_text("Disconnect now. They can still rejoin with the link.").clicked() {
                            c.remove_person(&p.name);
                        }
                    }
                });
            });
        }
        if let Some(n) = c.net() {
            for (path, got, total) in n.transfers() {
                ui.label(format!("Receiving {}", crate::file_name(&path)));
                ui.add(egui::ProgressBar::new(if total == 0 { 0. } else { got as f32 / total as f32 }).show_percentage());
            }
        }
        ui.separator();
        if let Some(file) = c.saved_host.clone() {
            if ui.button("Pause sharing").clicked() {
                c.leave(s);
            }
            hint(ui, "Pause to disconnect everyone and keep the link for next time.");
            ui.collapsing("Manage link", |ui| {
                hint(ui, "End this session and permanently disable the current link.");
                if ui.button("Stop & revoke link").clicked() {
                    c.leave(s);
                    if std::fs::remove_file(file).is_err() {
                        c.error = Some("Sharing stopped. Could not revoke the saved link.".into());
                    }
                }
            });
        } else {
            let label = if hosting { "Stop sharing (the link stops working)" } else { "Leave" };
            if ui.button(label).clicked() {
                c.leave(s);
            }
        }
    }
}
