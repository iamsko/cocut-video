//! Append-only CRC32-verified delta-op crash shield journal and lightweight snapshot time machine.

use std::collections::BTreeSet;
use std::fmt;
use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::atomic::atomic_write;

const JOURNAL_MAGIC: &[u8; 4] = b"CSHJ";
const FRAME_KIND_OP: u8 = 1;
const FRAME_KIND_CLEAN_EXIT: u8 = 2;
const FRAME_HEADER_LEN: usize = 13; // 4 magic + 1 kind + 4 len + 4 crc32

/// Error returned by [`CrashShieldJournal`] and [`SnapshotTimeMachine`].
#[derive(Debug)]
pub enum CrashShieldError {
    Io(std::io::Error),
    Json(serde_json::Error),
    Corrupt(String),
    NotFound(String),
}

impl fmt::Display for CrashShieldError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(err) => write!(f, "crash shield I/O error: {err}"),
            Self::Json(err) => write!(f, "crash shield JSON error: {err}"),
            Self::Corrupt(msg) => write!(f, "crash shield data corrupt: {msg}"),
            Self::NotFound(id) => write!(f, "snapshot `{id}` not found"),
        }
    }
}

impl std::error::Error for CrashShieldError {}

impl From<std::io::Error> for CrashShieldError {
    fn from(value: std::io::Error) -> Self {
        Self::Io(value)
    }
}

impl From<serde_json::Error> for CrashShieldError {
    fn from(value: serde_json::Error) -> Self {
        Self::Json(value)
    }
}

/// Compute standard IEEE 802.3 CRC32 in pure Rust (zero extra dependencies).
pub fn crc32_ieee(bytes: &[u8]) -> u32 {
    let mut crc: u32 = 0xffff_ffff;
    for &byte in bytes {
        crc ^= byte as u32;
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xedb8_8320 & mask);
        }
    }
    !crc
}

/// Single delta operation persisted in [`CrashShieldJournal`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct JournalOpRecord {
    pub seq: u64,
    pub timestamp_ms: u64,
    pub kind: String,
    pub payload: Value,
}

/// Outcome of scanning a [`CrashShieldJournal`] during startup recovery.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RecoveryReport {
    pub unclean_shutdown: bool,
    pub recovered_ops: Vec<JournalOpRecord>,
    pub skipped_corrupt_frames: usize,
    pub last_clean_seq: Option<u64>,
}

/// Append-only CRC32-framed delta-op journal for instant crash detection and recovery.
#[derive(Clone, Debug)]
pub struct CrashShieldJournal {
    path: PathBuf,
    next_seq: u64,
}

impl CrashShieldJournal {
    /// Open (or initialize metadata for) a crash shield journal at `path`.
    pub fn open(path: impl Into<PathBuf>) -> Result<Self, CrashShieldError> {
        let path = path.into();
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            fs::create_dir_all(parent)?;
        }
        let next_seq = if path.exists() {
            let raw = fs::read(&path)?;
            let parsed = scan_journal_frames(&raw);
            parsed.max_seq.saturating_add(1)
        } else {
            1
        };
        Ok(Self { path, next_seq })
    }

    /// Path of the backing journal file.
    pub fn path(&self) -> &PathBuf {
        &self.path
    }

    /// Next monotonic sequence number that will be assigned by [`Self::append_op`].
    pub fn next_seq(&self) -> u64 {
        self.next_seq
    }

    /// Append a CRC32-verified delta operation and `sync_all` it to disk.
    pub fn append_op(&mut self, kind: &str, payload: Value, timestamp_ms: u64) -> Result<u64, CrashShieldError> {
        let seq = self.next_seq;
        let record = JournalOpRecord {
            seq,
            timestamp_ms,
            kind: kind.to_string(),
            payload,
        };
        let encoded = serde_json::to_vec(&record)?;
        append_frame(&self.path, FRAME_KIND_OP, &encoded)?;
        self.next_seq = seq.saturating_add(1);
        Ok(seq)
    }

    /// Append a clean-exit sentinel frame indicating the session closed normally.
    pub fn mark_clean_exit(&mut self, timestamp_ms: u64) -> Result<(), CrashShieldError> {
        heal_torn_tail(&self.path)?;
        let marker = serde_json::json!({
            "clean_exit": true,
            "last_seq": self.next_seq.saturating_sub(1),
            "timestamp_ms": timestamp_ms,
        });
        let encoded = serde_json::to_vec(&marker)?;
        append_frame(&self.path, FRAME_KIND_CLEAN_EXIT, &encoded)
    }

    /// True when the journal contains delta operations written after the last clean-exit frame.
    pub fn detect_unclean_shutdown(&self) -> Result<bool, CrashShieldError> {
        let report = self.replay_recovery()?;
        Ok(report.unclean_shutdown)
    }

    /// Verify every frame's CRC32, skip damaged/torn trailing bytes, and return ops needing replay.
    pub fn replay_recovery(&self) -> Result<RecoveryReport, CrashShieldError> {
        if !self.path.exists() {
            return Ok(RecoveryReport {
                unclean_shutdown: false,
                recovered_ops: Vec::new(),
                skipped_corrupt_frames: 0,
                last_clean_seq: None,
            });
        }
        let raw = fs::read(&self.path)?;
        let scanned = scan_journal_frames(&raw);
        let unclean = !scanned.pending_ops.is_empty();
        Ok(RecoveryReport {
            unclean_shutdown: unclean,
            recovered_ops: scanned.pending_ops,
            skipped_corrupt_frames: scanned.skipped_corrupt,
            last_clean_seq: scanned.last_clean_seq,
        })
    }

    /// Truncate the journal after a confirmed full project save.
    pub fn truncate_after_save(&mut self) -> Result<(), CrashShieldError> {
        if self.path.exists() {
            File::create(&self.path)?.sync_all()?;
        }
        self.next_seq = 1;
        Ok(())
    }
}

