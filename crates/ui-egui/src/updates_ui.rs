//! Software updates, background check at startup, and startup prompt modal.

use serde_json::Value;

use crate::EditorApp;

#[cfg(not(target_arch = "wasm32"))]
use craft::ui::dialog::DialogHost;
#[cfg(not(target_arch = "wasm32"))]
use craft::update::stack_dialogs::{CheckChoice, UpdateCheckDialog};
#[cfg(not(target_arch = "wasm32"))]
use craft::update::updater::{Action, Status, Updater};

pub(crate) struct Runtime {
    #[cfg(not(target_arch = "wasm32"))]
    updater: Updater,
    /// The update prompt and the check result dialog.
    #[cfg(not(target_arch = "wasm32"))]
    dialogs: DialogHost,
    /// The desktop app turns the check at start on; tests and the web build leave it off.
    #[cfg(not(target_arch = "wasm32"))]
    startup_check: bool,
    /// The Nightly channel is updated by CoCut Launcher, never by this app's updater.
    #[cfg(not(target_arch = "wasm32"))]
    disabled: bool,
    #[cfg(not(target_arch = "wasm32"))]
    check_requested: bool,
    /// The context of the last frame, to wake the UI when a check is queued from a menu callback.
    #[cfg(not(target_arch = "wasm32"))]
    repaint: Option<egui::Context>,
    pub(crate) manual_window_open: bool,
    /// A status the control channel holds in place of the updater's (`ui.set {updater}`); the
    /// check result dialog shows it until it is closed or cleared.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) status_override: Option<Status>,
}

/// `ui.set {updater}`: puts the updater in a status without the network, or `null` to clear it.
/// `{status: checking|upToDate|failed|rateLimited|installing|ready|managed|updated|installFailed, detail?}`
/// shows that status in the check result dialog; `{available: {version, tag?, name?, url?}}`
/// offers a release, which opens the startup prompt.
///
/// The request is checked here and applied by the returned step, so a `ui.set` that another key refuses changes nothing.
pub(crate) fn check_status(v: &Value) -> Result<crate::control_holds::Apply, String> {
    #[cfg(not(target_arch = "wasm32"))]
    {
        if v.is_null() {
            return Ok(Box::new(|app: &mut crate::EditorApp| {
                app.updates_rt.status_override = None;
                app.updates_rt.manual_window_open = false;
            }));
        }
        let text = |value: &Value, key: &str| value.get(key).and_then(Value::as_str).map(str::to_string);
        if let Some(available) = v.get("available") {
            let version = text(available, "version").ok_or("`updater.available` needs `version`")?;
            let release = craft::update::Release {
                tag: text(available, "tag").unwrap_or_else(|| format!("v{version}")),
                version: craft::update::parse_version(&version),
                name: text(available, "name").unwrap_or_else(|| format!("CoCut {version}")),
                html_url: text(available, "url").unwrap_or_default(),
                ..Default::default()
            };
            return Ok(Box::new(move |app: &mut crate::EditorApp| app.updates_rt.updater.offer(release)));
        }
        let detail = text(v, "detail").unwrap_or_default();
        let status = match text(v, "status").ok_or("`updater` needs `status` or `available`")?.as_str() {
            "checking" => Status::Checking,
            "upToDate" => Status::UpToDate,
            "failed" => Status::Failed(detail),
            "rateLimited" => Status::RateLimited,
            "installing" => Status::Installing,
            "ready" => Status::Ready,
            "managed" => Status::Managed,
            "updated" => Status::Updated(detail),
            "installFailed" => Status::InstallFailed(detail),
            other => return Err(format!("unknown updater status `{other}`")),
        };
        Ok(Box::new(move |app: &mut crate::EditorApp| app.updates_rt.status_override = Some(status)))
    }
    #[cfg(target_arch = "wasm32")]
    {
        let _ = v;
        Err("the updater is not available in the web build".into())
    }
}

