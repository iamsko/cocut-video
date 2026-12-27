//! Live collaboration room state: named peer cursors, frame-pinned review comments,
//! client view-only review shares with watermarking/approval, and voice chat routing.

#![deny(
    clippy::cognitive_complexity,
    clippy::too_many_arguments,
    clippy::wildcard_imports
)]

use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, VecDeque};

/// Tasteful studio cursor color palette used for deterministic peer tinting.
const PEER_COLORS: [&str; 8] = [
    "#3B82F6", "#10B981", "#F59E0B", "#EC4899", "#8B5CF6", "#06B6D4", "#F97316", "#84CC16",
];

/// Return a stable hex accent color derived from a peer identifier.
pub fn deterministic_peer_color(peer_id: &str) -> &'static str {
    let mut hash = 0x811C_9DC5_u32;
    for b in peer_id.bytes() {
        hash ^= u32::from(b);
        hash = hash.wrapping_mul(0x0100_0193);
    }
    PEER_COLORS[(hash as usize) % PEER_COLORS.len()]
}

/// Real-time presence cursor shared by a collaborator across studios.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PeerCursor {
    pub peer_id: String,
    pub display_name: String,
    pub color_hex: String,
    pub active_studio: String,
    /// Normalized horizontal canvas coordinate (`0.0..=1.0`).
    pub norm_x: f32,
    /// Normalized vertical canvas coordinate (`0.0..=1.0`).
    pub norm_y: f32,
    pub active_tool: String,
    pub updated_at_ms: u64,
}

impl PeerCursor {
    /// Construct a cursor clamping normalized coordinates into `0.0..=1.0`.
    pub fn clamped(mut self) -> Self {
        self.norm_x = if self.norm_x.is_finite() {
            self.norm_x.clamp(0.0, 1.0)
        } else {
            0.5
        };
        self.norm_y = if self.norm_y.is_finite() {
            self.norm_y.clamp(0.0, 1.0)
        } else {
            0.5
        };
        if self.color_hex.trim().is_empty() {
            self.color_hex = deterministic_peer_color(&self.peer_id).to_string();
        }
        self
    }
}

/// Frame-pinned timestamped review note left by a collaborator or client.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FrameReviewComment {
    pub id: u64,
    pub author_id: String,
    pub author_name: String,
    pub frame_index: u64,
    pub timestamp_ms: u64,
    /// Optional normalized pin location on the frame (`0.0..=1.0`).
    pub norm_x: Option<f32>,
    /// Optional normalized pin location on the frame (`0.0..=1.0`).
    pub norm_y: Option<f32>,
    pub body: String,
    pub resolved: bool,
}

/// Input payload for creating a new frame-pinned comment.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NewFrameComment {
    pub author_id: String,
    pub author_name: String,
    pub frame_index: u64,
    pub timestamp_ms: u64,
    pub norm_x: Option<f32>,
    pub norm_y: Option<f32>,
    pub body: String,
}

/// Sign-off state for a shared client review link.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum ApprovalState {
    #[default]
    Pending,
    ChangesRequested,
    Approved,
}

/// View-only client review share link with optional watermark and approval status.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClientReviewShare {
    pub share_id: String,
    pub token: String,
    pub view_only: bool,
    pub watermark_enabled: bool,
    pub watermark_text: String,
    pub approval_state: ApprovalState,
    pub expires_at_ms: Option<u64>,
}

/// Single 16-bit PCM voice frame ready for transmission or jitter playback.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VoicePacket {
    pub peer_id: String,
    pub sequence: u32,
    pub timestamp_ms: u64,
    pub sample_rate_hz: u32,
    pub rms_level: f32,
    pub voice_active: bool,
    pub pcm16_samples: Vec<i16>,
}

/// Voice chat frame packetizer, RMS voice-activity detector, and bounded jitter buffer.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VoiceChatRouter {
    pub muted: bool,
    pub deafened: bool,
    pub vad_threshold: f32,
    pub max_jitter_packets: usize,
    next_seq: u32,
    jitter_buffer: BTreeMap<String, VecDeque<VoicePacket>>,
}

