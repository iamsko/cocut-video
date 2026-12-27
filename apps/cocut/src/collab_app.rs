//! CoCut Video: standalone video editor, Hollywood FX Lab, DocuForge, and Storyboard host with live co-editing.

use std::sync::Arc;
use std::time::Duration;

use cocut_collab::Collab;
use cocut_collab::ui::CollabUi;
use cocut_ui_egui::EditorApp;
use cocut_ui_egui::state::Mode;

pub struct CoCutApp {
    inner: EditorApp,
    collab: Collab,
    panel: CollabUi,
    updater: crate::updater::Updater,
}

impl CoCutApp {
    pub fn new(inner: EditorApp, ctx: &egui::Context) -> Self {
        let panel = CollabUi::default();
        let wake = ctx.clone();
        let collab = Collab::new(panel.name(), Arc::new(move || wake.request_repaint()));
        Self {
            inner,
            collab,
            panel,
            updater: Default::default(),
        }
    }

    /// Join the session of a clicked invite link.
    pub fn join(&mut self, link: &str) {
        self.panel.open = true;
        if let Err(e) = self.collab.join(&mut self.inner.session, link) {
            self.collab.error = Some(e);
        }
    }

    /// Execute a command queued by the Universal Command Palette or Asset Shelf.
    fn drain_pending_studio_command(&mut self, ctx: &egui::Context) {
        let Some((_mode, id, params)) = self.inner.pending_studio_command.take() else {
            return;
        };
        if let Err(err) = self.inner.session.execute(&id, params) {
            self.inner.status(format!("{id}: {err}"));
        }
        ctx.request_repaint();
    }
}

impl eframe::App for CoCutApp {
    fn raw_input_hook(&mut self, ctx: &egui::Context, raw_input: &mut egui::RawInput) {
        self.inner.raw_input_hook_with_studio(ctx, raw_input, None);
    }

    fn logic(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        let joined = self.collab.role() == cocut_collab::Role::Joining;
        self.collab.pump(&mut self.inner.session);
        // A guest that just received the shared project enters the editor directly.
        if joined && self.collab.role() == cocut_collab::Role::Guest {
            self.inner.ui.mode = Mode::Edit;
        }
        if std::mem::take(&mut self.inner.share_clicked) {
            self.panel.open = !self.panel.open;
        }
        self.inner.share_label = Some(CollabUi::button_label(&self.collab));
        self.inner.logic(ctx, frame);
        self.drain_pending_studio_command(ctx);
        if self.collab.role() != cocut_collab::Role::Solo {
            ctx.request_repaint_after(Duration::from_millis(120));
        }
    }

    fn on_exit(&mut self) {
        self.collab.leave(&mut self.inner.session);
        self.inner.on_exit();
        self.updater.on_exit();
    }

    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        self.inner.ui_with_split_studios(ui, frame, None, None);
        let editing = self.inner.ui.mode != Mode::Home;
        let ctx = ui.ctx().clone();
        self.panel.show(&ctx, &mut self.collab, &mut self.inner.session, editing);
        if !crate::launch_profile::current().is_nightly() {
            if std::mem::take(&mut self.inner.check_for_update) {
                self.updater.request_check(&ctx);
            }
            self.updater.show(&ctx, &self.inner, self.collab.role() == cocut_collab::Role::Solo && !self.panel.open);
        }
    }
}
