//! `mod.json` schema and validation for CoCut studio mods and custom FX packs.

use std::fmt;
use std::path::{Component, Path};

use serde::{Deserialize, Serialize};
use thiserror::Error;

/// Current CoCut core version used for compatibility checks against `min_core_version`.
pub const CORE_VERSION: &str = env!("CARGO_PKG_VERSION");

/// The creative studio or extension slot a mod implements.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ModKind {
    Photo,
    Vector,
    Develop,
    Motion,
    Sound,
    #[serde(rename = "3d")]
    Studio3D,
    #[serde(rename = "anim2d")]
    Animate2D,
    #[serde(rename = "layout")]
    LayoutDeck,
    #[serde(rename = "nodelab")]
    NodeLab,
    #[serde(rename = "board")]
    Storyboard,
    #[serde(rename = "whiteboard")]
    Whiteboard,
    #[serde(rename = "typeforge")]
    TypeForge,
    #[serde(rename = "cartography")]
    Cartography,
    #[serde(rename = "assetvault")]
    AssetVault,
    #[serde(rename = "creatorpack")]
    CreatorPack,
    #[serde(rename = "docuforge")]
    DocuForge,
    #[serde(rename = "stagemap")]
    StageMap,
    CustomFx,
}

impl ModKind {
    /// Canonical lowercase slug used in binary names (`cocut-mod-<slug>`) and manifest ids.
    pub const fn slug(self) -> &'static str {
        match self {
            Self::Photo => "photo",
            Self::Vector => "vector",
            Self::Develop => "develop",
            Self::Motion => "motion",
            Self::Sound => "sound",
            Self::Studio3D => "3d",
            Self::Animate2D => "anim2d",
            Self::LayoutDeck => "layout",
            Self::NodeLab => "nodelab",
            Self::Storyboard => "board",
            Self::Whiteboard => "whiteboard",
            Self::TypeForge => "typeforge",
            Self::Cartography => "cartography",
            Self::AssetVault => "assetvault",
            Self::CreatorPack => "creatorpack",
            Self::DocuForge => "docuforge",
            Self::StageMap => "stagemap",
            Self::CustomFx => "custom-fx",
        }
    }

    /// Expected standalone sidecar executable filename on the current platform.
    pub fn sidecar_binary_name(self) -> Option<&'static str> {
        #[cfg(windows)]
        {
            match self {
                Self::Photo => Some("cocut-mod-photo.exe"),
                Self::Vector => Some("cocut-mod-vector.exe"),
                Self::Develop => Some("cocut-mod-develop.exe"),
                Self::Motion => Some("cocut-mod-motion.exe"),
                Self::Sound => Some("cocut-mod-sound.exe"),
                Self::Studio3D => Some("cocut-mod-3d.exe"),
                Self::Animate2D => Some("cocut-mod-anim2d.exe"),
                Self::LayoutDeck => Some("cocut-mod-layout.exe"),
                Self::NodeLab => Some("cocut-mod-nodelab.exe"),
                Self::Storyboard => Some("cocut-mod-board.exe"),
                Self::Whiteboard => Some("cocut-mod-whiteboard.exe"),
                Self::TypeForge => Some("cocut-mod-typeforge.exe"),
                Self::Cartography => Some("cocut-mod-cartography.exe"),
                Self::AssetVault => Some("cocut-mod-assetvault.exe"),
                Self::CreatorPack => Some("cocut-mod-creatorpack.exe"),
                Self::DocuForge => Some("cocut-mod-docuforge.exe"),
                Self::StageMap => Some("cocut-mod-stagemap.exe"),
                Self::CustomFx => None,
            }
        }
        #[cfg(not(windows))]
        {
            match self {
                Self::Photo => Some("cocut-mod-photo"),
                Self::Vector => Some("cocut-mod-vector"),
                Self::Develop => Some("cocut-mod-develop"),
                Self::Motion => Some("cocut-mod-motion"),
                Self::Sound => Some("cocut-mod-sound"),
                Self::Studio3D => Some("cocut-mod-3d"),
                Self::Animate2D => Some("cocut-mod-anim2d"),
                Self::LayoutDeck => Some("cocut-mod-layout"),
                Self::NodeLab => Some("cocut-mod-nodelab"),
                Self::Storyboard => Some("cocut-mod-board"),
                Self::Whiteboard => Some("cocut-mod-whiteboard"),
                Self::TypeForge => Some("cocut-mod-typeforge"),
                Self::Cartography => Some("cocut-mod-cartography"),
                Self::AssetVault => Some("cocut-mod-assetvault"),
                Self::CreatorPack => Some("cocut-mod-creatorpack"),
                Self::DocuForge => Some("cocut-mod-docuforge"),
                Self::StageMap => Some("cocut-mod-stagemap"),
                Self::CustomFx => None,
            }
        }
    }

    /// All seventeen loadable studio module kinds.
    pub const fn studio_kinds() -> [Self; 17] {
        [
            Self::Photo,
            Self::Vector,
            Self::Develop,
            Self::Motion,
            Self::Sound,
            Self::Studio3D,
            Self::Animate2D,
            Self::LayoutDeck,
            Self::NodeLab,
            Self::Storyboard,
            Self::Whiteboard,
            Self::TypeForge,
            Self::Cartography,
            Self::AssetVault,
            Self::CreatorPack,
            Self::DocuForge,
            Self::StageMap,
        ]
    }
}

