//! Hold-to-talk live walkie-talkie director (`#20`).
//!
//! Captures live editorial context (playhead timecode, hovered layer/clip ID,
//! active studio, In/Out range) on hold start, appends streaming transcript
//! chunks without interrupting playback, and emits a stamped dispatch ticket
//! on release.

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

use serde::{Deserialize, Serialize};

use crate::CraftError;

/// Editor context snapshot captured when the director button is pressed.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct WalkieSessionSnapshot {
    pub playhead_sec: f64,
    pub hovered_layer_id: Option<String>,
    pub hovered_clip_id: Option<String>,
    pub active_studio: String,
    pub in_out_range: Option<(f64, f64)>,
    pub is_playing: bool,
}

impl Default for WalkieSessionSnapshot {
    fn default() -> Self {
        Self {
            playhead_sec: 0.0,
            hovered_layer_id: None,
            hovered_clip_id: None,
            active_studio: "sequence".into(),
            in_out_range: None,
            is_playing: false,
        }
    }
}

/// Stamped command dispatch ticket produced when releasing the hold-to-talk key.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DirectorDispatchTicket {
    pub ticket_id: u64,
    pub playhead_sec: f64,
    pub hovered_layer_id: Option<String>,
    pub hovered_clip_id: Option<String>,
    pub active_studio: String,
    pub in_out_range: Option<(f64, f64)>,
    pub transcript: String,
    pub started_at_ms: u64,
    pub dispatched_at_ms: u64,
    pub chunks_count: usize,
    pub playback_preserved: bool,
}

#[derive(Clone, Debug)]
struct ActiveHold {
    snapshot: WalkieSessionSnapshot,
    started_at_ms: u64,
    chunks: Vec<String>,
}

/// Non-blocking hold-to-talk director state machine.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct WalkieTalkieDirector {
    next_ticket_id: u64,
    history: Vec<DirectorDispatchTicket>,
    #[serde(skip)]
    active_hold: Option<ActiveHold>,
}

impl WalkieTalkieDirector {
    /// Create an idle walkie-talkie director.
    pub fn new() -> Self {
        Self {
            next_ticket_id: 1,
            history: Vec::new(),
            active_hold: None,
        }
    }

    /// True while a hold-to-talk capture session is active.
    pub fn is_holding(&self) -> bool {
        self.active_hold.is_some()
    }

    /// Borrow the snapshot captured at the start of the active hold.
    pub fn active_snapshot(&self) -> Option<&WalkieSessionSnapshot> {
        self.active_hold.as_ref().map(|h| &h.snapshot)
    }

    /// List previously dispatched tickets in chronological order.
    pub fn history(&self) -> &[DirectorDispatchTicket] {
        &self.history
    }

    /// Begin capturing a voice direction without pausing active playback.
    pub fn begin_hold(
        &mut self,
        mut snapshot: WalkieSessionSnapshot,
        now_ms: u64,
    ) -> Result<(), CraftError> {
        if self.active_hold.is_some() {
            return Err(CraftError::InvalidParameter {
                name: "hold_state",
                reason: "walkie hold session is already active",
            });
        }
        snapshot.playhead_sec = sanitize_non_neg(snapshot.playhead_sec);
        snapshot.in_out_range = snapshot.in_out_range.map(|(a, b)| {
            let sa = sanitize_non_neg(a);
            let sb = sanitize_non_neg(b);
            (sa.min(sb), sa.max(sb))
        });
        if snapshot.active_studio.trim().is_empty() {
            snapshot.active_studio = "sequence".into();
        }
        self.active_hold = Some(ActiveHold {
            snapshot,
            started_at_ms: now_ms,
            chunks: Vec::new(),
        });
        Ok(())
    }

    /// Append a live ASR transcript chunk while holding.
    pub fn push_transcript_chunk(&mut self, chunk: &str) -> Result<(), CraftError> {
        let Some(hold) = self.active_hold.as_mut() else {
            return Err(CraftError::InvalidParameter {
                name: "hold_state",
                reason: "cannot push transcript chunk without an active hold",
            });
        };
        let trimmed = chunk.trim();
        if !trimmed.is_empty() {
            hold.chunks.push(trimmed.to_string());
        }
        Ok(())
    }

