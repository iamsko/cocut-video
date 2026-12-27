//! Shared Global Brand Kit, Unified Asset Shelf, Reference Moodboard pins, and Auto-Proxy
//! 1/4-res cache descriptor shared across all 5 CoCut studios (Edit, Motion, Photo, Vector, Develop).

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::{HexColor, ItemId};

/// Semantic role of a color swatch inside the shared [`BrandKit`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum SwatchRole {
    Primary,
    Secondary,
    Accent,
    Surface,
    Text,
    #[default]
    Custom,
}

/// One named brand color swatch available in all 5 studios.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BrandSwatch {
    pub id: String,
    pub name: String,
    pub color: HexColor,
    #[serde(default)]
    pub role: SwatchRole,
}

/// Typographic role for a brand font pairing.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum FontRole {
    Display,
    Heading,
    #[default]
    Body,
    Caption,
    Mono,
}

/// One shared brand font specification (synced between Edit captions, Motion 3D text, Photo & Vector).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BrandFont {
    pub id: String,
    pub family: String,
    #[serde(default)]
    pub role: FontRole,
    #[serde(default = "default_font_weight")]
    pub weight: u16,
    #[serde(default)]
    pub italic: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fallback_families: Vec<String>,
}

fn default_font_weight() -> u16 {
    400
}

/// Category of an item pinned to the cross-studio Unified Asset Shelf.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum AssetShelfKind {
    Logo,
    Cutout,
    Lut,
    #[default]
    Template,
    Texture,
    MotionPreset,
    VectorSymbol,
    AudioSting,
    CustomFx,
}

/// One reusable creative asset pinned to the cross-studio Asset Shelf.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AssetShelfItem {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub kind: AssetShelfKind,
    /// Originating studio slug (`"edit"`, `"motion"`, `"photo"`, `"vector"`, `"develop"`, `"custom-fx"`).
    #[serde(default)]
    pub studio_origin: String,
    /// Project-relative path, LUT id, or custom-fx asset id.
    #[serde(default)]
    pub path_or_ref: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
    /// Linked project item id when backed by an embedded studio document or media clip.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub item_id: Option<ItemId>,
    /// Optional content-addressed thumbnail hash in the studio cache folder.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thumbnail_hash: Option<String>,
}

/// One visual reference image pinned to the cross-studio Reference Moodboard.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MoodboardPin {
    pub id: String,
    pub label: String,
    pub image_path: String,
    #[serde(default)]
    pub x: f32,
    #[serde(default)]
    pub y: f32,
    #[serde(default = "default_pin_scale")]
    pub scale: f32,
    /// Colors sampled directly from this reference pin via the eyedropper.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sampled_swatches: Vec<HexColor>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub notes: String,
}

fn default_pin_scale() -> f32 {
    1.0
}

/// Target downscale factor for lightweight timeline/scrubbing proxies on weak laptops.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ProxyResolution {
    Half,
    #[default]
    Quarter,
    Eighth,
}

impl ProxyResolution {
    /// Integer divisor applied to width and height.
    pub const fn divisor(self) -> u32 {
        match self {
            Self::Half => 2,
            Self::Quarter => 4,
            Self::Eighth => 8,
        }
    }
}

/// One generated or queued auto-proxy entry mapping a heavy clip to its fast-scrubbing proxy file.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProxyCacheEntry {
    pub item_id: ItemId,
    pub source_path: String,
    pub proxy_path: String,
    pub source_width: u32,
    pub source_height: u32,
    pub proxy_width: u32,
    pub proxy_height: u32,
    #[serde(default)]
    pub scale: ProxyResolution,
    #[serde(default)]
    pub ready: bool,
    #[serde(default)]
    pub byte_size: u64,
}

/// Project-wide Auto-Proxy 1/4-res cache descriptor for smooth editing on low-spec hardware.
///
/// Export always swaps back to original full-resolution media; proxies are only used for live
/// playback and timeline scrubbing.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProxyCacheDescriptor {
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default)]
    pub default_scale: ProxyResolution,
    /// Automatically proxy clips whose source width meets or exceeds this threshold (default: 2560px / >2.5K).
    #[serde(default = "default_min_proxy_width")]
    pub min_source_width: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cache_dir: Option<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub entries: BTreeMap<ItemId, ProxyCacheEntry>,
}

fn default_true() -> bool {
    true
}

fn default_min_proxy_width() -> u32 {
    2560
}

impl Default for ProxyCacheDescriptor {
    fn default() -> Self {
        Self {
            enabled: true,
            default_scale: ProxyResolution::Quarter,
            min_source_width: default_min_proxy_width(),
            cache_dir: None,
            entries: BTreeMap::new(),
        }
    }
}

impl ProxyCacheDescriptor {
    /// True when this descriptor carries no custom directory or tracked proxy entries and matches defaults.
    pub fn is_default_empty(&self) -> bool {
        self.enabled
            && self.default_scale == ProxyResolution::Quarter
            && self.min_source_width == default_min_proxy_width()
            && self.cache_dir.is_none()
            && self.entries.is_empty()
    }

    /// True if a clip with `(width, height)` should receive an automatic proxy under the current policy.
    pub fn needs_proxy(&self, width: u32, height: u32) -> bool {
        self.enabled && width.max(height) >= self.min_source_width
    }

    /// Compute even-aligned proxy dimensions `(proxy_w, proxy_h)` for a source frame at `scale`.
    pub fn compute_proxy_dimensions(width: u32, height: u32, scale: ProxyResolution) -> (u32, u32) {
        let div = scale.divisor().max(1);
        let even = |v: u32| -> u32 {
            let scaled = (v / div).max(2);
            scaled - (scaled % 2)
        };
        (even(width), even(height))
    }

