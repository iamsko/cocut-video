//! Official CoCut Mod Store catalog and 1-click install/enable/disable/uninstall persistence (`store_state.json`).

use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::manifest::{CORE_VERSION, ModError, ModKind, ModResult};

/// Filename persisted inside the mod store root directory.
pub const STORE_STATE_FILENAME: &str = "store_state.json";

/// Footprint badge rendered beside each store item.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModSizeBadge {
    pub ram_mb: u32,
    pub disk_mb: u32,
    pub tier: String,
}

impl ModSizeBadge {
    /// Classify a badge automatically from estimated RAM usage.
    pub fn new(ram_mb: u32, disk_mb: u32) -> Self {
        let tier = if ram_mb <= 48 {
            "Ultra-Light"
        } else if ram_mb <= 160 {
            "Light"
        } else if ram_mb <= 320 {
            "Standard"
        } else {
            "Heavy"
        };
        Self { ram_mb, disk_mb, tier: tier.to_string() }
    }
}

/// High-level store tab category.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ModCategory {
    Studio,
    FxPack,
    CreatorSuite,
}

/// Official catalog listing exposed by [`ModStoreCatalog`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModCatalogItem {
    pub id: String,
    pub name: String,
    pub kind: ModKind,
    pub version: String,
    pub category: ModCategory,
    pub description: String,
    pub badge: ModSizeBadge,
    pub capabilities: Vec<String>,
}

/// Persisted state of one installed mod in `store_state.json`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct InstalledModState {
    pub id: String,
    pub version: String,
    pub enabled: bool,
    pub installed_at_ms: u64,
    pub ram_mb: u32,
    pub disk_mb: u32,
}

/// On-disk JSON payload persisted in `store_state.json`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StoreState {
    pub schema_version: u32,
    pub installed: BTreeMap<String, InstalledModState>,
}

impl Default for StoreState {
    fn default() -> Self {
        Self { schema_version: 1, installed: BTreeMap::new() }
    }
}

/// Local catalog and lifecycle manager for official studio mods and FX packs.
#[derive(Clone, Debug)]
pub struct ModStoreCatalog {
    root_dir: PathBuf,
    items: Vec<ModCatalogItem>,
    state: StoreState,
}

impl ModStoreCatalog {
    /// Open (or initialize) a mod store backed by `<root_dir>/store_state.json`.
    pub fn new(root_dir: impl Into<PathBuf>) -> ModResult<Self> {
        let root_dir = root_dir.into();
        fs::create_dir_all(&root_dir).map_err(|source| ModError::Io { path: root_dir.display().to_string(), source })?;
        let state = load_store_state(&root_dir)?;
        Ok(Self {
            root_dir,
            items: official_catalog_items(),
            state,
        })
    }

    /// Path to `store_state.json`.
    pub fn state_path(&self) -> PathBuf {
        self.root_dir.join(STORE_STATE_FILENAME)
    }

    /// All official studio mods and FX packs in the store catalog.
    pub fn official_items(&self) -> &[ModCatalogItem] {
        &self.items
    }

    /// Look up an official catalog item by id.
    pub fn find_item(&self, id: &str) -> Option<&ModCatalogItem> {
        self.items.iter().find(|item| item.id == id)
    }

    /// Current persisted store state.
    pub fn state(&self) -> &StoreState {
        &self.state
    }

    /// True if `id` is currently installed.
    pub fn is_installed(&self, id: &str) -> bool {
        self.state.installed.contains_key(id)
    }

    /// True if `id` is installed and enabled.
    pub fn is_enabled(&self, id: &str) -> bool {
        self.state.installed.get(id).is_some_and(|m| m.enabled)
    }

    /// 1-click install of an official mod id, persisting `store_state.json`.
    pub fn install_mod(&mut self, id: &str, now_ms: u64) -> ModResult<InstalledModState> {
        let Some(item) = self.find_item(id).cloned() else {
            return Err(ModError::Validation(format!("unknown store mod id `{id}`")));
        };
        let entry = InstalledModState {
            id: item.id.clone(),
            version: item.version,
            enabled: true,
            installed_at_ms: now_ms,
            ram_mb: item.badge.ram_mb,
            disk_mb: item.badge.disk_mb,
        };
        self.state.installed.insert(item.id, entry.clone());
        self.persist()?;
        Ok(entry)
    }

    /// Enable an installed mod and persist `store_state.json`.
    pub fn enable_mod(&mut self, id: &str) -> ModResult<()> {
        let Some(entry) = self.state.installed.get_mut(id) else {
            return Err(ModError::Validation(format!("mod `{id}` is not installed")));
        };
        entry.enabled = true;
        self.persist()
    }