    /// Finalize the active hold and emit a context-stamped dispatch ticket.
    pub fn release_and_dispatch(
        &mut self,
        now_ms: u64,
    ) -> Result<DirectorDispatchTicket, CraftError> {
        let Some(hold) = self.active_hold.take() else {
            return Err(CraftError::InvalidParameter {
                name: "hold_state",
                reason: "no active hold session to dispatch",
            });
        };
        let transcript = hold.chunks.join(" ");
        if transcript.is_empty() {
            return Err(CraftError::InvalidParameter {
                name: "transcript",
                reason: "cannot dispatch an empty voice direction",
            });
        }
        let id = self.next_ticket_id.max(1);
        self.next_ticket_id = id.saturating_add(1);
        let ticket = DirectorDispatchTicket {
            ticket_id: id,
            playhead_sec: hold.snapshot.playhead_sec,
            hovered_layer_id: hold.snapshot.hovered_layer_id,
            hovered_clip_id: hold.snapshot.hovered_clip_id,
            active_studio: hold.snapshot.active_studio,
            in_out_range: hold.snapshot.in_out_range,
            transcript,
            started_at_ms: hold.started_at_ms,
            dispatched_at_ms: now_ms.max(hold.started_at_ms),
            chunks_count: hold.chunks.len(),
            playback_preserved: hold.snapshot.is_playing,
        };
        self.history.push(ticket.clone());
        Ok(ticket)
    }
}

fn sanitize_non_neg(v: f64) -> f64 {
    if v.is_finite() { v.max(0.0) } else { 0.0 }
}

#[cfg(test)]
mod tests {
    use crate::walkie_director::{WalkieSessionSnapshot, WalkieTalkieDirector};

    #[test]
    fn hold_stream_and_dispatch_stamps_full_context() {
        let mut dir = WalkieTalkieDirector::new();
        let snap = WalkieSessionSnapshot {
            playhead_sec: 14.25,
            hovered_layer_id: Some("layer_title".into()),
            hovered_clip_id: Some("clip_07".into()),
            active_studio: "docuforge".into(),
            in_out_range: Some((18.0, 12.0)),
            is_playing: true,
        };
        dir.begin_hold(snap, 1000).expect("begin");
        assert!(dir.is_holding());
        dir.push_transcript_chunk("  Tighten this cut ").expect("chunk 1");
        dir.push_transcript_chunk("and add warm spotlight").expect("chunk 2");
        let ticket = dir.release_and_dispatch(2150).expect("dispatch");
        assert!(!dir.is_holding());
        assert_eq!(ticket.ticket_id, 1);
        assert_eq!(ticket.playhead_sec, 14.25);
        assert_eq!(ticket.hovered_layer_id.as_deref(), Some("layer_title"));
        assert_eq!(ticket.hovered_clip_id.as_deref(), Some("clip_07"));
        assert_eq!(ticket.active_studio, "docuforge");
        assert_eq!(ticket.in_out_range, Some((12.0, 18.0)));
        assert_eq!(ticket.transcript, "Tighten this cut and add warm spotlight");
        assert_eq!(ticket.chunks_count, 2);
        assert!(ticket.playback_preserved);
        assert_eq!(dir.history().len(), 1);
    }

    #[test]
    fn rejects_invalid_transitions_and_empty_dispatch() {
        let mut dir = WalkieTalkieDirector::new();
        assert!(dir.push_transcript_chunk("hi").is_err());
        assert!(dir.release_and_dispatch(10).is_err());
        dir.begin_hold(WalkieSessionSnapshot::default(), 10).expect("begin");
        assert!(dir.begin_hold(WalkieSessionSnapshot::default(), 20).is_err());
        dir.push_transcript_chunk("   ").expect("whitespace ignored");
        assert!(dir.release_and_dispatch(30).is_err());
        assert!(!dir.is_holding());
    }
}