    /// Register or update a proxy entry for `item_id`.
    pub fn register_entry(&mut self, entry: ProxyCacheEntry) {
        self.entries.insert(entry.item_id, entry);
    }

    /// Look up the ready proxy path for `item_id` when auto-proxy playback is active.
    pub fn ready_proxy_path(&self, item_id: ItemId) -> Option<&str> {
        if !self.enabled {
            return None;
        }
        self.entries.get(&item_id).filter(|e| e.ready).map(|e| e.proxy_path.as_str())
    }
}

/// Project-wide Global Brand Kit + Unified Asset Shelf + Reference Moodboard + Auto-Proxy cache.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct BrandKit {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub swatches: Vec<BrandSwatch>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fonts: Vec<BrandFont>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub asset_shelf: Vec<AssetShelfItem>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub moodboard: Vec<MoodboardPin>,
    #[serde(default, skip_serializing_if = "ProxyCacheDescriptor::is_default_empty")]
    pub proxy_cache: ProxyCacheDescriptor,
}

impl BrandKit {
    /// True when the brand kit holds no user data (so empty projects omit `brand_kit` in JSON).
    pub fn is_empty(&self) -> bool {
        self.name.is_empty()
            && self.swatches.is_empty()
            && self.fonts.is_empty()
            && self.asset_shelf.is_empty()
            && self.moodboard.is_empty()
            && self.proxy_cache.is_default_empty()
    }

    /// Insert or replace a swatch with matching `id`.
    pub fn upsert_swatch(&mut self, swatch: BrandSwatch) {
        if let Some(existing) = self.swatches.iter_mut().find(|s| s.id == swatch.id) {
            *existing = swatch;
        } else {
            self.swatches.push(swatch);
        }
    }

    /// Insert or replace an asset shelf entry with matching `id`.
    pub fn upsert_asset(&mut self, item: AssetShelfItem) {
        if let Some(existing) = self.asset_shelf.iter_mut().find(|a| a.id == item.id) {
            *existing = item;
        } else {
            self.asset_shelf.push(item);
        }
    }

    /// Pin or update a reference moodboard card with matching `id`.
    pub fn upsert_moodboard_pin(&mut self, pin: MoodboardPin) {
        if let Some(existing) = self.moodboard.iter_mut().find(|p| p.id == pin.id) {
            *existing = pin;
        } else {
            self.moodboard.push(pin);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{
        AssetShelfItem, AssetShelfKind, BrandFont, BrandKit, BrandSwatch, FontRole, MoodboardPin, ProxyCacheDescriptor, ProxyCacheEntry, ProxyResolution,
        SwatchRole,
    };
    use crate::{HexColor, ItemId, Project};

    #[test]
    fn brand_kit_defaults_empty_and_omits_from_blank_project_json() {
        let p = Project::new("Clean");
        assert!(p.brand_kit.is_empty());
        let json = p.to_json();
        assert!(!json.contains("brand_kit"));
        assert_eq!(Project::from_json(&json).unwrap(), p);
    }

    #[test]
    fn brand_kit_round_trips_swatches_shelf_moodboard_and_proxies() {
        let mut kit = BrandKit { name: "Studio Dark".into(), ..BrandKit::default() };
        kit.upsert_swatch(BrandSwatch {
            id: "primary".into(),
            name: "Cobalt".into(),
            color: HexColor([38, 128, 235]),
            role: SwatchRole::Primary,
        });
        kit.fonts.push(BrandFont {
            id: "display".into(),
            family: "Inter".into(),
            role: FontRole::Display,
            weight: 700,
            italic: false,
            fallback_families: vec!["Segoe UI".into()],
        });
        kit.upsert_asset(AssetShelfItem {
            id: "logo-main".into(),
            name: "Main Wordmark".into(),
            kind: AssetShelfKind::Logo,
            studio_origin: "vector".into(),
            path_or_ref: "assets/logo.svg".into(),
            tags: vec!["brand".into(), "vector".into()],
            item_id: Some(ItemId(42)),
            thumbnail_hash: None,
        });
        kit.upsert_moodboard_pin(MoodboardPin {
            id: "pin-1".into(),
            label: "Lighting Ref".into(),
            image_path: "refs/neon.png".into(),
            x: 120.0,
            y: 80.0,
            scale: 0.75,
            sampled_swatches: vec![HexColor([13, 19, 38]), HexColor([255, 60, 158])],
            notes: "Key rim light angle".into(),
        });

        let (pw, ph) = ProxyCacheDescriptor::compute_proxy_dimensions(3840, 2160, ProxyResolution::Quarter);
        assert_eq!((pw, ph), (960, 540));
        assert!(kit.proxy_cache.needs_proxy(3840, 2160));
        assert!(!kit.proxy_cache.needs_proxy(1920, 1080));

        kit.proxy_cache.register_entry(ProxyCacheEntry {
            item_id: ItemId(7),
            source_path: "media/clip_4k.mov".into(),
            proxy_path: "proxies/clip_4k_qtr.mov".into(),
            source_width: 3840,
            source_height: 2160,
            proxy_width: pw,
            proxy_height: ph,
            scale: ProxyResolution::Quarter,
            ready: true,
            byte_size: 4_500_000,
        });
        assert_eq!(kit.proxy_cache.ready_proxy_path(ItemId(7)), Some("proxies/clip_4k_qtr.mov"));

        let mut project = Project::new("Brand Suite");
        project.brand_kit = kit;
        assert!(project.max_id() >= 42);
        let roundtrip = Project::from_json(&project.to_json()).unwrap();
        assert_eq!(roundtrip, project);
    }
}
