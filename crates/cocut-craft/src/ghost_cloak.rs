//! "Ghost Cloak" metadata scrubber & invisible 8x8 DCT ownership seal (`#28`).
//!
//! - [`GhostCloakEngine::scrub_metadata_bytes`] strips Windows/Unix user paths,
//!   hostnames, EXIF/XMP/IPTC markers, and editing software trail strings.
//! - [`GhostCloakEngine::embed_ownership_seal`] and
//!   [`GhostCloakEngine::verify_ownership_seal`] embed and blindly detect a
//!   mid-band 8x8 2D DCT spread-spectrum/QIM ownership watermark with
//!   `PSNR > 44.0 dB`, correlation `> 0.75` for the valid key, and `< 0.25`
//!   for wrong keys or unsealed frames.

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

use crate::{CraftError, RgbaFrame};

const MID_BAND_COORDS: [(usize, usize); 12] = [
    (1, 2),
    (2, 1),
    (2, 2),
    (0, 3),
    (3, 0),
    (1, 3),
    (3, 1),
    (2, 3),
    (3, 2),
    (0, 4),
    (4, 0),
    (1, 4),
];

const QIM_DELTA: f32 = 4.0;

/// Audit summary returned by [`GhostCloakEngine::scrub_metadata_bytes`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScrubAuditReport {
    pub original_bytes: usize,
    pub scrubbed_bytes: usize,
    pub removed_paths: usize,
    pub removed_hostnames: usize,
    pub removed_metadata_markers: usize,
    pub removed_software_trails: usize,
    pub clean: bool,
}

/// Receipt emitted after embedding an invisible ownership seal.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct OwnershipSealReceipt {
    pub owner_key_hash: u64,
    pub project_id: String,
    pub blocks_embedded: usize,
    pub psnr_db: f32,
    pub self_correlation: f32,
    pub strength: f32,
}

/// Metadata privacy scrubber and invisible DCT ownership watermark engine.
#[derive(Clone, Copy, Debug, Default)]
pub struct GhostCloakEngine;

impl GhostCloakEngine {
    /// Strip identifying user paths, hostnames, EXIF/XMP/IPTC blocks, and software trails.
    pub fn scrub_metadata_bytes(raw: &[u8]) -> (Vec<u8>, ScrubAuditReport) {
        let mut buf = raw.to_vec();
        let mut removed_metadata_markers = 0usize;
        let mut removed_paths = 0usize;
        let mut removed_hostnames = 0usize;
        let mut removed_software_trails = 0usize;

        removed_metadata_markers += strip_range_ci(&mut buf, b"<x:xmpmeta", b"</x:xmpmeta>");
        removed_metadata_markers += strip_tokens_ci(
            &mut buf,
            &[
                b"Exif\0\0",
                b"http://ns.adobe.com/xap/1.0/",
                b"Photoshop 3.0",
                b"IPTC",
                b"APP13",
                b"APP1",
            ],
        );
        removed_software_trails += strip_tokens_ci(
            &mut buf,
            &[
                b"Adobe Premiere",
                b"After Effects",
                b"DaVinci Resolve",
                b"Final Cut Pro",
                b"HandBrake",
                b"FFmpeg",
                b"Lavf",
                b"x264",
                b"x265",
                b"Creator:",
            ],
        );
        removed_hostnames += strip_kv_tokens_ci(
            &mut buf,
            &[b"hostname=", b"COMPUTERNAME=", b"MACHINE=", b"USERNAME=", b"host="],
        );
        removed_paths += strip_user_paths(&mut buf);

        let clean = !contains_any_sensitive(&buf);
        let report = ScrubAuditReport {
            original_bytes: raw.len(),
            scrubbed_bytes: buf.len(),
            removed_paths,
            removed_hostnames,
            removed_metadata_markers,
            removed_software_trails,
            clean,
        };
        (buf, report)
    }