impl Default for VoiceChatRouter {
    fn default() -> Self {
        Self::new(0.025, 32)
    }
}

impl VoiceChatRouter {
    /// Construct a router with the given VAD RMS threshold and per-peer jitter capacity.
    pub fn new(vad_threshold: f32, max_jitter_packets: usize) -> Self {
        let safe_vad = if vad_threshold.is_finite() {
            vad_threshold.clamp(0.001, 1.0)
        } else {
            0.025
        };
        Self {
            muted: false,
            deafened: false,
            vad_threshold: safe_vad,
            max_jitter_packets: max_jitter_packets.max(2),
            next_seq: 1,
            jitter_buffer: BTreeMap::new(),
        }
    }

    /// Compute normalized root-mean-square energy (`0.0..=1.0`) for 16-bit PCM samples.
    pub fn compute_rms(samples: &[i16]) -> f32 {
        if samples.is_empty() {
            return 0.0;
        }
        let mut sum_sq = 0.0_f64;
        for &s in samples {
            let norm = f64::from(s) / 32_768.0;
            sum_sq += norm * norm;
        }
        (sum_sq / samples.len() as f64).sqrt().clamp(0.0, 1.0) as f32
    }

    /// Packetize outgoing 16-bit PCM audio. Returns `None` while muted or empty.
    pub fn packetize_pcm16(
        &mut self,
        peer_id: &str,
        timestamp_ms: u64,
        sample_rate_hz: u32,
        samples: &[i16],
    ) -> Option<VoicePacket> {
        if self.muted || samples.is_empty() {
            return None;
        }
        let rms_level = Self::compute_rms(samples);
        let seq = self.next_seq;
        self.next_seq = self.next_seq.saturating_add(1);
        Some(VoicePacket {
            peer_id: peer_id.to_string(),
            sequence: seq,
            timestamp_ms,
            sample_rate_hz: sample_rate_hz.max(8_000),
            rms_level,
            voice_active: rms_level >= self.vad_threshold,
            pcm16_samples: samples.to_vec(),
        })
    }

    /// Enqueue an inbound voice packet into the bounded per-peer jitter ring buffer.
    pub fn push_remote(&mut self, packet: VoicePacket) -> bool {
        if self.deafened {
            return false;
        }
        let queue = self
            .jitter_buffer
            .entry(packet.peer_id.clone())
            .or_default();
        while queue.len() >= self.max_jitter_packets {
            queue.pop_front();
        }
        queue.push_back(packet);
        true
    }

    /// Pop the next buffered packet for `peer_id`.
    pub fn pop_next(&mut self, peer_id: &str) -> Option<VoicePacket> {
        if self.deafened {
            return None;
        }
        self.jitter_buffer.get_mut(peer_id)?.pop_front()
    }

    /// Count queued packets currently held for `peer_id`.
    pub fn buffered_count(&self, peer_id: &str) -> usize {
        self.jitter_buffer.get(peer_id).map_or(0, VecDeque::len)
    }

    /// List peers whose most recent buffered packet shows active voice energy.
    pub fn active_speakers(&self) -> Vec<String> {
        if self.deafened {
            return Vec::new();
        }
        self.jitter_buffer
            .iter()
            .filter_map(|(peer_id, queue)| {
                let latest = queue.back()?;
                if latest.voice_active {
                    Some(peer_id.clone())
                } else {
                    None
                }
            })
            .collect()
    }
}

/// Complete live collaboration room state coordinating cursors, review pins, shares, and voice.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LiveCollabRoom {
    pub room_id: String,
    cursors: BTreeMap<String, PeerCursor>,
    comments: Vec<FrameReviewComment>,
    shares: BTreeMap<String, ClientReviewShare>,
    voice: VoiceChatRouter,
    next_comment_id: u64,
}