impl Default for Runtime {
    fn default() -> Self {
        Self {
            #[cfg(not(target_arch = "wasm32"))]
            updater: Updater::new(&crate::UPDATE_APP, env!("CARGO_PKG_VERSION")),
            #[cfg(not(target_arch = "wasm32"))]
            dialogs: DialogHost::new(),
            #[cfg(not(target_arch = "wasm32"))]
            startup_check: false,
            #[cfg(not(target_arch = "wasm32"))]
            disabled: false,
            #[cfg(not(target_arch = "wasm32"))]
            check_requested: false,
            #[cfg(not(target_arch = "wasm32"))]
            repaint: None,
            manual_window_open: false,
            #[cfg(not(target_arch = "wasm32"))]
            status_override: None,
        }
    }
}

impl EditorApp {
    /// Whether the app asks for a newer release when it starts (off until the desktop app turns it on).
    #[cfg(not(target_arch = "wasm32"))]
    pub fn set_startup_update_check(&mut self, on: bool) {
        self.updates_rt.startup_check = on;
    }

    /// Turn the updater off: a Nightly build is updated by CoCut Launcher, and offering stable
    /// releases here would replace it with a different channel.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn disable_updates(&mut self) {
        self.updates_rt.disabled = true;
        self.updates_rt.startup_check = false;
    }
}

pub(crate) fn check(app: &mut EditorApp) -> Result<Value, String> {
    #[cfg(not(target_arch = "wasm32"))]
    {
        if app.updates_rt.disabled {
            return Err("Nightly builds are updated by CoCut Launcher.".into());
        }
        app.updates_rt.check_requested = true;
        app.updates_rt.manual_window_open = true;
        if let Some(ctx) = &app.updates_rt.repaint {
            ctx.request_repaint();
        }
        Ok(Value::Null)
    }
    #[cfg(target_arch = "wasm32")]
    {
        app.updates_rt.manual_window_open = true;
        Ok(Value::Null)
    }
}

pub(crate) fn tick(app: &mut EditorApp, ctx: &egui::Context) {
    #[cfg(not(target_arch = "wasm32"))]
    {
        let rt = &mut app.updates_rt;
        rt.repaint = Some(ctx.clone());
        if rt.disabled {
            return;
        }
        if std::mem::take(&mut rt.check_requested) {
            rt.updater.check_now();
        } else if rt.startup_check {
            rt.updater.check_at_start();
        }
        rt.updater.tick(ctx);
    }
    #[cfg(target_arch = "wasm32")]
    let _ = (app, ctx);
}

pub(crate) fn show(app: &mut EditorApp, ui: &mut egui::Ui) {
    #[cfg(not(target_arch = "wasm32"))]
    {
        if app.updates_rt.disabled {
            return;
        }
        let ctx = &ui.ctx().clone();
        // The restart helper is scheduled before the app closes, so no update starts over unsaved work.
        let clean = !app.session.is_dirty();
        let rt = &mut app.updates_rt;
        let action = rt.updater.run(&mut rt.dialogs, clean);
        let status = rt.status_override.as_ref().unwrap_or_else(|| rt.updater.status());
        rt.manual_window_open = result_window_open(rt.manual_window_open, status, rt.check_requested);
        sync_check_dialog(rt);
        // Production's update dialogs stood their buttons at the end edge, the main one filled.
        craft::ui::runtime::env::with_env(
            ui,
            |overrides| {
                overrides.values.set(craft::ui::sections::DialogFooterLook::End);
            },
            |ui| rt.dialogs.run(ui),
        );
        if let Some(result) = rt.dialogs.take::<UpdateCheckDialog>() {
            match result.ok() {
                Some(CheckChoice::CheckAgain | CheckChoice::CheckNow) => rt.check_requested = true,
                // The next pass's `run` asks the window to close once nothing is unsaved.
                Some(CheckChoice::RestartToUpdate) => {
                    rt.updater.restart_to_update();
                    ctx.request_repaint();
                }
                // OK, Esc and the close box: a held status goes, else the updater's.
                _ => {
                    rt.manual_window_open = false;
                    if rt.status_override.take().is_none() {
                        rt.updater.dismiss_status();
                    }
                }
            }
        }
        // The dialogs' release-notes links go through `Cx::open_url` into the frame's open
        // requests, which `links::drain_open_requests` runs; only the updater's own action is
        // handed over here.
        match action {
            Action::OpenUrl(url) => crate::links::open(app, ctx, &url),
            Action::Close => ctx.send_viewport_cmd(egui::ViewportCommand::Close),
            _ => {}
        }
    }

    #[cfg(target_arch = "wasm32")]
    if app.updates_rt.manual_window_open {
        use craft::ui::contract::Bind;
        use craft::ui::dialog::Prompt;
        use craft::ui::sections::{DialogRole, FooterButton};

        let mut still_open = true;
        let shown = Prompt::new(tl!("CoCut Updates"), tl!("Update check is not supported in the web browser."))
            .automation_key("updates.unsupported")
            .opened(Bind::bound(&mut still_open))
            .answers([FooterButton::new(tl!("OK"), DialogRole::Accept)])
            .show(ui);
        if shown.picked.is_some() || shown.closed.is_some() || !still_open {
            app.updates_rt.manual_window_open = false;
        }
    }
}