    /// Disable an installed mod without removing its files, persisting `store_state.json`.
    pub fn disable_mod(&mut self, id: &str) -> ModResult<()> {
        let Some(entry) = self.state.installed.get_mut(id) else {
            return Err(ModError::Validation(format!("mod `{id}` is not installed")));
        };
        entry.enabled = false;
        self.persist()
    }

    /// Uninstall a mod and persist `store_state.json`. Returns `true` if it was installed.
    pub fn uninstall_mod(&mut self, id: &str) -> ModResult<bool> {
        let removed = self.state.installed.remove(id).is_some();
        if removed {
            self.persist()?;
        }
        Ok(removed)
    }

    /// Sum of disk footprint badges for all installed mods (MB).
    pub fn total_installed_disk_mb(&self) -> u32 {
        self.state.installed.values().map(|m| m.disk_mb).sum()
    }

    /// Sum of RAM footprint badges for enabled mods (MB).
    pub fn active_ram_budget_mb(&self) -> u32 {
        self.state.installed.values().filter(|m| m.enabled).map(|m| m.ram_mb).sum()
    }

    /// Reload `store_state.json` from disk.
    pub fn reload(&mut self) -> ModResult<()> {
        self.state = load_store_state(&self.root_dir)?;
        Ok(())
    }

    fn persist(&self) -> ModResult<()> {
        let path = self.state_path();
        let bytes = serde_json::to_vec_pretty(&self.state)
            .map_err(|source| ModError::Json { path: path.display().to_string(), source })?;
        fs::write(&path, bytes).map_err(|source| ModError::Io { path: path.display().to_string(), source })
    }
}

fn load_store_state(root_dir: &std::path::Path) -> ModResult<StoreState> {
    let path = root_dir.join(STORE_STATE_FILENAME);
    if !path.exists() {
        return Ok(StoreState::default());
    }
    let text = fs::read_to_string(&path).map_err(|source| ModError::Io { path: path.display().to_string(), source })?;
    serde_json::from_str(&text).map_err(|source| ModError::Json { path: path.display().to_string(), source })
}