impl LiveCollabRoom {
    /// Create an empty live collaboration room.
    pub fn new(room_id: impl Into<String>) -> Self {
        Self {
            room_id: room_id.into(),
            cursors: BTreeMap::new(),
            comments: Vec::new(),
            shares: BTreeMap::new(),
            voice: VoiceChatRouter::default(),
            next_comment_id: 1,
        }
    }

    /// Insert or update a collaborator cursor.
    pub fn update_cursor(&mut self, cursor: PeerCursor) {
        let clamped = cursor.clamped();
        self.cursors.insert(clamped.peer_id.clone(), clamped);
    }

    /// Remove a collaborator cursor when they leave the room.
    pub fn remove_cursor(&mut self, peer_id: &str) -> Option<PeerCursor> {
        self.cursors.remove(peer_id)
    }

    /// Read all active cursors in deterministic peer-id order.
    pub fn cursors(&self) -> Vec<&PeerCursor> {
        self.cursors.values().collect()
    }

    /// Filter active cursors currently viewing `studio`.
    pub fn cursors_in_studio(&self, studio: &str) -> Vec<&PeerCursor> {
        self.cursors
            .values()
            .filter(|c| c.active_studio == studio)
            .collect()
    }

    /// Add a frame-pinned review comment and return its assigned id.
    pub fn add_comment(&mut self, input: NewFrameComment) -> u64 {
        let id = self.next_comment_id;
        self.next_comment_id = self.next_comment_id.saturating_add(1);
        let comment = FrameReviewComment {
            id,
            author_id: input.author_id,
            author_name: input.author_name,
            frame_index: input.frame_index,
            timestamp_ms: input.timestamp_ms,
            norm_x: input.norm_x.map(|v| v.clamp(0.0, 1.0)),
            norm_y: input.norm_y.map(|v| v.clamp(0.0, 1.0)),
            body: input.body,
            resolved: false,
        };
        self.comments.push(comment);
        id
    }

    /// Mark a frame-pinned comment as resolved or unresolved.
    pub fn resolve_comment(&mut self, comment_id: u64, resolved: bool) -> bool {
        if let Some(comment) = self.comments.iter_mut().find(|c| c.id == comment_id) {
            comment.resolved = resolved;
            return true;
        }
        false
    }

    /// Return all comments pinned to a specific frame index.
    pub fn comments_for_frame(&self, frame_index: u64) -> Vec<&FrameReviewComment> {
        self.comments
            .iter()
            .filter(|c| c.frame_index == frame_index)
            .collect()
    }

    /// Borrow all review comments in chronological insertion order.
    pub fn all_comments(&self) -> &[FrameReviewComment] {
        &self.comments
    }

    /// Create or replace a view-only client review share link.
    pub fn create_review_share(
        &mut self,
        share_id: impl Into<String>,
        token: impl Into<String>,
        watermark_text: impl Into<String>,
        expires_at_ms: Option<u64>,
    ) -> &ClientReviewShare {
        let id = share_id.into();
        let share = ClientReviewShare {
            share_id: id.clone(),
            token: token.into(),
            view_only: true,
            watermark_enabled: true,
            watermark_text: watermark_text.into(),
            approval_state: ApprovalState::Pending,
            expires_at_ms,
        };
        match self.shares.entry(id) {
            std::collections::btree_map::Entry::Occupied(mut entry) => {
                entry.insert(share);
                entry.into_mut()
            }
            std::collections::btree_map::Entry::Vacant(entry) => entry.insert(share),
        }
    }

    /// Toggle watermark visibility on an existing review share.
    pub fn set_watermark(&mut self, share_id: &str, enabled: bool) -> bool {
        if let Some(share) = self.shares.get_mut(share_id) {
            share.watermark_enabled = enabled;
            return true;
        }
        false
    }

    /// Update the approval state of a client review share.
    pub fn set_approval_state(&mut self, share_id: &str, state: ApprovalState) -> bool {
        if let Some(share) = self.shares.get_mut(share_id) {
            share.approval_state = state;
            return true;
        }
        false
    }

