//! Discovery and lifecycle tracking for CoCut's `mods/` directory and `mods/custom-fx/` workshop.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::custom_fx::{CustomFxAsset, CustomFxReloadReport, poll_custom_fx_dirs, write_starter_custom_fx};
use crate::manifest::{CORE_VERSION, ModKind, ModManifest};

/// How a creative studio module is currently provided to CoCut.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ModStatus {
    /// Provided by an external standalone sidecar binary discovered in `mods/`.
    InstalledSidecar,
    /// Provided by the in-process studio host compiled into CoCut.
    BundledInProcess,
    /// Installed as a `mods/custom-fx/` hot-reloaded pack.
    InstalledCustomFx,
    /// Not currently installed or bundled.
    Unavailable,
}

/// Resolved mod entry tracked by [`ModRegistry`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModEntry {
    pub manifest: ModManifest,
    pub status: ModStatus,
    /// Directory containing `mod.json` (or the executable's `mods/` directory for bundled fallbacks).
    pub root_dir: PathBuf,
    /// Resolved path to the entry binary or asset directory, if present on disk.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub entry_path: Option<PathBuf>,
}

/// Scans `mods/` beside the CoCut executable and in user app-data, validates manifests,
/// tracks installed sidecars vs bundled in-process studios, and hot-reloads `mods/custom-fx/`.
#[derive(Clone, Debug)]
pub struct ModRegistry {
    search_roots: Vec<PathBuf>,
    bundled_studios: BTreeSet<ModKind>,
    core_version: String,
    entries: BTreeMap<String, ModEntry>,
    custom_fx: BTreeMap<PathBuf, CustomFxAsset>,
    diagnostics: Vec<String>,
}

impl ModRegistry {
    /// Construct a registry scanning `mods/` beside the current executable and in the user's
    /// platform application-data folder (`CoCut/mods`).
    pub fn discover_default(bundled_studios: impl IntoIterator<Item = ModKind>) -> Self {
        let mut roots = Vec::new();
        if let Ok(exe) = std::env::current_exe()
            && let Some(dir) = exe.parent()
        {
            roots.push(dir.join("mods"));
        }
        if let Some(app_data) = default_user_mods_dir() {
            if !roots.contains(&app_data) {
                roots.push(app_data);
            }
        }
        Self::with_roots(roots, bundled_studios)
    }

    /// Construct a registry with explicit `mods/` root directories (primarily for tests & custom installs).
    pub fn with_roots(search_roots: Vec<PathBuf>, bundled_studios: impl IntoIterator<Item = ModKind>) -> Self {
        let mut reg = Self {
            search_roots,
            bundled_studios: bundled_studios.into_iter().collect(),
            core_version: CORE_VERSION.to_string(),
            entries: BTreeMap::new(),
            custom_fx: BTreeMap::new(),
            diagnostics: Vec::new(),
        };
        reg.refresh();
        reg
    }

    /// Override the core version used to validate `min_core_version` (useful in tests).
    pub fn set_core_version(&mut self, version: impl Into<String>) {
        self.core_version = version.into();
    }

    /// Configured `mods/` root directories, in search priority order (exe-adjacent first, then user app-data).
    pub fn search_roots(&self) -> &[PathBuf] {
        &self.search_roots
    }

    /// Non-fatal diagnostics from the last [`Self::refresh`] pass (e.g. malformed or incompatible `mod.json`).
    pub fn diagnostics(&self) -> &[String] {
        &self.diagnostics
    }

    /// All discovered and bundled mod entries, keyed by manifest id.
    pub fn entries(&self) -> &BTreeMap<String, ModEntry> {
        &self.entries
    }

    /// All hot-reloaded `mods/custom-fx/` assets currently active.
    pub fn custom_fx_assets(&self) -> impl Iterator<Item = &CustomFxAsset> {
        self.custom_fx.values()
    }

    /// Look up a custom FX asset by its logical `id`.
    pub fn find_custom_fx(&self, id: &str) -> Option<&CustomFxAsset> {
        self.custom_fx.values().find(|asset| asset.id == id)
    }