impl fmt::Display for ModKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.slug())
    }
}

/// Errors produced when reading or validating a `mod.json` manifest.
#[derive(Debug, Error)]
pub enum ModError {
    #[error("I/O error at {path}: {source}")]
    Io {
        path: String,
        #[source]
        source: std::io::Error,
    },
    #[error("invalid JSON in mod manifest {path}: {source}")]
    Json {
        path: String,
        #[source]
        source: serde_json::Error,
    },
    #[error("invalid mod manifest: {0}")]
    Validation(String),
    #[error("mod `{id}` requires CoCut core >= {required}, running {current}")]
    IncompatibleCore { id: String, required: String, current: String },
}

pub type ModResult<T> = Result<T, ModError>;

/// On-disk `mod.json` descriptor for a CoCut studio sidecar or custom FX pack.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModManifest {
    /// Stable reverse-DNS or kebab-case identifier, e.g. `"cocut.studio.photo"`.
    pub id: String,
    /// Human-readable display title, e.g. `"CoCut Photo Studio"`.
    pub name: String,
    /// Semantic version string (`MAJOR.MINOR.PATCH`).
    pub version: String,
    /// Which studio or extension slot this mod provides.
    pub kind: ModKind,
    /// Relative executable or asset entry point inside the mod directory.
    pub entry: String,
    /// Advertised capabilities (e.g. `["ipc-stdio", "render-rgba", "camera-3d"]`).
    #[serde(default)]
    pub capabilities: Vec<String>,
    /// Minimum compatible CoCut core version (`MAJOR.MINOR.PATCH`).
    pub min_core_version: String,
    /// Optional short description shown in the Mod Manager UI.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
}

impl ModManifest {
    /// Build a standard manifest for one of the 4 official studio sidecar binaries.
    pub fn studio_default(kind: ModKind, name: impl Into<String>, version: impl Into<String>, capabilities: Vec<String>) -> Self {
        let entry = kind.sidecar_binary_name().unwrap_or("custom-fx").to_string();
        Self {
            id: format!("cocut.studio.{}", kind.slug()),
            name: name.into(),
            version: version.into(),
            kind,
            entry,
            capabilities,
            min_core_version: CORE_VERSION.to_string(),
            description: format!("Standalone CoCut {} studio module", kind.slug()),
        }
    }

