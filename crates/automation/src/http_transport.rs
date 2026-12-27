//! Loopback Streamable HTTP / SSE transport (`--http [HOST:PORT]`) for CoCut MCP 2.0.
//!
//! Uses only `tokio::net::TcpListener` (zero external HTTP crate dependencies),
//! enforces loopback-only binding plus an `Origin` DNS-rebinding guard, and
//! routes JSON-RPC 2.0 requests directly through an in-process `rmcp` duplex session.

#![forbid(unsafe_code)]

use std::sync::Arc;

use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader, Lines};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::Mutex;

use crate::CoCutMcp;

const MAX_HTTP_HEADER_BYTES: usize = 32 * 1024;
const MAX_HTTP_BODY_BYTES: usize = 16 * 1024 * 1024;

/// Return true only for loopback addresses (`127.0.0.1`, `localhost`, `[::1]`, `::1`).
pub fn is_loopback_bind(addr: &str) -> bool {
    let trimmed = addr.trim();
    let host = if let Some(rest) = trimmed.strip_prefix('[') {
        rest.split(']').next().unwrap_or("")
    } else {
        trimmed.rsplit_once(':').map(|(h, _)| h).unwrap_or(trimmed)
    };
    matches!(host, "127.0.0.1" | "localhost" | "::1")
}

/// DNS-rebinding guard: accept omitted `Origin` (native clients / curl) or loopback / ChatGPT / Claude origins.
pub fn is_allowed_origin(origin: Option<&str>) -> bool {
    let Some(raw) = origin.map(str::trim).filter(|s| !s.is_empty()) else {
        return true;
    };
    let lower = raw.to_ascii_lowercase();
    lower.starts_with("http://127.0.0.1")
        || lower.starts_with("http://localhost")
        || lower.starts_with("http://[::1]")
        || lower.starts_with("https://127.0.0.1")
        || lower.starts_with("https://localhost")
        || lower.starts_with("https://[::1]")
        || lower == "https://chatgpt.com"
        || lower == "https://claude.ai"
}

struct DuplexMcpBridge {
    tx: tokio::io::DuplexStream,
    rx: Lines<BufReader<tokio::io::DuplexStream>>,
    initialized: bool,
}

impl DuplexMcpBridge {
    fn start(server: CoCutMcp) -> Self {
        let (tx, server_in) = tokio::io::duplex(1 << 22);
        let (server_out, rx) = tokio::io::duplex(1 << 22);
        tokio::spawn(async move {
            let _ = server.serve_io(server_in, server_out).await;
        });
        Self {
            tx,
            rx: BufReader::new(rx).lines(),
            initialized: false,
        }
    }

    async fn send_line(&mut self, line: &str) -> Result<(), String> {
        self.tx
            .write_all(format!("{line}\n").as_bytes())
            .await
            .map_err(|e| format!("mcp bridge write: {e}"))
    }

    async fn recv_json(&mut self) -> Result<Value, String> {
        loop {
            let line = self
                .rx
                .next_line()
                .await
                .map_err(|e| format!("mcp bridge read: {e}"))?
                .ok_or_else(|| "mcp bridge closed".to_string())?;
            let val: Value = serde_json::from_str(&line).map_err(|e| format!("mcp bridge json: {e}"))?;
            // Skip asynchronous server notifications when awaiting a request reply.
            if val.get("id").is_some() || val.get("method").is_none() {
                return Ok(val);
            }
        }
    }

    async fn ensure_initialized(&mut self) -> Result<(), String> {
        if self.initialized {
            return Ok(());
        }
        let init_req = json!({
            "jsonrpc": "2.0",
            "id": "__cocut_http_auto_init__",
            "method": "initialize",
            "params": {
                "protocolVersion": "2025-06-18",
                "capabilities": {},
                "clientInfo": { "name": "cocut-http-bridge", "version": env!("CARGO_PKG_VERSION") }
            }
        });
        self.send_line(&init_req.to_string()).await?;
        let _ = self.recv_json().await?;
        self.send_line(&json!({"jsonrpc": "2.0", "method": "notifications/initialized"}).to_string())
            .await?;
        self.initialized = true;
        Ok(())
    }

