//! Stdio or loopback Streamable HTTP/SSE (`--http [HOST:PORT]`) MCP server process.
//! Do not initialize the GUI, updater, logs, or recovery.
use cocut_automation::{CoCutMcp, http_transport, live};
use std::path::PathBuf;

const DEFAULT_HTTP_ADDR: &str = "127.0.0.1:18770";

pub(super) fn start() -> Result<(), String> {
    let mut args = std::env::args_os().skip(2).peekable();
    let mut dir = None;
    let mut read_only = false;
    let mut compact_tools = false;
    let mut headless = false;
    let mut when_closed = None;
    let mut http_addr: Option<String> = None;
    while let Some(arg) = args.next() {
        match arg.to_str() {
            Some("--data-dir") if dir.is_none() => {
                let value = args.next().filter(|s| !s.is_empty() && !s.to_string_lossy().starts_with("--")).ok_or("--data-dir needs a folder")?;
                dir = Some(std::path::absolute(PathBuf::from(value)).map_err(|e| e.to_string())?);
            }
            Some("--read-only") => read_only = true,
            Some("--compact-tools") | Some("--compact") => compact_tools = true,
            Some("--headless") => headless = true,
            Some("--when-closed") if when_closed.is_none() => {
                let value = args.next().ok_or("--when-closed needs launch, headless or error")?;
                when_closed = Some(value.to_str().and_then(live::WhenAppClosed::parse).ok_or("Expected launch, headless or error")?);
            }
            Some("--http") if http_addr.is_none() => {
                let next_is_addr = args.peek().and_then(|s| s.to_str()).is_some_and(|s| !s.is_empty() && !s.starts_with("--"));
                if next_is_addr {
                    let value = args.next().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| DEFAULT_HTTP_ADDR.to_string());
                    http_addr = Some(value);
                } else {
                    http_addr = Some(DEFAULT_HTTP_ADDR.to_string());
                }
            }
            Some(s) if http_addr.is_none() && s.starts_with("--http=") => {
                let value = s.trim_start_matches("--http=");
                http_addr = Some(if value.is_empty() { DEFAULT_HTTP_ADDR.to_string() } else { value.to_string() });
            }
            _ => return Err("Usage: CoCut.exe mcp [--read-only] [--compact-tools] [--data-dir DIR] [--http [HOST:PORT]] [--headless | --when-closed launch|headless|error]".into()),
        }
    }
    if headless && when_closed.is_some() {
        return Err("--headless cannot be combined with --when-closed".into());
    }
    let data_dir = dir.or_else(cocut_engine::autosave::default_data_dir).ok_or("Cannot find the CoCut profile. Pass --data-dir DIR.")?;
    let presets = data_dir.clone();
    let session = move || {
        let mut session = cocut_engine::Session::default();
        session.export_presets.set_dir(&presets);
        session
    };
    let runtime = tokio::runtime::Builder::new_multi_thread().enable_all().worker_threads(2).thread_stack_size(8 * 1024 * 1024)
        .build().map_err(|e| e.to_string())?;
    let result = runtime.block_on(async move {
        let server = if headless {
            super::register_hardware_decoders();
            super::register_gpu_frame_renderer();
            CoCutMcp::headless(session())
        } else {
            // A disconnected agent must not mistake an empty in-memory project for the user's window.
            let root = data_dir.clone();
            let mut config = live::LiveConfig::new(data_dir.clone(), Box::new(move || {
                if when_closed == Some(live::WhenAppClosed::Headless) && live::agents_allowed_now(&live::read_integrations(&root)) {
                    Ok(session())
                } else {
                    Err("No live CoCut session. On the editor PC enable Let AI agents use this window in Agents, save settings and reconnect using the same Windows account.".into())
                }
            }));
            config.when_closed = Some(when_closed.unwrap_or(live::WhenAppClosed::Error));
            if when_closed == Some(live::WhenAppClosed::Launch) {
                let exe = std::env::current_exe().map_err(|e| e.to_string())?;
                config.launch = Some(Box::new(move || {
                    use std::process::{Command, Stdio};
                    Command::new(&exe).arg("--data-dir").arg(&data_dir)
                        .stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null())
                        .spawn().map(|_| ()).map_err(|e| e.to_string())
                }));
            }
            CoCutMcp::live(config)
        };
        let server = if read_only { server.inspection_only() } else { server };
        let server = if compact_tools { server.with_compact_tools(true) } else { server };
        if let Some(bind_addr) = http_addr {
            http_transport::serve_http(server, &bind_addr).await
        } else {
            server.serve_stdio().await.map_err(|e| e.to_string())
        }
    });
    runtime.shutdown_background();
    result
}
