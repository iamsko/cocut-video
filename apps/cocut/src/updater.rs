//! Stable desktop builds (Windows & Linux) check CoCut's public GitHub release feed in the
//! background. Installation never touches projects, preferences or saved connections.
use cocut_ui_egui::EditorApp;
use cocut_ui_egui::updates_ui::{self, UpdateUiPhase, UpdateUiSnapshot};
use semver::Version;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::mpsc::{self, Receiver};
use std::sync::{
    Arc,
    atomic::{AtomicU64, Ordering},
};
use std::thread;
use std::time::{Duration, Instant};

const CURRENT: &str = env!("CARGO_PKG_VERSION");
const FEED: &str = "https://api.github.com/repos/iamsko/CoCut-Windows/releases/latest";
const DOWNLOAD: &str = "https://github.com/iamsko/CoCut-Windows/releases/download";
const RELEASES_TAG: &str = "https://github.com/iamsko/CoCut-Windows/releases/tag";
const APPLY: &str = "--cocut-install-verified-update";
const RUN: &str = "COCUT_RESTART_ID";
const SHA: &str = "COCUT_PREVIOUS_HASH";
const INTERVAL: Duration = Duration::from_secs(3600);
const MAX_ASSET_BYTES: u64 = 2_147_483_648; // 2 GiB
const MAX_SUMS_BYTES: u64 = 1_048_576; // 1 MiB

#[cfg(target_os = "windows")]
const PLATFORM_LABEL: &str = "Windows x64";
#[cfg(not(target_os = "windows"))]
const PLATFORM_LABEL: &str = "Linux x64";

#[derive(Clone, Debug)]
struct Release {
    version: Version,
    asset_name: String,
    bytes: u64,
    /// Lowercase hex SHA-256 from `asset["digest"]` or resolved from `SHA256SUMS.txt`.
    digest: Option<String>,
    /// URL for `SHA256SUMS.txt` when the release asset omits GitHub's `digest` field.
    sums_url: Option<String>,
    release_url: String,
}

fn platform_asset_name() -> &'static str {
    if cfg!(target_os = "windows") {
        "CoCut.exe"
    } else {
        "CoCut-linux-x64"
    }
}

fn parse_release(json: &Value, current: &str) -> Result<Option<Release>, String> {
    parse_release_for(json, current, platform_asset_name())
}

fn parse_release_for(json: &Value, current: &str, asset_name: &str) -> Result<Option<Release>, String> {
    let invalid = "This release is missing a verified download for this platform.";
    if json["draft"] != false || json["prerelease"] != false {
        return Ok(None);
    }
    let tag = json["tag_name"].as_str().and_then(|s| s.strip_prefix('v')).ok_or(invalid)?;
    let version = Version::parse(tag).map_err(|_| invalid)?;
    if !version.pre.is_empty() || !version.build.is_empty() || version <= Version::parse(current).map_err(|_| invalid)? {
        return Ok(None);
    }
    let assets = json["assets"].as_array().ok_or(invalid)?;
    let asset = assets.iter().find(|x| x["name"] == asset_name && x["state"] == "uploaded").ok_or(invalid)?;
    let bytes = asset["size"].as_u64().filter(|n| (1..=MAX_ASSET_BYTES).contains(n)).ok_or(invalid)?;
    let digest = asset["digest"].as_str().and_then(|d| d.strip_prefix("sha256:")).filter(|s| valid_hash(s)).map(str::to_ascii_lowercase);
    let has_sums_asset = assets.iter().any(|x| x["name"] == "SHA256SUMS.txt" && x["state"] == "uploaded");
    let sums_url = if digest.is_none() && has_sums_asset {
        Some(format!("{DOWNLOAD}/v{version}/SHA256SUMS.txt"))
    } else {
        None
    };
    if digest.is_none() && sums_url.is_none() {
        return Err(invalid.into());
    }
    let release_url = json["html_url"]
        .as_str()
        .filter(|u| u.starts_with("https://github.com/iamsko/CoCut-Windows/"))
        .map(str::to_owned)
        .unwrap_or_else(|| format!("{RELEASES_TAG}/v{version}"));
    Ok(Some(Release {
        version,
        asset_name: asset_name.to_owned(),
        bytes,
        digest,
        sums_url,
        release_url,
    }))
}

