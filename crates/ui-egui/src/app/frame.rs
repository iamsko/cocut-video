use craft::ui::bars::{Bar, BarBackgroundPress, BarKind, StatusMessage, StatusProgress};
use craft::ui::contract::{Bind, BodyCx, ShowContainer as _};
use craft::ui::dialog::Prompt;
use craft::ui::notices::NoticeCenter;
use craft::ui::popover::DropVeil;
use craft::ui::runtime::env::WindowKey;
use craft::ui::sections::{DialogRole, FooterButton};
use craft::ui::shell::{AppShell, ScreenMode};

use super::{EditorApp, Tick, header, panels, state, updates_ui};
use crate::i18n::{I18N, lang};

impl EditorApp {
    // ---------------------------------------------------------------- frame

    /// Settings ▸ Media ▸ Automatically refresh growing files: every *Refresh growing files every*
    /// seconds, and as soon as the window comes back to the front (after a render in another app),
    /// stamp the project's media files on a worker thread and read the changed ones again
    /// ([`cocut_engine::media_watch`]).
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn tick_media_refresh(&mut self, ctx: &egui::Context, now: f64) {
        if let Some(r) = self.session.poll_media_scan() {
            match r {
                Ok(r) => {
                    if let Some(n) = r["refreshed"].as_array().map(Vec::len).filter(|n| *n > 0) {
                        self.status(format!("Refreshed {n} media item(s) changed on disk"));
                    }
                }
                Err(e) => self.status(e.to_string()),
            }
        }
        let media = &self.session.prefs.media;
        let (on, every) = (media.refresh_growing_files, f64::from(media.growing_refresh_seconds.max(1)));
        let (last_key, focus_key) = (egui::Id::unique("mediaWatch.lastScan"), egui::Id::unique("mediaWatch.focused"));
        let focused = self.native_window_focused.unwrap_or(false);
        let was_focused: bool = ctx.data(|d| d.get_temp(focus_key)).unwrap_or(focused);
        ctx.data_mut(|d| d.insert_temp(focus_key, focused));
        if !on || !cocut_engine::media_watch::has_media_files(&self.session.project) {
            return;
        }
        let last: f64 = ctx.data(|d| d.get_temp(last_key)).unwrap_or(f64::NEG_INFINITY);
        if now - last >= every || (focused && !was_focused) {
            ctx.data_mut(|d| d.insert_temp(last_key, now));
            self.session.start_media_scan();
        }
        let wait = if self.session.media_scan.is_some() { 0.1 } else { (every - (now - last)).clamp(0.1, every) };
        ctx.request_repaint_after(std::time::Duration::from_secs_f64(wait));
    }

    /// The document's title: the held title of a capture first, else the project name, marked
    /// "Edited" while it has unsaved changes. The header and the window title show the same text.
    pub fn document_title(&self) -> String {
        if let Some(title) = &self.holds.title_override {
            return title.clone();
        }
        // With no project open the window is the app's (CoCut Nightly in the nightly build).
        if !self.project_open() {
            return crate::os_window::name().into();
        }
        if self.session.is_dirty() { tlf!("{name} - Edited", name = self.session.project.name) } else { self.session.project.name.clone() }
    }

    /// Top-level UI pass: honor the injected panic test hook, then lay out the window on one
    /// `AppShell` (header, body by mode, status bar) and show what draws over it.
    pub(super) fn frame(&mut self, ui: &mut egui::Ui) {
        self.frame_with_studios(ui, None, None);
    }

    /// [`Self::frame`] with the host's Motion workspace: `motion` draws the body while the mode is
    /// [`state::Mode::Motion`] (with none, that body stays empty).
    pub(super) fn frame_with_motion(&mut self, ui: &mut egui::Ui, motion: Option<&mut dyn FnMut(&mut egui::Ui)>) {
        self.frame_with_studios(ui, motion, None);
    }

