//! Release `SHA256SUMS` verification and 64 KiB content-addressed delta update planning.

use serde::{Deserialize, Serialize};

use crate::delta_update::{DeltaManifest, DeltaPatch, compute_delta, sha256_hex};
use crate::manifest::{ModError, ModResult};

/// One parsed line from a GNU-style `SHA256SUMS` manifest.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReleaseChecksumEntry {
    pub filename: String,
    pub sha256: String,
}

/// Summary plan comparing a full binary download against a 64 KiB chunk delta patch.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DeltaUpdatePlan {
    pub current_version: String,
    pub target_version: String,
    pub use_delta: bool,
    pub full_bytes: usize,
    pub delta_bytes: usize,
    pub savings_pct: f64,
    pub target_sha256: String,
}

/// Parse GNU-style `SHA256SUMS` lines (`<64-hex>  <filename>` or `<64-hex> *<filename>`).
///
/// Blank lines, `#` comments, and malformed entries are skipped safely.
pub fn parse_sha256sums(text: &str) -> Vec<ReleaseChecksumEntry> {
    let mut entries = Vec::new();
    for raw_line in text.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some((digest, rest)) = line.split_once(|c: char| c.is_ascii_whitespace()) else {
            continue;
        };
        if digest.len() != 64 || !digest.bytes().all(|b| b.is_ascii_hexdigit()) {
            continue;
        }
        let rest = rest.trim_start();
        let filename = rest.strip_prefix('*').unwrap_or(rest).trim();
        if filename.is_empty() {
            continue;
        }
        entries.push(ReleaseChecksumEntry {
            filename: filename.to_string(),
            sha256: digest.to_ascii_lowercase(),
        });
    }
    entries
}

/// Verify `bytes` against the expected SHA-256 digest for `filename` in `sums`.
///
/// Returns the verified lowercase hex SHA-256 digest on success.
pub fn verify_bytes_against_sums(filename: &str, bytes: &[u8], sums: &[ReleaseChecksumEntry]) -> ModResult<String> {
    let Some(entry) = sums.iter().find(|e| e.filename == filename) else {
        return Err(ModError::Validation(format!("no SHA-256 checksum entry found for `{filename}`")));
    };
    let actual = sha256_hex(bytes);
    if !actual.eq_ignore_ascii_case(&entry.sha256) {
        return Err(ModError::Validation(format!(
            "SHA-256 mismatch for `{filename}`: expected {}, got {actual}",
            entry.sha256
        )));
    }
    Ok(actual)
}

/// Build a 64 KiB chunk [`DeltaPatch`] from `current_bytes` to `target_bytes` and summarize
/// bandwidth savings in a [`DeltaUpdatePlan`].
pub fn plan_and_build_delta_update(
    current_version: &str,
    target_version: &str,
    current_bytes: &[u8],
    target_bytes: &[u8],
) -> ModResult<(DeltaUpdatePlan, DeltaPatch)> {
    let manifest = DeltaManifest::from_bytes(target_version, target_bytes);
    let patch = compute_delta(current_bytes, &manifest, target_bytes)?;
    let full_bytes = target_bytes.len();
    let delta_bytes = patch.download_bytes();
    let use_delta = delta_bytes < full_bytes;
    let savings_pct = if full_bytes == 0 {
        0.0
    } else {
        (full_bytes.saturating_sub(delta_bytes) as f64 / full_bytes as f64) * 100.0
    };
    let plan = DeltaUpdatePlan {
        current_version: current_version.to_string(),
        target_version: target_version.to_string(),
        use_delta,
        full_bytes,
        delta_bytes,
        savings_pct,
        target_sha256: manifest.file_sha256.clone(),
    };
    Ok((plan, patch))
}

#[cfg(test)]
mod tests {
    use crate::auto_updater::{parse_sha256sums, plan_and_build_delta_update, verify_bytes_against_sums};
    use crate::delta_update::{CHUNK_SIZE_BYTES, apply_binary_delta, sha256_hex};

    #[test]
    fn parse_and_verify_sha256sums_handles_text_and_binary_modes() {
        let bin_a = b"cocut-v1.3.0-windows-x64.exe";
        let bin_b = b"cocut-v1.3.0-linux-x64.tar.gz";
        let sum_a = sha256_hex(bin_a).to_ascii_uppercase();
        let sum_b = sha256_hex(bin_b);

        let text = format!(
            "# CoCut v1.3.0 release checksums\n\n{sum_a}  cocut-win.exe\n{sum_b} *cocut-linux.tar.gz\nnot-a-hash  ignored.bin\n"
        );
        let parsed = parse_sha256sums(&text);
        assert_eq!(parsed.len(), 2);
        assert_eq!(parsed[0].filename, "cocut-win.exe");
        assert_eq!(parsed[0].sha256, sha256_hex(bin_a));
        assert_eq!(parsed[1].filename, "cocut-linux.tar.gz");

        assert_eq!(verify_bytes_against_sums("cocut-win.exe", bin_a, &parsed).unwrap(), sha256_hex(bin_a));
        assert_eq!(verify_bytes_against_sums("cocut-linux.tar.gz", bin_b, &parsed).unwrap(), sum_b);
        assert!(verify_bytes_against_sums("cocut-win.exe", b"corrupted", &parsed).is_err());
        assert!(verify_bytes_against_sums("missing.bin", bin_a, &parsed).is_err());
    }

    #[test]
    fn plan_and_build_delta_update_achieves_savings_and_reconstructs_exact_target() {
        let mut current = vec![0u8; CHUNK_SIZE_BYTES * 8];
        for (i, b) in current.iter_mut().enumerate() {
            *b = ((i / CHUNK_SIZE_BYTES) * 31 + (i % 251)) as u8;
        }
        let mut target = current.clone();
        for b in &mut target[CHUNK_SIZE_BYTES * 5..CHUNK_SIZE_BYTES * 5 + 64] {
            *b ^= 0x5a;
        }

        let (plan, patch) = plan_and_build_delta_update("1.2.0", "1.3.0", &current, &target).unwrap();
        assert_eq!(plan.current_version, "1.2.0");
        assert_eq!(plan.target_version, "1.3.0");
        assert!(plan.use_delta);
        assert_eq!(plan.full_bytes, CHUNK_SIZE_BYTES * 8);
        assert_eq!(plan.delta_bytes, CHUNK_SIZE_BYTES);
        assert!((plan.savings_pct - 87.5).abs() < 1e-9);
        assert_eq!(plan.target_sha256, sha256_hex(&target));

        let rebuilt = apply_binary_delta(&current, &patch).unwrap();
        assert_eq!(rebuilt, target);
    }

    #[test]
    fn plan_sets_use_delta_false_when_entire_binary_changes() {
        let current: Vec<u8> = (0..CHUNK_SIZE_BYTES * 2)
            .map(|i| ((i / CHUNK_SIZE_BYTES) * 13 + (i % 241)) as u8)
            .collect();
        let target: Vec<u8> = (0..CHUNK_SIZE_BYTES * 2)
            .map(|i| ((i / CHUNK_SIZE_BYTES) * 53 + (i % 251) + 7) as u8)
            .collect();

        let (plan, _patch) = plan_and_build_delta_update("1.2.0", "1.3.0", &current, &target).unwrap();
        assert!(!plan.use_delta);
        assert_eq!(plan.full_bytes, plan.delta_bytes);
        assert!((plan.savings_pct - 0.0).abs() < 1e-9);
    }
}
