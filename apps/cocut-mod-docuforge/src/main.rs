//! Standalone CoCut DocuForge Studio sidecar binary (`cocut-mod-docuforge`).
//!
//! Supports `--version`, `--manifest`, `--ipc-stdio`, and `--studio-dir`.

#![forbid(unsafe_code)]
#![cfg_attr(
    not(test),
    deny(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::unimplemented,
        clippy::todo,
        clippy::unreachable
    )
)]

use std::io::{BufRead, Write};
use std::path::PathBuf;
use std::process::ExitCode;

use cocut_docuforge::commands::{
    DocuForgeSession, execute_studio_command, list_studio_commands, render_preview_rgba,
};
use cocut_mods::{
    ModKind, ModManifest, StudioIpcRequest, StudioIpcResponse, encode_base64,
    filter_command_list_json,
};
use serde_json::Value;

const LOW_SPEC_MAX_WIDTH: u32 = 640;
const LOW_SPEC_MAX_HEIGHT: u32 = 360;

struct DocuForgeWorker {
    session: DocuForgeSession,
    _studio_dir: Option<PathBuf>,
    low_spec: bool,
}

impl DocuForgeWorker {
    fn new(studio_dir: Option<PathBuf>) -> Self {
        Self {
            session: DocuForgeSession::default(),
            _studio_dir: studio_dir,
            low_spec: false,
        }
    }

    fn handle(&mut self, req: StudioIpcRequest) -> (StudioIpcResponse, bool) {
        match req {
            StudioIpcRequest::Ping => (
                StudioIpcResponse::Pong {
                    studio: ModKind::DocuForge,
                    version: env!("CARGO_PKG_VERSION").to_string(),
                    low_spec: self.low_spec,
                },
                false,
            ),
            StudioIpcRequest::ListCommands { prefix } => {
                let (count, commands) =
                    filter_command_list_json(list_studio_commands(), prefix.as_deref());
                (StudioIpcResponse::Commands { count, commands }, false)
            }
            StudioIpcRequest::ExecuteCommand { command, params, doc } => {
                (self.exec_cmd(&command, params, doc), false)
            }
            StudioIpcRequest::RenderRgba { doc, max_width, max_height, .. } => {
                (self.render_rgba(doc, max_width, max_height), false)
            }
            StudioIpcRequest::ExportDoc { .. } => match serde_json::to_value(&self.session) {
                Ok(doc) => (StudioIpcResponse::DocPayload { doc, text: None }, false),
                Err(err) => (
                    StudioIpcResponse::err("docuforge_export_failed", err.to_string()),
                    false,
                ),
            },
            StudioIpcRequest::ImportDoc { doc } => (self.import_doc(doc), false),
            StudioIpcRequest::TrimCaches => {
                self.session.trim_caches();
                (
                    StudioIpcResponse::Ack {
                        message: "docuforge caches trimmed".into(),
                    },
                    false,
                )
            }
            StudioIpcRequest::SetLowSpec { enabled } => {
                self.low_spec = enabled;
                if enabled {
                    self.session.trim_caches();
                }
                (
                    StudioIpcResponse::Ack {
                        message: format!("docuforge low_spec={enabled}"),
                    },
                    false,
                )
            }
            StudioIpcRequest::Shutdown => {
                self.session.trim_caches();
                (
                    StudioIpcResponse::Ack {
                        message: "docuforge worker shutting down".into(),
                    },
                    true,
                )
            }
        }
    }

    fn exec_cmd(&mut self, command: &str, params: Value, doc: Option<Value>) -> StudioIpcResponse {
        if let Some(doc_val) = doc
            && let Ok(parsed) = serde_json::from_value::<DocuForgeSession>(doc_val)
        {
            self.session = parsed;
        }
        let before = serde_json::to_value(&self.session).unwrap_or(Value::Null);
        match execute_studio_command(&mut self.session, command, params) {
            Ok(result) => {
                let after = serde_json::to_value(&self.session).unwrap_or(Value::Null);
                let changed = after != before;
                StudioIpcResponse::CommandResult {
                    result,
                    doc: Some(after),
                    changed,
                }
            }
            Err(err) => StudioIpcResponse::err("docuforge_command_failed", err),
        }
    }

