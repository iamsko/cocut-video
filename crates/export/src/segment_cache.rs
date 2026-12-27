//! InstantRender 2-second segment cache for copy-through incremental exports.
//!
//! Each export timeline is partitioned into fixed-duration segments (default [`DEFAULT_SEGMENT_SECS`]).
//! Unchanged segments whose content-addressed SHA-256 [`SegmentKey`] is resident in
//! [`InstantRenderCache`] are planned as [`SegmentPlanAction::CopyThrough`] so exports skip
//! redundant rendering and encoding while keeping memory strictly bounded via LRU eviction.

use std::collections::{BTreeMap, HashMap};

use serde::{Deserialize, Serialize};

/// Default duration of one InstantRender cache segment in seconds.
pub const DEFAULT_SEGMENT_SECS: f64 = 2.0;

/// Estimated relative cost of copying a cached encoded segment versus rendering and encoding it.
const COPY_THROUGH_COST_FACTOR: f64 = 0.05;

const SHA256_H0: [u32; 8] = [
    0x6a09_e667, 0xbb67_ae85, 0x3c6e_f372, 0xa54f_f53a,
    0x510e_527f, 0x9b05_688c, 0x1f83_d9ab, 0x5be0_cd19,
];

const SHA256_K: [u32; 64] = [
    0x428a_2f98, 0x7137_4491, 0xb5c0_fbcf, 0xe9b5_dba5, 0x3956_c25b, 0x59f1_11f1, 0x923f_82a4, 0xab1c_5ed5,
    0xd807_aa98, 0x1283_5b01, 0x2431_85be, 0x550c_7dc3, 0x72be_5d74, 0x80de_b1fe, 0x9bdc_06a7, 0xc19b_f174,
    0xe49b_69c1, 0xefbe_4786, 0x0fc1_9dc6, 0x240c_a1cc, 0x2de9_2c6f, 0x4a74_84aa, 0x5cb0_a9dc, 0x76f9_88da,
    0x983e_5152, 0xa831_c66d, 0xb003_27c8, 0xbf59_7fc7, 0xc6e0_0bf3, 0xd5a7_9147, 0x06ca_6351, 0x1429_2967,
    0x27b7_0a85, 0x2e1b_2138, 0x4d2c_6dfc, 0x5338_0d13, 0x650a_7354, 0x766a_0abb, 0x81c2_c92e, 0x9272_2c85,
    0xa2bf_e8a1, 0xa81a_664b, 0xc24b_8b70, 0xc76c_51a3, 0xd192_e819, 0xd699_0624, 0xf40e_3585, 0x106a_a070,
    0x19a4_c116, 0x1e37_6c08, 0x2748_774c, 0x34b0_bcb5, 0x391c_0cb3, 0x4ed8_aa4a, 0x5b9c_ca4f, 0x682e_6ff3,
    0x748f_82ee, 0x78a5_636f, 0x84c8_7814, 0x8cc7_0208, 0x90be_fffa, 0xa450_6ceb, 0xbef9_a3f7, 0xc671_78f2,
];

/// Content-addressed key uniquely identifying one encoded export segment.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct SegmentKey {
    pub segment_index: u32,
    pub start_tick: i64,
    pub end_tick: i64,
    pub width: u32,
    pub height: u32,
    pub fps_num: u32,
    pub fps_den: u32,
    pub codec: String,
    pub content_hash: String,
}

/// Planner action for one export segment.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum SegmentPlanAction {
    /// Cached segment matches the exact key and can be stream-copied directly.
    CopyThrough,
    /// Segment is absent or modified and must be rendered and encoded.
    RenderDirty,
}

/// Per-segment entry in an [`InstantRenderPlan`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SegmentPlanItem {
    pub segment_index: u32,
    pub action: SegmentPlanAction,
    pub content_hash: String,
    pub cached_bytes: usize,
}

/// Full incremental export plan derived from [`InstantRenderCache`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct InstantRenderPlan {
    pub total_segments: usize,
    pub copy_through_segments: usize,
    pub dirty_segments: usize,
    pub cache_hit_ratio: f64,
    pub estimated_speedup_x: f64,
    pub items: Vec<SegmentPlanItem>,
}

struct CacheEntry {
    bytes: Vec<u8>,
    seq: u64,
}

/// Bounded in-memory LRU cache for encoded 2-second export segments.
pub struct InstantRenderCache {
    max_bytes: usize,
    resident_bytes: usize,
    next_seq: u64,
    entries: HashMap<SegmentKey, CacheEntry>,
    order: BTreeMap<u64, SegmentKey>,
}