    /// [`Self::frame`] with optional primary and secondary embedded studio closures for Split View.
    pub(super) fn frame_with_studios(
        &mut self,
        ui: &mut egui::Ui,
        mut primary_studio: Option<&mut dyn FnMut(&mut egui::Ui)>,
        mut secondary_studio: Option<&mut dyn FnMut(&mut egui::Ui)>,
    ) {
        if std::mem::take(&mut self.panic_next_frame) {
            crate::injected_fault("injected UI fault");
        }
        let ctx = ui.ctx().clone();
        self.settle_project_open();
        // Text to Speech panel selection and its repaint cadence are presentation state; they do
        // not poll a background queue.
        panels::tts::follow_selection(self);
        panels::graphics::session::reconcile(self);
        // One request per bring-forward: this pass's dock runs all pass it, and a later pass does
        // not take the stacking back.
        self.dock_focus_pass = self.dock_focus.take();
        self.dock_raise_pass = self.dock_raise.take();
        if self.ui.tts.pending.is_some() || self.ui.tts.download_job.is_some() {
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
        }
        // Embedded studios (Vector, Photo, Develop, Motion) draw their own status bar, so hide CoCut's
        // bottom status bar while they show unless a CoCut background job or toast message needs attention.
        let show_status_bar = self.ui.show_status_bar
            && ((!self.ui.mode.is_embedded_studio() && self.ui.mode != state::Mode::Home)
                || self.background_job_running()
                || !self.ui.status.is_empty());
        let hint = if show_status_bar { self.status_text(ui) } else { String::new() };
        let job = self.running_job();
        // asked every frame though shown once a second: each call is also a reading of the job's speed
        let eta = job.as_ref().and_then(|job| job.progress.eta());
        let mut cancel_job = false;
        let mut surface_clicked = false;
        let screen = if self.ui.fullscreen_program { ScreenMode::FullScreen } else { ScreenMode::Standard };
        let title = self.document_title();
        let show_header = self.ui.show_header;

        panels::audio_fx_editor::sync(self, &ctx);
        let shown = AppShell::new(WindowKey::main())
            .screen_mode(Bind::given(screen))
            .window_title(title)
            .title_bar_if(show_header, |_: &EditorApp| None, |ui, cx: &mut BodyCx<'_>, app: &mut EditorApp| header::show(app, ui, cx))
            .status(
                show_status_bar,
                |_: &EditorApp| None,
                |ui, _, _: &mut EditorApp| {
                    // A click on the bar beside the message dismisses it, as production did.
                    let bar = Bar::new("", BarKind::Status)
                        .background_press(BarBackgroundPress::Click)
                        .trailing(|ui, _| {
                            let Some(job) = &job else { return };
                            let fraction = job.progress.fraction().clamp(0.0, 1.0);
                            let verb = if matches!(job.kind, cocut_engine::JobKind::Preview | cocut_engine::JobKind::AudioPreview) {
                                I18N.t(lang(), &job.label).to_string()
                            } else if job.label.starts_with("Downloading ") {
                                // a speech model download (G19): it is not an export
                                tl!("Downloading").to_string()
                            } else if let Some(clip) = job.label.strip_prefix("Stabilizing ") {
                                format!("{} {clip}", tl!("Stabilizing"))
                            } else {
                                tl!("Exporting").to_string()
                            };
                            let progress = StatusProgress::new(format!("{verb}…"), Some(fraction))
                                .remaining(eta)
                                .cancel(tl!("Cancel").to_string())
                                .automation_key("status.job");
                            cancel_job |= progress.show(ui).cancelled;
                        })
                        .show(ui, |ui, _| {
                            StatusMessage::new(hint.clone()).automation_key("status.text").show(ui);
                        });
                    surface_clicked |= bar.output.surface_clicked;
                },
            )
            .body(|ui, _, app: &mut EditorApp| {
                panels::dialogs::windows(app, ui);
                if app.ui.fullscreen_program {
                    // The backdrop and the hidden pointer of `ScreenMode::FullScreen` belong to the framework shell's full-screen mode; the body draws the monitor only.
                    let full = ui.max_rect();
                    panels::monitor::show(app, ui, full, panels::monitor::Which::Program);
                    return;
                }
                let full_rect = ui.max_rect();
                let (shelf_split, drawer_rect) = panels::asset_shelf::split_body_rect(app, full_rect);
                let layout = panels::v1_workspace::partition_body(app, &ctx, shelf_split);
                let rect = layout.main;
                if let Some(rail_rect) = layout.rail {
                    panels::v1_morph_bar::show_rail(app, ui, rail_rect);
                }
                if let Some(inspector_rect) = layout.inspector {
                    panels::v1_morph_bar::show_drawer(ui, inspector_rect);
                }
                if let Some(nodes_rect) = layout.nodes {
                    panels::v1_workspace::show_nodes_drawer(ui, nodes_rect);
                }
                if let Some(tl_rect) = layout.still_timeline {
                    panels::v1_workspace::show_still_timeline_drawer(app, ui, tl_rect);
                }
                let ws_snap = panels::v1_workspace::load_state(&ctx);
                let can_split = !matches!(app.ui.mode, state::Mode::Home | state::Mode::Import | state::Mode::Export)
                    && rect.width() >= 520.0;
                let active_split = if can_split { ws_snap.split_studio } else { None };
                let (primary_rect, divider_rect, secondary_rect) = if active_split.is_some() {
                    let ratio = ws_snap.split_ratio.clamp(0.25, 0.75);
                    let div_w = crate::v1_theme::SPLIT_DIVIDER_WIDTH;
                    let split_x = (rect.left() + (rect.width() - div_w) * ratio)
                        .clamp(rect.left() + rect.width() * 0.25, rect.right() - rect.width() * 0.25 - div_w);
                    let left = egui::Rect::from_min_max(rect.min, egui::pos2(split_x, rect.bottom()));
                    let div = egui::Rect::from_min_max(egui::pos2(split_x, rect.top()), egui::pos2(split_x + div_w, rect.bottom()));
                    let right = egui::Rect::from_min_max(egui::pos2(split_x + div_w, rect.top()), rect.max);
                    (left, Some(div), Some(right))
                } else {
                    (rect, None, None)
                };

                if let Some(div_rect) = divider_rect {
                    let hit_rect = div_rect.expand2(egui::vec2(3.0, 0.0));
                    let resp = ui
                        .interact(hit_rect, ui.make_persistent_id("v2.split.divider"), egui::Sense::drag())
                        .on_hover_cursor(egui::CursorIcon::ResizeHorizontal)
                        .on_hover_text("Drag to resize Split View");
                    if resp.dragged()
                        && let Some(pos) = resp.interact_pointer_pos()
                    {
                        let next_ratio = ((pos.x - rect.left()) / rect.width().max(1.0)).clamp(0.25, 0.75);
                        panels::v1_workspace::with_state(&ctx, |s| s.split_ratio = next_ratio);
                    }
                    let pal = crate::v1_theme::V1Palette::of_ctx(&ctx);
                    crate::v1_theme::split_divider(ui.painter(), div_rect, resp.hovered(), resp.dragged(), pal);
                }

                let mut split_action: Option<bool> = None; // false = close, true = swap
                if app.ui.mode.is_embedded_studio() {
                    // The host's embedded studio workspace takes the primary pane, outside the import drop veil.
                    let salt = match app.ui.mode {
                        state::Mode::Motion => "cocut-motion-body",
                        state::Mode::Photo => "cocut-photo-body",
                        state::Mode::Vector => "cocut-vector-body",
                        state::Mode::Develop => "cocut-develop-body",
                        _ => "cocut-studio-body",
                    };
                    if let Some(studio) = primary_studio.as_mut() {
                        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(primary_rect).id_salt(salt));
                        child.set_clip_rect(primary_rect.intersect(ui.clip_rect()));
                        studio(&mut child);
                    }
                } else {
                    // The files the OS dropped that no panel's own target took wait for the next
                    // input pass (`handle_drops`) with the files of the dock's windows.
                    let mut dropped = Vec::new();
                    let mut main_ui = ui.new_child(egui::UiBuilder::new().max_rect(primary_rect).id_salt("cocut-main-body"));
                    main_ui.set_clip_rect(primary_rect.intersect(ui.clip_rect()));
                    let _ = DropVeil::new(tl!("Import").to_string()).positional().show_with_files(&mut main_ui, |ui, files| {
                        dropped = files.map(|files| files.files.clone()).unwrap_or_default();
                        match app.ui.mode {
                            state::Mode::Edit => {
                                if let Some(side_studio) = ws_snap.active_side_studio {
                                    panels::v1_side_studio::show(app, ui, primary_rect, side_studio);
                                } else {
                                    let mut dock = primary_rect;
                                    if app.ui.workspace == "Focus" && app.ui.keys.maximized.is_none() && primary_rect.height() >= 300.0 {
                                        dock.min.y = crate::header::focus_tools(app, ui, primary_rect);
                                    }
                                    app.dock_area(ui, dock);
                                }
                            }
                            state::Mode::Home => panels::home::show(app, ui),
                            state::Mode::Import => panels::import_mode::show(app, ui),
                            state::Mode::Export => panels::export_mode::show(app, ui),
                            // drawn above, outside the drop veil
                            state::Mode::Motion | state::Mode::Photo | state::Mode::Vector | state::Mode::Develop => {}
                        }
                    });
                    app.window_files.extend(dropped);
                }

                if let (Some(sec_studio), Some(sec_rect)) = (active_split, secondary_rect) {
                    let pal = crate::v1_theme::V1Palette::of_ctx(&ctx);
                    let header_h = crate::v1_theme::SPLIT_HEADER_HEIGHT;
                    let sec_head = egui::Rect::from_min_size(sec_rect.min, egui::vec2(sec_rect.width(), header_h));
                    let sec_body = egui::Rect::from_min_max(egui::pos2(sec_rect.left(), sec_head.bottom()), sec_rect.max);
                    {
                        let p = ui.painter();
                        p.rect_filled(sec_head, 0, pal.bg_surface);
                        p.line_segment([sec_head.left_bottom(), sec_head.right_bottom()], crate::v1_theme::hairline(pal.border_subtle));
                    }
                    let mut head_ui = ui.new_child(egui::UiBuilder::new().max_rect(sec_head.shrink2(egui::vec2(8.0, 2.0))).id_salt("v2.split.header"));
                    head_ui.horizontal_centered(|ui| {
                        let (dr, _) = ui.allocate_exact_size(egui::vec2(8.0, 8.0), egui::Sense::hover());
                        crate::v1_theme::draw_status_dot(ui.painter(), dr.center(), 3.0, pal.accent);
                        ui.label(
                            egui::RichText::new(sec_studio.label())
                                .font(crate::v1_theme::semibold_font(ui, 11.5))
                                .color(pal.text_primary),
                        );
                        ui.label(egui::RichText::new("Split Pane").size(10.5).color(pal.text_dim));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if crate::v1_theme::pill_button(ui, "Close Split", false, pal).clicked() {
                                split_action = Some(false);
                            }
                            if crate::v1_theme::pill_button(ui, "Swap", false, pal).clicked() {
                                split_action = Some(true);
                            }
                        });
                    });

                    if sec_studio.mode().is_none() {
                        let mut sec_ui = ui.new_child(egui::UiBuilder::new().max_rect(sec_body).id_salt(("v2.split.side", sec_studio.slug())));
                        sec_ui.set_clip_rect(sec_body.intersect(ui.clip_rect()));
                        panels::v1_side_studio::show(app, &mut sec_ui, sec_body, sec_studio);
                    } else if let Some(sec_draw) = secondary_studio.as_mut()
                        && sec_studio.is_embedded()
                    {
                        let mut sec_ui = ui.new_child(egui::UiBuilder::new().max_rect(sec_body).id_salt("v2.split.embedded"));
                        sec_ui.set_clip_rect(sec_body.intersect(ui.clip_rect()));
                        sec_draw(&mut sec_ui);
                    } else if sec_studio == panels::v1_workspace::StudioId::Sequence
                        && app.ui.mode != state::Mode::Edit
                    {
                        let mut sec_ui = ui.new_child(egui::UiBuilder::new().max_rect(sec_body).id_salt("v2.split.sequence"));
                        sec_ui.set_clip_rect(sec_body.intersect(ui.clip_rect()));
                        app.dock_area(&mut sec_ui, sec_body);
                    } else {
                        let mut sec_ui = ui.new_child(egui::UiBuilder::new().max_rect(sec_body).id_salt("v2.split.placeholder"));
                        sec_ui.set_clip_rect(sec_body.intersect(ui.clip_rect()));
                        sec_ui.painter().rect_filled(sec_body, 0, pal.bg_canvas);
                        sec_ui.centered_and_justified(|ui| {
                            crate::v1_theme::card_frame(pal).show(ui, |ui| {
                                ui.vertical_centered(|ui| {
                                    ui.label(
                                        egui::RichText::new(sec_studio.label())
                                            .font(crate::v1_theme::semibold_font(ui, 15.0))
                                            .color(pal.text_primary),
                                    );
                                    ui.label(egui::RichText::new(sec_studio.subtitle()).size(12.0).color(pal.text_muted));
                                    ui.add_space(10.0);
                                    if crate::v1_theme::cobalt_button(ui, "Swap to Primary", pal).clicked() {
                                        split_action = Some(true);
                                    }
                                });
                            });
                        });
                    }
                }

                if let Some(do_swap) = split_action {
                    if do_swap {
                        panels::v1_workspace::swap_split_studios(app, &ctx);
                    } else {
                        panels::v1_workspace::with_state(&ctx, |s| s.split_studio = None);
                    }
                }

                if let Some(drawer_rect) = drawer_rect {
                    panels::asset_shelf::show_drawer(app, ui, drawer_rect);
                }
            })
            .show(ui, self);
        self.ui.fullscreen_program = shown.screen_mode == ScreenMode::FullScreen;
        panels::keyboard::apply_pending_monitor_fullscreen(self, &ctx);

        let notices = NoticeCenter::new().show(ui);
        crate::graphics_notice::ends(self, &ctx, &notices.ends);
        crate::notices::ends(self, &ctx, &notices.ends);
        panels::shortcuts::ends(self, &notices.ends);
        panels::dialogs::show(self, &ctx);
        // after the panels, so a Cancel pressed in this pass wins over a download finishing in it
        panels::speech_model::poll(self, &ctx);
        updates_ui::show(self, ui);
        panels::command_palette::show(self, &ctx);
        panels::v1_workspace::show_focus_overlay(&ctx);

        if cancel_job && let Some(job) = &job {
            // Go through the command so a Warp Stabilizer analysis also sees its stop flag; a bare
            // `progress.cancel` only stops the job once the analysis has already returned.
            let _ = self.session.execute("jobs.cancel", serde_json::json!({"job": job.id}));
            self.watched_render = None;
        }
        if surface_clicked {
            self.ui.status.clear();
        }
    }

    /// The text of the status bar's message: the status the app set, which clears after eight
    /// seconds, else the control server's startup notice, else the hint of the current tool.
    fn status_text(&mut self, ui: &egui::Ui) -> String {
        let now = ui.input(|i| i.time);
        if self.ui.status != self.status_seen.0 {
            self.status_seen = (self.ui.status.clone(), now);
        } else if !self.ui.status.is_empty() {
            if now - self.status_seen.1 > 8.0 {
                self.ui.status.clear();
            } else {
                ui.ctx().request_repaint_after(std::time::Duration::from_secs(1));
            }
        }
        // The control server's startup notice (#3436): a session that asked for `--control` must
        // be able to see that it is not serving, whenever it looks. Any real status replaces it;
        // it comes back once that clears. Each cause translates as a whole sentence, so the
        // status bar reads in the interface language throughout.
        if self.ui.status.is_empty()
            && let Some(notice) = &self.control_notice
        {
            match notice {
                crate::ControlNotice::Token => {
                    self.ui.status =
                        tl!("The control server is disabled: COCUT_CONTROL_TOKEN must contain 64 random hex characters (see docs/control-protocol.md)")
                            .into()
                }
                crate::ControlNotice::Bind { port, error } => {
                    self.ui.status = tlf!("The control server can't listen on 127.0.0.1:{port}: {error}", port = port, error = error)
                }
            }
        }
        if !self.ui.status.is_empty() { self.ui.status.clone() } else { self.hint_text() }
    }

    /// The running job (export / render previews), if any; plays the rendered range when a preview
    /// render completes. Runs every frame, with or without the status bar.
    pub(super) fn poll_jobs(&mut self, ctx: &egui::Context) -> Option<cocut_engine::Job> {
        use std::sync::atomic::Ordering;
        let running = self.session.jobs.iter().rev().find(|j| !j.progress.finished.load(Ordering::Relaxed)).cloned();
        // Play after rendering previews.
        if let Some((id, from)) = self.watched_render
            && let Some(j) = self.session.jobs.iter().find(|j| j.id == id)
            && j.progress.finished.load(Ordering::Relaxed)
        {
            self.watched_render = None;
            let ok = j.progress.error.lock().map(|e| e.is_none()).unwrap_or(false);
            if ok && self.ui.play_after_render && !self.playback.playing {
                self.session.set_playhead(from);
                self.play(1.0);
            }
        }
        let job = running?;
        if job.kind == cocut_engine::JobKind::Preview && self.watched_render.is_none_or(|w| w.0 != job.id) {
            let from = self.session.active_sequence().and_then(|q| q.mark_in).unwrap_or(Tick::ZERO);
            self.watched_render = Some((job.id, from));
        }
        ctx.request_repaint_after(std::time::Duration::from_millis(150));
        Some(job)
    }

    /// The running job for drawing only; polling/play-after-render stays in logic.
    fn running_job(&self) -> Option<cocut_engine::Job> {
        use std::sync::atomic::Ordering;
        self.session.jobs.iter().rev().find(|j| !j.progress.finished.load(Ordering::Relaxed)).cloned()
    }

    /// Contextual hint for the status bar (Premiere shows tool/gesture hints here).
    fn hint_text(&self) -> String {
        // Home has no tool: its cards and list say what they do.
        if self.ui.mode == state::Mode::Home {
            return String::new();
        }
        let mac = cfg!(target_os = "macos");
        match self.ui.tool {
            state::Tool::Selection if mac => {
                tl!("Click to select, or click in empty space and drag to marquee select. Use Shift, Opt, and Cmd for other options.")
            }
            state::Tool::Selection => tl!("Click to select, or click in empty space and drag to marquee select. Use Shift, Alt, and Ctrl for other options."),
            state::Tool::TrackSelectForward => tl!("Click to select all clips to the right in all tracks. Shift-click for a single track."),
            state::Tool::TrackSelectBackward => tl!("Click to select all clips to the left in all tracks. Shift-click for a single track."),
            state::Tool::Ripple => tl!("Drag an edit point to ripple trim; later clips move to keep the gap closed."),
            state::Tool::Rolling => tl!("Drag an edit point to roll it: the out of one clip and the in of the next move together."),
            state::Tool::RateStretch => tl!("Drag an edge to change the clip's speed so it fills the new duration."),
            state::Tool::Remix => tl!("Drag the edge of a music clip to remix it to the new duration at musically matching beats."),
            state::Tool::Razor => tl!("Click to split a clip. Shift-click to split all tracks."),
            state::Tool::Slip => tl!("Drag a clip to slip its source in/out without moving it."),
            state::Tool::Slide => tl!("Drag a clip to slide it between its neighbours."),
            state::Tool::Hand => tl!("Drag to scroll the timeline."),
            state::Tool::Zoom if mac => tl!("Click to zoom in; Opt-click to zoom out."),
            state::Tool::Zoom => tl!("Click to zoom in; Alt-click to zoom out."),
            _ => "",
        }
        .to_string()
    }
}