/// Extract a lowercase 64-character hex SHA-256 checksum for `filename` from a `SHA256SUMS.txt`
/// manifest. Supports standard two-space, tab, and binary `*` prefixes.
fn parse_sha256sums_for(text: &str, filename: &str) -> Option<String> {
    for raw_line in text.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let mut parts = line.splitn(2, |c: char| c.is_ascii_whitespace());
        let hash = parts.next()?.trim();
        let rest = parts.next()?.trim_start();
        let name = rest.strip_prefix('*').unwrap_or(rest).trim();
        let name = name.strip_prefix("./").unwrap_or(name);
        if name == filename {
            return valid_hash(hash).then(|| hash.to_ascii_lowercase());
        }
    }
    None
}

fn valid_hash(value: &str) -> bool {
    value.len() == 64 && value.bytes().all(|b| b.is_ascii_hexdigit())
}

fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .https_only(true)
        .tls_config(
            ureq::tls::TlsConfig::builder()
                .provider(ureq::tls::TlsProvider::Rustls)
                .root_certs(ureq::tls::RootCerts::PlatformVerifier)
                .unversioned_rustls_crypto_provider(std::sync::Arc::new(rustls_rustcrypto::provider()))
                .build(),
        )
        .timeout_connect(Some(Duration::from_secs(15)))
        .timeout_per_read(Some(Duration::from_secs(45)))
        .timeout_global(Some(Duration::from_secs(1800)))
        .build()
        .into()
}

fn get(url: &str) -> Result<ureq::Body, String> {
    agent()
        .get(url)
        .header("User-Agent", concat!("CoCut/", env!("CARGO_PKG_VERSION")))
        .call()
        .map(|response| response.into_body())
        .map_err(|_| "Could not reach GitHub. Please try again later.".into())
}

fn resolve_release_digest(release: &mut Release) -> Result<String, String> {
    if let Some(d) = &release.digest {
        return Ok(d.clone());
    }
    let sums_url = release
        .sums_url
        .clone()
        .ok_or_else(|| "This release is missing a verified SHA-256 checksum.".to_owned())?;
    let mut text = String::new();
    get(&sums_url)?
        .as_reader()
        .take(MAX_SUMS_BYTES)
        .read_to_string(&mut text)
        .map_err(|_| "Could not read SHA256SUMS.txt from GitHub.".to_owned())?;
    let digest = parse_sha256sums_for(&text, &release.asset_name)
        .ok_or_else(|| format!("SHA256SUMS.txt did not contain a valid checksum for {}.", release.asset_name))?;
    release.digest = Some(digest.clone());
    Ok(digest)
}

fn check() -> Result<Option<Release>, String> {
    let json: Value = serde_json::from_reader(get(FEED)?.as_reader().take(2_000_000)).map_err(|_| "Could not read the latest release.")?;
    let Some(mut release) = parse_release(&json, CURRENT)? else {
        return Ok(None);
    };
    let _ = resolve_release_digest(&mut release)?;
    Ok(Some(release))
}

fn checksum(path: &Path) -> io::Result<String> {
    let mut hash = Sha256::new();
    io::copy(&mut File::open(path)?, &mut hash)?;
    Ok(format!("{:x}", hash.finalize()))
}

fn staging_dir(exe: &Path, id: u128) -> PathBuf {
    exe.with_file_name(format!(".cocut-update-{id}"))
}

fn stage_id(dir: &Path) -> Option<u128> {
    let meta = fs::symlink_metadata(dir).ok()?;
    if !meta.is_dir() || meta.file_type().is_symlink() {
        return None;
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const REPARSE_POINT: u32 = 0x400;
        if meta.file_attributes() & REPARSE_POINT != 0 {
            return None;
        }
    }
    let id: u128 = dir.file_name()?.to_str()?.strip_prefix(".cocut-update-")?.parse().ok()?;
    if dir != staging_dir(dir, id) {
        return None;
    }
    Some(id)
}

fn cleanup(dir: &Path, exe: &Path) {
    if stage_id(dir).is_none() {
        return;
    }
    if let Some(name) = exe.file_name() {
        let _ = fs::remove_file(dir.join(name));
    }
    for file in ["new.bin", "ready", "previous.bin"] {
        let _ = fs::remove_file(dir.join(file));
    }
    let _ = fs::remove_dir(dir);
}

struct Pending {
    path: PathBuf,
    old_hash: String,
    digest: String,
}