/// Whether the check result dialog shows this frame. It answers Help ▸ Check for Updates until the
/// requested check ends, and it shows whenever the status is not idle: at the first start after an
/// update, the check at start leaves `Updated` or `InstallFailed`. A check that finds a release
/// leaves the status idle and the startup prompt takes over, so the dialog closes then.
#[cfg(not(target_arch = "wasm32"))]
fn result_window_open(open: bool, status: &Status, check_requested: bool) -> bool {
    !matches!(status, Status::Idle) || (open && check_requested)
}

/// Opens the check result dialog on the host while it should show and feeds it the updater's
/// status, or closes it once it should not.
#[cfg(not(target_arch = "wasm32"))]
fn sync_check_dialog(rt: &mut Runtime) {
    use craft::ui::dialog::StackDialog;
    if !rt.manual_window_open {
        if let Some(id) = rt.dialogs.get::<UpdateCheckDialog>().map(StackDialog::id) {
            rt.dialogs.close_by_id(id);
        }
        return;
    }
    let status = rt.status_override.clone().unwrap_or_else(|| rt.updater.status().clone());
    if let Some(dialog) = rt.dialogs.get_mut::<UpdateCheckDialog>() {
        dialog.set_status(status);
    } else {
        let mut dialog = UpdateCheckDialog::new(env!("CARGO_PKG_VERSION"));
        dialog.set_status(status);
        rt.dialogs.open(dialog);
    }
}

/// Starts an update that waits for the app to exit. Called from `on_exit`; dropping the updater
/// does the same, and later calls do nothing.
pub(crate) fn exiting(app: &mut EditorApp) {
    #[cfg(not(target_arch = "wasm32"))]
    app.updates_rt.updater.start_pending_update();
    #[cfg(target_arch = "wasm32")]
    let _ = app;
}

/// Live phase reported by the native GitHub updater to `crates/ui-egui`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum UpdateUiPhase {
    #[default]
    Idle,
    Checking,
    UpToDate,
    Available,
    Downloading,
    Verifying,
    ReadyToRestart,
    Error,
}

/// Live snapshot of the desktop updater pushed every frame into `egui::Context` temp memory.
#[derive(Clone, Debug, Default)]
pub struct UpdateUiSnapshot {
    pub phase: UpdateUiPhase,
    pub current_version: String,
    pub available_version: Option<String>,
    pub release_url: Option<String>,
    pub bytes_downloaded: u64,
    pub bytes_total: u64,
    pub message: String,
}

fn snapshot_id() -> egui::Id {
    egui::Id::unique("cocut.v2.updateSnapshot")
}

fn download_req_id() -> egui::Id {
    egui::Id::unique("cocut.v2.updateDownloadReq")
}

fn restart_req_id() -> egui::Id {
    egui::Id::unique("cocut.v2.updateRestartReq")
}