    /// Resolve how `kind` is currently provided (`InstalledSidecar`, `BundledInProcess`, or `Unavailable`).
    pub fn studio_status(&self, kind: ModKind) -> ModStatus {
        if self.sidecar_binary_for(kind).is_some() {
            return ModStatus::InstalledSidecar;
        }
        if self.bundled_studios.contains(&kind) {
            return ModStatus::BundledInProcess;
        }
        ModStatus::Unavailable
    }

    /// Return the on-disk executable path for a studio sidecar binary, if installed and present.
    pub fn sidecar_binary_for(&self, kind: ModKind) -> Option<PathBuf> {
        for entry in self.entries.values() {
            if entry.manifest.kind == kind && entry.status == ModStatus::InstalledSidecar {
                if let Some(path) = &entry.entry_path
                    && path.is_file()
                {
                    return Some(path.clone());
                }
            }
        }
        let bin_name = kind.sidecar_binary_name()?;
        for root in &self.search_roots {
            let direct = root.join(bin_name);
            if direct.is_file() {
                return Some(direct);
            }
        }
        None
    }

    /// Re-scan all configured `mods/` roots for manifests, standalone studio binaries, and custom-fx assets.
    pub fn refresh(&mut self) -> CustomFxReloadReport {
        self.entries.clear();
        self.diagnostics.clear();

        let roots = self.search_roots.clone();
        for root in &roots {
            self.scan_root(root);
        }
        self.register_bundled_fallbacks();
        self.poll_custom_fx()
    }

    /// Fast 0-second hot-reload poll of `mods/custom-fx/` directories across all search roots.
    pub fn poll_custom_fx(&mut self) -> CustomFxReloadReport {
        let fx_dirs: Vec<PathBuf> = self.search_roots.iter().map(|r| r.join("custom-fx")).collect();
        poll_custom_fx_dirs(&fx_dirs, &mut self.custom_fx)
    }

    /// Ensure the primary `mods/custom-fx/` folder exists and contains the starter `.wgsl` & `.json` examples,
    /// then immediately poll so they become available right away.
    pub fn ensure_starter_custom_fx(&mut self) -> std::io::Result<CustomFxReloadReport> {
        let target = self
            .search_roots
            .first()
            .cloned()
            .unwrap_or_else(|| PathBuf::from("mods"))
            .join("custom-fx");
        let _ = write_starter_custom_fx(&target)?;
        Ok(self.poll_custom_fx())
    }

    fn scan_root(&mut self, root: &Path) {
        if !root.is_dir() {
            return;
        }
        let Ok(read_dir) = std::fs::read_dir(root) else {
            return;
        };
        let mut manifest_paths = Vec::new();
        for entry in read_dir.flatten() {
            let path = entry.path();
            if path.is_dir() {
                let nested = path.join("mod.json");
                if nested.is_file() {
                    manifest_paths.push(nested);
                }
            } else if is_manifest_file(&path) {
                manifest_paths.push(path);
            }
        }
        manifest_paths.sort();

        for manifest_path in manifest_paths {
            self.load_manifest_at(&manifest_path);
        }

        // Also detect bare `mods/cocut-mod-<studio>.exe` binaries even if `mod.json` was omitted.
        for kind in ModKind::studio_kinds() {
            let Some(bin_name) = kind.sidecar_binary_name() else { continue };
            let candidate = root.join(bin_name);
            if candidate.is_file() {
                let manifest = ModManifest::studio_default(
                    kind,
                    format!("CoCut {} Studio", title_case_slug(kind)),
                    self.core_version.clone(),
                    vec!["ipc-stdio".into(), "render-rgba".into()],
                );
                self.entries.entry(manifest.id.clone()).or_insert_with(|| ModEntry {
                    manifest,
                    status: ModStatus::InstalledSidecar,
                    root_dir: root.to_path_buf(),
                    entry_path: Some(candidate),
                });
            }
        }
    }

