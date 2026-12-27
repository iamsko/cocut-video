//! JSON-line IPC protocol between CoCut core and standalone studio sidecar binaries.

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use thiserror::Error;

use crate::manifest::ModKind;

/// Transport channel used to communicate with a studio mod worker.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum IpcTransport {
    /// Newline-delimited JSON over child `stdin` / `stdout` (`--ipc-stdio`).
    Stdio,
    /// Platform named pipe / Unix domain socket path (`\\.\pipe\cocut-mod-<studio>`).
    NamedPipe(String),
}

/// Requests sent from CoCut core to a studio sidecar worker (1 JSON object per line).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum StudioIpcRequest {
    Ping,
    ListCommands {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        prefix: Option<String>,
    },
    ExecuteCommand {
        command: String,
        #[serde(default)]
        params: Value,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        doc: Option<Value>,
    },
    RenderRgba {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        doc: Option<Value>,
        #[serde(default)]
        max_width: u32,
        #[serde(default)]
        max_height: u32,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        artboard: Option<usize>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        scale: Option<f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        photo_id: Option<u64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        comp_id: Option<u64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        tick: Option<i64>,
    },
    ExportDoc {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        format: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        artboard: Option<usize>,
    },
    ImportDoc {
        doc: Value,
    },
    TrimCaches,
    SetLowSpec {
        enabled: bool,
    },
    Shutdown,
}

/// Responses returned by a studio sidecar worker (1 JSON object per line).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum StudioIpcResponse {
    Pong {
        studio: ModKind,
        version: String,
        low_spec: bool,
    },
    Commands {
        count: usize,
        commands: Vec<Value>,
    },
    CommandResult {
        result: Value,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        doc: Option<Value>,
        changed: bool,
    },
    RgbaFrame {
        width: u32,
        height: u32,
        /// Straight-alpha RGBA8 pixels encoded as standard Base64.
        rgba_base64: String,
    },
    DocPayload {
        doc: Value,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        text: Option<String>,
    },
    Ack {
        message: String,
    },
    Error {
        code: String,
        message: String,
    },
}

/// Transport or protocol errors while exchanging JSON-line messages.
#[derive(Debug, Error)]
pub enum StudioIpcError {
    #[error("IPC serialization error: {0}")]
    Serialize(#[from] serde_json::Error),
    #[error("IPC I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("sidecar binary for `{0}` is not installed; fall back to in-process host")]
    SidecarUnavailable(ModKind),
    #[error("sidecar process `{0}` terminated unexpectedly")]
    ProcessExited(ModKind),
    #[error("sidecar `{studio}` returned error ({code}): {message}")]
    Remote { studio: ModKind, code: String, message: String },
}

impl StudioIpcRequest {
    /// Encode as a single newline-terminated JSON line.
    pub fn to_json_line(&self) -> Result<String, StudioIpcError> {
        let mut s = serde_json::to_string(self)?;
        s.push('\n');
        Ok(s)
    }

    /// Decode from a single JSON line (trimmed of trailing newline).
    pub fn from_json_line(line: &str) -> Result<Self, StudioIpcError> {
        Ok(serde_json::from_str(line.trim())?)
    }
}

impl StudioIpcResponse {
    /// Encode as a single newline-terminated JSON line.
    pub fn to_json_line(&self) -> Result<String, StudioIpcError> {
        let mut s = serde_json::to_string(self)?;
        s.push('\n');
        Ok(s)
    }

    /// Decode from a single JSON line (trimmed of trailing newline).
    pub fn from_json_line(line: &str) -> Result<Self, StudioIpcError> {
        Ok(serde_json::from_str(line.trim())?)
    }

    /// Convenience constructor for structured worker errors.
    pub fn err(code: impl Into<String>, message: impl Into<String>) -> Self {
        Self::Error { code: code.into(), message: message.into() }
    }
}

/// Normalize and optionally prefix-filter a studio command listing returned as either a JSON array
/// or `{"commands": [...]}`.
pub fn filter_command_list_json(list: Value, prefix: Option<&str>) -> (usize, Vec<Value>) {
    let pref = prefix.unwrap_or("");
    let raw = match list {
        Value::Array(items) => items,
        Value::Object(mut map) => match map.remove("commands") {
            Some(Value::Array(items)) => items,
            _ => Vec::new(),
        },
        _ => Vec::new(),
    };
    let filtered: Vec<Value> = raw
        .into_iter()
        .filter(|entry| {
            pref.is_empty()
                || entry
                    .get("id")
                    .and_then(Value::as_str)
                    .is_some_and(|id| id.starts_with(pref))
        })
        .collect();
    let count = filtered.len();
    (count, filtered)
}

/// Build a canonical JSON descriptor for a command entry.
pub fn command_descriptor_json(id: &str, label: &str, params: &str, journal: bool) -> Value {
    json!({
        "id": id,
        "label": label,
        "params": params,
        "journal": journal,
    })
}