impl InstantRenderCache {
    /// Create a new bounded segment cache holding at most `max_bytes` of encoded payloads.
    pub fn new(max_bytes: usize) -> Self {
        Self {
            max_bytes,
            resident_bytes: 0,
            next_seq: 0,
            entries: HashMap::new(),
            order: BTreeMap::new(),
        }
    }

    /// Compute a lowercase hex SHA-256 hash over an ordered sequence of input slices in pure Rust.
    ///
    /// Each slice is length-prefixed with its 64-bit little-endian byte length so boundary shifts
    /// between adjacent slices (e.g. `["ab", "c"]` vs `["a", "bc"]`) cannot collide.
    pub fn compute_segment_hash(inputs: &[&[u8]]) -> String {
        let mut hasher = Sha256::new();
        for slice in inputs {
            let len_bytes = (slice.len() as u64).to_le_bytes();
            hasher.update(&len_bytes);
            hasher.update(slice);
        }
        hasher.finish_hex()
    }

    /// Insert or replace an encoded segment, evicting least-recently-used entries so total
    /// resident bytes stay strictly `<= max_bytes`.
    ///
    /// Payloads larger than `max_bytes` are not cached (and any prior entry for `key` is removed).
    pub fn put_segment(&mut self, key: SegmentKey, encoded_bytes: Vec<u8>) {
        if let Some(prev) = self.entries.remove(&key) {
            self.order.remove(&prev.seq);
            self.resident_bytes = self.resident_bytes.saturating_sub(prev.bytes.len());
        }
        if encoded_bytes.len() > self.max_bytes {
            return;
        }
        while self.resident_bytes.saturating_add(encoded_bytes.len()) > self.max_bytes {
            let Some((_, oldest_key)) = self.order.pop_first() else {
                break;
            };
            if let Some(evicted) = self.entries.remove(&oldest_key) {
                self.resident_bytes = self.resident_bytes.saturating_sub(evicted.bytes.len());
            }
        }
        let seq = self.alloc_seq();
        self.resident_bytes = self.resident_bytes.saturating_add(encoded_bytes.len());
        self.order.insert(seq, key.clone());
        self.entries.insert(key, CacheEntry { bytes: encoded_bytes, seq });
    }

    /// Fetch cached segment bytes and promote `key` to most-recently-used.
    pub fn get_segment(&mut self, key: &SegmentKey) -> Option<&[u8]> {
        let new_seq = self.alloc_seq();
        let entry = self.entries.get_mut(key)?;
        self.order.remove(&entry.seq);
        entry.seq = new_seq;
        self.order.insert(new_seq, key.clone());
        Some(&entry.bytes)
    }

    /// Plan which segments can be stream-copied from cache versus re-rendered and re-encoded.
    pub fn plan_export(&self, keys: &[SegmentKey]) -> InstantRenderPlan {
        let mut copy_through_segments = 0usize;
        let mut dirty_segments = 0usize;
        let mut items = Vec::with_capacity(keys.len());

        for key in keys {
            if let Some(entry) = self.entries.get(key) {
                copy_through_segments += 1;
                items.push(SegmentPlanItem {
                    segment_index: key.segment_index,
                    action: SegmentPlanAction::CopyThrough,
                    content_hash: key.content_hash.clone(),
                    cached_bytes: entry.bytes.len(),
                });
            } else {
                dirty_segments += 1;
                items.push(SegmentPlanItem {
                    segment_index: key.segment_index,
                    action: SegmentPlanAction::RenderDirty,
                    content_hash: key.content_hash.clone(),
                    cached_bytes: 0,
                });
            }
        }

        let total_segments = keys.len();
        let cache_hit_ratio = if total_segments == 0 {
            0.0
        } else {
            copy_through_segments as f64 / total_segments as f64
        };
        let estimated_speedup_x = if total_segments == 0 {
            1.0
        } else {
            let baseline = total_segments as f64;
            let planned = (dirty_segments as f64) + (copy_through_segments as f64) * COPY_THROUGH_COST_FACTOR;
            (baseline / planned.max(f64::EPSILON)).max(1.0)
        };

        InstantRenderPlan {
            total_segments,
            copy_through_segments,
            dirty_segments,
            cache_hit_ratio,
            estimated_speedup_x,
            items,
        }
    }

    /// Total encoded payload bytes currently held in cache.
    pub fn bytes_resident(&self) -> usize {
        self.resident_bytes
    }