fn download_to(mut release: Release, exe: &Path, received: &AtomicU64) -> Result<Pending, String> {
    let write_error = "Save CoCut in a writable folder with enough free space, then retry.";
    let expected_digest = resolve_release_digest(&mut release)?;
    let id = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_err(|_| write_error)?.as_nanos();
    let dir = staging_dir(exe, id);
    let path = dir.join(exe.file_name().ok_or(write_error)?);
    let mut body = get(&format!("{DOWNLOAD}/v{}/{}", release.version, release.asset_name))?;
    fs::create_dir(&dir).map_err(|_| write_error)?;
    let result = (|| {
        let mut file = File::create_new(&path).map_err(|_| write_error)?;
        let mut reader = body.as_reader().take(release.bytes + 1);
        let mut buffer = vec![0u8; 128 * 1024];
        let mut size = 0;
        loop {
            let n = reader.read(&mut buffer).map_err(|_| "Download interrupted. Try again.")?;
            if n == 0 {
                break;
            }
            file.write_all(&buffer[..n]).map_err(|_| write_error)?;
            size += n as u64;
            received.store(size, Ordering::Relaxed);
        }
        file.sync_all().map_err(|_| write_error)?;
        drop(file);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).map_err(|_| write_error)?;
        }
        if size != release.bytes || checksum(&path).map_err(|_| write_error)? != expected_digest {
            return Err("The download failed verification. Your app was not replaced.".to_string());
        }
        Ok(Pending { path, old_hash: checksum(exe).map_err(|_| write_error)?, digest: expected_digest })
    })();
    if result.is_err() {
        cleanup(&dir, exe);
    }
    result
}

enum Event {
    Checked(Result<Option<Release>, String>),
    Downloaded(Result<Pending, String>),
}

#[derive(Default)]
pub struct Updater {
    next: Option<Instant>,
    task: Option<Receiver<Event>>,
    manual: bool,
    minimized: bool,
    failed: bool,
    checked_ok: bool,
    received: Option<Arc<AtomicU64>>,
    available: Option<Release>,
    status: Option<String>,
    dismissed: Option<Version>,
    pending: Option<Pending>,
    restart: bool,
    acknowledged: bool,
}

impl Updater {
    fn run(&mut self, ctx: &egui::Context, work: impl FnOnce() -> Event + Send + 'static) {
        let (tx, rx) = mpsc::channel();
        let ctx = ctx.clone();
        self.task = Some(rx);
        thread::spawn(move || {
            let _ = tx.send(work());
            ctx.request_repaint();
        });
    }

    pub fn request_check(&mut self, ctx: &egui::Context) {
        self.minimized = false;
        self.manual = true;
        self.dismissed = None;
        if self.pending.is_some() || self.received.is_some() {
            return;
        }
        self.failed = false;
        self.checked_ok = false;
        self.status = Some("Checking for updates…".into());
        self.available = None;
        if self.task.is_none() {
            self.next = Some(Instant::now() + INTERVAL);
            self.run(ctx, || Event::Checked(check()));
        }
    }

    fn start_download(&mut self, ctx: &egui::Context, release: Release, idle: bool) {
        let progress = Arc::new(AtomicU64::new(0));
        self.failed = false;
        self.manual = true;
        self.status = None;
        self.received = Some(progress.clone());
        // Only an explicit "Update & restart" from idle Home authorizes a
        // restart. Starting a project or session cancels that authorization.
        self.restart = idle;
        self.run(ctx, move || {
            Event::Downloaded(
                std::env::current_exe().map_err(|_| "Could not locate the running app.".to_string()).and_then(|exe| download_to(release, &exe, &progress)),
            )
        });
    }

    fn progress(&self) -> Option<(u64, u64)> {
        let total = self.available.as_ref()?.bytes;
        Some((self.received.as_ref()?.load(Ordering::Relaxed).min(total), total))
    }

    fn snapshot(&self) -> UpdateUiSnapshot {
        let (phase, bytes_downloaded, bytes_total, message) = if let Some((got, total)) = self.progress() {
            if total > 0 && got >= total {
                (UpdateUiPhase::Verifying, got, total, "Verifying SHA-256 checksum…".to_owned())
            } else {
                let pct = if total > 0 { got.saturating_mul(100) / total } else { 0 };
                (UpdateUiPhase::Downloading, got, total, format!("Downloading update · {pct}%"))
            }
        } else if self.pending.is_some() {
            let total = self.available.as_ref().map_or(0, |r| r.bytes);
            let msg = self.status.clone().unwrap_or_else(|| "Update downloaded and verified. Ready to restart.".to_owned());
            (UpdateUiPhase::ReadyToRestart, total, total, msg)
        } else if self.task.is_some() {
            (UpdateUiPhase::Checking, 0, 0, self.status.clone().unwrap_or_else(|| "Checking GitHub for updates…".to_owned()))
        } else if self.failed {
            (UpdateUiPhase::Error, 0, 0, self.status.clone().unwrap_or_else(|| "Update check failed. Please try again.".to_owned()))
        } else if let Some(release) = &self.available {
            let msg = self.status.clone().unwrap_or_else(|| format!("CoCut {} is available ({PLATFORM_LABEL}).", release.version));
            (UpdateUiPhase::Available, 0, release.bytes, msg)
        } else if self.checked_ok {
            let msg = self.status.clone().unwrap_or_else(|| format!("CoCut {CURRENT} is up to date."));
            (UpdateUiPhase::UpToDate, 0, 0, msg)
        } else {
            (
                UpdateUiPhase::Idle,
                0,
                0,
                self.status.clone().unwrap_or_else(|| format!("CoCut {CURRENT} installed. Checks GitHub hourly.")),
            )
        };
        UpdateUiSnapshot {
            phase,
            current_version: CURRENT.to_owned(),
            available_version: self.available.as_ref().map(|r| r.version.to_string()),
            release_url: self.available.as_ref().map(|r| r.release_url.clone()),
            bytes_downloaded,
            bytes_total,
            message,
        }
    }

