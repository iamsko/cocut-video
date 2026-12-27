//! Zero-second hot-reload scanner for `mods/custom-fx/` (`.wgsl` shaders and `.json` effect/macro recipes).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Built-in starter WGSL shader: lightweight horizontal anamorphic highlight glow.
pub const DEFAULT_ANAMORPHIC_GLOW_WGSL: &str = r#"// CoCut Custom FX Starter Shader: Anamorphic Glow
// Drop or edit .wgsl files inside `mods/custom-fx/` for 0-second live reload.

struct AnamorphicParams {
    threshold: f32,
    intensity: f32,
    streak_width: f32,
    tint_r: f32,
    tint_g: f32,
    tint_b: f32,
    _pad0: f32,
    _pad1: f32,
};

@group(0) @binding(0) var src_tex: texture_2d<f32>;
@group(0) @binding(1) var src_sampler: sampler;
@group(0) @binding(2) var<uniform> params: AnamorphicParams;

@fragment
fn fs_main(@location(0) uv: vec2<f32>) -> @location(0) vec4<f32> {
    let base = textureSample(src_tex, src_sampler, uv);
    let tex_size = vec2<f32>(textureDimensions(src_tex));
    let step_x = max(params.streak_width, 1.0) / max(tex_size.x, 1.0);

    var streak = vec3<f32>(0.0);
    var weight_sum = 0.0;
    for (var i: i32 = -6; i <= 6; i = i + 1) {
        let fi = f32(i);
        let w = exp(-(fi * fi) / 14.0);
        let sample_uv = clamp(uv + vec2<f32>(fi * step_x, 0.0), vec2<f32>(0.0), vec2<f32>(1.0));
        let rgb = textureSample(src_tex, src_sampler, sample_uv).rgb;
        let luma = dot(rgb, vec3<f32>(0.2126, 0.7152, 0.0722));
        let bright = max(luma - params.threshold, 0.0);
        streak = streak + rgb * bright * w;
        weight_sum = weight_sum + w;
    }

    let tint = vec3<f32>(params.tint_r, params.tint_g, params.tint_b);
    let glow = (streak / max(weight_sum, 0.0001)) * tint * params.intensity;
    return vec4<f32>(min(base.rgb + glow, vec3<f32>(1.0)), base.a);
}
"#;

/// Built-in starter JSON recipe: cyberpunk cyan/magenta duotone & subtle halation preset.
pub const DEFAULT_CYBER_DUOTONE_JSON: &str = r##"{
  "id": "custom.cyber_duotone",
  "name": "Cyber Duotone",
  "kind": "effect-recipe",
  "version": "1.0.0",
  "studios": ["edit", "motion", "photo", "develop"],
  "description": "High-contrast shadow indigo to neon cyan/magenta duotone look with soft film grain.",
  "params": {
    "shadowColor": "#0D1326",
    "midtoneColor": "#1E90FF",
    "highlightColor": "#FF3C9E",
    "contrast": 1.18,
    "halation": 0.22,
    "grain": 0.08
  },
  "steps": [
    { "op": "luma_remap", "gamma": 1.05 },
    { "op": "gradient_map", "stops": ["#0D1326", "#1E90FF", "#FF3C9E"] },
    { "op": "film_grain", "amount": 0.08, "monochrome": true }
  ]
}
"##;

/// Classification of a hot-reloaded file in `mods/custom-fx/`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum CustomFxKind {
    /// `.wgsl` GPU/CPU shader source.
    WgslShader,
    /// `.json` effect preset, macro chain, or shader parameter recipe.
    JsonRecipe,
}

/// One live-loaded custom effect asset discovered in `mods/custom-fx/`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CustomFxAsset {
    /// Stable asset identifier derived from filename stem or JSON `id`.
    pub id: String,
    /// Human-readable display name.
    pub name: String,
    /// Asset kind (`.wgsl` shader or `.json` recipe).
    pub kind: CustomFxKind,
    /// Absolute path on disk.
    pub path: PathBuf,
    /// Last observed modification timestamp in nanoseconds since UNIX epoch.
    pub modified_ns: u128,
    /// Raw UTF-8 source text (`.wgsl` code or `.json` text).
    pub source: String,
    /// Parsed JSON payload when `kind == CustomFxKind::JsonRecipe`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recipe: Option<Value>,
    /// Non-fatal parse/validation note if the user is mid-edit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub warning: Option<String>,
}

/// Summary returned by a single hot-reload poll pass.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CustomFxReloadReport {
    pub added: Vec<String>,
    pub updated: Vec<String>,
    pub removed: Vec<String>,
    pub warnings: Vec<String>,
}

impl CustomFxReloadReport {
    pub fn has_changes(&self) -> bool {
        !self.added.is_empty() || !self.updated.is_empty() || !self.removed.is_empty()
    }
}

