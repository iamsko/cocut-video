//! Standalone CoCut Storyboard Studio sidecar binary (`cocut-mod-board`).
//!
//! Supports `--version`, `--manifest`, and `--ipc-stdio` JSON-line worker mode.

#![forbid(unsafe_code)]
#![cfg_attr(
    not(test),
    deny(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::unimplemented,
        clippy::todo,
        clippy::unreachable,
    )
)]

use std::io::{BufRead, Write};
use std::process::ExitCode;

use cocut_mods::{
    ModKind, ModManifest, StudioIpcRequest, StudioIpcResponse, encode_base64, filter_command_list_json,
};
use cocut_storyboard::{
    Storyboard, TimelineBridgeOptions, build_edit_timeline_plan, execute_board_command, list_board_commands,
    timeline_plan_to_json,
};
use serde_json::Value;

const LOW_SPEC_MAX_SIDE: u32 = 960;

struct StoryboardWorker {
    board: Storyboard,
    low_spec: bool,
}

impl StoryboardWorker {
    fn new() -> Self {
        Self { board: Storyboard::starter_template("Untitled Storyboard"), low_spec: false }
    }

    fn handle(&mut self, req: StudioIpcRequest) -> (StudioIpcResponse, bool) {
        match req {
            StudioIpcRequest::Ping => (
                StudioIpcResponse::Pong {
                    studio: ModKind::Storyboard,
                    version: env!("CARGO_PKG_VERSION").to_string(),
                    low_spec: self.low_spec,
                },
                false,
            ),
            StudioIpcRequest::ListCommands { prefix } => {
                let (count, commands) = filter_command_list_json(list_board_commands(), prefix.as_deref());
                (StudioIpcResponse::Commands { count, commands }, false)
            }
            StudioIpcRequest::ExecuteCommand { command, params, doc } => (self.exec_cmd(&command, params, doc), false),
            StudioIpcRequest::RenderRgba { doc, max_width, max_height, .. } => {
                (self.render_rgba(doc, max_width, max_height), false)
            }
            StudioIpcRequest::ExportDoc { format, .. } => (self.export_doc(format.as_deref()), false),
            StudioIpcRequest::ImportDoc { doc } => (self.import_doc(doc), false),
            StudioIpcRequest::TrimCaches => {
                self.board.rebuild_spatial_index();
                (StudioIpcResponse::Ack { message: "storyboard spatial index compacted".into() }, false)
            }
            StudioIpcRequest::SetLowSpec { enabled } => {
                self.low_spec = enabled;
                (StudioIpcResponse::Ack { message: format!("storyboard low_spec={enabled}") }, false)
            }
            StudioIpcRequest::Shutdown => {
                (StudioIpcResponse::Ack { message: "storyboard worker shutting down".into() }, true)
            }
        }
    }

    fn exec_cmd(&mut self, command: &str, params: Value, doc: Option<Value>) -> StudioIpcResponse {
        if let Some(incoming) = doc
            && !incoming.is_null()
            && command != "board.newBoard"
        {
            match Storyboard::from_value(&incoming) {
                Ok(parsed) => self.board = parsed,
                Err(err) => return StudioIpcResponse::err("storyboard_doc_invalid", err.to_string()),
            }
        }
        let rev_before = self.board.revision;
        match execute_board_command(&mut self.board, command, params) {
            Ok(result) => {
                let changed = self.board.revision != rev_before || command == "board.newBoard";
                match self.board.to_value() {
                    Ok(doc_val) => StudioIpcResponse::CommandResult { result, doc: Some(doc_val), changed },
                    Err(err) => StudioIpcResponse::err("storyboard_serialize_failed", err.to_string()),
                }
            }
            Err(err) => StudioIpcResponse::err("storyboard_command_failed", err),
        }
    }

    fn render_rgba(&self, doc: Option<Value>, max_width: u32, max_height: u32) -> StudioIpcResponse {
        let (mw, mh) = clamp_render_bounds(max_width, max_height, self.low_spec);
        let rendered = match doc {
            Some(ref val) if !val.is_null() => match Storyboard::from_value(val) {
                Ok(parsed) => parsed.render_overview_rgba(mw, mh),
                Err(err) => return StudioIpcResponse::err("storyboard_render_failed", err.to_string()),
            },
            _ => self.board.render_overview_rgba(mw, mh),
        };
        StudioIpcResponse::RgbaFrame {
            width: rendered.0,
            height: rendered.1,
            rgba_base64: encode_base64(&rendered.2),
        }
    }

    fn export_doc(&self, format: Option<&str>) -> StudioIpcResponse {
        let Ok(doc_val) = self.board.to_value() else {
            return StudioIpcResponse::err("storyboard_export_failed", "failed to serialize board");
        };
        if let Some(fmt) = format {
            if fmt.eq_ignore_ascii_case("markdown") || fmt.eq_ignore_ascii_case("md") {
                return StudioIpcResponse::DocPayload {
                    doc: doc_val,
                    text: Some(self.board.export_shot_list_markdown()),
                };
            }
            if fmt.eq_ignore_ascii_case("timeline") || fmt.eq_ignore_ascii_case("edit") {
                let plan = build_edit_timeline_plan(&self.board, &TimelineBridgeOptions::default());
                return match timeline_plan_to_json(&plan) {
                    Ok(text) => StudioIpcResponse::DocPayload { doc: doc_val, text: Some(text) },
                    Err(err) => StudioIpcResponse::err("storyboard_timeline_export_failed", err.to_string()),
                };
            }
        }
        StudioIpcResponse::DocPayload { doc: doc_val, text: None }
    }

    fn import_doc(&mut self, doc: Value) -> StudioIpcResponse {
        match Storyboard::from_value(&doc) {
            Ok(parsed) => {
                self.board = parsed;
                StudioIpcResponse::Ack { message: "storyboard document imported".into() }
            }
            Err(err) => StudioIpcResponse::err("storyboard_import_failed", err.to_string()),
        }
    }
}

fn clamp_render_bounds(max_w: u32, max_h: u32, low_spec: bool) -> (u32, u32) {
    if !low_spec {
        return (max_w, max_h);
    }
    let w = if max_w == 0 { LOW_SPEC_MAX_SIDE } else { max_w.min(LOW_SPEC_MAX_SIDE) };
    let h = if max_h == 0 { LOW_SPEC_MAX_SIDE } else { max_h.min(LOW_SPEC_MAX_SIDE) };
    (w, h)
}

fn build_manifest() -> ModManifest {
    ModManifest::studio_default(
        ModKind::Storyboard,
        "CoCut Storyboard Studio",
        env!("CARGO_PKG_VERSION"),
        vec![
            "ipc-stdio".into(),
            "render-rgba".into(),
            "infinite-canvas".into(),
            "quadtree-culling".into(),
            "fountain-parser".into(),
            "edit-timeline-bridge".into(),
            "shot-list-markdown".into(),
        ],
    )
}

fn run_stdio_loop() -> ExitCode {
    let mut worker = StoryboardWorker::new();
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

    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--version" | "-V" => {
                println!("cocut-mod-board {}", env!("CARGO_PKG_VERSION"));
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
            other => {
                eprintln!(
                    "cocut-mod-board: unknown option `{other}` (expected --version, --manifest, or --ipc-stdio)"
                );
                return ExitCode::from(2);
            }
        }
    }

    if ipc_stdio {
        return run_stdio_loop();
    }

    println!(
        "cocut-mod-board {} (usage: --ipc-stdio | --manifest | --version)",
        env!("CARGO_PKG_VERSION")
    );
    ExitCode::SUCCESS
}