    /// Starter manifests for all 17 modular studio slots in the CoCut v1.1 Creative Suite.
    pub fn all_studio_defaults() -> Vec<Self> {
        let specs: [(ModKind, &str, &[&str]); 17] = [
            (ModKind::Photo, "CoCut Photo Studio", &["ipc-stdio", "render-rgba", "camera-3d", "mockup-3d"]),
            (ModKind::Vector, "CoCut Vector Studio", &["ipc-stdio", "render-rgba", "svg-export", "auto-layout"]),
            (ModKind::Develop, "CoCut Develop Studio", &["ipc-stdio", "render-rgba", "raw-develop", "cube-lut"]),
            (ModKind::Motion, "CoCut Motion Studio", &["ipc-stdio", "render-rgba", "extrude-3d", "particles"]),
            (ModKind::Sound, "CoCut SoundForge Studio", &["ipc-stdio", "modal-foley", "midi-synth", "wav-export"]),
            (ModKind::Studio3D, "CoCut Studio 3D", &["ipc-stdio", "render-rgba", "sculpt-bvh", "pbr-passes"]),
            (ModKind::Animate2D, "CoCut Animate 2D", &["ipc-stdio", "render-rgba", "fabrik-ik", "lip-sync"]),
            (ModKind::LayoutDeck, "CoCut Layout & Deck", &["ipc-stdio", "render-rgba", "magic-move", "pdf-export"]),
            (ModKind::NodeLab, "CoCut NodeLab", &["ipc-stdio", "render-rgba", "pbr-maps", "wgsl-mod-publish"]),
            (ModKind::Storyboard, "CoCut Storyboard", &["ipc-stdio", "quadtree-canvas", "fountain-script", "timeline-bridge"]),
            (ModKind::Whiteboard, "CoCut Whiteboard", &["ipc-stdio", "infinite-canvas", "sketch-ink", "diagram-export"]),
            (ModKind::TypeForge, "CoCut TypeForge", &["ipc-stdio", "kinetic-type", "variable-fonts", "caption-presets"]),
            (ModKind::Cartography, "CoCut Cartography", &["ipc-stdio", "map-tiles", "route-animation", "geojson-import"]),
            (ModKind::AssetVault, "CoCut Asset Vault", &["ipc-stdio", "content-index", "tag-search", "proxy-cache"]),
            (ModKind::CreatorPack, "CoCut Creator Pack", &["ipc-stdio", "multi-deliverable", "social-reframe", "thumbnail-kit"]),
            (ModKind::DocuForge, "CoCut DocuForge Studio", &["ipc-stdio", "render-rgba", "crime-scene-3d", "evidence-desk", "physics-120hz"]),
            (ModKind::StageMap, "CoCut StageMap Studio", &["ipc-stdio", "render-rgba", "homography-keystone", "room-illusions", "head-tracked-portal"]),
        ];
        specs
            .into_iter()
            .map(|(kind, name, caps)| {
                Self::studio_default(kind, name, CORE_VERSION, caps.iter().map(|c| (*c).to_string()).collect())
            })
            .collect()
    }

    /// Read and validate a `mod.json` file from disk.
    pub fn load_from_file(path: &Path) -> ModResult<Self> {
        let text = std::fs::read_to_string(path).map_err(|source| ModError::Io { path: path.display().to_string(), source })?;
        let manifest: Self = serde_json::from_str(&text).map_err(|source| ModError::Json { path: path.display().to_string(), source })?;
        manifest.validate_against(CORE_VERSION)?;
        Ok(manifest)
    }

    /// Validate field constraints and semver compatibility against `core_version`.
    pub fn validate_against(&self, core_version: &str) -> ModResult<()> {
        if self.id.trim().is_empty() {
            return Err(ModError::Validation("`id` must not be empty".into()));
        }
        if !self.id.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_')) {
            return Err(ModError::Validation(format!("`id` contains invalid characters: {}", self.id)));
        }
        if self.name.trim().is_empty() {
            return Err(ModError::Validation("`name` must not be empty".into()));
        }
        parse_semver(&self.version).ok_or_else(|| ModError::Validation(format!("invalid semver `version`: {}", self.version)))?;
        let min_ver = parse_semver(&self.min_core_version)
            .ok_or_else(|| ModError::Validation(format!("invalid semver `min_core_version`: {}", self.min_core_version)))?;
        let cur_ver = parse_semver(core_version)
            .ok_or_else(|| ModError::Validation(format!("invalid semver core version: {core_version}")))?;
        if !is_safe_relative_entry(&self.entry) {
            return Err(ModError::Validation(format!("unsafe or empty `entry`: {}", self.entry)));
        }
        if cur_ver < min_ver {
            return Err(ModError::IncompatibleCore {
                id: self.id.clone(),
                required: self.min_core_version.clone(),
                current: core_version.to_string(),
            });
        }
        Ok(())
    }
}

/// Reject empty, absolute, drive-prefixed, UNC, alternate-data-stream, or `..` traversal paths.
fn is_safe_relative_entry(entry: &str) -> bool {
    let trimmed = entry.trim();
    if trimmed.is_empty() || trimmed.starts_with(['/', '\\']) || trimmed.contains(':') {
        return false;
    }
    let mut has_normal = false;
    for comp in Path::new(trimmed).components() {
        match comp {
            Component::Normal(seg) => {
                if seg.to_string_lossy().contains(':') {
                    return false;
                }
                has_normal = true;
            }
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => return false,
        }
    }
    has_normal
}

/// Parse a `MAJOR.MINOR.PATCH` string (ignoring optional `-prerelease` / `+build` suffix).
pub(crate) fn parse_semver(raw: &str) -> Option<(u64, u64, u64)> {
    let core = raw.trim().split(['-', '+']).next()?;
    let mut parts = core.split('.');
    let major = parts.next()?.parse::<u64>().ok()?;
    let minor = parts.next()?.parse::<u64>().ok()?;
    let patch = parts.next()?.parse::<u64>().ok()?;
    if parts.next().is_some() {
        return None;
    }
    Some((major, minor, patch))
}