    /// Embed a blind mid-band 8x8 2D DCT ownership seal into `frame`.
    pub fn embed_ownership_seal(
        frame: &RgbaFrame,
        owner_key: &str,
        project_id: &str,
    ) -> Result<(RgbaFrame, OwnershipSealReceipt), CraftError> {
        validate_seal_inputs(frame, owner_key, project_id)?;
        let blocks_x = (frame.width / 8) as usize;
        let blocks_y = (frame.height / 8) as usize;
        let seed = seal_seed(owner_key, project_id);
        let cos_tbl = build_dct_matrix();

        let mut out_pixels = frame.pixels.clone();
        let w = frame.width as usize;
        let mut block_idx = 0usize;

        for by in 0..blocks_y {
            for bx in 0..blocks_x {
                let mut luma = [[0.0_f32; 8]; 8];
                let mut min_rgb = 255u8;
                let mut max_rgb = 0u8;
                for y in 0..8 {
                    for x in 0..8 {
                        let off = ((by * 8 + y) * w + (bx * 8 + x)) * 4;
                        let r = out_pixels[off];
                        let g = out_pixels[off + 1];
                        let b = out_pixels[off + 2];
                        min_rgb = min_rgb.min(r.min(g.min(b)));
                        max_rgb = max_rgb.max(r.max(g.max(b)));
                        luma[y][x] = 0.299 * f32::from(r) + 0.587 * f32::from(g) + 0.114 * f32::from(b);
                    }
                }

                let mut coeff = dct_8x8(&luma, &cos_tbl);
                let pn = block_pn_sequence(seed, block_idx as u64);
                for (k, &(v, u)) in MID_BAND_COORDS.iter().enumerate() {
                    coeff[v][u] = qim_embed(coeff[v][u], pn[k], QIM_DELTA);
                }
                let recon = idct_8x8(&coeff, &cos_tbl);

                let dc_guard = if min_rgb < 3 {
                    3.0
                } else if max_rgb > 252 {
                    -3.0
                } else {
                    0.0
                };

                for y in 0..8 {
                    for x in 0..8 {
                        let off = ((by * 8 + y) * w + (bx * 8 + x)) * 4;
                        let dy = ((recon[y][x] - luma[y][x]) + dc_guard).round() as i32;
                        out_pixels[off] = (i32::from(out_pixels[off]) + dy).clamp(0, 255) as u8;
                        out_pixels[off + 1] =
                            (i32::from(out_pixels[off + 1]) + dy).clamp(0, 255) as u8;
                        out_pixels[off + 2] =
                            (i32::from(out_pixels[off + 2]) + dy).clamp(0, 255) as u8;
                    }
                }
                block_idx += 1;
            }
        }

        let sealed = RgbaFrame::from_raw(frame.width, frame.height, out_pixels)?;
        let psnr_db = compute_psnr_db(frame, &sealed);
        let self_correlation = Self::verify_ownership_seal(&sealed, owner_key, project_id)?;

        Ok((
            sealed,
            OwnershipSealReceipt {
                owner_key_hash: seed,
                project_id: project_id.to_string(),
                blocks_embedded: block_idx,
                psnr_db,
                self_correlation,
                strength: QIM_DELTA,
            },
        ))
    }

    /// Blindly compute normalized correlation (`0.0..=1.0`) for `(owner_key, project_id)`.
    pub fn verify_ownership_seal(
        frame: &RgbaFrame,
        owner_key: &str,
        project_id: &str,
    ) -> Result<f32, CraftError> {
        validate_seal_inputs(frame, owner_key, project_id)?;
        let blocks_x = (frame.width / 8) as usize;
        let blocks_y = (frame.height / 8) as usize;
        let seed = seal_seed(owner_key, project_id);
        let cos_tbl = build_dct_matrix();
        let w = frame.width as usize;

        let mut corr_sum = 0.0_f64;
        let mut count = 0u64;
        let mut block_idx = 0usize;

        for by in 0..blocks_y {
            for bx in 0..blocks_x {
                let mut luma = [[0.0_f32; 8]; 8];
                for y in 0..8 {
                    for x in 0..8 {
                        let off = ((by * 8 + y) * w + (bx * 8 + x)) * 4;
                        let r = frame.pixels[off];
                        let g = frame.pixels[off + 1];
                        let b = frame.pixels[off + 2];
                        luma[y][x] = 0.299 * f32::from(r) + 0.587 * f32::from(g) + 0.114 * f32::from(b);
                    }
                }
                let coeff = dct_8x8(&luma, &cos_tbl);
                let pn = block_pn_sequence(seed, block_idx as u64);
                for (k, &(v, u)) in MID_BAND_COORDS.iter().enumerate() {
                    let phase = std::f32::consts::PI * coeff[v][u] / QIM_DELTA;
                    corr_sum += f64::from(phase.sin() * pn[k]);
                    count += 1;
                }
                block_idx += 1;
            }
        }
        if count == 0 {
            return Ok(0.0);
        }
        Ok((corr_sum / (count as f64)).clamp(0.0, 1.0) as f32)
    }
}

fn validate_seal_inputs(
    frame: &RgbaFrame,
    owner_key: &str,
    project_id: &str,
) -> Result<(), CraftError> {
    let _ = RgbaFrame::expected_byte_len(frame.width, frame.height)?;
    if frame.width < 8 || frame.height < 8 {
        return Err(CraftError::InvalidDimensions {
            width: frame.width,
            height: frame.height,
        });
    }
    if owner_key.trim().is_empty() {
        return Err(CraftError::InvalidParameter {
            name: "owner_key",
            reason: "must not be empty",
        });
    }
    if project_id.trim().is_empty() {
        return Err(CraftError::InvalidParameter {
            name: "project_id",
            reason: "must not be empty",
        });
    }
    Ok(())
}