    fn later(&mut self) {
        self.dismissed = self.available.take().map(|r| r.version);
        self.manual = false;
        self.minimized = false;
        self.failed = false;
        self.restart = false;
        self.status = None;
        if let Some(p) = self.pending.take()
            && let Some(dir) = p.path.parent()
        {
            cleanup(dir, &p.path);
        }
    }

    fn poll(&mut self, ctx: &egui::Context) {
        let now = Instant::now();
        if self.next.is_none_or(|t| t <= now) && self.task.is_none() && self.pending.is_none() && !self.manual {
            self.next = Some(now + INTERVAL);
            self.run(ctx, || Event::Checked(check()));
        }
        if let Some(next) = self.next
            && next > now
        {
            ctx.request_repaint_after(next - now);
        }
        if self.received.is_some() {
            ctx.request_repaint_after(Duration::from_millis(150));
        }
        let Some(rx) = &self.task else {
            return;
        };
        let result = rx.try_recv();
        if matches!(result, Err(mpsc::TryRecvError::Empty)) {
            return;
        }
        self.task = None;
        self.received = None;
        self.failed = false;
        self.status = None;
        match result {
            Ok(Event::Checked(Ok(Some(update)))) => {
                self.checked_ok = false;
                if self.dismissed.as_ref() != Some(&update.version) {
                    if self.available.as_ref().is_none_or(|v| v.version != update.version) {
                        self.minimized = false;
                    }
                    self.available = Some(update);
                }
            }
            Ok(Event::Checked(Ok(None))) => {
                self.available = None;
                self.checked_ok = true;
                if self.manual {
                    self.status = Some(format!("CoCut {CURRENT} is up to date."));
                }
            }
            Ok(Event::Checked(Err(e))) => {
                self.checked_ok = false;
                if self.manual {
                    self.failed = true;
                    self.status = Some(e);
                }
            }
            Ok(Event::Downloaded(Ok(pending))) => {
                self.pending = Some(pending);
            }
            Ok(Event::Downloaded(Err(e))) => {
                self.restart = false;
                self.failed = true;
                self.status = Some(e);
            }
            Err(_) => {
                self.restart = false;
                if self.manual {
                    self.failed = true;
                    self.status = Some("Update interrupted. Please try again.".into());
                }
            }
        }
    }