    /// Validate a view-only share token at `now_ms`.
    pub fn validate_share_token(&self, share_id: &str, token: &str, now_ms: u64) -> bool {
        let Some(share) = self.shares.get(share_id) else {
            return false;
        };
        if share.token != token {
            return false;
        }
        match share.expires_at_ms {
            Some(exp) => now_ms <= exp,
            None => true,
        }
    }

    /// Lookup a client review share by id.
    pub fn share(&self, share_id: &str) -> Option<&ClientReviewShare> {
        self.shares.get(share_id)
    }

    /// Borrow the voice chat router.
    pub fn voice(&self) -> &VoiceChatRouter {
        &self.voice
    }

    /// Mutably borrow the voice chat router.
    pub fn voice_mut(&mut self) -> &mut VoiceChatRouter {
        &mut self.voice
    }
}

#[cfg(test)]
mod tests {
    use crate::live_room::{
        ApprovalState, LiveCollabRoom, NewFrameComment, PeerCursor, VoiceChatRouter,
        deterministic_peer_color,
    };

    #[test]
    fn cursors_clamp_and_filter_by_studio() {
        let mut room = LiveCollabRoom::new("room-alpha");
        room.update_cursor(PeerCursor {
            peer_id: "p1".into(),
            display_name: "Maya".into(),
            color_hex: String::new(),
            active_studio: "color".into(),
            norm_x: 1.5,
            norm_y: -0.2,
            active_tool: "wheels".into(),
            updated_at_ms: 10,
        });
        let color_peers = room.cursors_in_studio("color");
        assert_eq!(color_peers.len(), 1);
        assert!((color_peers[0].norm_x - 1.0).abs() < 1e-4);
        assert!((color_peers[0].norm_y - 0.0).abs() < 1e-4);
        assert_eq!(color_peers[0].color_hex, deterministic_peer_color("p1"));
    }

    #[test]
    fn comments_and_review_shares_roundtrip() {
        let mut room = LiveCollabRoom::new("room-beta");
        let cid = room.add_comment(NewFrameComment {
            author_id: "client-1".into(),
            author_name: "Sam".into(),
            frame_index: 240,
            timestamp_ms: 10_000,
            norm_x: Some(0.4),
            norm_y: Some(0.6),
            body: "Lift midtones slightly".into(),
        });
        assert_eq!(room.comments_for_frame(240).len(), 1);
        assert!(room.resolve_comment(cid, true));
        assert!(room.all_comments()[0].resolved);

        room.create_review_share("sh-1", "tok-xyz", "CLIENT REVIEW", Some(5_000));
        assert!(room.validate_share_token("sh-1", "tok-xyz", 4_000));
        assert!(!room.validate_share_token("sh-1", "tok-xyz", 6_000));
        assert!(room.set_watermark("sh-1", false));
        assert!(room.set_approval_state("sh-1", ApprovalState::Approved));
        assert_eq!(
            room.share("sh-1").map(|s| s.approval_state),
            Some(ApprovalState::Approved)
        );
    }

    #[test]
    fn voice_router_detects_vad_and_bounds_jitter() {
        let mut router = VoiceChatRouter::new(0.05, 2);
        let quiet = vec![10i16; 160];
        let loud = vec![10_000i16; 160];
        let p1 = router.packetize_pcm16("p1", 0, 48_000, &quiet);
        let p2 = router.packetize_pcm16("p1", 20, 48_000, &loud);
        let p3 = router.packetize_pcm16("p1", 40, 48_000, &loud);
        assert!(p1.as_ref().is_some_and(|p| !p.voice_active));
        assert!(p2.as_ref().is_some_and(|p| p.voice_active));
        if let (Some(a), Some(b), Some(c)) = (p1, p2, p3) {
            assert!(router.push_remote(a));
            assert!(router.push_remote(b));
            assert!(router.push_remote(c));
        }
        assert_eq!(router.buffered_count("p1"), 2);
        assert_eq!(router.active_speakers(), vec!["p1"]);

        router.muted = true;
        assert!(router.packetize_pcm16("p1", 60, 48_000, &loud).is_none());
        router.deafened = true;
        assert!(router.pop_next("p1").is_none());
    }
}
