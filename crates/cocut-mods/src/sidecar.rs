//! Sidecar studio worker process launcher, crash recovery, and graceful in-process fallback.

use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

use crate::ipc::{IpcTransport, StudioIpcError, StudioIpcRequest, StudioIpcResponse};
use crate::manifest::ModKind;
use crate::registry::ModRegistry;

/// Launch and recovery policy for a [`SidecarModProcess`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SidecarConfig {
    pub kind: ModKind,
    /// Optional explicit path to `cocut-mod-<studio>.exe`. When `None`, the sidecar is unavailable
    /// and CoCut automatically falls back to the in-process studio host.
    pub binary_path: Option<PathBuf>,
    /// Maximum automatic restart attempts after an unexpected worker crash before falling back.
    pub max_restarts: u32,
    /// Initial low-spec memory/preview mode propagated to the sidecar after startup.
    pub low_spec: bool,
    /// Selected IPC transport (defaults to `--ipc-stdio`).
    pub transport: IpcTransport,
}

impl SidecarConfig {
    /// Resolve sidecar configuration for `kind` from a [`ModRegistry`].
    pub fn from_registry(registry: &ModRegistry, kind: ModKind, low_spec: bool) -> Self {
        Self {
            kind,
            binary_path: registry.sidecar_binary_for(kind),
            max_restarts: 2,
            low_spec,
            transport: IpcTransport::Stdio,
        }
    }
}

/// Observed lifecycle state of a [`SidecarModProcess`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SidecarState {
    /// Configured with a valid binary, not spawned yet (lazy startup).
    Idle,
    /// Running and connected over JSON-line IPC.
    Running,
    /// Binary missing or exceeded restart limit: caller should use the in-process studio host.
    FallbackInProcess,
    /// Explicitly shut down.
    Stopped,
}

struct RunningChild {
    child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
}

/// Manages one standalone studio sidecar binary (`mods/cocut-mod-<studio>.exe --ipc-stdio`).
///
/// - Lazy-starts on first request so unused studios consume 0 MB RAM.
/// - Automatically restarts on unexpected crash up to `config.max_restarts`.
/// - Signals [`SidecarState::FallbackInProcess`] if the mod binary is not installed or crashes
///   repeatedly, so CoCut seamlessly falls back to the compiled-in studio host.
pub struct SidecarModProcess {
    config: SidecarConfig,
    state: SidecarState,
    restarts: u32,
    running: Option<RunningChild>,
}

impl SidecarModProcess {
    /// Create a lazily-initialized sidecar handle. Does not spawn any OS process yet.
    pub fn new(config: SidecarConfig) -> Self {
        let initial_state = match &config.binary_path {
            Some(p) if p.is_file() => SidecarState::Idle,
            _ => SidecarState::FallbackInProcess,
        };
        Self { config, state: initial_state, restarts: 0, running: None }
    }

    pub fn kind(&self) -> ModKind {
        self.config.kind
    }

    pub fn state(&self) -> SidecarState {
        self.state
    }

    pub fn restart_count(&self) -> u32 {
        self.restarts
    }

    /// True when the sidecar binary is unavailable or exhausted restarts and the caller should
    /// route operations to the in-process studio host instead.
    pub fn should_fallback_in_process(&self) -> bool {
        self.state == SidecarState::FallbackInProcess
    }

    /// Spawn the sidecar process if it is not already running.
    pub fn ensure_started(&mut self) -> Result<(), StudioIpcError> {
        if self.running.is_some() {
            return Ok(());
        }
        let Some(binary) = self.config.binary_path.as_ref().filter(|p| p.is_file()).cloned() else {
            self.state = SidecarState::FallbackInProcess;
            return Err(StudioIpcError::SidecarUnavailable(self.config.kind));
        };

        let mut cmd = Command::new(&binary);
        match &self.config.transport {
            IpcTransport::Stdio => {
                cmd.arg("--ipc-stdio");
            }
            IpcTransport::NamedPipe(pipe) => {
                cmd.arg("--ipc-pipe").arg(pipe);
            }
        }
        cmd.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());

        let mut child = cmd.spawn()?;
        let stdin = match child.stdin.take() {
            Some(s) => s,
            None => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(StudioIpcError::ProcessExited(self.config.kind));
            }
        };
        let stdout = match child.stdout.take() {
            Some(s) => BufReader::new(s),
            None => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(StudioIpcError::ProcessExited(self.config.kind));
            }
        };

        self.running = Some(RunningChild { child, stdin, stdout });
        self.state = SidecarState::Running;

        if self.config.low_spec {
            let _ = self.exchange_once(&StudioIpcRequest::SetLowSpec { enabled: true });
        }
        Ok(())
    }

    /// Send a request and wait for the worker's response, with automatic crash recovery up to
    /// `config.max_restarts`.
    pub fn request(&mut self, req: &StudioIpcRequest) -> Result<StudioIpcResponse, StudioIpcError> {
        if self.state == SidecarState::FallbackInProcess {
            return Err(StudioIpcError::SidecarUnavailable(self.config.kind));
        }

        let mut attempt = 0u32;
        loop {
            self.ensure_started()?;
            match self.exchange_once(req) {
                Ok(resp) => return Ok(resp),
                Err(err) => {
                    self.terminate_child();
                    if matches!(req, StudioIpcRequest::Shutdown) {
                        self.state = SidecarState::Stopped;
                        return Err(err);
                    }
                    if attempt >= self.config.max_restarts {
                        log::warn!("CoCut mod `{}` exceeded {} restarts; falling back to in-process host", self.config.kind, self.config.max_restarts);
                        self.state = SidecarState::FallbackInProcess;
                        return Err(err);
                    }
                    attempt += 1;
                    self.restarts = self.restarts.saturating_add(1);
                    log::warn!("CoCut mod `{}` crashed ({err}); restarting (attempt {attempt})", self.config.kind);
                }
            }
        }
    }

    /// Gracefully ask the worker to flush caches and exit, then reap the child process.
    pub fn shutdown(&mut self) {
        if self.running.is_some() {
            let _ = self.exchange_once(&StudioIpcRequest::Shutdown);
        }
        self.terminate_child();
        if self.state != SidecarState::FallbackInProcess {
            self.state = SidecarState::Stopped;
        }
    }

    fn exchange_once(&mut self, req: &StudioIpcRequest) -> Result<StudioIpcResponse, StudioIpcError> {
        let Some(proc) = self.running.as_mut() else {
            return Err(StudioIpcError::ProcessExited(self.config.kind));
        };
        let line = req.to_json_line()?;
        proc.stdin.write_all(line.as_bytes())?;
        proc.stdin.flush()?;

        let mut reply_line = String::new();
        let read = proc.stdout.read_line(&mut reply_line)?;
        if read == 0 {
            return Err(StudioIpcError::ProcessExited(self.config.kind));
        }
        StudioIpcResponse::from_json_line(&reply_line)
    }

    fn terminate_child(&mut self) {
        if let Some(mut proc) = self.running.take() {
            drop(proc.stdin);
            match proc.child.try_wait() {
                Ok(Some(_)) => {}
                _ => {
                    let _ = proc.child.kill();
                    let _ = proc.child.wait();
                }
            }
        }
    }
}

impl Drop for SidecarModProcess {
    fn drop(&mut self) {
        self.shutdown();
    }
}