    fn compact(&mut self, ctx: &egui::Context) {
        let label = if let Some((got, total)) = self.progress() {
            if total > 0 && got >= total {
                "Verifying update…".into()
            } else {
                let pct = if total > 0 { got.saturating_mul(100) / total } else { 0 };
                format!("Downloading update · {pct}%")
            }
        } else if self.failed {
            "Update failed · Retry".into()
        } else if self.pending.is_some() {
            "Update ready".into()
        } else if self.available.is_some() {
            "Update available".into()
        } else if self.task.is_some() {
            "Checking for updates…".into()
        } else {
            "CoCut is up to date".into()
        };
        egui::Area::new(egui::Id::unique("cocut.update.notice"))
            .order(egui::Order::Foreground)
            .movable(false)
            .anchor(egui::Align2::RIGHT_BOTTOM, [-14., -34.])
            .show(ctx, |ui| {
                egui::Frame::popup(ui.style()).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        if ui.button(label).on_hover_text("View update details").clicked() {
                            self.minimized = false;
                            self.manual = true;
                            ctx.request_repaint();
                        }
                        if self.task.is_none() && self.pending.is_none() && ui.small_button("×").on_hover_text("Dismiss").clicked() {
                            self.later();
                        }
                    });
                });
            });
    }

    pub fn show(&mut self, ctx: &egui::Context, app: &EditorApp, solo: bool) {
        if crate::launch_profile::current().is_nightly() {
            return;
        }
        if !self.acknowledged {
            self.acknowledged = true;
            acknowledge();
        }
        self.poll(ctx);
        let idle = solo && app.ui.mode == cocut_ui_egui::state::Mode::Home && !app.project_open() && !app.session.is_dirty() && !app.background_job_running();
        if !idle {
            self.restart = false;
        }

        // Honor actions triggered from Home ▸ Updates or Settings panels.
        if updates_ui::take_download_request(ctx) {
            if self.task.is_some() || self.pending.is_some() {
                // Already active or ready; do not start a duplicate download.
            } else if let Some(update) = self.available.clone() {
                self.start_download(ctx, update, idle);
            } else {
                self.failed = true;
                self.manual = true;
                self.status = Some("No release is ready to download. Check for updates first.".into());
            }
        }
        if updates_ui::take_restart_request(ctx) {
            if self.pending.is_some() {
                if idle {
                    self.restart = true;
                    ctx.request_repaint();
                } else {
                    self.manual = true;
                    self.minimized = false;
                    self.status = Some("Save and close your project (and finish active jobs or sharing) to restart and install.".into());
                }
            } else {
                self.failed = true;
                self.manual = true;
                self.status = Some("No verified update is downloaded yet.".into());
            }
        }

        // Push live snapshot every tick so Updates panel and sidebar dots always reflect real state.
        updates_ui::set_live_snapshot(ctx, self.snapshot());

        if self.pending.is_some() && self.restart && idle {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            return;
        }
        if self.status.is_none() && self.available.is_none() && self.pending.is_none() {
            return;
        }
        if self.minimized || (!idle && !self.manual) {
            self.compact(ctx);
            return;
        }
        egui::Window::new("CoCut updates").anchor(egui::Align2::CENTER_CENTER, [0., 0.]).default_width(380.).resizable(false).collapsible(false).show(
            ctx,
            |ui| {
                ui.spacing_mut().item_spacing.y = 8.;
                if let Some(update) = &self.available {
                    let summary = if self.pending.is_some() { "is ready" } else { "is available" };
                    ui.label(egui::RichText::new(format!("CoCut {} {summary}", update.version)).strong());
                    ui.label(format!("Installed {CURRENT}   ·   {PLATFORM_LABEL}   ·   {:.1} MB", update.bytes as f64 / 1e6));
                    ui.hyperlink_to("View release notes", &update.release_url);
                    ui.label("Both editors need the same version to work together.");
                    if !idle {
                        ui.label("Keep editing while the update downloads. To restart, finish jobs, leave sharing, and save and close your project.");
                    }
                }
                if let Some((got, total)) = self.progress() {
                    let frac = if total > 0 { got as f32 / total as f32 } else { 0.0 };
                    let text = if total > 0 && got >= total {
                        "Verifying download…".into()
                    } else {
                        format!("{:.1} of {:.1} MB", got as f64 / 1e6, total as f64 / 1e6)
                    };
                    ui.add(egui::ProgressBar::new(frac).desired_width(ui.available_width()).text(text));
                } else if self.task.is_some() {
                    ui.spinner();
                }
                if let Some(status) = &self.status {
                    ui.label(status);
                }
                ui.horizontal_wrapped(|ui| {
                    if self.task.is_none() {
                        if self.pending.is_some() {
                            if idle && ui.button("Restart now").clicked() {
                                self.restart = true;
                                ctx.request_repaint();
                            }
                        } else if let Some(update) = self.available.clone() {
                            let action = match (self.failed, idle) {
                                (true, true) => "Retry & restart",
                                (true, false) => "Retry download",
                                (false, true) => "Update & restart",
                                (false, false) => "Download update",
                            };
                            if ui.button(action).clicked() {
                                self.start_download(ctx, update, idle);
                            }
                        } else if self.failed && ui.button("Retry check").clicked() {
                            self.request_check(ctx);
                        }
                    }
                    if self.task.is_some() || self.pending.is_some() || !idle && self.available.is_some() {
                        if ui.button("Minimize").clicked() {
                            self.minimized = true;
                            self.restart = false;
                        }
                    }
                    if self.task.is_none() && self.pending.is_none() && ui.button(if self.available.is_some() { "Later" } else { "Close" }).clicked() {
                        self.later();
                    }
                });
            },
        );
    }

    pub fn on_exit(&mut self) {
        let Some(p) = self.pending.take() else { return };
        if !self.restart {
            if let Some(dir) = p.path.parent() {
                cleanup(dir, &p.path);
            }
            return;
        }
        if checksum(&p.path).ok().as_ref() != Some(&p.digest) || Command::new(&p.path).arg(APPLY).env(SHA, p.old_hash).env_remove(RUN).spawn().is_err() {
            crate::tell("CoCut could not start the update. Reopen your existing app to try again.", true);
        }
    }
}

