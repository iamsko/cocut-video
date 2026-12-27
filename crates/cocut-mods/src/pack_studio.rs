//! PackStudio `.cocut-pack` bundle creation, SHA-256 integrity verification, and safe installation.

use std::collections::HashSet;
use std::fs;
use std::path::{Component, Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::manifest::{CORE_VERSION, ModError, ModResult, parse_semver};
use crate::{decode_base64, encode_base64, sha256_hex};

/// File extension used for distributable CoCut creator asset packs.
pub const PACK_EXTENSION: &str = "cocut-pack";

/// Supported asset payload kinds inside a [`CreatorPackBundle`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum PackAssetKind {
    NodeLabShader,
    CopyNinjaBlueprint,
    DocuForgeRoom,
    StageMapIllusion,
    McpRecipe,
}

impl PackAssetKind {
    fn tag(self) -> &'static str {
        match self {
            Self::NodeLabShader => "nodelab-shader",
            Self::CopyNinjaBlueprint => "copyninja-blueprint",
            Self::DocuForgeRoom => "docuforge-room",
            Self::StageMapIllusion => "stagemap-illusion",
            Self::McpRecipe => "mcp-recipe",
        }
    }
}

/// One integrity-checked asset entry embedded inside a `.cocut-pack` bundle.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PackAssetEntry {
    pub rel_path: String,
    pub kind: PackAssetKind,
    pub sha256: String,
    pub data_base64: String,
}

/// Self-contained creator asset pack bundle verified by per-asset and whole-bundle SHA-256 hashes.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CreatorPackBundle {
    pub schema_version: u32,
    pub id: String,
    pub name: String,
    pub author: String,
    pub version: String,
    pub min_core_version: String,
    pub assets: Vec<PackAssetEntry>,
    pub bundle_sha256: String,
}

/// Build a verified [`CreatorPackBundle`] from raw in-memory asset bytes.
pub fn build_pack_bundle(
    id: &str,
    name: &str,
    author: &str,
    version: &str,
    raw_assets: &[(&str, PackAssetKind, &[u8])],
) -> ModResult<CreatorPackBundle> {
    validate_pack_metadata(id, name, author, version, CORE_VERSION)?;

    let mut seen_paths = HashSet::with_capacity(raw_assets.len());
    let mut assets = Vec::with_capacity(raw_assets.len());
    for &(rel_path, kind, data) in raw_assets {
        validate_safe_rel_path(rel_path)?;
        if !seen_paths.insert(rel_path.to_string()) {
            return Err(ModError::Validation(format!("duplicate asset path `{rel_path}` in pack")));
        }
        assets.push(PackAssetEntry {
            rel_path: rel_path.to_string(),
            kind,
            sha256: sha256_hex(data),
            data_base64: encode_base64(data),
        });
    }

    let mut bundle = CreatorPackBundle {
        schema_version: 1,
        id: id.to_string(),
        name: name.to_string(),
        author: author.to_string(),
        version: version.to_string(),
        min_core_version: CORE_VERSION.to_string(),
        assets,
        bundle_sha256: String::new(),
    };
    bundle.bundle_sha256 = compute_bundle_sha256(&bundle);
    Ok(bundle)
}

/// Verify schema, metadata, safe relative paths, every asset's Base64/SHA-256, and `bundle_sha256`.
pub fn verify_pack_integrity(bundle: &CreatorPackBundle) -> ModResult<()> {
    if bundle.schema_version != 1 {
        return Err(ModError::Validation(format!("unsupported pack schema_version {}", bundle.schema_version)));
    }
    validate_pack_metadata(&bundle.id, &bundle.name, &bundle.author, &bundle.version, &bundle.min_core_version)?;

    let min_ver = parse_semver(&bundle.min_core_version)
        .ok_or_else(|| ModError::Validation(format!("invalid semver `min_core_version`: {}", bundle.min_core_version)))?;
    let cur_ver = parse_semver(CORE_VERSION)
        .ok_or_else(|| ModError::Validation(format!("invalid semver core version: {CORE_VERSION}")))?;
    if cur_ver < min_ver {
        return Err(ModError::IncompatibleCore {
            id: bundle.id.clone(),
            required: bundle.min_core_version.clone(),
            current: CORE_VERSION.to_string(),
        });
    }

    let mut seen_paths = HashSet::with_capacity(bundle.assets.len());
    for asset in &bundle.assets {
        validate_safe_rel_path(&asset.rel_path)?;
        if !seen_paths.insert(&asset.rel_path) {
            return Err(ModError::Validation(format!("duplicate asset path `{}` in pack", asset.rel_path)));
        }
        let decoded = decode_base64(&asset.data_base64)
            .map_err(|msg| ModError::Validation(format!("asset `{}` has invalid base64: {msg}", asset.rel_path)))?;
        let actual_sha = sha256_hex(&decoded);
        if !actual_sha.eq_ignore_ascii_case(&asset.sha256) {
            return Err(ModError::Validation(format!("asset `{}` failed SHA-256 integrity check", asset.rel_path)));
        }
    }

    let expected_bundle_sha = compute_bundle_sha256(bundle);
    if !expected_bundle_sha.eq_ignore_ascii_case(&bundle.bundle_sha256) {
        return Err(ModError::Validation("pack bundle_sha256 integrity check failed".into()));
    }
    Ok(())
}