    /// Number of encoded segments currently held in cache.
    pub fn segment_count(&self) -> usize {
        self.entries.len()
    }

    fn alloc_seq(&mut self) -> u64 {
        let seq = self.next_seq;
        self.next_seq = self.next_seq.saturating_add(1);
        seq
    }
}

struct Sha256 {
    state: [u32; 8],
    buf: [u8; 64],
    buf_len: usize,
    total_len: u64,
}

impl Sha256 {
    fn new() -> Self {
        Self {
            state: SHA256_H0,
            buf: [0u8; 64],
            buf_len: 0,
            total_len: 0,
        }
    }

    fn update(&mut self, mut data: &[u8]) {
        self.total_len = self.total_len.wrapping_add(data.len() as u64);
        if self.buf_len > 0 {
            let take = (64 - self.buf_len).min(data.len());
            self.buf[self.buf_len..self.buf_len + take].copy_from_slice(&data[..take]);
            self.buf_len += take;
            data = &data[take..];
            if self.buf_len == 64 {
                compress_block(&mut self.state, &self.buf);
                self.buf_len = 0;
            }
        }
        while data.len() >= 64 {
            let block = &data[..64];
            compress_block(&mut self.state, block);
            data = &data[64..];
        }
        if !data.is_empty() {
            self.buf[..data.len()].copy_from_slice(data);
            self.buf_len = data.len();
        }
    }

    fn finish_hex(mut self) -> String {
        let bit_len = self.total_len.wrapping_mul(8);
        self.buf[self.buf_len] = 0x80;
        self.buf_len += 1;
        if self.buf_len > 56 {
            self.buf[self.buf_len..].fill(0);
            compress_block(&mut self.state, &self.buf);
            self.buf_len = 0;
        }
        self.buf[self.buf_len..56].fill(0);
        self.buf[56..64].copy_from_slice(&bit_len.to_be_bytes());
        compress_block(&mut self.state, &self.buf);

        const HEX: &[u8; 16] = b"0123456789abcdef";
        let mut out = String::with_capacity(64);
        for word in self.state {
            for b in word.to_be_bytes() {
                out.push(HEX[(b >> 4) as usize] as char);
                out.push(HEX[(b & 0x0f) as usize] as char);
            }
        }
        out
    }
}

fn compress_block(state: &mut [u32; 8], block: &[u8]) {
    let mut w = [0u32; 64];
    for i in 0..16 {
        let off = i * 4;
        w[i] = u32::from_be_bytes([block[off], block[off + 1], block[off + 2], block[off + 3]]);
    }
    for i in 16..64 {
        let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
        let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
        w[i] = w[i - 16].wrapping_add(s0).wrapping_add(w[i - 7]).wrapping_add(s1);
    }
    let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut h] = *state;
    for i in 0..64 {
        let cap_s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
        let ch = (e & f) ^ ((!e) & g);
        let t1 = h.wrapping_add(cap_s1).wrapping_add(ch).wrapping_add(SHA256_K[i]).wrapping_add(w[i]);
        let cap_s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
        let maj = (a & b) ^ (a & c) ^ (b & c);
        let t2 = cap_s0.wrapping_add(maj);
        h = g;
        g = f;
        f = e;
        e = d.wrapping_add(t1);
        d = c;
        c = b;
        b = a;
        a = t1.wrapping_add(t2);
    }
    let next = [a, b, c, d, e, f, g, h];
    for i in 0..8 {
        state[i] = state[i].wrapping_add(next[i]);
    }
}

#[cfg(test)]
mod tests {
    use super::{DEFAULT_SEGMENT_SECS, InstantRenderCache, SegmentKey, SegmentPlanAction, Sha256};

    fn make_key(index: u32, payload: &[u8]) -> SegmentKey {
        SegmentKey {
            segment_index: index,
            start_tick: i64::from(index) * 2_000,
            end_tick: i64::from(index + 1) * 2_000,
            width: 1920,
            height: 1080,
            fps_num: 30,
            fps_den: 1,
            codec: "h264".into(),
            content_hash: InstantRenderCache::compute_segment_hash(&[payload]),
        }
    }

    #[test]
    fn default_segment_duration_is_two_seconds() {
        assert!((DEFAULT_SEGMENT_SECS - 2.0).abs() < f64::EPSILON);
    }

