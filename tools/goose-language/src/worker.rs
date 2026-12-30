//! Worker boundary for the Goose LSP host.
//!
//! This module deliberately defines the command/event contract separately from
//! the synchronous protocol client. The production worker implementation must
//! own the process and both pipes; callers (including the UI) only enqueue
//! commands and drain events. No blocking operation belongs in the frame loop.

use std::path::PathBuf;
use std::sync::mpsc::{Receiver, SyncSender, TryRecvError};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u32)]
pub enum LspState {
    Stopped = 0,
    Starting = 1,
    Initializing = 2,
    Ready = 3,
    Degraded = 4,
    Stopping = 5,
    Failed = 6,
}

#[derive(Debug, Clone)]
pub enum LspCommand {
    Open { uri: String, language_id: String, version: i64, text: String },
    Change { uri: String, version: i64, text: String },
    Close { uri: String },
    Stop,
}

#[derive(Debug, Clone)]
pub enum LspEvent {
    State(LspState),
    Diagnostics { uri: String, version: Option<i64>, payload_json: String },
    ServerMessage { payload_json: String },
    Error { code: u32, message: String },
    Exited { code: Option<i32> },
}

/// Bounded command queue prevents editor-side unbounded memory growth.
/// The sender is intended to be held by the Zig host behind an opaque handle.
pub struct LspCommandPort {
    tx: SyncSender<LspCommand>,
}

impl LspCommandPort {
    pub fn new(tx: SyncSender<LspCommand>) -> Self { Self { tx } }

    pub fn submit(&self, command: LspCommand) -> Result<(), LspCommand> {
        self.tx.try_send(command).map_err(|e| match e {
            std::sync::mpsc::TrySendError::Full(v) |
            std::sync::mpsc::TrySendError::Disconnected(v) => v,
        })
    }
}

/// Non-blocking event drain for the editor frame. The caller supplies a strict
/// per-frame budget; remaining events stay queued for the next frame.
pub fn drain_events(rx: &Receiver<LspEvent>, max_events: usize) -> Vec<LspEvent> {
    let mut events = Vec::with_capacity(max_events.min(64));
    for _ in 0..max_events {
        match rx.try_recv() {
            Ok(event) => events.push(event),
            Err(TryRecvError::Empty | TryRecvError::Disconnected) => break,
        }
    }
    events
}

/// Canonical workspace root passed to initialize(rootUri). URI encoding is
/// performed by the host's URI utility, not by string concatenation here.
#[derive(Debug, Clone)]
pub struct LspConfig {
    pub executable: PathBuf,
    pub workspace_root: PathBuf,
    pub command_capacity: usize,
    pub event_capacity: usize,
    pub shutdown_timeout_ms: u64,
}

impl Default for LspConfig {
    fn default() -> Self {
        Self {
            executable: PathBuf::new(),
            workspace_root: PathBuf::new(),
            command_capacity: 128,
            event_capacity: 256,
            shutdown_timeout_ms: 2_000,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::sync_channel;

    #[test]
    fn command_queue_is_bounded() {
        let (tx, _rx) = sync_channel(1);
        let port = LspCommandPort::new(tx);
        port.submit(LspCommand::Stop).unwrap();
        assert!(port.submit(LspCommand::Stop).is_err());
    }

    #[test]
    fn event_drain_respects_budget() {
        let (tx, rx) = std::sync::mpsc::channel();
        tx.send(LspEvent::State(LspState::Starting)).unwrap();
        tx.send(LspEvent::State(LspState::Ready)).unwrap();
        assert_eq!(drain_events(&rx, 1).len(), 1);
        assert_eq!(drain_events(&rx, 8).len(), 1);
    }
}