fn seal_seed(owner_key: &str, project_id: &str) -> u64 {
    let mut h = 0xCBF2_9CE4_8422_2325_u64;
    for b in owner_key.bytes().chain(std::iter::once(0u8)).chain(project_id.bytes()) {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0100_0000_01B3);
    }
    h
}

fn block_pn_sequence(seed: u64, block_idx: u64) -> [f32; 12] {
    let mut state = seed ^ block_idx.wrapping_mul(0x9E37_79B9_7F4A_7C15);
    let mut out = [1.0_f32; 12];
    for slot in &mut out {
        state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^= z >> 31;
        *slot = if (z & 1) == 0 { 1.0 } else { -1.0 };
    }
    out
}

fn qim_embed(val: f32, bit: f32, delta: f32) -> f32 {
    let offset = if bit >= 0.0 { 0.5 } else { 1.5 };
    let period = 2.0 * delta;
    let shifted = (val - offset * delta) / period;
    shifted.round() * period + offset * delta
}

fn build_dct_matrix() -> [[f32; 8]; 8] {
    let mut m = [[0.0_f32; 8]; 8];
    let inv_sqrt8 = (1.0_f32 / 8.0).sqrt();
    for u in 0..8 {
        let alpha = if u == 0 { inv_sqrt8 } else { 0.5 };
        for x in 0..8 {
            let angle = ((2 * x + 1) as f32) * (u as f32) * std::f32::consts::PI / 16.0;
            m[u][x] = alpha * angle.cos();
        }
    }
    m
}

fn dct_8x8(block: &[[f32; 8]; 8], c: &[[f32; 8]; 8]) -> [[f32; 8]; 8] {
    let mut tmp = [[0.0_f32; 8]; 8];
    let mut out = [[0.0_f32; 8]; 8];
    for y in 0..8 {
        for u in 0..8 {
            let mut s = 0.0_f32;
            for x in 0..8 {
                s += block[y][x] * c[u][x];
            }
            tmp[y][u] = s;
        }
    }
    for v in 0..8 {
        for u in 0..8 {
            let mut s = 0.0_f32;
            for y in 0..8 {
                s += c[v][y] * tmp[y][u];
            }
            out[v][u] = s;
        }
    }
    out
}

fn idct_8x8(coeff: &[[f32; 8]; 8], c: &[[f32; 8]; 8]) -> [[f32; 8]; 8] {
    let mut tmp = [[0.0_f32; 8]; 8];
    let mut out = [[0.0_f32; 8]; 8];
    for y in 0..8 {
        for u in 0..8 {
            let mut s = 0.0_f32;
            for v in 0..8 {
                s += c[v][y] * coeff[v][u];
            }
            tmp[y][u] = s;
        }
    }
    for y in 0..8 {
        for x in 0..8 {
            let mut s = 0.0_f32;
            for u in 0..8 {
                s += tmp[y][u] * c[u][x];
            }
            out[y][x] = s;
        }
    }
    out
}

fn compute_psnr_db(orig: &RgbaFrame, sealed: &RgbaFrame) -> f32 {
    let mut sq = 0.0_f64;
    let mut count = 0u64;
    let total_px = (orig.width as usize) * (orig.height as usize);
    for i in 0..total_px {
        let off = i * 4;
        for c in 0..3 {
            let d = f64::from(orig.pixels[off + c]) - f64::from(sealed.pixels[off + c]);
            sq += d * d;
            count += 1;
        }
    }
    if count == 0 || sq == 0.0 {
        return 99.0;
    }
    let mse = sq / (count as f64);
    (10.0 * ((255.0_f64 * 255.0_f64) / mse).log10()) as f32
}

fn find_ci(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.is_empty() || needle.len() > haystack.len() {
        return None;
    }
    haystack
        .windows(needle.len())
        .position(|w| w.eq_ignore_ascii_case(needle))
}

fn strip_range_ci(buf: &mut Vec<u8>, start_tag: &[u8], end_tag: &[u8]) -> usize {
    let mut removed = 0usize;
    while let Some(s) = find_ci(buf, start_tag) {
        let search_from = s + start_tag.len();
        let end = find_ci(&buf[search_from..], end_tag)
            .map(|rel| search_from + rel + end_tag.len())
            .unwrap_or(buf.len());
        buf.drain(s..end);
        removed += 1;
    }
    removed
}

fn strip_tokens_ci(buf: &mut Vec<u8>, tokens: &[&[u8]]) -> usize {
    let mut removed = 0usize;
    for &tok in tokens {
        while let Some(pos) = find_ci(buf, tok) {
            buf.drain(pos..pos + tok.len());
            removed += 1;
        }
    }
    removed
}