    #[test]
    fn sha256_matches_fips_vectors_and_boundary_prefixes_prevent_collisions() {
        let empty = Sha256::new();
        assert_eq!(empty.finish_hex(), "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855");
        let mut abc = Sha256::new();
        abc.update(b"abc");
        assert_eq!(abc.finish_hex(), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");

        let mut split = Sha256::new();
        split.update(&[b'a'; 60]);
        split.update(&[b'a'; 60]);
        let mut single = Sha256::new();
        single.update(&[b'a'; 120]);
        assert_eq!(split.finish_hex(), single.finish_hex());

        let h1 = InstantRenderCache::compute_segment_hash(&[b"ab", b"c"]);
        let h2 = InstantRenderCache::compute_segment_hash(&[b"a", b"bc"]);
        let h3 = InstantRenderCache::compute_segment_hash(&[b"ab", b"c"]);
        assert_eq!(h1.len(), 64);
        assert_ne!(h1, h2);
        assert_eq!(h1, h3);
    }

    #[test]
    fn lru_eviction_keeps_bytes_strictly_bounded_and_respects_recency() {
        let mut cache = InstantRenderCache::new(100);
        let k0 = make_key(0, b"seg-0");
        let k1 = make_key(1, b"seg-1");
        let k2 = make_key(2, b"seg-2");

        cache.put_segment(k0.clone(), vec![1u8; 40]);
        cache.put_segment(k1.clone(), vec![2u8; 40]);
        assert_eq!(cache.bytes_resident(), 80);
        assert_eq!(cache.segment_count(), 2);

        // Touch k0 so k1 becomes least-recently-used.
        assert_eq!(cache.get_segment(&k0), Some(&[1u8; 40][..]));

        // Inserting k2 (40 bytes) must evict k1 (not k0) to stay <= 100 bytes.
        cache.put_segment(k2.clone(), vec![3u8; 40]);
        assert!(cache.bytes_resident() <= 100);
        assert_eq!(cache.bytes_resident(), 80);
        assert_eq!(cache.segment_count(), 2);
        assert!(cache.get_segment(&k0).is_some());
        assert!(cache.get_segment(&k1).is_none());
        assert!(cache.get_segment(&k2).is_some());

        // Replacing an existing entry updates byte count accurately.
        cache.put_segment(k0.clone(), vec![9u8; 60]);
        assert_eq!(cache.bytes_resident(), 100);
        assert_eq!(cache.get_segment(&k0), Some(&[9u8; 60][..]));

        // Oversized payload is refused and removes any previous entry for the same key.
        cache.put_segment(k0.clone(), vec![7u8; 101]);
        assert!(cache.get_segment(&k0).is_none());
        assert_eq!(cache.bytes_resident(), 40);
        assert_eq!(cache.segment_count(), 1);
    }

    #[test]
    fn plan_export_reports_copy_through_dirty_ratio_and_speedup() {
        let mut cache = InstantRenderCache::new(1024);
        let keys: Vec<SegmentKey> = (0..5).map(|i| make_key(i, format!("frame-{i}").as_bytes())).collect();

        // Empty timeline plan is finite and well-defined.
        let empty = cache.plan_export(&[]);
        assert_eq!(empty.total_segments, 0);
        assert_eq!(empty.copy_through_segments, 0);
        assert_eq!(empty.dirty_segments, 0);
        assert!((empty.cache_hit_ratio - 0.0).abs() < f64::EPSILON);
        assert!((empty.estimated_speedup_x - 1.0).abs() < f64::EPSILON);

        // Cache 4 of 5 segments.
        for key in &keys[..4] {
            cache.put_segment(key.clone(), vec![42u8; 128]);
        }

        let plan = cache.plan_export(&keys);
        assert_eq!(plan.total_segments, 5);
        assert_eq!(plan.copy_through_segments, 4);
        assert_eq!(plan.dirty_segments, 1);
        assert!((plan.cache_hit_ratio - 0.8).abs() < 1e-9);
        assert!(plan.estimated_speedup_x > 3.5);
        assert_eq!(plan.items.len(), 5);
        assert!(plan.items[..4].iter().all(|item| item.action == SegmentPlanAction::CopyThrough && item.cached_bytes == 128));
        assert_eq!(plan.items[4].action, SegmentPlanAction::RenderDirty);
        assert_eq!(plan.items[4].cached_bytes, 0);

        // Round-trip serde check.
        let json = serde_json::to_string(&plan).unwrap();
        let decoded: super::InstantRenderPlan = serde_json::from_str(&json).unwrap();
        assert_eq!(decoded, plan);
    }
}