    async fn forward(&mut self, msg: Value) -> Result<Option<Value>, String> {
        let method = msg.get("method").and_then(Value::as_str).unwrap_or("");
        let has_id = msg.get("id").is_some();

        if method == "initialize" {
            self.send_line(&msg.to_string()).await?;
            let resp = self.recv_json().await?;
            self.initialized = true;
            return Ok(Some(resp));
        }
        if method == "notifications/initialized" || !has_id {
            if !self.initialized && method != "notifications/initialized" {
                self.ensure_initialized().await?;
            }
            self.send_line(&msg.to_string()).await?;
            return Ok(None);
        }

        self.ensure_initialized().await?;
        self.send_line(&msg.to_string()).await?;
        let resp = self.recv_json().await?;
        Ok(Some(resp))
    }
}

/// Bind a loopback address (`127.0.0.1:18770`, etc.) and serve Streamable HTTP/SSE MCP 2.0.
pub async fn serve_http(server: CoCutMcp, bind_addr: &str) -> Result<(), String> {
    if !is_loopback_bind(bind_addr) {
        return Err(format!(
            "refusing non-loopback MCP HTTP bind `{bind_addr}` (use 127.0.0.1, localhost, or [::1])"
        ));
    }
    let listener = TcpListener::bind(bind_addr)
        .await
        .map_err(|e| format!("bind {bind_addr}: {e}"))?;
    serve_http_listener(server, listener).await
}

/// Serve Streamable HTTP/SSE MCP 2.0/3.0 on an already-bound loopback [`TcpListener`].
pub async fn serve_http_listener(server: CoCutMcp, listener: TcpListener) -> Result<(), String> {
    let metrics_server = server.clone();
    let bridge = Arc::new(Mutex::new(DuplexMcpBridge::start(server)));
    loop {
        let (stream, _peer) = listener
            .accept()
            .await
            .map_err(|e| format!("http accept: {e}"))?;
        let bridge = bridge.clone();
        let metrics_server = metrics_server.clone();
        tokio::spawn(async move {
            let _ = handle_connection(stream, bridge, metrics_server).await;
        });
    }
}

async fn handle_connection(
    mut stream: TcpStream,
    bridge: Arc<Mutex<DuplexMcpBridge>>,
    metrics_server: CoCutMcp,
) -> Result<(), String> {
    let Some((method, path, origin, body)) = read_http_request(&mut stream).await? else {
        return Ok(());
    };

    if !is_allowed_origin(origin.as_deref()) {
        return write_json_response(&mut stream, 403, "Forbidden", &json!({"error": "origin rejected by DNS-rebinding guard"}), None).await;
    }

    let cors_origin = origin.as_deref().unwrap_or("http://127.0.0.1");
    let clean_path = path.split('?').next().unwrap_or(path.as_str());

    match (method.as_str(), clean_path) {
        ("OPTIONS", _) => write_empty_response(&mut stream, 204, "No Content", Some(cors_origin)).await,
        ("GET", "/health") => {
            let payload = json!({
                "ok": true,
                "server": "cocut",
                "version": env!("CARGO_PKG_VERSION"),
                "transport": "streamable-http",
                "endpoint": "/mcp",
                "sse": "/mcp/sse",
                "metrics": "/metrics",
                "activity": "/activity",
                "vault": "/vault",
                "copilot_control": "/copilot/control",
            });
            write_json_response(&mut stream, 200, "OK", &payload, Some(cors_origin)).await
        }
        ("GET", "/metrics") => {
            let payload = metrics_server.metrics_json();
            write_json_response(&mut stream, 200, "OK", &payload, Some(cors_origin)).await
        }
        ("GET", "/activity") => {
            let payload = metrics_server.activity_json();
            write_json_response(&mut stream, 200, "OK", &payload, Some(cors_origin)).await
        }
        ("GET", "/vault") => {
            let payload = metrics_server.vault_json();
            write_json_response(&mut stream, 200, "OK", &payload, Some(cors_origin)).await
        }
        ("POST", "/copilot/control") => {
            let req_val: Value = match serde_json::from_slice(&body) {
                Ok(v) => v,
                Err(e) => {
                    return write_json_response(
                        &mut stream,
                        400,
                        "Bad Request",
                        &json!({"error": format!("parse error: {e}")}),
                        Some(cors_origin),
                    )
                    .await;
                }
            };
            let action = req_val.get("action").and_then(Value::as_str).unwrap_or("");
            let checkpoint_id = req_val.get("checkpoint_id").and_then(Value::as_str);
            match metrics_server.copilot_control(action, checkpoint_id) {
                Ok(payload) => write_json_response(&mut stream, 200, "OK", &payload, Some(cors_origin)).await,
                Err(e) => write_json_response(&mut stream, 400, "Bad Request", &json!({"error": e}), Some(cors_origin)).await,
            }
        }
        ("GET", "/mcp/sse") => write_sse_handshake(&mut stream, cors_origin).await,
        ("POST", "/mcp") => {
            let req_val: Value = match serde_json::from_slice(&body) {
                Ok(v) => v,
                Err(e) => {
                    let err = json!({
                        "jsonrpc": "2.0",
                        "id": Value::Null,
                        "error": { "code": -32700, "message": format!("parse error: {e}") }
                    });
                    return write_json_response(&mut stream, 400, "Bad Request", &err, Some(cors_origin)).await;
                }
            };
            let mut guard = bridge.lock().await;
            if let Value::Array(batch) = req_val {
                if batch.is_empty() {
                    let err = json!({
                        "jsonrpc": "2.0",
                        "id": Value::Null,
                        "error": { "code": -32600, "message": "empty JSON-RPC batch" }
                    });
                    return write_json_response(&mut stream, 400, "Bad Request", &err, Some(cors_origin)).await;
                }
                let mut responses = Vec::with_capacity(batch.len());
                for item in batch {
                    match guard.forward(item).await {
                        Ok(Some(resp)) => responses.push(resp),
                        Ok(None) => {}
                        Err(e) => responses.push(json!({
                            "jsonrpc": "2.0",
                            "id": Value::Null,
                            "error": { "code": -32603, "message": e }
                        })),
                    }
                }
                if responses.is_empty() {
                    return write_empty_response(&mut stream, 202, "Accepted", Some(cors_origin)).await;
                }
                return write_json_response(&mut stream, 200, "OK", &Value::Array(responses), Some(cors_origin)).await;
            }
            match guard.forward(req_val).await {
                Ok(Some(resp)) => write_json_response(&mut stream, 200, "OK", &resp, Some(cors_origin)).await,
                Ok(None) => write_empty_response(&mut stream, 202, "Accepted", Some(cors_origin)).await,
                Err(e) => {
                    let err = json!({
                        "jsonrpc": "2.0",
                        "id": Value::Null,
                        "error": { "code": -32603, "message": e }
                    });
                    write_json_response(&mut stream, 500, "Internal Server Error", &err, Some(cors_origin)).await
                }
            }
        }
        _ => write_json_response(&mut stream, 404, "Not Found", &json!({"error": "not found"}), Some(cors_origin)).await,
    }
}