/// Verify `bundle` and unpack its assets into `<mods_root>/packs/<bundle.id>/`.
///
/// Returns the exact list of written asset file paths.
pub fn install_pack_into_dir(bundle: &CreatorPackBundle, mods_root: &Path) -> ModResult<Vec<PathBuf>> {
    verify_pack_integrity(bundle)?;

    let pack_dir = mods_root.join("packs").join(&bundle.id);
    let mut written = Vec::with_capacity(bundle.assets.len());
    for asset in &bundle.assets {
        let bytes = decode_base64(&asset.data_base64)
            .map_err(|msg| ModError::Validation(format!("asset `{}` has invalid base64: {msg}", asset.rel_path)))?;
        let dest = pack_dir.join(&asset.rel_path);
        if !dest.starts_with(&pack_dir) {
            return Err(ModError::Validation(format!("asset path `{}` escapes pack directory", asset.rel_path)));
        }
        if let Some(parent) = dest.parent() {
            fs::create_dir_all(parent).map_err(|source| ModError::Io { path: parent.display().to_string(), source })?;
        }
        fs::write(&dest, bytes).map_err(|source| ModError::Io { path: dest.display().to_string(), source })?;
        written.push(dest);
    }
    Ok(written)
}

fn validate_pack_metadata(id: &str, name: &str, author: &str, version: &str, min_core_version: &str) -> ModResult<()> {
    if id.trim().is_empty() || !id.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_')) {
        return Err(ModError::Validation(format!("invalid pack id `{id}`")));
    }
    if name.trim().is_empty() {
        return Err(ModError::Validation("pack `name` must not be empty".into()));
    }
    if author.trim().is_empty() {
        return Err(ModError::Validation("pack `author` must not be empty".into()));
    }
    parse_semver(version).ok_or_else(|| ModError::Validation(format!("invalid semver `version`: {version}")))?;
    parse_semver(min_core_version)
        .ok_or_else(|| ModError::Validation(format!("invalid semver `min_core_version`: {min_core_version}")))?;
    Ok(())
}

/// Reject empty, absolute, backslash-escaped, colon/ADS, NUL, or `..`/`.` relative paths.
fn validate_safe_rel_path(rel_path: &str) -> ModResult<()> {
    if rel_path.trim().is_empty()
        || rel_path != rel_path.trim()
        || rel_path.starts_with(['/', '\\'])
        || rel_path.contains([':', '\\', '\0'])
        || rel_path.contains("//")
    {
        return Err(ModError::Validation(format!("unsafe pack asset path `{rel_path}`")));
    }
    let mut has_normal = false;
    for comp in Path::new(rel_path).components() {
        match comp {
            Component::Normal(seg) => {
                let text = seg.to_string_lossy();
                if text.is_empty() || text == "." || text == ".." || text.contains(':') {
                    return Err(ModError::Validation(format!("unsafe pack asset path `{rel_path}`")));
                }
                has_normal = true;
            }
            Component::CurDir | Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                return Err(ModError::Validation(format!("unsafe pack asset path `{rel_path}`")));
            }
        }
    }
    if !has_normal {
        return Err(ModError::Validation(format!("unsafe pack asset path `{rel_path}`")));
    }
    Ok(())
}