// A helper runs from a freshly created sibling directory. Never accept a
// destination path from arguments or a release document.
fn apply() -> io::Result<()> {
    let helper = std::env::current_exe()?;
    let bad = || io::Error::other("Invalid update handoff");
    let dir = helper.parent().ok_or_else(bad)?;
    let id = stage_id(dir).ok_or_else(bad)?;
    let exe = dir.parent().ok_or_else(bad)?.join(helper.file_name().ok_or_else(bad)?);
    if dir != staging_dir(&exe, id) {
        return Err(bad());
    }
    #[cfg(windows)]
    if exe.extension().is_none_or(|ext| !ext.eq_ignore_ascii_case("exe")) {
        return Err(bad());
    }
    let previous = std::env::var(SHA).map_err(|_| bad())?;
    let backup = replace(&exe, &helper, &previous)?;
    if let Ok(mut child) = Command::new(&exe).env_remove(SHA).env(RUN, id.to_string()).spawn() {
        // A slow startup must never be killed. Roll back only if the process
        // actually exits before creating its first editor frame.
        let until = Instant::now() + Duration::from_secs(120);
        loop {
            if dir.join("ready").is_file() || Instant::now() >= until {
                return Ok(());
            }
            if child.try_wait()?.is_some() {
                if dir.join("ready").is_file() {
                    return Ok(());
                }
                break;
            }
            thread::sleep(Duration::from_millis(200));
        }
    }
    rollback(&exe, &backup, &previous)?;
    Command::new(&exe).env_remove(SHA).env_remove(RUN).spawn()?;
    Err(io::Error::other("The previous version was restored."))
}

fn replace(exe: &Path, helper: &Path, previous: &str) -> io::Result<PathBuf> {
    let bad = || io::Error::other("Invalid update handoff");
    let dir = helper.parent().ok_or_else(bad)?;
    if stage_id(dir).is_none()
        || dir.parent() != exe.parent()
        || helper.file_name() != exe.file_name()
        || !valid_hash(previous)
        || checksum(exe)? != previous
        || !fs::symlink_metadata(exe)?.is_file()
        || !fs::symlink_metadata(helper)?.is_file()
    {
        return Err(bad());
    }
    let replacement = dir.join("new.bin");
    let backup = dir.join("previous.bin");
    let mut file = File::create_new(&replacement)?;
    io::copy(&mut File::open(helper)?, &mut file)?;
    file.sync_all()?;
    drop(file);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&replacement, fs::Permissions::from_mode(0o755))?;
    }
    if checksum(&replacement)? != checksum(helper)? {
        return Err(bad());
    }
    fs::hard_link(exe, &backup).or_else(|_| {
        let mut file = File::create_new(&backup)?;
        io::copy(&mut File::open(exe)?, &mut file)?;
        file.sync_all()
    })?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&backup, fs::Permissions::from_mode(0o755))?;
    }
    if checksum(&backup)? != previous || checksum(exe)? != previous {
        return Err(bad());
    }
    // On Windows rename uses MoveFileExW with REPLACE_EXISTING. Retry while
    // the outgoing process still has its image loaded. On Unix, rename is atomic.
    let deadline = Instant::now() + Duration::from_secs(30);
    while let Err(error) = fs::rename(&replacement, exe) {
        if Instant::now() >= deadline {
            return Err(error);
        }
        thread::sleep(Duration::from_millis(200));
    }
    Ok(backup)
}

fn rollback(exe: &Path, backup: &Path, previous: &str) -> io::Result<()> {
    if checksum(backup)? != previous {
        return Err(io::Error::other("Could not verify the previous CoCut."));
    }
    fs::rename(backup, exe)
}

pub fn helper() -> Option<i32> {
    if std::env::args_os().nth(1).as_deref() != Some(std::ffi::OsStr::new(APPLY)) {
        return None;
    }
    Some(match apply() {
        Ok(()) => 0,
        Err(error) => {
            crate::tell(&format!("Could not complete the CoCut update. {error}"), true);
            1
        }
    })
}