/// Store the latest updater snapshot in `ctx` temp memory.
pub fn set_live_snapshot(ctx: &egui::Context, snap: UpdateUiSnapshot) {
    ctx.data_mut(|d| d.insert_temp(snapshot_id(), snap));
}

/// Read the latest updater snapshot from `ctx` temp memory.
pub fn live_snapshot(ctx: &egui::Context) -> UpdateUiSnapshot {
    ctx.data(|d| d.get_temp::<UpdateUiSnapshot>(snapshot_id())).unwrap_or_else(|| UpdateUiSnapshot {
        current_version: env!("CARGO_PKG_VERSION").to_owned(),
        message: format!("CoCut {} installed.", env!("CARGO_PKG_VERSION")),
        ..Default::default()
    })
}

/// True when a newer verified release is available or ready to install.
pub fn has_available_update(ctx: &egui::Context) -> bool {
    matches!(
        live_snapshot(ctx).phase,
        UpdateUiPhase::Available | UpdateUiPhase::Downloading | UpdateUiPhase::Verifying | UpdateUiPhase::ReadyToRestart
    )
}

/// Queue a download request for the native updater to pick up on the next frame.
pub fn request_download(ctx: &egui::Context) {
    ctx.data_mut(|d| d.insert_temp(download_req_id(), true));
    ctx.request_repaint();
}

/// Consume a pending download request, returning true once if one was queued.
pub fn take_download_request(ctx: &egui::Context) -> bool {
    let pending = ctx.data(|d| d.get_temp::<bool>(download_req_id())).unwrap_or(false);
    if pending {
        ctx.data_mut(|d| d.insert_temp(download_req_id(), false));
    }
    pending
}

/// Queue a restart-and-install request for the native updater to pick up on the next frame.
pub fn request_restart(ctx: &egui::Context) {
    ctx.data_mut(|d| d.insert_temp(restart_req_id(), true));
    ctx.request_repaint();
}

/// Consume a pending restart-and-install request, returning true once if one was queued.
pub fn take_restart_request(ctx: &egui::Context) -> bool {
    let pending = ctx.data(|d| d.get_temp::<bool>(restart_req_id())).unwrap_or(false);
    if pending {
        ctx.data_mut(|d| d.insert_temp(restart_req_id(), false));
    }
    pending
}