fn compute_bundle_sha256(bundle: &CreatorPackBundle) -> String {
    let mut buf = Vec::new();
    push_field(&mut buf, &bundle.schema_version.to_le_bytes());
    push_field(&mut buf, bundle.id.as_bytes());
    push_field(&mut buf, bundle.name.as_bytes());
    push_field(&mut buf, bundle.author.as_bytes());
    push_field(&mut buf, bundle.version.as_bytes());
    push_field(&mut buf, bundle.min_core_version.as_bytes());
    push_field(&mut buf, &(bundle.assets.len() as u64).to_le_bytes());
    for asset in &bundle.assets {
        push_field(&mut buf, asset.rel_path.as_bytes());
        push_field(&mut buf, asset.kind.tag().as_bytes());
        push_field(&mut buf, asset.sha256.as_bytes());
        push_field(&mut buf, asset.data_base64.as_bytes());
    }
    sha256_hex(&buf)
}

fn push_field(buf: &mut Vec<u8>, bytes: &[u8]) {
    buf.extend_from_slice(&(bytes.len() as u64).to_le_bytes());
    buf.extend_from_slice(bytes);
}

#[cfg(test)]
mod tests {
    use tempfile::TempDir;

    use crate::pack_studio::{
        PACK_EXTENSION, PackAssetKind, build_pack_bundle, install_pack_into_dir, verify_pack_integrity,
    };

    #[test]
    fn build_verify_and_install_pack_bundle_round_trips() {
        assert_eq!(PACK_EXTENSION, "cocut-pack");
        let shader = b"@fragment fn fs_main() -> vec4<f32> { return vec4<f32>(1.0); }";
        let recipe = br#"{"recipe":"kinetic-title","fps":60}"#;

        let bundle = build_pack_bundle(
            "creator.cinema-kit",
            "Cinema Kit",
            "CoCut Labs",
            "1.3.0",
            &[
                ("shaders/glow.wgsl", PackAssetKind::NodeLabShader, shader),
                ("recipes/title.json", PackAssetKind::McpRecipe, recipe),
            ],
        )
        .unwrap();

        assert_eq!(bundle.schema_version, 1);
        assert_eq!(bundle.assets.len(), 2);
        assert_eq!(bundle.bundle_sha256.len(), 64);
        assert!(verify_pack_integrity(&bundle).is_ok());

        let tmp = TempDir::new().unwrap();
        let written = install_pack_into_dir(&bundle, tmp.path()).unwrap();
        assert_eq!(written.len(), 2);
        assert_eq!(std::fs::read(&written[0]).unwrap(), shader);
        assert_eq!(std::fs::read(&written[1]).unwrap(), recipe);
        assert!(written[0].starts_with(tmp.path().join("packs").join("creator.cinema-kit")));

        let json = serde_json::to_string(&bundle).unwrap();
        let parsed: crate::pack_studio::CreatorPackBundle = serde_json::from_str(&json).unwrap();
        assert_eq!(parsed, bundle);
    }

    #[test]
    fn pack_rejects_traversal_absolute_colon_and_backslash_paths() {
        let bad_paths = [
            "",
            "   ",
            "../escape.wgsl",
            "shaders/../../escape.wgsl",
            "/etc/passwd",
            r"\windows\system32\evil.dll",
            r"shaders\glow.wgsl",
            r"..\evil.wgsl",
            r"C:\evil.wgsl",
            "shader.wgsl:ads",
            "./glow.wgsl",
            "shaders//glow.wgsl",
        ];
        for bad in bad_paths {
            let err = build_pack_bundle("bad.pack", "Bad", "Author", "1.0.0", &[(bad, PackAssetKind::DocuForgeRoom, b"x")]);
            assert!(err.is_err(), "expected path `{bad}` to be rejected");
        }
    }

    #[test]
    fn pack_rejects_tampered_asset_and_bundle_checksums() {
        let mut bundle = build_pack_bundle(
            "tamper.test",
            "Tamper Test",
            "QA",
            "1.0.0",
            &[("stage/portal.json", PackAssetKind::StageMapIllusion, b"original")],
        )
        .unwrap();

        let mut bad_data = bundle.clone();
        bad_data.assets[0].data_base64 = crate::encode_base64(b"modified");
        assert!(verify_pack_integrity(&bad_data).is_err());

        bundle.name = "Renamed After Sign".into();
        assert!(verify_pack_integrity(&bundle).is_err());

        let tmp = TempDir::new().unwrap();
        assert!(install_pack_into_dir(&bundle, tmp.path()).is_err());
        assert!(!tmp.path().join("packs").exists());
    }
}