    fn load_manifest_at(&mut self, manifest_path: &Path) {
        let text = match std::fs::read_to_string(manifest_path) {
            Ok(t) => t,
            Err(err) => {
                self.diagnostics.push(format!("{}: {err}", manifest_path.display()));
                return;
            }
        };
        let manifest: ModManifest = match serde_json::from_str(&text) {
            Ok(m) => m,
            Err(err) => {
                self.diagnostics.push(format!("{}: invalid JSON: {err}", manifest_path.display()));
                return;
            }
        };
        if let Err(err) = manifest.validate_against(&self.core_version) {
            self.diagnostics.push(format!("{}: {err}", manifest_path.display()));
            return;
        }
        let parent = manifest_path.parent().unwrap_or_else(|| Path::new(".")).to_path_buf();
        let entry_path = parent.join(&manifest.entry);
        let status = match manifest.kind {
            ModKind::CustomFx => ModStatus::InstalledCustomFx,
            _ if entry_path.is_file() => ModStatus::InstalledSidecar,
            _ if self.bundled_studios.contains(&manifest.kind) => ModStatus::BundledInProcess,
            _ => ModStatus::Unavailable,
        };
        let resolved_entry = entry_path.exists().then_some(entry_path);
        self.entries.entry(manifest.id.clone()).or_insert(ModEntry {
            manifest,
            status,
            root_dir: parent,
            entry_path: resolved_entry,
        });
    }

    fn register_bundled_fallbacks(&mut self) {
        let fallback_root = self.search_roots.first().cloned().unwrap_or_else(|| PathBuf::from("mods"));
        for &kind in &self.bundled_studios {
            let already_present = self.entries.values().any(|e| e.manifest.kind == kind);
            if already_present {
                continue;
            }
            let manifest = ModManifest::studio_default(
                kind,
                format!("CoCut {} Studio (Bundled)", title_case_slug(kind)),
                self.core_version.clone(),
                vec!["in-process".into(), "render-rgba".into()],
            );
            self.entries.insert(
                manifest.id.clone(),
                ModEntry {
                    manifest,
                    status: ModStatus::BundledInProcess,
                    root_dir: fallback_root.clone(),
                    entry_path: None,
                },
            );
        }
    }
}

fn is_manifest_file(path: &Path) -> bool {
    let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
        return false;
    };
    name.eq_ignore_ascii_case("mod.json") || name.to_ascii_lowercase().ends_with(".mod.json")
}

fn title_case_slug(kind: ModKind) -> &'static str {
    match kind {
        ModKind::Photo => "Photo",
        ModKind::Vector => "Vector",
        ModKind::Develop => "Develop",
        ModKind::Motion => "Motion",
        ModKind::Sound => "SoundForge",
        ModKind::Studio3D => "Studio 3D",
        ModKind::Animate2D => "Animate 2D",
        ModKind::LayoutDeck => "Layout & Deck",
        ModKind::NodeLab => "NodeLab",
        ModKind::Storyboard => "Storyboard",
        ModKind::Whiteboard => "Whiteboard",
        ModKind::TypeForge => "TypeForge",
        ModKind::Cartography => "Cartography",
        ModKind::AssetVault => "Asset Vault",
        ModKind::CreatorPack => "Creator Pack",
        ModKind::DocuForge => "DocuForge",
        ModKind::StageMap => "StageMap",
        ModKind::CustomFx => "Custom FX",
    }
}

/// Platform-appropriate user app-data `mods/` directory (`%APPDATA%\CoCut\mods` on Windows,
/// `~/Library/Application Support/CoCut/mods` on macOS, `$XDG_DATA_HOME/cocut/mods` on Linux).
pub fn default_user_mods_dir() -> Option<PathBuf> {
    #[cfg(windows)]
    {
        std::env::var_os("APPDATA")
            .or_else(|| std::env::var_os("LOCALAPPDATA"))
            .map(|base| PathBuf::from(base).join("CoCut").join("mods"))
    }
    #[cfg(target_os = "macos")]
    {
        std::env::var_os("HOME").map(|home| PathBuf::from(home).join("Library").join("Application Support").join("CoCut").join("mods"))
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        if let Some(xdg) = std::env::var_os("XDG_DATA_HOME") {
            return Some(PathBuf::from(xdg).join("cocut").join("mods"));
        }
        std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".local").join("share").join("cocut").join("mods"))
    }
}