    fn render_rgba(
        &mut self,
        doc: Option<Value>,
        max_width: u32,
        max_height: u32,
    ) -> StudioIpcResponse {
        if let Some(doc_val) = doc
            && let Ok(parsed) = serde_json::from_value::<DocuForgeSession>(doc_val)
        {
            self.session = parsed;
        }
        let (mw, mh) = clamp_render_bounds(max_width, max_height, self.low_spec);
        let (width, height, pixels) = render_preview_rgba(&self.session, mw, mh);
        StudioIpcResponse::RgbaFrame {
            width,
            height,
            rgba_base64: encode_base64(&pixels),
        }
    }

    fn import_doc(&mut self, doc: Value) -> StudioIpcResponse {
        match serde_json::from_value::<DocuForgeSession>(doc) {
            Ok(parsed) => {
                self.session = parsed;
                StudioIpcResponse::Ack {
                    message: "docuforge document imported".into(),
                }
            }
            Err(err) => {
                StudioIpcResponse::err("docuforge_import_failed", err.to_string())
            }
        }
    }
}

fn clamp_render_bounds(max_w: u32, max_h: u32, low_spec: bool) -> (u32, u32) {
    if !low_spec {
        return (max_w, max_h);
    }
    let w = if max_w == 0 { LOW_SPEC_MAX_WIDTH } else { max_w.min(LOW_SPEC_MAX_WIDTH) };
    let h = if max_h == 0 { LOW_SPEC_MAX_HEIGHT } else { max_h.min(LOW_SPEC_MAX_HEIGHT) };
    (w, h)
}

fn build_manifest() -> ModManifest {
    ModManifest::studio_default(
        ModKind::DocuForge,
        "CoCut DocuForge Studio",
        env!("CARGO_PKG_VERSION"),
        vec![
            "ipc-stdio".into(),
            "render-rgba".into(),
            "crime-scene-3d".into(),
            "evidence-desk".into(),
            "cinema-data".into(),
            "photo-parallax".into(),
            "puppet-rig-2d".into(),
            "infinite-zoom".into(),
            "history-timeline".into(),
            "xray-exploded".into(),
            "motion-physics".into(),
            "story-director".into(),
        ],
    )
}

fn run_stdio_loop(studio_dir: Option<PathBuf>) -> ExitCode {
    let mut worker = DocuForgeWorker::new(studio_dir);
    let stdin = std::io::stdin();
    let stdout = std::io::stdout();
    let mut out = stdout.lock();

    for line_res in stdin.lock().lines() {
        let Ok(line) = line_res else { break };
        if line.trim().is_empty() {
            continue;
        }
        let (resp, should_exit) = match StudioIpcRequest::from_json_line(&line) {
            Ok(req) => worker.handle(req),
            Err(err) => (StudioIpcResponse::err("invalid_request", err.to_string()), false),
        };
        let Ok(wire) = resp.to_json_line() else { break };
        if out.write_all(wire.as_bytes()).is_err() || out.flush().is_err() {
            break;
        }
        if should_exit {
            break;
        }
    }
    ExitCode::SUCCESS
}

fn main() -> ExitCode {
    let mut args = std::env::args().skip(1);
    let mut ipc_stdio = false;
    let mut studio_dir = None;

    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--version" | "-V" => {
                println!("cocut-mod-docuforge {}", env!("CARGO_PKG_VERSION"));
                return ExitCode::SUCCESS;
            }
            "--manifest" => match serde_json::to_string_pretty(&build_manifest()) {
                Ok(json) => {
                    println!("{json}");
                    return ExitCode::SUCCESS;
                }
                Err(err) => {
                    eprintln!("failed to serialize manifest: {err}");
                    return ExitCode::FAILURE;
                }
            },
            "--ipc-stdio" => ipc_stdio = true,
            "--studio-dir" => {
                studio_dir = args.next().map(PathBuf::from);
            }
            other => {
                eprintln!(
                    "cocut-mod-docuforge: unknown option `{other}` (expected --version, --manifest, --ipc-stdio, or --studio-dir)"
                );
                return ExitCode::from(2);
            }
        }
    }

    if ipc_stdio {
        return run_stdio_loop(studio_dir);
    }

    println!(
        "cocut-mod-docuforge {} (usage: --ipc-stdio | --manifest | --version | --studio-dir <path>)",
        env!("CARGO_PKG_VERSION")
    );
    ExitCode::SUCCESS
}
