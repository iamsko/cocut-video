//! Content-addressed 64 KiB chunk binary delta updates verified with pure-Rust SHA-256.

use std::collections::{BTreeMap, HashMap};

use serde::{Deserialize, Serialize};

use crate::manifest::{ModError, ModResult};

/// Default chunk size for content-addressed delta manifests (64 KiB).
pub const CHUNK_SIZE_BYTES: usize = 64 * 1024;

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

/// Compute a lowercase hex FIPS 180-4 SHA-256 digest in pure Rust.
pub fn sha256_hex(data: &[u8]) -> String {
    let mut h = SHA256_H0;
    let mut padded = Vec::with_capacity(data.len() + 72);
    padded.extend_from_slice(data);
    padded.push(0x80);
    while padded.len() % 64 != 56 {
        padded.push(0);
    }
    let bit_len = (data.len() as u64).wrapping_mul(8);
    padded.extend_from_slice(&bit_len.to_be_bytes());
    for block in padded.chunks_exact(64) {
        compress_block(&mut h, block);
    }
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(64);
    for word in h {
        for b in word.to_be_bytes() {
            out.push(HEX[(b >> 4) as usize] as char);
            out.push(HEX[(b & 0x0f) as usize] as char);
        }
    }
    out
}

fn compress_block(h: &mut [u32; 8], block: &[u8]) {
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
    let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh] = *h;
    for i in 0..64 {
        let cap_s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
        let ch = (e & f) ^ ((!e) & g);
        let t1 = hh.wrapping_add(cap_s1).wrapping_add(ch).wrapping_add(SHA256_K[i]).wrapping_add(w[i]);
        let cap_s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
        let maj = (a & b) ^ (a & c) ^ (b & c);
        let t2 = cap_s0.wrapping_add(maj);
        hh = g;
        g = f;
        f = e;
        e = d.wrapping_add(t1);
        d = c;
        c = b;
        b = a;
        a = t1.wrapping_add(t2);
    }
    let next = [a, b, c, d, e, f, g, hh];
    for i in 0..8 {
        h[i] = h[i].wrapping_add(next[i]);
    }
}

/// Descriptor for one fixed-size content-addressed chunk.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChunkRef {
    pub index: u64,
    pub sha256: String,
    pub size: usize,
}

/// Content-addressed manifest describing a release binary as 64 KiB SHA-256 chunks.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeltaManifest {
    pub version: String,
    pub total_size: u64,
    pub file_sha256: String,
    pub chunk_size: usize,
    pub chunks: Vec<ChunkRef>,
}

impl DeltaManifest {
    /// Build a manifest using the standard 64 KiB chunk size.
    pub fn from_bytes(version: impl Into<String>, data: &[u8]) -> Self {
        Self::from_bytes_with_chunk_size(version, data, CHUNK_SIZE_BYTES)
    }

    /// Build a manifest with a custom positive chunk size.
    pub fn from_bytes_with_chunk_size(version: impl Into<String>, data: &[u8], chunk_size: usize) -> Self {
        let size = chunk_size.max(1);
        let chunks = data
            .chunks(size)
            .enumerate()
            .map(|(idx, slice)| ChunkRef {
                index: idx as u64,
                sha256: sha256_hex(slice),
                size: slice.len(),
            })
            .collect();
        Self {
            version: version.into(),
            total_size: data.len() as u64,
            file_sha256: sha256_hex(data),
            chunk_size: size,
            chunks,
        }
    }
}

/// Binary delta containing only chunks missing from the local file.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeltaPatch {
    pub target_manifest: DeltaManifest,
    pub reused_chunks: usize,
    pub changed_chunks: BTreeMap<String, Vec<u8>>,
}

impl DeltaPatch {
    /// Number of raw bytes that must be fetched for changed chunks.
    pub fn download_bytes(&self) -> usize {
        self.changed_chunks.values().map(Vec::len).sum()
    }

    /// Bandwidth saved relative to downloading the entire target file (`[0.0, 1.0]`).
    pub fn savings_ratio(&self) -> f32 {
        let total = self.target_manifest.total_size;
        if total == 0 {
            return 1.0;
        }
        let downloaded = self.download_bytes() as u64;
        total.saturating_sub(downloaded) as f32 / total as f32
    }
}