fn append_frame(path: &Path, kind: u8, payload: &[u8]) -> Result<(), CrashShieldError> {
    let crc = crc32_ieee(payload);
    let len = u32::try_from(payload.len()).map_err(|_| CrashShieldError::Corrupt("journal frame exceeds u32".into()))?;
    let mut file = OpenOptions::new().create(true).append(true).open(path)?;
    file.write_all(JOURNAL_MAGIC)?;
    file.write_all(&[kind])?;
    file.write_all(&len.to_le_bytes())?;
    file.write_all(&crc.to_le_bytes())?;
    file.write_all(payload)?;
    file.sync_all()?;
    Ok(())
}

fn heal_torn_tail(path: &Path) -> Result<(), CrashShieldError> {
    if !path.exists() {
        return Ok(());
    }
    let raw = fs::read(path)?;
    let scanned = scan_journal_frames(&raw);
    if scanned.valid_end < raw.len() {
        let mut file = File::create(path)?;
        file.write_all(&raw[..scanned.valid_end])?;
        file.sync_all()?;
    }
    Ok(())
}

struct ScannedJournal {
    pending_ops: Vec<JournalOpRecord>,
    skipped_corrupt: usize,
    last_clean_seq: Option<u64>,
    max_seq: u64,
    valid_end: usize,
}

fn scan_journal_frames(data: &[u8]) -> ScannedJournal {
    let mut pending_ops = Vec::new();
    let mut skipped_corrupt = 0usize;
    let mut last_clean_seq = None;
    let mut max_seq = 0u64;
    let mut pos = 0usize;
    let mut valid_end = 0usize;

    while pos < data.len() {
        if pos + FRAME_HEADER_LEN > data.len() || &data[pos..pos + 4] != JOURNAL_MAGIC {
            skipped_corrupt += 1;
            break;
        }
        let kind = data[pos + 4];
        let len = u32::from_le_bytes([data[pos + 5], data[pos + 6], data[pos + 7], data[pos + 8]]) as usize;
        let expected_crc = u32::from_le_bytes([data[pos + 9], data[pos + 10], data[pos + 11], data[pos + 12]]);
        let payload_start = pos + FRAME_HEADER_LEN;
        let Some(payload_end) = payload_start.checked_add(len) else {
            skipped_corrupt += 1;
            break;
        };
        let Some(payload) = data.get(payload_start..payload_end) else {
            skipped_corrupt += 1;
            break;
        };
        if crc32_ieee(payload) != expected_crc {
            skipped_corrupt += 1;
            pos = payload_end;
            valid_end = payload_end;
            continue;
        }
        handle_valid_frame(kind, payload, &mut pending_ops, &mut last_clean_seq, &mut max_seq, &mut skipped_corrupt);
        pos = payload_end;
        valid_end = payload_end;
    }

    ScannedJournal { pending_ops, skipped_corrupt, last_clean_seq, max_seq, valid_end }
}

fn handle_valid_frame(
    kind: u8,
    payload: &[u8],
    pending_ops: &mut Vec<JournalOpRecord>,
    last_clean_seq: &mut Option<u64>,
    max_seq: &mut u64,
    skipped_corrupt: &mut usize,
) {
    match kind {
        FRAME_KIND_OP => match serde_json::from_slice::<JournalOpRecord>(payload) {
            Ok(op) => {
                *max_seq = (*max_seq).max(op.seq);
                pending_ops.push(op);
            }
            Err(_) => *skipped_corrupt += 1,
        },
        FRAME_KIND_CLEAN_EXIT => {
            if let Ok(val) = serde_json::from_slice::<Value>(payload)
                && let Some(seq) = val.get("last_seq").and_then(Value::as_u64)
            {
                *last_clean_seq = Some(seq);
                *max_seq = (*max_seq).max(seq);
            }
            pending_ops.clear();
        }
        _ => *skipped_corrupt += 1,
    }
}