fn acknowledge() {
    let Some(id) = std::env::var(RUN).ok().and_then(|n| n.parse::<u128>().ok()) else { return };
    let Ok(exe) = std::env::current_exe() else { return };
    let dir = staging_dir(&exe, id);
    if stage_id(&dir) != Some(id) || !dir.join("previous.bin").is_file() || File::create_new(dir.join("ready")).is_err() {
        return;
    }
    thread::spawn(move || {
        thread::sleep(Duration::from_secs(3));
        cleanup(&dir, &exe);
    });
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;

    #[test]
    #[ignore = "opt in to contacting the public GitHub release feed"]
    fn live_feed() -> Result<(), String> {
        let value: Value = serde_json::from_reader(get(FEED)?.as_reader().take(2_000_000)).map_err(|e| e.to_string())?;
        assert!(value["tag_name"].as_str().is_some_and(|s| s.starts_with('v')));
        assert_eq!(value["draft"], false);
        assert_eq!(value["prerelease"], false);
        parse_release(&value, CURRENT)?;
        let asset_name = platform_asset_name();
        if value["assets"].as_array().is_some_and(|a| a.iter().any(|asset| asset["name"] == asset_name)) {
            assert!(parse_release(&value, "0.0.0")?.is_some());
        }
        Ok(())
    }

    #[test]
    #[ignore = "opt in to downloading the latest public Windows EXE as inert temporary data"]
    fn live_exe_download() -> Result<(), String> {
        let value: Value = serde_json::from_reader(get(FEED)?.as_reader().take(2_000_000)).map_err(|e| e.to_string())?;
        let release = parse_release_for(&value, "0.0.0", "CoCut.exe")?.ok_or("No stable Windows executable on GitHub.")?;
        let id = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
        let root = std::env::temp_dir().join(format!("CoCut-asset-check-{id}"));
        fs::create_dir(&root).map_err(|e| e.to_string())?;
        let fixture = root.join("fixture.bin");
        fs::write(&fixture, b"test installation").map_err(|e| e.to_string())?;
        let received = AtomicU64::new(0);
        let result = download_to(release.clone(), &fixture, &received).and_then(|pending| {
            let mut magic = [0u8; 2];
            let header = File::open(&pending.path).and_then(|mut file| file.read_exact(&mut magic));
            cleanup(pending.path.parent().unwrap(), &fixture);
            header.map_err(|e| e.to_string())?;
            if &magic != b"MZ" || received.load(Ordering::Relaxed) != release.bytes {
                return Err("Windows EXE or byte count mismatch".into());
            }
            if let Some(d) = &release.digest
                && &pending.digest != d
            {
                return Err("Digest mismatch".into());
            }
            Ok(())
        });
        fs::remove_file(&fixture).map_err(|e| e.to_string())?;
        fs::remove_dir(&root).map_err(|e| e.to_string())?;
        result
    }

    #[test]
    fn parse_sha256sums_handles_multiple_formats_and_errors() {
        let h1 = "a".repeat(64);
        let h2 = "B".repeat(64);
        let manifest = format!(
            "# release checksums\n\
             {h1}  CoCut-linux-x64\n\
             {h2} *CoCut.exe\n\
             not-a-valid-hash  CoCut-bad\n"
        );
        assert_eq!(parse_sha256sums_for(&manifest, "CoCut-linux-x64"), Some(h1));
        assert_eq!(parse_sha256sums_for(&manifest, "CoCut.exe"), Some(h2.to_ascii_lowercase()));
        assert_eq!(parse_sha256sums_for(&manifest, "missing-file"), None);
        assert_eq!(parse_sha256sums_for(&manifest, "CoCut-bad"), None);
    }

    #[test]
    fn notification_progress_and_retry_state() {
        let mut updater = Updater::default();
        updater.available = parse_release_for(&release("v0.23.0", "CoCut.exe"), "0.22.0", "CoCut.exe").unwrap();
        updater.received = Some(Arc::new(AtomicU64::new(12)));
        assert_eq!(updater.progress(), Some((12, 50)));
        updater.restart = true;
        updater.manual = true;
        updater.next = Some(Instant::now() + INTERVAL);
        let (tx, rx) = mpsc::channel();
        updater.task = Some(rx);
        assert!(tx.send(Event::Downloaded(Err("interrupted".into()))).is_ok());
        updater.poll(&egui::Context::default());
        assert!(updater.failed && !updater.restart && updater.available.is_some());
        assert!(updater.progress().is_none());
        let snap = updater.snapshot();
        assert_eq!(snap.phase, UpdateUiPhase::Error);
        updater.later();
        assert_eq!(updater.dismissed, Some(Version::new(0, 23, 0)));
        assert!(!updater.failed && updater.available.is_none());
    }

    #[test]
    fn replaces_and_rolls_back_only_the_test_binary() -> io::Result<()> {
        let id = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
        let root = std::env::temp_dir().join(format!("CoCut-update-test-{id}"));
        fs::create_dir(&root)?;
        let original = root.join(platform_asset_name());
        let project = root.join("demo.fcproj");
        let dir = staging_dir(&original, id);
        fs::create_dir(&dir)?;
        let helper = dir.join(platform_asset_name());
        let unrelated = dir.join("unrelated.txt");
        fs::write(&project, b"personal work")?;
        fs::write(&unrelated, b"leave alone")?;
        fs::write(&original, b"old")?;
        fs::write(&helper, b"new")?;
        let previous = checksum(&original)?;
        assert!(replace(&original, &helper, &"0".repeat(64)).is_err());
        assert!(replace(&project, &helper, &checksum(&project)?).is_err());
        assert_eq!(fs::read(&original)?, b"old");
        let backup = replace(&original, &helper, &previous)?;
        assert_eq!(fs::read(&original)?, b"new");
        assert_eq!(fs::read(&backup)?, b"old");
        rollback(&original, &backup, &previous)?;
        cleanup(&dir, &original);
        cleanup(&root, &original);
        assert_eq!(fs::read(&original)?, b"old");
        assert_eq!(fs::read(&project)?, b"personal work");
        assert_eq!(fs::read(&unrelated)?, b"leave alone");
        for file in [original, project, unrelated] {
            fs::remove_file(file)?;
        }
        fs::remove_dir(dir)?;
        fs::remove_dir(root)
    }

    fn release(tag: &str, asset_name: &str) -> Value {
        serde_json::json!({
            "draft": false,
            "prerelease": false,
            "tag_name": tag,
            "html_url": format!("{RELEASES_TAG}/{tag}"),
            "assets": [{
                "name": asset_name,
                "size": 50,
                "state": "uploaded",
                "digest": format!("sha256:{}", "1".repeat(64))
            }]
        })
    }

    #[test]
    fn newer_stable_verified_platform_releases_only() {
        for tag in ["v0.21.2", "v0.22.0", "v0.23.0-beta.1"] {
            assert!(matches!(parse_release_for(&release(tag, "CoCut.exe"), "0.22.0", "CoCut.exe"), Ok(None)));
            assert!(matches!(parse_release_for(&release(tag, "CoCut-linux-x64"), "0.22.0", "CoCut-linux-x64"), Ok(None)));
        }

        // Drafts rejected
        let mut draft = release("v2.0.0", "CoCut.exe");
        draft["draft"] = Value::Bool(true);
        assert!(matches!(parse_release_for(&draft, "1.0.0", "CoCut.exe"), Ok(None)));

        // Both Windows and Linux assets accepted with digest
        let win = parse_release_for(&release("v2.0.1", "CoCut.exe"), "2.0.0", "CoCut.exe").unwrap().unwrap();
        assert_eq!(win.asset_name, "CoCut.exe");
        assert_eq!(win.release_url, format!("{RELEASES_TAG}/v2.0.1"));
        assert!(win.digest.is_some());

        let linux = parse_release_for(&release("v2.0.1", "CoCut-linux-x64"), "2.0.0", "CoCut-linux-x64").unwrap().unwrap();
        assert_eq!(linux.asset_name, "CoCut-linux-x64");
        assert!(linux.digest.is_some());

        // Missing digest without SHA256SUMS.txt fails
        let mut no_digest = release("v2.1.0", "CoCut.exe");
        no_digest["assets"][0]["digest"] = Value::Null;
        assert!(parse_release_for(&no_digest, "2.0.0", "CoCut.exe").is_err());

        // Missing digest WITH SHA256SUMS.txt falls back cleanly
        let mut with_sums = release("v2.1.0", "CoCut-linux-x64");
        with_sums["assets"][0]["digest"] = Value::Null;
        with_sums["assets"].as_array_mut().unwrap().push(serde_json::json!({
            "name": "SHA256SUMS.txt",
            "size": 128,
            "state": "uploaded"
        }));
        let parsed = parse_release_for(&with_sums, "2.0.0", "CoCut-linux-x64").unwrap().unwrap();
        assert!(parsed.digest.is_none());
        assert_eq!(parsed.sums_url.as_deref(), Some("https://github.com/iamsko/CoCut-Windows/releases/download/v2.1.0/SHA256SUMS.txt"));

        // Over 1 GiB up to 2 GiB accepted
        let mut large = release("v2.1.0", "CoCut-linux-x64");
        large["assets"][0]["size"] = serde_json::json!(1_500_000_000u64);
        assert!(parse_release_for(&large, "2.0.0", "CoCut-linux-x64").unwrap().is_some());

        // Wrong asset rejected
        let mut zip = release("v2.1.0", "CoCut.zip");
        zip["assets"][0]["name"] = "CoCut.zip".into();
        assert!(parse_release_for(&zip, "2.0.0", "CoCut.exe").is_err());
    }
}