async fn read_http_request(stream: &mut TcpStream) -> Result<Option<(String, String, Option<String>, Vec<u8>)>, String> {
    let mut buf = Vec::with_capacity(4096);
    let mut temp = [0u8; 2048];
    let header_end = loop {
        if let Some(pos) = find_header_end(&buf) {
            break pos;
        }
        if buf.len() >= MAX_HTTP_HEADER_BYTES {
            return Err("http headers too large".into());
        }
        let n = stream.read(&mut temp).await.map_err(|e| format!("http read: {e}"))?;
        if n == 0 {
            return Ok(None);
        }
        buf.extend_from_slice(&temp[..n]);
    };

    let head = String::from_utf8_lossy(&buf[..header_end]);
    let mut lines = head.split("\r\n");
    let request_line = lines.next().unwrap_or("");
    let mut parts = request_line.split_whitespace();
    let method = parts.next().unwrap_or("").to_ascii_uppercase();
    let path = parts.next().unwrap_or("/").to_string();

    let mut content_length = 0usize;
    let mut origin = None;
    for line in lines {
        if let Some((k, v)) = line.split_once(':') {
            let key = k.trim().to_ascii_lowercase();
            let val = v.trim();
            if key == "content-length" {
                content_length = val.parse::<usize>().unwrap_or(0);
            } else if key == "origin" {
                origin = Some(val.to_string());
            }
        }
    }
    if content_length > MAX_HTTP_BODY_BYTES {
        return Err("http body too large".into());
    }

    let body_start = header_end + 4;
    let mut body = if buf.len() > body_start {
        buf[body_start..].to_vec()
    } else {
        Vec::new()
    };
    while body.len() < content_length {
        let need = (content_length - body.len()).min(temp.len());
        let n = stream.read(&mut temp[..need]).await.map_err(|e| format!("http body read: {e}"))?;
        if n == 0 {
            break;
        }
        body.extend_from_slice(&temp[..n]);
    }
    body.truncate(content_length);

    Ok(Some((method, path, origin, body)))
}

fn find_header_end(buf: &[u8]) -> Option<usize> {
    buf.windows(4).position(|w| w == b"\r\n\r\n")
}