/// Compute the minimal chunk patch needed to upgrade `local_bytes` to `remote_bytes`.
pub fn compute_delta(local_bytes: &[u8], remote_manifest: &DeltaManifest, remote_bytes: &[u8]) -> ModResult<DeltaPatch> {
    if sha256_hex(remote_bytes) != remote_manifest.file_sha256 {
        return Err(ModError::Validation("remote bytes do not match target manifest SHA-256".into()));
    }
    let chunk_size = remote_manifest.chunk_size.max(1);
    let local_hashes: HashMap<String, ()> = local_bytes
        .chunks(chunk_size)
        .map(|slice| (sha256_hex(slice), ()))
        .collect();

    let mut reused = 0usize;
    let mut changed = BTreeMap::new();
    for (chunk_ref, remote_slice) in remote_manifest.chunks.iter().zip(remote_bytes.chunks(chunk_size)) {
        if local_hashes.contains_key(&chunk_ref.sha256) {
            reused += 1;
        } else {
            changed.entry(chunk_ref.sha256.clone()).or_insert_with(|| remote_slice.to_vec());
        }
    }
    Ok(DeltaPatch {
        target_manifest: remote_manifest.clone(),
        reused_chunks: reused,
        changed_chunks: changed,
    })
}

/// Reconstruct the updated binary by reusing matching local chunks and inserting patched chunks,
/// verifying every chunk hash and the final full-file SHA-256.
pub fn apply_binary_delta(local_bytes: &[u8], patch: &DeltaPatch) -> ModResult<Vec<u8>> {
    let manifest = &patch.target_manifest;
    let chunk_size = manifest.chunk_size.max(1);
    let local_chunks: HashMap<String, &[u8]> = local_bytes
        .chunks(chunk_size)
        .map(|slice| (sha256_hex(slice), slice))
        .collect();

    let mut output = Vec::with_capacity(manifest.total_size as usize);
    for chunk_ref in &manifest.chunks {
        let bytes = if let Some(existing) = local_chunks.get(&chunk_ref.sha256) {
            *existing
        } else if let Some(patched) = patch.changed_chunks.get(&chunk_ref.sha256) {
            patched.as_slice()
        } else {
            return Err(ModError::Validation(format!("missing chunk `{}` while applying delta", chunk_ref.sha256)));
        };
        if bytes.len() != chunk_ref.size || sha256_hex(bytes) != chunk_ref.sha256 {
            return Err(ModError::Validation(format!("chunk {} failed SHA-256 verification", chunk_ref.index)));
        }
        output.extend_from_slice(bytes);
    }
    if output.len() as u64 != manifest.total_size || sha256_hex(&output) != manifest.file_sha256 {
        return Err(ModError::Validation("reconstructed binary failed final SHA-256 check".into()));
    }
    Ok(output)
}

#[cfg(test)]
mod tests {
    use crate::delta_update::{CHUNK_SIZE_BYTES, DeltaManifest, apply_binary_delta, compute_delta, sha256_hex};

    #[test]
    fn delta_update_reuses_unchanged_64k_chunks_and_verifies_sha256() {
        let mut old_bin = vec![0x11u8; CHUNK_SIZE_BYTES * 4];
        for (i, b) in old_bin.iter_mut().enumerate() {
            *b = ((i / CHUNK_SIZE_BYTES) * 17 + (i % 251)) as u8;
        }
        let mut new_bin = old_bin.clone();
        // Mutate only chunk #2.
        for b in &mut new_bin[CHUNK_SIZE_BYTES * 2..CHUNK_SIZE_BYTES * 2 + 128] {
            *b ^= 0xaa;
        }

        let manifest = DeltaManifest::from_bytes("1.0.1", &new_bin);
        assert_eq!(manifest.chunks.len(), 4);

        let patch = compute_delta(&old_bin, &manifest, &new_bin).unwrap();
        assert_eq!(patch.reused_chunks, 3);
        assert_eq!(patch.changed_chunks.len(), 1);
        assert!(patch.savings_ratio() >= 0.74);

        let rebuilt = apply_binary_delta(&old_bin, &patch).unwrap();
        assert_eq!(rebuilt, new_bin);
        assert_eq!(sha256_hex(&rebuilt), manifest.file_sha256);
    }
}
