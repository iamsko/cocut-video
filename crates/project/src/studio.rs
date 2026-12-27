//! Documents of the Photo, Vector and Develop studios, held inside a CoCut project.
//!
//! The project crate does not depend on any studio crate: each document is kept as the JSON its
//! studio writes (`serde_json::Value`), so the project file, undo snapshots and the collaboration
//! diff all see it as ordinary JSON. Layer, node and photo arrays inside that JSON carry `id`
//! fields, which lets the collaboration patch merge two people's edits per layer / node / photo
//! instead of last-writer-wins on the whole document.
//!
//! Pixel payloads (Photo tiles, Vector embedded images) never go into the project JSON. They are
//! content-addressed files in the project's studio folder; envelopes refer to them by hash.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// A Photo (layered raster) document.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct PhotoDocEnvelope {
    /// Display name, shown in the Project panel and the studio's tab.
    #[serde(default)]
    pub name: String,
    /// Canvas size in pixels.
    #[serde(default)]
    pub width: u32,
    #[serde(default)]
    pub height: u32,
    /// Content revision: [`content_rev`] of `manifest`. Equal documents have equal revisions on
    /// every peer, so caches keyed by it never go stale across a collaboration session.
    #[serde(default)]
    pub rev: u64,
    /// The studio's document manifest (layers, masks, adjustments, text); no pixels.
    #[serde(default)]
    pub manifest: serde_json::Value,
}

/// A Vector (illustration) document.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct VectorDocEnvelope {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub rev: u64,
    /// Pixels per point when an artboard is drawn at clip scale 1.0.
    #[serde(default = "one")]
    pub raster_scale: f64,
    /// The studio's document (artboards, layers, nodes, styles, swatches).
    #[serde(default)]
    pub doc: serde_json::Value,
    /// Embedded images, by the document's image key.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub blobs: BTreeMap<String, StudioBlob>,
}

/// A binary payload stored beside the project, named by its content hash.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct StudioBlob {
    #[serde(default)]
    pub mime: String,
    /// Lower-case hex digest; the file name in the studio folder.
    pub hash: String,
    #[serde(default)]
    pub len: u64,
}

/// The Develop studio's photo library: imported photos, their non-destructive develop settings,
/// ratings, albums and masks.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct LightCatalogEnvelope {
    #[serde(default)]
    pub rev: u64,
    /// The catalog snapshot.
    #[serde(default)]
    pub catalog: serde_json::Value,
    /// Side files the library keeps (presets, view state), by name.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub files: BTreeMap<String, serde_json::Value>,
}

fn one() -> f64 {
    1.0
}

/// A stable 64-bit digest (FNV-1a) of a value's JSON form. Object keys in `serde_json::Value` are
/// sorted, so two peers holding the same document compute the same revision.
pub fn content_rev<T: Serialize + ?Sized>(value: &T) -> u64 {
    struct Fnv(u64);
    impl std::io::Write for Fnv {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            for &b in buf {
                self.0 ^= u64::from(b);
                self.0 = self.0.wrapping_mul(0x0000_0100_0000_01b3);
            }
            Ok(buf.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    let mut h = Fnv(0xcbf2_9ce4_8422_2325);
    // Writing into the hasher cannot fail; a value that cannot serialise hashes as what was written.
    let _ = serde_json::to_writer(&mut h, value);
    h.0
}

impl PhotoDocEnvelope {
    /// A blank document of `width` x `height` pixels.
    pub fn blank(name: impl Into<String>, width: u32, height: u32) -> Self {
        let mut env = PhotoDocEnvelope { name: name.into(), width, height, rev: 0, manifest: serde_json::Value::Null };
        env.rev = content_rev(&(&env.manifest, width, height));
        env
    }

    /// Recompute [`Self::rev`] after the manifest or size changed.
    pub fn touch(&mut self) {
        self.rev = content_rev(&(&self.manifest, self.width, self.height));
    }
}

impl VectorDocEnvelope {
    pub fn blank(name: impl Into<String>) -> Self {
        let mut env = VectorDocEnvelope { name: name.into(), raster_scale: 1.0, ..VectorDocEnvelope::default() };
        env.touch();
        env
    }

    pub fn touch(&mut self) {
        self.rev = content_rev(&(&self.doc, &self.blobs));
    }
}

impl LightCatalogEnvelope {
    pub fn touch(&mut self) {
        self.rev = content_rev(&self.catalog);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn content_rev_ignores_key_order() {
        let a: serde_json::Value = serde_json::from_str(r#"{"a":1,"b":[1,2]}"#).unwrap();
        let b: serde_json::Value = serde_json::from_str(r#"{"b":[1,2],"a":1}"#).unwrap();
        assert_eq!(content_rev(&a), content_rev(&b));
        assert_ne!(content_rev(&a), content_rev(&json!({"a": 2, "b": [1, 2]})));
    }

    #[test]
    fn envelopes_round_trip_and_default_missing_fields() {
        let mut p = PhotoDocEnvelope::blank("Thumb", 1280, 720);
        p.manifest = json!({"layers": [{"id": 1, "name": "Background"}]});
        p.touch();
        let back: PhotoDocEnvelope = serde_json::from_value(serde_json::to_value(&p).unwrap()).unwrap();
        assert_eq!(back, p);

        let v: VectorDocEnvelope = serde_json::from_value(json!({"name": "Logo"})).unwrap();
        assert_eq!(v.raster_scale, 1.0);
        assert!(v.blobs.is_empty());
        assert!(!serde_json::to_string(&v).unwrap().contains("blobs"));
    }

    #[test]
    fn touch_tracks_content() {
        let mut v = VectorDocEnvelope::blank("Logo");
        let before = v.rev;
        v.doc = json!({"layers": [{"id": 7}]});
        v.touch();
        assert_ne!(v.rev, before);
    }
}