/// Write the starter `anamorphic_glow.wgsl` and `cyber_duotone.json` examples into `custom_fx_dir`
/// without overwriting files the user has already customized.
pub fn write_starter_custom_fx(custom_fx_dir: &Path) -> std::io::Result<usize> {
    std::fs::create_dir_all(custom_fx_dir)?;
    let mut written = 0usize;
    let wgsl_path = custom_fx_dir.join("anamorphic_glow.wgsl");
    if !wgsl_path.exists() {
        std::fs::write(&wgsl_path, DEFAULT_ANAMORPHIC_GLOW_WGSL)?;
        written += 1;
    }
    let json_path = custom_fx_dir.join("cyber_duotone.json");
    if !json_path.exists() {
        std::fs::write(&json_path, DEFAULT_CYBER_DUOTONE_JSON)?;
        written += 1;
    }
    Ok(written)
}

/// Poll all `roots` for `.wgsl` and `.json` files, updating `assets` in place with mtime + size/content checks.
pub(crate) fn poll_custom_fx_dirs(roots: &[PathBuf], assets: &mut BTreeMap<PathBuf, CustomFxAsset>) -> CustomFxReloadReport {
    let mut report = CustomFxReloadReport::default();
    let mut seen = BTreeMap::<PathBuf, (CustomFxKind, u128, u64)>::new();

    for dir in roots {
        collect_fx_files(dir, &mut seen);
    }

    let removed_paths: Vec<PathBuf> = assets.keys().filter(|p| !seen.contains_key(*p)).cloned().collect();
    for path in removed_paths {
        if let Some(old) = assets.remove(&path) {
            report.removed.push(old.id);
        }
    }

    for (path, (kind, mtime_ns, byte_len)) in seen {
        let unchanged = assets
            .get(&path)
            .is_some_and(|existing| existing.modified_ns == mtime_ns && existing.source.len() as u64 == byte_len);
        if unchanged {
            continue;
        }
        match load_custom_fx_asset(&path, kind, mtime_ns) {
            Ok(asset) => {
                if let Some(warn) = &asset.warning {
                    report.warnings.push(format!("{}: {warn}", asset.id));
                }
                let id = asset.id.clone();
                if assets.insert(path, asset).is_some() {
                    report.updated.push(id);
                } else {
                    report.added.push(id);
                }
            }
            Err(err) => {
                report.warnings.push(format!("{}: {err}", path.display()));
            }
        }
    }

    report
}

fn collect_fx_files(dir: &Path, out: &mut BTreeMap<PathBuf, (CustomFxKind, u128, u64)>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            continue;
        }
        let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
            continue;
        };
        let kind = if ext.eq_ignore_ascii_case("wgsl") {
            CustomFxKind::WgslShader
        } else if ext.eq_ignore_ascii_case("json") {
            CustomFxKind::JsonRecipe
        } else {
            continue;
        };
        if let Ok(meta) = entry.metadata() {
            let mtime_ns = system_time_ns(meta.modified().ok());
            out.insert(path, (kind, mtime_ns, meta.len()));
        }
    }
}

fn system_time_ns(time: Option<SystemTime>) -> u128 {
    time.and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map_or(0, |d| d.as_nanos())
}

fn load_custom_fx_asset(path: &Path, kind: CustomFxKind, modified_ns: u128) -> Result<CustomFxAsset, String> {
    let source = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
    let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("custom_fx").to_string();
    match kind {
        CustomFxKind::WgslShader => {
            let warning = validate_wgsl_quick(&source);
            Ok(CustomFxAsset { id: stem.clone(), name: stem, kind, path: path.to_path_buf(), modified_ns, source, recipe: None, warning })
        }
        CustomFxKind::JsonRecipe => {
            let (id, name, recipe, warning) = match serde_json::from_str::<Value>(&source) {
                Ok(val) => {
                    let id = val.get("id").and_then(Value::as_str).filter(|s| !s.trim().is_empty()).unwrap_or(&stem).to_string();
                    let name = val.get("name").and_then(Value::as_str).filter(|s| !s.trim().is_empty()).unwrap_or(&id).to_string();
                    (id, name, Some(val), None)
                }
                Err(err) => (stem.clone(), stem, None, Some(format!("JSON parse error: {err}"))),
            };
            Ok(CustomFxAsset { id, name, kind, path: path.to_path_buf(), modified_ns, source, recipe, warning })
        }
    }
}

fn validate_wgsl_quick(source: &str) -> Option<String> {
    if source.trim().is_empty() {
        return Some("WGSL shader file is empty".into());
    }
    if !source.contains("@fragment") && !source.contains("@compute") && !source.contains("fn ") {
        return Some("WGSL shader has no entry point (`@fragment` / `@compute` / `fn`)".into());
    }
    None
}