/// Metadata for a named milestone checkpoint stored by [`SnapshotTimeMachine`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SnapshotMeta {
    pub id: String,
    pub label: String,
    pub created_at_ms: u64,
    pub byte_size: usize,
    pub crc32: u32,
    pub op_count: usize,
}

/// High-level structural diff summary between two milestone snapshots.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SnapshotDiffSummary {
    pub from_id: String,
    pub to_id: String,
    pub byte_delta: i64,
    pub added_keys: Vec<String>,
    pub removed_keys: Vec<String>,
    pub changed_keys: Vec<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct SnapshotEnvelope {
    meta: SnapshotMeta,
    state: Value,
}

/// Lightweight named milestone checkpoint store with CRC32 verification and rollback.
#[derive(Clone, Debug)]
pub struct SnapshotTimeMachine {
    dir: PathBuf,
    counter: u64,
}

impl SnapshotTimeMachine {
    /// Open or create a snapshot checkpoint directory.
    pub fn new(dir: impl Into<PathBuf>) -> Result<Self, CrashShieldError> {
        let dir = dir.into();
        fs::create_dir_all(&dir)?;
        let counter = count_existing_snapshots(&dir) + 1;
        Ok(Self { dir, counter })
    }

    /// Create a named milestone checkpoint verified by CRC32.
    pub fn create_snapshot(
        &mut self,
        label: &str,
        state: &Value,
        created_at_ms: u64,
        op_count: usize,
    ) -> Result<SnapshotMeta, CrashShieldError> {
        let id = format!("snap-{:04}-{created_at_ms}", self.counter);
        self.counter = self.counter.saturating_add(1);
        let state_bytes = serde_json::to_vec(state)?;
        let meta = SnapshotMeta {
            id: id.clone(),
            label: label.to_string(),
            created_at_ms,
            byte_size: state_bytes.len(),
            crc32: crc32_ieee(&state_bytes),
            op_count,
        };
        let env = SnapshotEnvelope { meta: meta.clone(), state: state.clone() };
        let path = self.snapshot_path(&id);
        let encoded = serde_json::to_vec_pretty(&env)?;
        atomic_write(&path, &encoded)?;
        Ok(meta)
    }

    /// List all valid snapshots sorted chronologically.
    pub fn list_snapshots(&self) -> Result<Vec<SnapshotMeta>, CrashShieldError> {
        let mut items = Vec::new();
        for entry in fs::read_dir(&self.dir)? {
            let entry = entry?;
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) != Some("snap") {
                continue;
            }
            if let Ok(env) = read_snapshot_envelope(&path) {
                items.push(env.meta);
            }
        }
        items.sort_by_key(|m| (m.created_at_ms, m.id.clone()));
        Ok(items)
    }

    /// Compute a top-level structural diff summary between two snapshots.
    pub fn diff_summary(&self, from_id: &str, to_id: &str) -> Result<SnapshotDiffSummary, CrashShieldError> {
        let from_env = self.load_envelope(from_id)?;
        let to_env = self.load_envelope(to_id)?;
        let byte_delta = (to_env.meta.byte_size as i64) - (from_env.meta.byte_size as i64);
        let (added_keys, removed_keys, changed_keys) = diff_json_objects(&from_env.state, &to_env.state);
        Ok(SnapshotDiffSummary {
            from_id: from_id.to_string(),
            to_id: to_id.to_string(),
            byte_delta,
            added_keys,
            removed_keys,
            changed_keys,
        })
    }

    /// Restore the verified JSON state stored in snapshot `id`.
    pub fn rollback_to_snapshot(&self, id: &str) -> Result<Value, CrashShieldError> {
        Ok(self.load_envelope(id)?.state)
    }

    /// Delete a snapshot by id, returning `true` if a file was removed.
    pub fn delete_snapshot(&self, id: &str) -> Result<bool, CrashShieldError> {
        let path = self.snapshot_path(id);
        if !path.exists() {
            return Ok(false);
        }
        fs::remove_file(path)?;
        Ok(true)
    }

    fn snapshot_path(&self, id: &str) -> PathBuf {
        self.dir.join(format!("{id}.snap"))
    }

    fn load_envelope(&self, id: &str) -> Result<SnapshotEnvelope, CrashShieldError> {
        let path = self.snapshot_path(id);
        if !path.exists() {
            return Err(CrashShieldError::NotFound(id.to_string()));
        }
        read_snapshot_envelope(&path)
    }
}