impl EditorApp {
    /// The "CoCut hit an error" prompt after a caught UI panic, drawn every pass while the
    /// error is open. Save Project runs `file.save` and leaves the prompt open; Continue, Escape
    /// and the close action clear the error.
    ///
    /// Called by `ui_inner` after the panic guard, so a panel that panics on every pass cannot hide it.
    pub(super) fn error_window(&mut self, ui: &mut egui::Ui) {
        let Some(msg) = self.ui_error.clone() else { return };
        let mut prompt = Prompt::new(
            tl!("CoCut hit an error").to_string(),
            tl!("Something went wrong while drawing the window. Your project is still open; save it to be safe.").to_string(),
        )
        .paragraph(msg)
        .automation_key("error")
        .answers([
            FooterButton::new(tl!("Save Project").to_string(), DialogRole::Accept).stays_open(true).key("save").start_place(0),
            FooterButton::new(tl!("Continue").to_string(), DialogRole::Cancel).key("dismiss").start_place(1),
        ]);
        if let Some(path) = craft::platform::logs::crash::log_path() {
            prompt = prompt.note(tlf!("Details: {path}", path = path.display()));
        }
        // Production's error window was one of its small dialogs, not a message box: the bold title centred on its
        // title bar, Save Project then Continue at the start.
        let out = craft::ui::runtime::env::with_env(ui, crate::panels::dialogs::small_window, |ui| prompt.show(ui));
        if out.picked == Some(0) {
            let ctx = ui.ctx().clone();
            let _ = crate::menus::invoke(self, &ctx, "file.save", serde_json::json!({}));
        }
        if out.closed.is_some() {
            self.ui_error = None;
        }
    }
}