async fn write_json_response(
    stream: &mut TcpStream,
    status: u16,
    reason: &str,
    payload: &Value,
    cors_origin: Option<&str>,
) -> Result<(), String> {
    let body = serde_json::to_vec(payload).unwrap_or_else(|_| b"{}".to_vec());
    let origin = cors_origin.unwrap_or("http://127.0.0.1");
    let header = format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nAccess-Control-Allow-Origin: {origin}\r\nAccess-Control-Allow-Headers: Content-Type, Accept, Mcp-Session-Id\r\nAccess-Control-Allow-Methods: GET, POST, OPTIONS\r\nConnection: close\r\n\r\n",
        body.len()
    );
    stream.write_all(header.as_bytes()).await.map_err(|e| e.to_string())?;
    stream.write_all(&body).await.map_err(|e| e.to_string())?;
    stream.flush().await.map_err(|e| e.to_string())
}

async fn write_empty_response(stream: &mut TcpStream, status: u16, reason: &str, cors_origin: Option<&str>) -> Result<(), String> {
    let origin = cors_origin.unwrap_or("http://127.0.0.1");
    let header = format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Length: 0\r\nAccess-Control-Allow-Origin: {origin}\r\nAccess-Control-Allow-Headers: Content-Type, Accept, Mcp-Session-Id\r\nAccess-Control-Allow-Methods: GET, POST, OPTIONS\r\nConnection: close\r\n\r\n"
    );
    stream.write_all(header.as_bytes()).await.map_err(|e| e.to_string())?;
    stream.flush().await.map_err(|e| e.to_string())
}