fn strip_kv_tokens_ci(buf: &mut Vec<u8>, prefixes: &[&[u8]]) -> usize {
    let mut removed = 0usize;
    for &prefix in prefixes {
        while let Some(pos) = find_ci(buf, prefix) {
            let mut end = pos + prefix.len();
            while end < buf.len() && !is_delimiter(buf[end]) {
                end += 1;
            }
            buf.drain(pos..end);
            removed += 1;
        }
    }
    removed
}

fn strip_user_paths(buf: &mut Vec<u8>) -> usize {
    let mut removed = 0usize;
    let patterns: &[&[u8]] = &[b"C:\\Users\\", b"C:/Users/", b"/home/", b"/Users/"];
    for &pat in patterns {
        while let Some(pos) = find_ci(buf, pat) {
            let mut end = pos + pat.len();
            while end < buf.len() && !is_path_delimiter(buf[end]) {
                end += 1;
            }
            buf.drain(pos..end);
            removed += 1;
        }
    }
    removed
}

fn is_delimiter(b: u8) -> bool {
    matches!(b, b'\0' | b'\n' | b'\r' | b';' | b',' | b'"' | b'\'' | b'>' | b' ' | b'\t')
}

fn is_path_delimiter(b: u8) -> bool {
    matches!(b, b'\0' | b'\n' | b'\r' | b';' | b',' | b'"' | b'\'' | b'>' | b'\t' | b' ')
}

fn contains_any_sensitive(buf: &[u8]) -> bool {
    let markers: &[&[u8]] = &[
        b"<x:xmpmeta",
        b"Exif\0\0",
        b"Photoshop 3.0",
        b"IPTC",
        b"C:\\Users\\",
        b"C:/Users/",
        b"/home/",
        b"/Users/",
        b"hostname=",
        b"COMPUTERNAME=",
        b"Adobe Premiere",
        b"DaVinci Resolve",
        b"Lavf",
    ];
    markers.iter().any(|m| find_ci(buf, m).is_some())
}

#[cfg(test)]
mod tests {
    use crate::RgbaFrame;
    use crate::ghost_cloak::GhostCloakEngine;

    #[test]
    fn scrubs_paths_hostnames_exif_xmp_and_software_trails() {
        let raw = b"HDR Exif\0\0 C:\\Users\\alice\\secret.proj /home/bob/clip.mp4 \
            hostname=WORKSTATION-99 <x:xmpmeta>author</x:xmpmeta> \
            Adobe Premiere Lavf59.27 IPTC PAYLOAD_OK";
        let (clean, report) = GhostCloakEngine::scrub_metadata_bytes(raw);
        let text = String::from_utf8_lossy(&clean);
        assert!(report.clean);
        assert!(report.removed_paths >= 2);
        assert!(report.removed_hostnames >= 1);
        assert!(report.removed_metadata_markers >= 3);
        assert!(report.removed_software_trails >= 2);
        assert!(!text.contains("alice"));
        assert!(!text.contains("bob"));
        assert!(!text.contains("WORKSTATION-99"));
        assert!(!text.contains("xmpmeta"));
        assert!(text.contains("PAYLOAD_OK"));
    }

    #[test]
    fn dct_ownership_seal_meets_psnr_and_key_separation() {
        let w = 64u32;
        let h = 64u32;
        let mut pixels = Vec::with_capacity((w * h * 4) as usize);
        for y in 0..h {
            for x in 0..w {
                let r = ((x * 3 + y) % 180 + 35) as u8;
                let g = ((y * 3 + x / 2) % 180 + 35) as u8;
                let b = (((x + y) * 2) % 180 + 35) as u8;
                pixels.extend_from_slice(&[r, g, b, 255]);
            }
        }
        let frame = RgbaFrame::from_raw(w, h, pixels).expect("frame");
        let (sealed, receipt) =
            GhostCloakEngine::embed_ownership_seal(&frame, "owner-secret-key", "proj-110")
                .expect("embed");
        assert!(receipt.psnr_db > 44.0, "psnr was {}", receipt.psnr_db);
        assert!(receipt.self_correlation > 0.75, "corr was {}", receipt.self_correlation);

        let ok_corr =
            GhostCloakEngine::verify_ownership_seal(&sealed, "owner-secret-key", "proj-110")
                .expect("verify ok");
        let bad_key =
            GhostCloakEngine::verify_ownership_seal(&sealed, "wrong-key-xyz", "proj-110")
                .expect("verify bad key");
        let unsealed =
            GhostCloakEngine::verify_ownership_seal(&frame, "owner-secret-key", "proj-110")
                .expect("verify unsealed");
        assert!(ok_corr > 0.75, "ok_corr={ok_corr}");
        assert!(bad_key < 0.25, "bad_key={bad_key}");
        assert!(unsealed < 0.25, "unsealed={unsealed}");
    }
}