fn official_catalog_items() -> Vec<ModCatalogItem> {
    let studios: [(ModKind, &str, ModCategory, u32, u32, &str, &[&str]); 17] = [
        (ModKind::Photo, "CoCut Photo Studio", ModCategory::Studio, 220, 65, "Raster layers, masks, retouching, and 3D mockups", &["ipc-stdio", "render-rgba", "camera-3d"]),
        (ModKind::Vector, "CoCut Vector Studio", ModCategory::Studio, 140, 42, "Precision Bezier vectors, auto-layout, and SVG export", &["ipc-stdio", "render-rgba", "svg-export"]),
        (ModKind::Develop, "CoCut Develop Studio", ModCategory::Studio, 190, 54, "RAW develop pipeline, curves, and 3D LUT grading", &["ipc-stdio", "render-rgba", "raw-develop"]),
        (ModKind::Motion, "CoCut Motion Studio", ModCategory::Studio, 280, 78, "Keyframed motion graphics, particles, and 3D extrusion", &["ipc-stdio", "render-rgba", "particles"]),
        (ModKind::Sound, "CoCut SoundForge Studio", ModCategory::Studio, 96, 38, "Modal foley synthesis, MIDI instruments, and stems", &["ipc-stdio", "modal-foley", "wav-export"]),
        (ModKind::Studio3D, "CoCut Studio 3D", ModCategory::Studio, 340, 95, "BVH sculpting, PBR passes, and lightweight viewport", &["ipc-stdio", "sculpt-bvh", "pbr-passes"]),
        (ModKind::Animate2D, "CoCut Animate 2D", ModCategory::Studio, 128, 44, "2D rigging, FABRIK IK, and lip-sync animation", &["ipc-stdio", "fabrik-ik", "lip-sync"]),
        (ModKind::LayoutDeck, "CoCut Layout & Deck", ModCategory::Studio, 110, 36, "Slide decks, magic-move transitions, and PDF output", &["ipc-stdio", "magic-move", "pdf-export"]),
        (ModKind::NodeLab, "CoCut NodeLab", ModCategory::Studio, 150, 40, "Procedural PBR material graphs and WGSL publishing", &["ipc-stdio", "pbr-maps", "wgsl-mod-publish"]),
        (ModKind::Storyboard, "CoCut Storyboard", ModCategory::Studio, 88, 28, "Quadtree storyboard canvas and Fountain script sync", &["ipc-stdio", "fountain-script", "timeline-bridge"]),
        (ModKind::Whiteboard, "CoCut Whiteboard", ModCategory::Studio, 64, 22, "Zero-lag infinite sketch canvas and diagram export", &["ipc-stdio", "infinite-canvas", "sketch-ink"]),
        (ModKind::TypeForge, "CoCut TypeForge", ModCategory::Studio, 72, 26, "Kinetic typography templates and variable-font titles", &["ipc-stdio", "kinetic-type", "caption-presets"]),
        (ModKind::Cartography, "CoCut Cartography", ModCategory::Studio, 130, 48, "Animated maps, flight paths, and GeoJSON layers", &["ipc-stdio", "map-tiles", "route-animation"]),
        (ModKind::AssetVault, "CoCut Asset Vault", ModCategory::CreatorSuite, 56, 18, "Local content-addressed media library and proxy cache", &["ipc-stdio", "content-index", "proxy-cache"]),
        (ModKind::CreatorPack, "CoCut Creator Pack", ModCategory::CreatorSuite, 48, 20, "Multi-deliverable social export presets and thumbnail kit", &["ipc-stdio", "multi-deliverable", "social-reframe"]),
        (ModKind::DocuForge, "CoCut DocuForge Studio", ModCategory::Studio, 96, 38, "10 documentary & animation studios: 3D scenes, data, physics, rigs", &["ipc-stdio", "render-rgba", "crime-scene-3d"]),
        (ModKind::StageMap, "CoCut StageMap Studio", ModCategory::Studio, 64, 22, "3D projector mapping, keystone warp, portals & room illusions", &["ipc-stdio", "render-rgba", "homography-keystone"]),
    ];

    let mut out: Vec<ModCatalogItem> = studios
        .into_iter()
        .map(|(kind, name, category, ram_mb, disk_mb, desc, caps)| ModCatalogItem {
            id: format!("cocut.studio.{}", kind.slug()),
            name: name.to_string(),
            kind,
            version: CORE_VERSION.to_string(),
            category,
            description: desc.to_string(),
            badge: ModSizeBadge::new(ram_mb, disk_mb),
            capabilities: caps.iter().map(|c| (*c).to_string()).collect(),
        })
        .collect();

    out.push(ModCatalogItem {
        id: "cocut.fx.cinematic-glow".into(),
        name: "Cinematic Anamorphic FX Pack".into(),
        kind: ModKind::CustomFx,
        version: CORE_VERSION.to_string(),
        category: ModCategory::FxPack,
        description: "Hot-reloadable WGSL flares, halation, and duotone looks".into(),
        badge: ModSizeBadge::new(16, 4),
        capabilities: vec!["custom-fx".into(), "wgsl".into()],
    });
    out.push(ModCatalogItem {
        id: "cocut.fx.creator-titles".into(),
        name: "Creator Kinetic Titles Pack".into(),
        kind: ModKind::CustomFx,
        version: CORE_VERSION.to_string(),
        category: ModCategory::FxPack,
        description: "Drop-in JSON lower-thirds, callouts, and caption styles".into(),
        badge: ModSizeBadge::new(12, 3),
        capabilities: vec!["custom-fx".into(), "json-recipe".into()],
    });
    out
}

#[cfg(test)]
mod tests {
    use tempfile::TempDir;

    use crate::store::{ModStoreCatalog, STORE_STATE_FILENAME};

    #[test]
    fn store_catalog_install_toggle_persist_and_uninstall() {
        let tmp = TempDir::new().unwrap();
        let mut store = ModStoreCatalog::new(tmp.path()).unwrap();
        assert!(store.official_items().len() >= 19);

        let installed = store.install_mod("cocut.studio.whiteboard", 1000).unwrap();
        assert!(installed.enabled);
        assert!(store.is_installed("cocut.studio.whiteboard"));
        assert!(store.is_enabled("cocut.studio.whiteboard"));
        assert!(tmp.path().join(STORE_STATE_FILENAME).is_file());

        store.disable_mod("cocut.studio.whiteboard").unwrap();
        assert!(!store.is_enabled("cocut.studio.whiteboard"));
        assert_eq!(store.active_ram_budget_mb(), 0);
        assert!(store.total_installed_disk_mb() > 0);

        store.enable_mod("cocut.studio.whiteboard").unwrap();
        assert!(store.is_enabled("cocut.studio.whiteboard"));

        let reopened = ModStoreCatalog::new(tmp.path()).unwrap();
        assert!(reopened.is_enabled("cocut.studio.whiteboard"));

        assert!(store.uninstall_mod("cocut.studio.whiteboard").unwrap());
        assert!(!store.is_installed("cocut.studio.whiteboard"));
    }
}