async fn write_sse_handshake(stream: &mut TcpStream, cors_origin: &str) -> Result<(), String> {
    let event = "event: endpoint\ndata: /mcp\n\n";
    let header = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nCache-Control: no-cache\r\nContent-Length: {}\r\nAccess-Control-Allow-Origin: {cors_origin}\r\nConnection: close\r\n\r\n{event}",
        event.len()
    );
    stream.write_all(header.as_bytes()).await.map_err(|e| e.to_string())?;
    stream.flush().await.map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loopback_and_origin_guards_reject_external_hosts() {
        assert!(is_loopback_bind("127.0.0.1:18770"));
        assert!(is_loopback_bind("localhost:0"));
        assert!(is_loopback_bind("[::1]:18770"));
        assert!(!is_loopback_bind("0.0.0.0:18770"));
        assert!(!is_loopback_bind("192.168.1.25:18770"));

        assert!(is_allowed_origin(None));
        assert!(is_allowed_origin(Some("http://127.0.0.1:3000")));
        assert!(is_allowed_origin(Some("https://chatgpt.com")));
        assert!(is_allowed_origin(Some("https://claude.ai")));
        assert!(!is_allowed_origin(Some("https://evil.example.com")));
    }

    async fn raw_http(addr: &str, req: &str) -> (u16, String) {
        let mut s = TcpStream::connect(addr).await.unwrap();
        s.write_all(req.as_bytes()).await.unwrap();
        let mut out = String::new();
        s.read_to_string(&mut out).await.unwrap();
        let status = out
            .lines()
            .next()
            .and_then(|l| l.split_whitespace().nth(1))
            .and_then(|c| c.parse::<u16>().ok())
            .unwrap_or(0);
        let body = out.split_once("\r\n\r\n").map(|(_, b)| b.to_string()).unwrap_or_default();
        (status, body)
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn serve_http_round_trips_health_sse_initialize_tools_and_call() {
        let mut session = cocut_engine::Session::default();
        session.execute("file.openDemoProject", json!({})).unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap().to_string();
        let task = tokio::spawn(serve_http_listener(CoCutMcp::headless(session), listener));

        let (st, health) = raw_http(&addr, "GET /health HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n").await;
        assert_eq!(st, 200);
        assert!(health.contains("\"streamable-http\""), "{health}");

        let (st, sse) = raw_http(&addr, "GET /mcp/sse HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n").await;
        assert_eq!(st, 200);
        assert!(sse.contains("event: endpoint"), "{sse}");

        // DNS rebinding guard blocks untrusted Origin.
        let (st, _) = raw_http(&addr, "GET /health HTTP/1.1\r\nHost: 127.0.0.1\r\nOrigin: https://evil.example\r\n\r\n").await;
        assert_eq!(st, 403);

        // JSON-RPC initialize
        let init_body = json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "initialize",
            "params": {
                "protocolVersion": "2025-06-18",
                "capabilities": {},
                "clientInfo": { "name": "test", "version": "1.0" }
            }
        })
        .to_string();
        let req = format!("POST /mcp HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{init_body}", init_body.len());
        let (st, body) = raw_http(&addr, &req).await;
        assert_eq!(st, 200);
        let init_json: Value = serde_json::from_str(&body).unwrap();
        assert_eq!(init_json["result"]["serverInfo"]["name"], json!("cocut"));

        // JSON-RPC tools/list
        let list_body = json!({"jsonrpc": "2.0", "id": 2, "method": "tools/list"}).to_string();
        let req = format!("POST /mcp HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{list_body}", list_body.len());
        let (st, body) = raw_http(&addr, &req).await;
        assert_eq!(st, 200);
        let list_json: Value = serde_json::from_str(&body).unwrap();
        let tools = list_json["result"]["tools"].as_array().unwrap();
        assert!(tools.len() <= crate::mcp_v2::MAX_ADVERTISED_TOOLS, "got {} tools", tools.len());

        // JSON-RPC tools/call
        let call_body = json!({
            "jsonrpc": "2.0",
            "id": 3,
            "method": "tools/call",
            "params": { "name": "doc_inspect", "arguments": {} }
        })
        .to_string();
        let req = format!("POST /mcp HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{call_body}", call_body.len());
        let (st, body) = raw_http(&addr, &req).await;
        assert_eq!(st, 200);
        let call_json: Value = serde_json::from_str(&body).unwrap();
        assert_eq!(call_json["result"]["isError"], json!(false), "{call_json}");

        // JSON-RPC 2.0 batch array on POST /mcp
        let batch_body = json!([
            {"jsonrpc": "2.0", "id": 10, "method": "ping"},
            {"jsonrpc": "2.0", "id": 11, "method": "resources/list"}
        ])
        .to_string();
        let req = format!("POST /mcp HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{batch_body}", batch_body.len());
        let (st, body) = raw_http(&addr, &req).await;
        assert_eq!(st, 200);
        let batch_json: Value = serde_json::from_str(&body).unwrap();
        let arr = batch_json.as_array().unwrap();
        assert_eq!(arr.len(), 2, "{batch_json}");
        assert_eq!(arr[0]["id"], json!(10));
        assert_eq!(arr[1]["id"], json!(11));

        // GET /metrics live TokenSavingsLedger endpoint
        let (st, metrics_body) = raw_http(&addr, "GET /metrics HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n").await;
        assert_eq!(st, 200);
        let metrics_json: Value = serde_json::from_str(&metrics_body).unwrap();
        assert!(metrics_json["state_rev"].is_u64(), "{metrics_json}");
        assert!(metrics_json["ledger"].is_object(), "{metrics_json}");

        // GET /activity, GET /vault, and POST /copilot/control (MCP 4.0 Live Co-Pilot)
        let (st, act_body) = raw_http(&addr, "GET /activity HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n").await;
        assert_eq!(st, 200);
        let act_json: Value = serde_json::from_str(&act_body).unwrap();
        assert_eq!(act_json["paused"], json!(false), "{act_json}");

        let (st, vault_body) = raw_http(&addr, "GET /vault HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n").await;
        assert_eq!(st, 200);
        let vault_json: Value = serde_json::from_str(&vault_body).unwrap();
        assert!(vault_json["count"].is_u64(), "{vault_json}");

        let pause_body = json!({"action": "pause"}).to_string();
        let req = format!(
            "POST /copilot/control HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{pause_body}",
            pause_body.len()
        );
        let (st, cp_body) = raw_http(&addr, &req).await;
        assert_eq!(st, 200);
        let cp_json: Value = serde_json::from_str(&cp_body).unwrap();
        assert_eq!(cp_json["paused"], json!(true), "{cp_json}");

        let resume_body = json!({"action": "resume"}).to_string();
        let req = format!(
            "POST /copilot/control HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{resume_body}",
            resume_body.len()
        );
        let (st, cp_body) = raw_http(&addr, &req).await;
        assert_eq!(st, 200);
        let cp_json: Value = serde_json::from_str(&cp_body).unwrap();
        assert_eq!(cp_json["paused"], json!(false), "{cp_json}");

        let bad_body = json!({"action": "invalid_action"}).to_string();
        let req = format!(
            "POST /copilot/control HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{bad_body}",
            bad_body.len()
        );
        let (st, _) = raw_http(&addr, &req).await;
        assert_eq!(st, 400);

        task.abort();
    }
}