/// Redesigned quiet-luxury obsidian Updates panel (Home ▸ Updates).
pub fn show_panel(app: &mut EditorApp, ui: &mut egui::Ui) {
    use crate::panels::v1_workspace::{TactileUiEvent, UpdateChannel, load_state, save_state};
    use crate::v1_theme::{self, V1Palette};

    let pal = V1Palette::of_ctx(ui.ctx());
    let mut state = load_state(ui.ctx());
    let snap = live_snapshot(ui.ctx());

    ui.label(egui::RichText::new("Updates").font(v1_theme::semibold_font(ui, 24.0)).color(pal.text_primary));
    ui.label(
        egui::RichText::new("Verified GitHub releases for Windows and Linux with SHA-256 integrity checks.")
            .size(12.0)
            .color(pal.text_muted),
    );
    ui.add_space(14.0);

    v1_theme::card_frame(pal).show(ui, |ui| {
        ui.horizontal(|ui| {
            let current = if snap.current_version.is_empty() { env!("CARGO_PKG_VERSION") } else { snap.current_version.as_str() };
            ui.label(egui::RichText::new(format!("CoCut {current}")).font(v1_theme::semibold_font(ui, 16.0)).color(pal.text_primary));
            match snap.phase {
                UpdateUiPhase::Idle => {
                    v1_theme::badge_chip(ui, "Ready", pal.text_muted, pal.bg_canvas);
                }
                UpdateUiPhase::Checking => {
                    ui.spinner();
                    v1_theme::badge_chip(ui, "Checking…", pal.accent, pal.accent_soft);
                }
                UpdateUiPhase::UpToDate => {
                    v1_theme::badge_chip(ui, "Up to Date", pal.emerald, pal.bg_canvas);
                }
                UpdateUiPhase::Available => {
                    v1_theme::badge_chip(ui, "Update Available", pal.accent, pal.accent_soft);
                }
                UpdateUiPhase::Downloading => {
                    v1_theme::badge_chip(ui, "Downloading", pal.accent, pal.accent_soft);
                }
                UpdateUiPhase::Verifying => {
                    ui.spinner();
                    v1_theme::badge_chip(ui, "Verifying SHA-256", pal.accent, pal.accent_soft);
                }
                UpdateUiPhase::ReadyToRestart => {
                    v1_theme::badge_chip(ui, "Ready to Install", pal.emerald, pal.bg_canvas);
                }
                UpdateUiPhase::Error => {
                    v1_theme::badge_chip(ui, "Check Failed", pal.rose, pal.bg_canvas);
                }
            }
        });
        ui.add_space(6.0);
        if !snap.message.is_empty() {
            let msg_color = if snap.phase == UpdateUiPhase::Error { pal.rose } else { pal.text_muted };
            ui.label(egui::RichText::new(&snap.message).size(12.0).color(msg_color));
        }
        if let Some(ver) = &snap.available_version {
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                let size_text = if snap.bytes_total > 0 {
                    format!("Version {ver}  ·  {:.1} MB", snap.bytes_total as f64 / 1e6)
                } else {
                    format!("Version {ver}")
                };
                ui.label(egui::RichText::new(size_text).font(v1_theme::semibold_font(ui, 12.5)).color(pal.text_primary));
                if let Some(url) = &snap.release_url
                    && !url.is_empty()
                {
                    ui.hyperlink_to("Release Notes", url);
                }
            });
        }
        if matches!(snap.phase, UpdateUiPhase::Downloading | UpdateUiPhase::Verifying) {
            ui.add_space(8.0);
            let frac = if snap.bytes_total > 0 {
                (snap.bytes_downloaded as f32 / snap.bytes_total as f32).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let bar_text = if snap.phase == UpdateUiPhase::Verifying {
                "Verifying SHA-256 checksum…".to_owned()
            } else if snap.bytes_total > 0 {
                format!("{:.1} / {:.1} MB", snap.bytes_downloaded as f64 / 1e6, snap.bytes_total as f64 / 1e6)
            } else {
                "Downloading…".to_owned()
            };
            ui.add(egui::ProgressBar::new(frac).desired_width(ui.available_width().max(200.0)).text(bar_text));
        }
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            ui.label(egui::RichText::new("Release Channel:").size(11.5).color(pal.text_muted));
            for ch in UpdateChannel::ALL {
                if v1_theme::pill_button(ui, ch.label(), state.update_channel == ch, pal).clicked() {
                    state.update_channel = ch;
                    state.emit(TactileUiEvent::SoftClick);
                }
            }
        });
        ui.add_space(10.0);
        ui.horizontal_wrapped(|ui| {
            match snap.phase {
                UpdateUiPhase::Available => {
                    if v1_theme::cobalt_button(ui, "Download Update", pal).clicked() {
                        request_download(ui.ctx());
                        state.emit(TactileUiEvent::SoftClick);
                    }
                    if v1_theme::pill_button(ui, "Check Again", false, pal).clicked() {
                        app.check_for_update = true;
                        state.emit(TactileUiEvent::SoftClick);
                    }
                }
                UpdateUiPhase::ReadyToRestart => {
                    if v1_theme::cobalt_button(ui, "Restart & Install", pal).clicked() {
                        request_restart(ui.ctx());
                        state.emit(TactileUiEvent::MagneticSnap);
                    }
                }
                UpdateUiPhase::Error => {
                    if snap.available_version.is_some()
                        && v1_theme::cobalt_button(ui, "Retry Download", pal).clicked()
                    {
                        request_download(ui.ctx());
                        state.emit(TactileUiEvent::SoftClick);
                    }
                    if v1_theme::pill_button(ui, "Retry Check", false, pal).clicked() {
                        app.check_for_update = true;
                        state.emit(TactileUiEvent::SoftClick);
                    }
                }
                UpdateUiPhase::Checking | UpdateUiPhase::Downloading | UpdateUiPhase::Verifying => {
                    ui.add_enabled(false, egui::Button::new("Working…"));
                }
                UpdateUiPhase::Idle | UpdateUiPhase::UpToDate => {
                    if v1_theme::cobalt_button(ui, "Check for Updates", pal).clicked() {
                        app.check_for_update = true;
                        state.emit(TactileUiEvent::SoftClick);
                    }
                }
            }
            v1_theme::badge_chip(ui, "SHA-256 Verified", pal.accent, pal.accent_soft);
        });
        ui.add_space(12.0);
        v1_theme::section_heading(ui, "What's New in CoCut 2.0", pal);
        for line in [
            "Clean 42px obsidian top bar with live multi-studio tabs & split view",
            "All 18 studios initialize reliably from any open project",
            "5 new WGSL GPU compute shaders: Halation, Film Grain, Bloom, Chroma Key & Studio Relight",
            "Cross-platform verified GitHub auto-updater (Windows & Linux) with SHA256SUMS fallback",
            "Project Featherweight release profile with hot-crate speed overrides",
            "Real hardware encoder probing & live Co-Pilot / Updates status (zero fake controls)",
        ] {
            ui.label(egui::RichText::new(format!("•  {line}")).size(11.5).color(pal.text_muted));
        }
    });

    save_state(ui.ctx(), state);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Offers `release` and returns once its prompt is open. The updater reads the installed
    /// files for an offer on a thread of its own and does not wake the UI when it answers: each
    /// tick polls for the answer, so the test ticks until the prompt opens, and fails rather than
    /// waits forever if the answer never comes. A copy the launcher manages ignores the offer and
    /// fails the test.
    #[cfg(not(target_arch = "wasm32"))]
    fn offer_and_wait(updater: &mut Updater, release: craft::update::Release) {
        let ctx = egui::Context::default();
        updater.offer(release);
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
        while !updater.prompt_open() {
            // `offer`, and the tick that takes the thread's answer, read the launcher's choice: a
            // managed copy opens no prompt, and no further answer would come.
            assert!(updater.managed().is_none(), "the launcher manages this copy, so it ignored the offer");
            assert!(std::time::Instant::now() < deadline, "the offer's inspection never answered");
            std::thread::sleep(std::time::Duration::from_millis(5));
            updater.tick(&ctx);
        }
    }

    #[test]
    #[cfg(not(target_arch = "wasm32"))]
    fn update_notes_link_reaches_the_desktop_host() {
        use craft::ui::runtime::open::OpenRequest;
        let ctx = egui::Context::default();
        let mut app = EditorApp::new(cocut_engine::Session::default(), &ctx);
        let url = "https://github.com/iamsko/CoCut-Windows/releases/tag/v99.0.0";
        offer_and_wait(
            &mut app.updates_rt.updater,
            craft::update::Release { tag: "v99.0.0".into(), version: craft::update::parse_version("99.0.0"), html_url: url.into(), ..Default::default() },
        );
        crate::framework::install_headless(&ctx);
        ctx.global_style_mut(|style| style.animation_time = 0.0);
        let frame = |app: &mut EditorApp, events| {
            crate::framework::before_input(&ctx, app);
            let mut output = ctx.run_ui(
                egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1000.0, 700.0))), events, ..Default::default() },
                |ui| show(app, ui),
            );
            output.textures_delta.clear();
            output
        };
        frame(&mut app, vec![]);
        let output = frame(&mut app, vec![]);
        let link = craft::update::stack_dialogs::UpdateWords::default().whats_new.as_str().to_owned();
        fn position(shape: &egui::Shape, link: &str) -> Option<egui::Pos2> {
            match shape {
                egui::Shape::Vec(shapes) => shapes.iter().find_map(|shape| position(shape, link)),
                egui::Shape::Text(t) if t.galley.text() == link => Some(t.pos + t.galley.rect.center().to_vec2()),
                _ => None,
            }
        }
        let at = output.shapes.iter().find_map(|shape| position(&shape.shape, &link)).expect("update notes link");
        frame(&mut app, vec![egui::Event::PointerMoved(at)]);
        // Each `frame` starts with `before_input`, which takes the previous frame's output and
        // drains it: the click's request is still unread right after its own frame, and no
        // later frame runs, so nothing is opened for real.
        frame(&mut app, vec![egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed: true, modifiers: egui::Modifiers::NONE }]);
        frame(&mut app, vec![egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed: false, modifiers: egui::Modifiers::NONE }]);
        let opened: Vec<Option<String>> = craft::ui::runtime::frame::take_output(&ctx)
            .opened
            .into_iter()
            .map(|request| match request {
                OpenRequest::Url { url, .. } => Some(url),
                _ => None,
            })
            .collect();
        assert_eq!(opened, [Some(url.to_string())]);
    }

    /// Every status but Idle opens the result dialog by itself; Idle keeps it open only while a
    /// requested check is still queued.
    #[test]
    #[cfg(not(target_arch = "wasm32"))]
    fn result_window_shows_every_status_but_idle() {
        let shown = [
            Status::Checking,
            Status::UpToDate,
            Status::Failed("offline".into()),
            Status::Installing,
            Status::Ready,
            Status::Managed,
            Status::Updated("1.2.3".into()),
            Status::InstallFailed("access denied".into()),
        ];
        for status in &shown {
            assert!(result_window_open(false, status, false), "{status:?} opens the dialog without a requested check");
        }
        assert!(!result_window_open(false, &Status::Idle, false));
        assert!(!result_window_open(true, &Status::Idle, false), "a check that found a release closes it");
        assert!(result_window_open(true, &Status::Idle, true), "a queued check keeps it open");
        assert!(!result_window_open(false, &Status::Idle, true), "a queued check does not open it");
    }

    #[test]
    fn live_snapshot_and_request_flags_round_trip() {
        let ctx = egui::Context::default();
        assert_eq!(live_snapshot(&ctx).phase, UpdateUiPhase::Idle);
        assert!(!has_available_update(&ctx));
        assert!(!take_download_request(&ctx));
        assert!(!take_restart_request(&ctx));

        set_live_snapshot(
            &ctx,
            UpdateUiSnapshot {
                phase: UpdateUiPhase::Available,
                current_version: "2.0.0".to_owned(),
                available_version: Some("2.0.1".to_owned()),
                release_url: Some("https://github.com/iamsko/CoCut-Windows/releases/tag/v2.0.1".to_owned()),
                bytes_downloaded: 0,
                bytes_total: 42_000_000,
                message: "CoCut 2.0.1 is available.".to_owned(),
            },
        );
        let snap = live_snapshot(&ctx);
        assert_eq!(snap.phase, UpdateUiPhase::Available);
        assert_eq!(snap.available_version.as_deref(), Some("2.0.1"));
        assert!(has_available_update(&ctx));

        set_live_snapshot(
            &ctx,
            UpdateUiSnapshot {
                phase: UpdateUiPhase::UpToDate,
                current_version: "2.0.0".to_owned(),
                ..Default::default()
            },
        );
        assert!(!has_available_update(&ctx));

        request_download(&ctx);
        assert!(take_download_request(&ctx));
        assert!(!take_download_request(&ctx));

        request_restart(&ctx);
        assert!(take_restart_request(&ctx));
        assert!(!take_restart_request(&ctx));
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod nightly_tests {
    /// A Nightly build is updated by CoCut Launcher: the stable updater must not run, and a
    /// manual check says so instead of offering a release from another channel.
    #[test]
    fn a_nightly_app_never_asks_the_stable_updater() {
        let mut app = crate::EditorApp::new(cocut_engine::Session::default(), &egui::Context::default());
        app.set_startup_update_check(true);
        app.disable_updates();
        assert!(super::check(&mut app).unwrap_err().contains("CoCut Launcher"));
    }
}