fn read_snapshot_envelope(path: &Path) -> Result<SnapshotEnvelope, CrashShieldError> {
    let bytes = fs::read(path)?;
    let env: SnapshotEnvelope = serde_json::from_slice(&bytes)?;
    let state_bytes = serde_json::to_vec(&env.state)?;
    if crc32_ieee(&state_bytes) != env.meta.crc32 {
        return Err(CrashShieldError::Corrupt(format!("snapshot `{}` CRC32 mismatch", env.meta.id)));
    }
    Ok(env)
}

fn count_existing_snapshots(dir: &Path) -> u64 {
    let Ok(entries) = fs::read_dir(dir) else {
        return 0;
    };
    entries
        .flatten()
        .filter(|e| e.path().extension().and_then(|ext| ext.to_str()) == Some("snap"))
        .count() as u64
}

fn diff_json_objects(from: &Value, to: &Value) -> (Vec<String>, Vec<String>, Vec<String>) {
    let (Some(a), Some(b)) = (from.as_object(), to.as_object()) else {
        let changed = if from != to { vec!["<root>".into()] } else { Vec::new() };
        return (Vec::new(), Vec::new(), changed);
    };
    let mut keys = BTreeSet::new();
    keys.extend(a.keys().cloned());
    keys.extend(b.keys().cloned());
    let mut added = Vec::new();
    let mut removed = Vec::new();
    let mut changed = Vec::new();
    for key in keys {
        match (a.get(&key), b.get(&key)) {
            (None, Some(_)) => added.push(key),
            (Some(_), None) => removed.push(key),
            (Some(va), Some(vb)) if va != vb => changed.push(key),
            _ => {}
        }
    }
    (added, removed, changed)
}

#[cfg(test)]
mod tests {
    use serde_json::json;
    use tempfile::TempDir;

    use crate::crash_shield::{CrashShieldJournal, SnapshotTimeMachine, crc32_ieee};

    #[test]
    fn crc32_ieee_matches_standard_vector() {
        assert_eq!(crc32_ieee(b"123456789"), 0xcbf4_3926);
        assert_eq!(crc32_ieee(b""), 0);
    }

    #[test]
    fn journal_detects_unclean_shutdown_and_skips_torn_tail() {
        let tmp = TempDir::new().unwrap();
        let path = tmp.path().join("session.journal");

        let mut journal = CrashShieldJournal::open(&path).unwrap();
        assert!(!journal.detect_unclean_shutdown().unwrap());

        let s1 = journal.append_op("clip.trim", json!({"clip": 1, "frames": 12}), 100).unwrap();
        let s2 = journal.append_op("color.gain", json!({"gain": 1.15}), 200).unwrap();
        assert_eq!((s1, s2), (1, 2));
        assert!(journal.detect_unclean_shutdown().unwrap());

        // Simulate power cut leaving truncated trailing bytes.
        let mut bytes = std::fs::read(&path).unwrap();
        bytes.extend_from_slice(b"CSHJ\x01\xff\x00\x00\x00dead");
        std::fs::write(&path, &bytes).unwrap();

        let report = journal.replay_recovery().unwrap();
        assert!(report.unclean_shutdown);
        assert_eq!(report.recovered_ops.len(), 2);
        assert_eq!(report.skipped_corrupt_frames, 1);

        // Clean exit clears pending ops for next launch.
        journal.mark_clean_exit(300).unwrap();
        assert!(!journal.detect_unclean_shutdown().unwrap());
    }

    #[test]
    fn snapshot_time_machine_creates_diffs_and_rolls_back() {
        let tmp = TempDir::new().unwrap();
        let mut tm = SnapshotTimeMachine::new(tmp.path().join("snaps")).unwrap();

        let v1 = json!({"title": "Cut 1", "clips": 3, "legacy": true});
        let v2 = json!({"title": "Cut 2", "clips": 5, "grade": "warm"});

        let m1 = tm.create_snapshot("Rough Cut", &v1, 1000, 3).unwrap();
        let m2 = tm.create_snapshot("Color Pass", &v2, 2000, 9).unwrap();

        let list = tm.list_snapshots().unwrap();
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].id, m1.id);
        assert_eq!(list[1].id, m2.id);

        let diff = tm.diff_summary(&m1.id, &m2.id).unwrap();
        assert_eq!(diff.added_keys, vec!["grade"]);
        assert_eq!(diff.removed_keys, vec!["legacy"]);
        assert_eq!(diff.changed_keys, vec!["clips", "title"]);

        let restored = tm.rollback_to_snapshot(&m1.id).unwrap();
        assert_eq!(restored, v1);
        assert!(tm.delete_snapshot(&m2.id).unwrap());
        assert_eq!(tm.list_snapshots().unwrap().len(), 1);
    }
}
