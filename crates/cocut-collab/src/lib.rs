//! CoCut: live co-editing for the CoCut editor.
//!
//! Every peer runs a full editor session. Each frame [`Collab::pump`] compares the session's
//! project with what was last synced and turns any change into a small property-level patch
//! ([`patch`]). The host puts patches in order and sends them to everyone; a guest shows the
//! host's confirmed state with its own not-yet-confirmed patches on top. Undo / Redo in a shared
//! session take back only your own edits.

#![allow(clippy::too_many_lines)]

pub mod live_room;
pub mod net;
pub mod patch;
mod saved;
pub mod tunnel;
pub mod ui;

use cocut_engine::Session;
use cocut_engine::project::{ItemKind, MediaRef, Project, content_rev};
use net::{Inbound, JoinLink, Msg, Net, PeerInfo, Wake};
use patch::Op;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Prefix for content-addressed studio blob keys (`PhotoDocEnvelope` tiles/blobs and
/// `VectorDocEnvelope` embedded `StudioBlob`s) transferred over the encrypted media channel.
pub const STUDIO_BLOB_PREFIX: &str = "studio-blob:";

/// How far apart each person's new ids start, so two people adding clips at once never pick
/// the same id. Ids restart above the largest one in use at every sync.
const ID_SLOT: u64 = 1 << 20;
/// Edits closer together than this (a drag) are sent as one change.
const SEND_EVERY: Duration = Duration::from_millis(40);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    Solo,
    Hosting,
    Joining,
    Guest,
}

struct Step {
    fwd: Vec<Op>,
    inv: Vec<Op>,
    label: String,
}

pub struct Collab {
    pub me: String,
    role: Role,
    net: Option<Net>,
    wake: Wake,
    /// Host: the shared document. Guest: the host's last confirmed document. Media paths in it
    /// are the shared ones (as on the machine of whoever imported the file).
    shared: Value,
    seq: u64,
    /// Guest: own changes the host has not confirmed yet.
    pending: VecDeque<(u64, Vec<Op>)>,
    next_local: u64,
    /// What the editor shows, in shared terms, as of the last sync.
    last_local: Value,
    last_rev: u64,
    last_epoch: u64,
    last_step: usize,
    last_send: Instant,
    slot: u32,
    next_slot: u32,
    undo: Vec<Step>,
    redo: Vec<Step>,
    /// Shared media path → the file on this machine (files received from collaborators).
    local_of: HashMap<String, PathBuf>,
    wanted: BTreeSet<String>,
    media_scan: Option<(u64, Instant)>,
    /// Host: who asked for a file it does not have yet.
    waiters: BTreeMap<String, Vec<u64>>,
    peers: BTreeMap<String, PeerInfo>,
    pub log: Vec<String>,
    pub error: Option<String>,
    last_presence: Instant,
    my_presence: PeerInfo,
    /// The guest has a document to show (its Welcome arrived) and must rebuild its view.
    rebuild: bool,
    install: bool,
    /// Install even when the document did not change (a file arrived: its path maps anew).
    force: bool,
    /// Host: the no-setup route friends dial. Guest: the local end of it.
    tunnel: Option<tunnel::Tunnel>,
    invite: Option<JoinLink>,
    saved_host: Option<PathBuf>,
    save_invite: Option<JoinLink>,
    active_path: Option<String>,
    /// Host: whether people who join may change the project.
    pub guests_edit: bool,
    /// Host: who may only watch.
    viewers: BTreeSet<String>,
    /// Guest: whether the host lets this person change the project.
    can_edit: bool,
    /// Media files this person put in the project. No other file on this machine is ever sent.
    mine: BTreeSet<String>,
    /// Local content-addressed studio blob directory (Photo tiles/blobs, Vector embedded blobs).
    studio_dir: Option<PathBuf>,
}

fn now_ms() -> Instant {
    Instant::now()
}

fn is_remote_url(s: &str) -> bool {
    let lower = s.trim_start().to_ascii_lowercase();
    lower.starts_with("http://")
        || lower.starts_with("https://")
        || lower.starts_with("data:")
        || lower.starts_with("mailto:")
        || lower.starts_with("ftp://")
        || lower.starts_with("//")
}

fn is_valid_blob_hash(s: &str) -> bool {
    !s.is_empty() && s.len() <= 128 && s.bytes().all(|b| b.is_ascii_hexdigit())
}

fn is_blake3_hex(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit())
}

fn studio_blob_key(rel: &str) -> String {
    format!("{STUDIO_BLOB_PREFIX}{rel}")
}

fn parse_studio_blob_key(shared: &str) -> Option<&str> {
    let rel = shared.strip_prefix(STUDIO_BLOB_PREFIX)?;
    if rel.is_empty() || rel.starts_with('/') || rel.contains('\\') || rel.contains(':') || rel.contains("..") {
        return None;
    }
    if rel.split('/').any(str::is_empty) {
        return None;
    }
    if !rel.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'/' | b'.' | b'-' | b'_')) {
        return None;
    }
    Some(rel)
}

/// Companion `<stem>.xmp` path for a RAW / photo file, preserving the path's separator style.
fn stem_xmp_path(path: &str) -> Option<String> {
    let sep_idx = path.rfind(['/', '\\']);
    let (prefix, name) = match sep_idx {
        Some(i) => (&path[..=i], &path[i + 1..]),
        None => ("", path),
    };
    let dot = name.rfind('.')?;
    if dot == 0 {
        return None;
    }
    let ext = &name[dot + 1..];
    if ext.eq_ignore_ascii_case("xmp") {
        return None;
    }
    Some(format!("{prefix}{}.xmp", &name[..dot]))
}

/// Companion `<stem>.xmp` / `<file>.xmp` sidecar candidates next to a local file on disk.
fn existing_companion_sidecars(path: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut candidates = Vec::with_capacity(4);
    if let Some(stem) = stem_xmp_path(path) {
        candidates.push(stem.clone());
        if let Some(base) = stem.strip_suffix(".xmp") {
            candidates.push(format!("{base}.XMP"));
        }
    }
    if !path.to_ascii_lowercase().ends_with(".xmp") {
        candidates.push(format!("{path}.xmp"));
        candidates.push(format!("{path}.XMP"));
    }
    for cand in candidates {
        if Path::new(&cand).is_file() {
            out.push(cand);
        }
    }
    out
}

fn push_local_path(v: Option<&Value>, out: &mut BTreeSet<String>) {
    if let Some(Value::String(p)) = v
        && !p.is_empty()
        && !is_remote_url(p)
    {
        out.insert(p.clone());
    }
}

fn collect_studio_blobs_map(m: &serde_json::Map<String, Value>, out: &mut BTreeSet<String>) {
    for entry in m.values() {
        if let Some(h) = entry.get("hash").and_then(Value::as_str)
            && is_valid_blob_hash(h)
        {
            out.insert(studio_blob_key(&h.to_ascii_lowercase()));
        }
    }
}

fn collect_photo_media(v: &Value, out: &mut BTreeSet<String>) {
    match v {
        Value::Object(m) => {
            if let Some(Value::String(p)) = m.get("File").and_then(|f| f.get("path"))
                && m.len() == 1
                && !p.is_empty()
                && !is_remote_url(p)
            {
                out.insert(p.clone());
            }
            if m.get("kind").and_then(Value::as_str) == Some("linked") {
                push_local_path(m.get("path"), out);
            }
            if m.get("kind").and_then(Value::as_str) == Some("embedded")
                && let Some(h) = m.get("blob").and_then(Value::as_str)
                && is_valid_blob_hash(h)
            {
                out.insert(studio_blob_key(&format!("blobs/{}.zst", h.to_ascii_lowercase())));
            }
            if m.get("type").and_then(Value::as_str).is_some_and(|t| t.eq_ignore_ascii_case("file")) {
                push_local_path(m.get("path"), out);
            }
            if let Some(Value::Array(stamps)) = m.get("linked_stamps") {
                for stamp in stamps {
                    push_local_path(stamp.get("path"), out);
                }
            }
            if let Some(Value::Array(tiles)) = m.get("tiles") {
                for tile in tiles {
                    if let Some(h) = tile.get("hash").and_then(Value::as_str)
                        && is_valid_blob_hash(h)
                    {
                        out.insert(studio_blob_key(&format!("tiles/{}.zst", h.to_ascii_lowercase())));
                    }
                }
            }
            for key in ["icc_profile", "exif", "psd_raw", "svg", "record"] {
                if let Some(h) = m.get(key).and_then(Value::as_str)
                    && is_blake3_hex(h)
                {
                    out.insert(studio_blob_key(&format!("blobs/{}.zst", h.to_ascii_lowercase())));
                }
            }
            if let Some(Value::Array(atts)) = m.get("attachments") {
                for att in atts {
                    if let Some(h) = att.as_str()
                        && is_blake3_hex(h)
                    {
                        out.insert(studio_blob_key(&format!("blobs/{}.zst", h.to_ascii_lowercase())));
                    }
                }
            }
            for key in ["psd_blocks", "psd_resources", "psd_global_blocks"] {
                if let Some(Value::Array(entries)) = m.get(key) {
                    for entry in entries {
                        if let Some(h) = entry.as_array().and_then(|a| a.last()).and_then(Value::as_str)
                            && is_blake3_hex(h)
                        {
                            out.insert(studio_blob_key(&format!("blobs/{}.zst", h.to_ascii_lowercase())));
                        }
                    }
                }
            }
            if let Some(Value::Object(blobs)) = m.get("blobs") {
                collect_studio_blobs_map(blobs, out);
            }
            for key in ["sidecar", "sidecar_path", "xmp_path"] {
                push_local_path(m.get(key), out);
            }
            m.values().for_each(|e| collect_photo_media(e, out));
        }
        Value::Array(a) => a.iter().for_each(|e| collect_photo_media(e, out)),
        _ => {}
    }
}

fn collect_vector_media(v: &Value, out: &mut BTreeSet<String>) {
    match v {
        Value::Object(m) => {
            if let Some(Value::String(p)) = m.get("File").and_then(|f| f.get("path"))
                && m.len() == 1
                && !p.is_empty()
                && !is_remote_url(p)
            {
                out.insert(p.clone());
            }
            if m.get("type").and_then(Value::as_str).is_some_and(|t| t.eq_ignore_ascii_case("file")) {
                push_local_path(m.get("path"), out);
            }
            if let Some(link) = m.get("link") {
                match link {
                    Value::Object(lo) => push_local_path(lo.get("path"), out),
                    Value::String(_)
                        if m.contains_key("key")
                            || matches!(m.get("type").and_then(Value::as_str), Some("image" | "placeddocument")) =>
                    {
                        push_local_path(Some(link), out);
                    }
                    _ => {}
                }
            }
            if let Some(Value::Array(scripts)) = m.get("svg_scripts") {
                for script in scripts {
                    push_local_path(Some(script), out);
                }
            }
            if let Some(Value::Object(blobs)) = m.get("blobs") {
                collect_studio_blobs_map(blobs, out);
            }
            for key in ["sidecar", "sidecar_path", "xmp_path"] {
                push_local_path(m.get(key), out);
            }
            m.values().for_each(|e| collect_vector_media(e, out));
        }
        Value::Array(a) => a.iter().for_each(|e| collect_vector_media(e, out)),
        _ => {}
    }
}

fn collect_light_media(v: &Value, out: &mut BTreeSet<String>) {
    match v {
        Value::Object(m) => {
            if let Some(Value::String(p)) = m.get("File").and_then(|f| f.get("path"))
                && m.len() == 1
                && !p.is_empty()
                && !is_remote_url(p)
            {
                out.insert(p.clone());
            }
            if m.get("type").and_then(Value::as_str).is_some_and(|t| t.eq_ignore_ascii_case("file")) {
                push_local_path(m.get("path"), out);
            }
            for key in ["sidecar", "sidecar_path", "xmp_path"] {
                push_local_path(m.get(key), out);
            }
            if let Some(Value::String(profile)) = m.get("sidecar_read_profile")
                && !profile.is_empty()
                && let Some(src) = m.get("source").and_then(Value::as_object)
                && src.get("type").and_then(Value::as_str).is_some_and(|t| t.eq_ignore_ascii_case("file"))
                && let Some(Value::String(p)) = src.get("path")
                && !p.is_empty()
                && !is_remote_url(p)
                && let Some(xmp) = stem_xmp_path(p)
            {
                out.insert(xmp);
            }
            if let Some(Value::Object(blobs)) = m.get("blobs") {
                collect_studio_blobs_map(blobs, out);
            }
            m.values().for_each(|e| collect_light_media(e, out));
        }
        Value::Array(a) => a.iter().for_each(|e| collect_light_media(e, out)),
        _ => {}
    }
}

/// Paths of the media files and content-addressed studio blobs a shared document refers to:
/// - CoCut `{"File": {"path": …}}`
/// - Motion footage, proxies, image sequences, and `ParamUi::File` (LUT/OCIO) properties
/// - Photo linked smart objects, video layers, and content-addressed tiles/blobs (`photo_docs`)
/// - Vector linked images, placed documents, local SVG scripts, and `StudioBlob`s (`vector_docs`)
/// - Develop RAW/photo files and XMP sidecars (`light_catalog`)
pub fn media_paths(v: &Value, out: &mut BTreeSet<String>) {
    fn collect_footage(m: &serde_json::Map<String, Value>, out: &mut BTreeSet<String>) {
        push_local_path(m.get("path"), out);
        if let Some(Value::Array(seq)) = m.get("sequence") {
            for entry in seq {
                push_local_path(Some(entry), out);
            }
        }
    }
    match v {
        Value::Object(m) => {
            if let Some(Value::String(p)) = m.get("File").and_then(|f| f.get("path"))
                && m.len() == 1
                && !p.is_empty()
                && !is_remote_url(p)
            {
                out.insert(p.clone());
            }
            if m.get("type").and_then(Value::as_str) == Some("Footage") {
                collect_footage(m, out);
            }
            if let Some(Value::Object(footage)) = m.get("footage") {
                collect_footage(footage, out);
            }
            if m.get("ui").and_then(|u| u.get("kind")).and_then(Value::as_str) == Some("File") {
                push_local_path(m.get("value").and_then(|val| val.get("v")), out);
            }
            for (k, e) in m {
                match k.as_str() {
                    "photo_docs" => collect_photo_media(e, out),
                    "vector_docs" => collect_vector_media(e, out),
                    "light_catalog" => collect_light_media(e, out),
                    _ => media_paths(e, out),
                }
            }
        }
        Value::Array(a) => a.iter().for_each(|e| media_paths(e, out)),
        _ => {}
    }
}

fn strip_doc_next_id(v: &mut Value) {
    if let Value::Object(m) = v {
        m.remove("next_id");
        if let Some(Value::Object(inner)) = m.get_mut("document") {
            inner.remove("next_id");
        }
    }
}

fn strip_studio_media_ref_revisions(v: &mut Value) {
    let Some(Value::Object(items)) = v.get_mut("items") else { return };
    for item in items.values_mut() {
        let Some(media) = item.get_mut("kind").and_then(|k| k.get_mut("Media")).and_then(|m| m.get_mut("media")) else {
            continue;
        };
        if let Value::Object(mo) = media {
            for variant in ["PhotoDoc", "VectorDoc", "DevelopedPhoto"] {
                if let Some(Value::Object(inner)) = mo.get_mut(variant) {
                    inner.remove("revision");
                }
            }
        }
    }
}

/// Drops peer-local id counters and derived studio revisions from a shared document: each person
/// keeps their own id slot, and envelope revisions are recomputed deterministically on load.
fn strip_next_ids(v: &mut Value) {
    if let Value::Object(m) = v {
        m.remove("next_id");
        if let Some(Value::Object(motion)) = m.get_mut("motion") {
            motion.remove("next_id");
        }
        if let Some(Value::Object(photo_docs)) = m.get_mut("photo_docs") {
            for env in photo_docs.values_mut() {
                if let Value::Object(eo) = env {
                    eo.remove("rev");
                    if let Some(manifest) = eo.get_mut("manifest") {
                        strip_doc_next_id(manifest);
                    }
                }
            }
        }
        if let Some(Value::Object(vector_docs)) = m.get_mut("vector_docs") {
            for env in vector_docs.values_mut() {
                if let Value::Object(eo) = env {
                    eo.remove("rev");
                    if let Some(doc) = eo.get_mut("doc") {
                        strip_doc_next_id(doc);
                    }
                }
            }
        }
        if let Some(Value::Object(light)) = m.get_mut("light_catalog") {
            light.remove("rev");
            if let Some(Value::Object(cat)) = light.get_mut("catalog") {
                for key in ["next_id", "next_photo", "next_album", "next_stack"] {
                    cat.remove(key);
                }
            }
        }
    }
    strip_studio_media_ref_revisions(v);
}

/// Ensure omitted-when-empty studio maps exist as `{}` in the shared JSON so two peers adding
/// their first Photo doc, Vector doc, Vector blob, or Develop stack merge key-by-key instead of
/// replacing the map whole.
fn normalize_shared_containers(v: &mut Value) {
    let Value::Object(m) = v else { return };
    m.entry("photo_docs").or_insert_with(|| Value::Object(serde_json::Map::new()));
    m.entry("vector_docs").or_insert_with(|| Value::Object(serde_json::Map::new()));
    if let Some(Value::Object(vector_docs)) = m.get_mut("vector_docs") {
        for env in vector_docs.values_mut() {
            if let Value::Object(eo) = env {
                eo.entry("blobs").or_insert_with(|| Value::Object(serde_json::Map::new()));
            }
        }
    }
    if let Some(Value::Object(light)) = m.get_mut("light_catalog") {
        light.entry("files").or_insert_with(|| Value::Object(serde_json::Map::new()));
        if let Some(Value::Object(cat)) = light.get_mut("catalog")
            && (cat.get("photos").is_some_and(Value::is_object) || cat.get("albums").is_some_and(Value::is_object))
        {
            cat.entry("photos").or_insert_with(|| Value::Object(serde_json::Map::new()));
            cat.entry("albums").or_insert_with(|| Value::Object(serde_json::Map::new()));
            cat.entry("stacks").or_insert_with(|| Value::Object(serde_json::Map::new()));
        }
    }
}

fn max_nested_id(v: &Value, max: &mut u64) {
    match v {
        Value::Object(m) => {
            for k in ["id", "uid"] {
                if let Some(id) = m.get(k).and_then(Value::as_u64) {
                    *max = (*max).max(id);
                }
            }
            for map_key in ["items", "photos", "albums", "stacks"] {
                if let Some(Value::Object(items)) = m.get(map_key) {
                    for key in items.keys() {
                        if let Ok(id) = key.parse::<u64>() {
                            *max = (*max).max(id);
                        }
                    }
                }
            }
            m.values().for_each(|e| max_nested_id(e, max));
        }
        Value::Array(a) => a.iter().for_each(|e| max_nested_id(e, max)),
        _ => {}
    }
}

fn max_collection_id(v: &Value) -> u64 {
    let mut max = 0u64;
    match v {
        Value::Object(m) => {
            for (k, entry) in m {
                if let Ok(id) = k.parse::<u64>() {
                    max = max.max(id);
                }
                if let Some(id) = entry.get("id").and_then(Value::as_u64) {
                    max = max.max(id);
                }
            }
        }
        Value::Array(a) => {
            for entry in a {
                if let Some(id) = entry.get("id").or_else(|| entry.get("uid")).and_then(Value::as_u64) {
                    max = max.max(id);
                }
            }
        }
        _ => {}
    }
    max
}

#[derive(Default)]
struct CurrentStudioIds {
    project: u64,
    motion: u64,
    photo: HashMap<String, u64>,
    vector: HashMap<String, u64>,
    light_next_id: Option<u64>,
    light_next_photo: u64,
    light_next_album: u64,
    light_next_stack: u64,
}

impl CurrentStudioIds {
    fn from_project(p: &Project) -> Self {
        let read_doc_next = |v: &Value| {
            v.get("document")
                .and_then(|d| d.get("next_id"))
                .or_else(|| v.get("next_id"))
                .and_then(Value::as_u64)
                .unwrap_or(1)
        };
        let photo = p.photo_docs.iter().map(|(id, env)| (id.0.to_string(), read_doc_next(&env.manifest))).collect();
        let vector = p.vector_docs.iter().map(|(id, env)| (id.0.to_string(), read_doc_next(&env.doc))).collect();
        let (light_next_id, light_next_photo, light_next_album, light_next_stack) = match p.light_catalog.as_deref() {
            Some(env) => (
                env.catalog.get("next_id").and_then(Value::as_u64),
                env.catalog.get("next_photo").and_then(Value::as_u64).unwrap_or(1),
                env.catalog.get("next_album").and_then(Value::as_u64).unwrap_or(1),
                env.catalog.get("next_stack").and_then(Value::as_u64).unwrap_or(1),
            ),
            None => (None, 1, 1, 1),
        };
        Self {
            project: p.next_id,
            motion: p.motion.as_ref().map_or(1, |m| m.next_id),
            photo,
            vector,
            light_next_id,
            light_next_photo,
            light_next_album,
            light_next_stack,
        }
    }
}

/// Gives the document's Motion project (if any) this person's id counter.
fn restore_motion_next_id(v: &mut Value, slot: u32, current: u64) {
    let Some(Value::Object(motion)) = v.get_mut("motion") else { return };
    let mut max = 0u64;
    for val in motion.values() {
        max_nested_id(val, &mut max);
    }
    let base = max.saturating_add(1).saturating_add(u64::from(slot) * ID_SLOT);
    motion.insert("next_id".into(), Value::from(current.max(base)));
}

fn restore_doc_next_id(doc: &mut Value, slot: u32, current: u64) {
    let target = match doc {
        Value::Object(m) if m.get("document").is_some_and(Value::is_object) => m.get_mut("document").and_then(Value::as_object_mut),
        Value::Object(m) if !m.is_empty() => Some(m),
        _ => None,
    };
    let Some(obj) = target else { return };
    let mut max = 0u64;
    for val in obj.values() {
        max_nested_id(val, &mut max);
    }
    let base = max.saturating_add(1).saturating_add(u64::from(slot) * ID_SLOT);
    obj.insert("next_id".into(), Value::from(current.max(base)));
}

/// Gives Photo, Vector, Develop, and Motion envelopes this person's slotted id counters so two
/// collaborators adding layers, nodes, photos, or albums concurrently never collide.
fn restore_studio_next_ids(v: &mut Value, slot: u32, current: &CurrentStudioIds) {
    restore_motion_next_id(v, slot, current.motion);
    let Value::Object(root) = v else { return };
    if let Some(Value::Object(photo_docs)) = root.get_mut("photo_docs") {
        for (doc_id, env) in photo_docs.iter_mut() {
            if let Some(manifest) = env.get_mut("manifest") {
                let cur = current.photo.get(doc_id).copied().unwrap_or(1);
                restore_doc_next_id(manifest, slot, cur);
            }
        }
    }
    if let Some(Value::Object(vector_docs)) = root.get_mut("vector_docs") {
        for (doc_id, env) in vector_docs.iter_mut() {
            if let Some(doc) = env.get_mut("doc") {
                let cur = current.vector.get(doc_id).copied().unwrap_or(1);
                restore_doc_next_id(doc, slot, cur);
            }
        }
    }
    if let Some(Value::Object(light)) = root.get_mut("light_catalog")
        && let Some(Value::Object(cat)) = light.get_mut("catalog")
        && !cat.is_empty()
    {
        let slot_offset = u64::from(slot) * ID_SLOT;
        let is_catalog_schema = cat.contains_key("photos") || cat.contains_key("albums") || cat.contains_key("stacks");
        if is_catalog_schema {
            let max_photo = cat.get("photos").map(max_collection_id).unwrap_or(0);
            let max_album = cat.get("albums").map(max_collection_id).unwrap_or(0);
            let max_stack = cat.get("stacks").map(max_collection_id).unwrap_or(0);
            let np = current.light_next_photo.max(max_photo.saturating_add(1).saturating_add(slot_offset));
            let na = current.light_next_album.max(max_album.saturating_add(1).saturating_add(slot_offset));
            let ns = current.light_next_stack.max(max_stack.saturating_add(1).saturating_add(slot_offset));
            cat.insert("next_photo".into(), Value::from(np));
            cat.insert("next_album".into(), Value::from(na));
            cat.insert("next_stack".into(), Value::from(ns));
        }
        if !is_catalog_schema || current.light_next_id.is_some() {
            let mut max = 0u64;
            for val in cat.values() {
                max_nested_id(val, &mut max);
            }
            let cur = current.light_next_id.unwrap_or(1);
            let base = max.saturating_add(1).saturating_add(slot_offset);
            cat.insert("next_id".into(), Value::from(cur.max(base)));
        }
    }
}

struct CanonicalStudioRevs {
    photo: HashMap<u64, u64>,
    vector: HashMap<u64, u64>,
    light: Option<u64>,
}

/// Compute peer-identical `content_rev` values from the stripped shared JSON (before per-peer
/// `next_id` counters are restored), so equal documents carry equal revisions on every peer and
/// timeline/studio caches invalidate cleanly after any remote merge.
fn compute_canonical_studio_revs(shared: &Value) -> CanonicalStudioRevs {
    let mut photo = HashMap::new();
    let mut vector = HashMap::new();
    let mut light = None;
    let empty_obj = Value::Object(serde_json::Map::new());
    if let Some(Value::Object(photo_docs)) = shared.get("photo_docs") {
        for (id, env) in photo_docs {
            if let Ok(doc_id) = id.parse::<u64>() {
                let manifest = env.get("manifest").unwrap_or(&Value::Null);
                let width = env.get("width").and_then(Value::as_u64).unwrap_or(0) as u32;
                let height = env.get("height").and_then(Value::as_u64).unwrap_or(0) as u32;
                photo.insert(doc_id, content_rev(&(manifest, width, height)));
            }
        }
    }
    if let Some(Value::Object(vector_docs)) = shared.get("vector_docs") {
        for (id, env) in vector_docs {
            if let Ok(doc_id) = id.parse::<u64>() {
                let doc = env.get("doc").unwrap_or(&Value::Null);
                let blobs = env.get("blobs").unwrap_or(&empty_obj);
                vector.insert(doc_id, content_rev(&(doc, blobs)));
            }
        }
    }
    if let Some(Value::Object(lc)) = shared.get("light_catalog") {
        let catalog = lc.get("catalog").unwrap_or(&Value::Null);
        light = Some(content_rev(catalog));
    }
    CanonicalStudioRevs { photo, vector, light }
}

fn apply_canonical_studio_revs(p: &mut Project, revs: &CanonicalStudioRevs) {
    for (id, env) in p.photo_docs.iter_mut() {
        if let Some(&rev) = revs.photo.get(&id.0) {
            Arc::make_mut(env).rev = rev;
        }
    }
    for (id, env) in p.vector_docs.iter_mut() {
        if let Some(&rev) = revs.vector.get(&id.0) {
            Arc::make_mut(env).rev = rev;
        }
    }
    if let (Some(env), Some(rev)) = (p.light_catalog.as_mut(), revs.light) {
        Arc::make_mut(env).rev = rev;
    }
    for item in p.items.values_mut() {
        if let ItemKind::Media(clip) = &mut item.kind {
            match &mut clip.media {
                MediaRef::PhotoDoc { doc_id, revision } => {
                    if let Some(&rev) = revs.photo.get(&doc_id.0) {
                        *revision = rev;
                    }
                }
                MediaRef::VectorDoc { doc_id, revision, .. } => {
                    if let Some(&rev) = revs.vector.get(&doc_id.0) {
                        *revision = rev;
                    }
                }
                MediaRef::DevelopedPhoto { revision, .. } => {
                    if let Some(rev) = revs.light {
                        *revision = rev;
                    }
                }
                _ => {}
            }
        }
    }
}

/// A short id for an op list, for the log: the label CoCut gave the undo step.
fn step_label(s: &Session) -> String {
    s.history.undo.last().map(|u| u.0.clone()).unwrap_or_else(|| "edit".into())
}

fn step_marker(s: &Session) -> usize {
    s.history.undo.last().map_or(0, |u| Arc::as_ptr(&u.1) as usize)
}

impl Collab {
    pub fn new(me: &str, wake: Wake) -> Self {
        Self {
            me: me.to_string(),
            role: Role::Solo,
            net: None,
            wake,
            shared: Value::Null,
            seq: 0,
            pending: VecDeque::new(),
            next_local: 1,
            last_local: Value::Null,
            last_rev: 0,
            last_epoch: 0,
            last_step: 0,
            last_send: now_ms(),
            slot: 0,
            next_slot: 1,
            undo: Vec::new(),
            redo: Vec::new(),
            local_of: HashMap::new(),
            wanted: BTreeSet::new(),
            media_scan: None,
            waiters: BTreeMap::new(),
            peers: BTreeMap::new(),
            log: Vec::new(),
            error: None,
            last_presence: now_ms(),
            my_presence: PeerInfo::default(),
            rebuild: false,
            install: false,
            force: false,
            tunnel: None,
            invite: None,
            saved_host: None,
            save_invite: None,
            active_path: None,
            guests_edit: true,
            viewers: BTreeSet::new(),
            can_edit: true,
            mine: BTreeSet::new(),
            studio_dir: None,
        }
    }

    /// Configure the local content-addressed studio blob directory (Photo tiles/blobs, Vector
    /// embedded blobs), shared with embedded studio hosts such as `PhotoHost::set_studio_dir`.
    pub fn set_studio_dir(&mut self, dir: Option<PathBuf>) {
        self.studio_dir = dir;
    }

    pub fn studio_dir(&self) -> Option<&Path> {
        self.studio_dir.as_deref()
    }

    /// Locate a synced or local content-addressed studio blob (`studio-blob:<rel>` or `<rel>`).
    pub fn studio_blob_local(&self, key: &str) -> Option<PathBuf> {
        let shared = if key.starts_with(STUDIO_BLOB_PREFIX) { key.to_string() } else { studio_blob_key(key) };
        self.file_here(&shared)
    }

    fn effective_studio_dir(&self) -> Option<PathBuf> {
        if let Some(dir) = &self.studio_dir {
            return Some(dir.clone());
        }
        if let Some(path) = self.active_path.as_deref() {
            let p = Path::new(path);
            if let Some(stem) = p.file_stem() {
                let parent = p.parent().unwrap_or_else(|| Path::new("."));
                return Some(parent.join(format!("{}.studio", stem.to_string_lossy())));
            }
        }
        self.net.as_ref().map(|n| n.cache_dir().join("studio"))
    }

    pub fn role(&self) -> Role {
        self.role
    }
    pub fn net(&self) -> Option<&Net> {
        self.net.as_ref()
    }
    pub fn peers(&self) -> Vec<PeerInfo> {
        self.peers.values().cloned().collect()
    }
    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }
    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }
    pub fn pending(&self) -> usize {
        self.pending.len()
    }

    /// Whether `name` may change the project (host's view).
    pub fn may_edit(&self, name: &str) -> bool {
        !self.viewers.contains(name)
    }
    /// Whether this person may change the project.
    pub fn can_edit(&self) -> bool {
        self.can_edit
    }
    /// The link to send a friend, once sharing online.
    pub fn invite(&self) -> Option<String> {
        self.invite.as_ref().map(ToString::to_string)
    }

    /// Host: make the running session reachable from anywhere, with nothing to set up.
    pub fn share_online(&mut self) -> Result<String, String> {
        self.online(None)
    }

    fn online(&mut self, key: Option<iroh::SecretKey>) -> Result<String, String> {
        if let Some(l) = self.invite() {
            return Ok(l);
        }
        if self.role != Role::Hosting {
            return Err("start sharing first".into());
        }
        let link = self.net.as_ref().and_then(Net::link).ok_or("start sharing first")?;
        let port = link.addr.rsplit(':').next().and_then(|p| p.parse().ok()).ok_or("no local port")?;
        let (tunnel, id) = match key {
            Some(key) => tunnel::host_with_key(port, key)?,
            None => tunnel::host(port)?,
        };
        self.tunnel = Some(tunnel);
        self.invite = Some(JoinLink { addr: "p2p".into(), room: Some(id), token: link.token });
        self.invite().ok_or_else(|| "no link".into())
    }

    /// Host: let `name` edit, or only watch.
    pub fn set_can_edit(&mut self, name: &str, can: bool) {
        if can {
            self.viewers.remove(name);
        } else {
            self.viewers.insert(name.to_string());
        }
        if let Some(net) = &self.net
            && let Some(conn) = net.conn_named(name)
        {
            net.send(conn, Msg::Access { can_edit: can });
        }
    }

    /// Host: disconnect `name`. The link still works until sharing is stopped.
    pub fn remove_person(&mut self, name: &str) {
        let Some(net) = self.net.clone() else { return };
        let Some(conn) = net.conn_named(name) else { return };
        net.send(conn, Msg::Denied { reason: "The host removed you from the session.".into() });
        net.drop_conn(conn);
        self.peers.remove(name);
        self.viewers.remove(name);
        net.broadcast(&Msg::Gone { name: name.to_string() }, None);
        self.note(format!("Removed {name}"));
    }

    fn note(&mut self, s: impl Into<String>) {
        let s = s.into();
        log::info!("cocut: {s}");
        self.log.push(s);
        if self.log.len() > 200 {
            self.log.drain(..50);
        }
    }

    // ---- documents ------------------------------------------------------------------------

    /// The session's project in shared terms: no `next_id` (each person keeps their own), and
    /// files received from collaborators named by their shared path.
    fn to_shared(&self, p: &Project) -> Value {
        let mut v = serde_json::to_value(p).unwrap_or(Value::Null);
        strip_next_ids(&mut v);
        normalize_shared_containers(&mut v);
        if !self.local_of.is_empty() {
            let back: HashMap<String, String> = self
                .local_of
                .iter()
                .filter(|(s, _)| !s.starts_with(STUDIO_BLOB_PREFIX))
                .map(|(s, l)| (l.to_string_lossy().to_string(), s.clone()))
                .collect();
            if !back.is_empty() {
                patch::map_strings(&mut v, &|s| back.get(s).cloned());
            }
        }
        v
    }

    /// A shared document as a project for this machine.
    fn from_shared(&self, v: &Value, current: &CurrentStudioIds) -> Result<Project, String> {
        let revs = compute_canonical_studio_revs(v);
        let mut v = v.clone();
        if !self.local_of.is_empty() {
            let map: HashMap<String, String> = self
                .local_of
                .iter()
                .filter(|(s, _)| !s.starts_with(STUDIO_BLOB_PREFIX))
                .map(|(s, l)| (s.clone(), l.to_string_lossy().to_string()))
                .collect();
            if !map.is_empty() {
                patch::map_strings(&mut v, &|s| map.get(s).cloned());
            }
        }
        if let Value::Object(m) = &mut v {
            m.insert("next_id".into(), Value::from(1u64));
        }
        restore_studio_next_ids(&mut v, self.slot, current);
        let mut p: Project = serde_json::from_value(v).map_err(|e| format!("the shared project could not be read: {e}"))?;
        let base = p.max_id().saturating_add(1).saturating_add(u64::from(self.slot) * ID_SLOT);
        p.next_id = current.project.max(base);
        apply_canonical_studio_revs(&mut p, &revs);
        Ok(p)
    }

    fn install_view(&mut self, s: &mut Session, view: &Value) {
        let current = CurrentStudioIds::from_project(&s.project);
        match self.from_shared(view, &current) {
            Ok(p) => {
                s.apply_remote(p);
                self.last_local = self.to_shared(&s.project);
                self.last_rev = s.revision;
                self.last_step = step_marker(s);
            }
            Err(e) => {
                self.note(e);
                if let Some(n) = &self.net
                    && !n.is_host()
                {
                    n.send(0, Msg::Resync);
                }
            }
        }
    }

    fn record_owned_media(&mut self, paths: impl IntoIterator<Item = String>) {
        for p in paths {
            if !p.starts_with(STUDIO_BLOB_PREFIX) {
                for sidecar in existing_companion_sidecars(&p) {
                    self.mine.insert(sidecar);
                }
            }
            self.mine.insert(p);
        }
    }

    // ---- starting and stopping --------------------------------------------------------------

    /// Start sharing the open project. Returns the invite link.
    pub fn host(&mut self, s: &mut Session, public_host: Option<&str>) -> Result<JoinLink, String> {
        if self.role == Role::Hosting
            && let Some(l) = self.net.as_ref().and_then(Net::link)
        {
            return Ok(l);
        }
        self.start_host(s, public_host, Net::host(self.wake.clone()))
    }

    fn saved_room(&mut self, s: &mut Session, resume: bool) -> Result<String, String> {
        let project = s.path.as_deref().and_then(|p| Path::new(p).canonicalize().ok()).ok_or("Save this project first so CoCut can recognize it next time.")?;
        let file = saved::host_path(&project).map_err(|_| "Could not find your Windows profile.")?;
        let key = if resume {
            match saved::load(&file) {
                Ok(saved::Record::Host { project: original, key }) if original == project => iroh::SecretKey::from_bytes(&key),
                _ => return Err("Could not unlock this project’s saved connection.".into()),
            }
        } else {
            iroh::SecretKey::generate()
        };
        let net = Net::for_room(self.wake.clone(), &key);
        let bytes = key.to_bytes();
        self.start_host(s, Some("127.0.0.1"), net)?;
        let link = self.online(Some(key))?;
        if !resume {
            saved::Record::Host { project, key: bytes }.save().map_err(|_| "Could not save a new connection. Check for an existing invite.")?;
        }
        self.saved_host = Some(file);
        Ok(link)
    }

    fn start_host(&mut self, s: &mut Session, public_host: Option<&str>, net: Net) -> Result<JoinLink, String> {
        self.leave(s);
        let link = net.listen(public_host, 47_800)?;
        self.net = Some(net);
        self.role = Role::Hosting;
        self.active_path = s.path.clone();
        self.slot = 0;
        self.next_slot = 1;
        self.seq = 0;
        self.shared = self.to_shared(&s.project);
        let mut initial = BTreeSet::new();
        media_paths(&self.shared, &mut initial);
        self.record_owned_media(initial);
        self.last_local = self.shared.clone();
        self.last_rev = s.revision;
        self.last_epoch = s.document_epoch;
        self.begin_history(s);
        self.peers.clear();
        self.peers.insert(self.me.clone(), PeerInfo { name: self.me.clone(), ..Default::default() });
        self.error = None;
        self.note("Sharing started. Send the invite link to a friend.");
        Ok(link)
    }

    pub fn share_relay(&mut self, relay: &str) -> Result<JoinLink, String> {
        match (&self.net, self.role) {
            (Some(n), Role::Hosting) => n.share_relay(relay),
            _ => Err("start sharing first".into()),
        }
    }

    pub fn join(&mut self, s: &mut Session, link: &str) -> Result<(), String> {
        self.join_with(s, link, false)
    }

    fn join_with(&mut self, s: &mut Session, link: &str, remember: bool) -> Result<(), String> {
        let mut link = JoinLink::parse(link)?;
        if s.is_dirty() {
            return Err("Save your changes before joining another project.".into());
        }
        self.leave(s);
        if link.addr == "p2p" {
            if remember {
                self.save_invite = Some(link.clone());
            }
            let id = link.room.take().ok_or("link is incomplete")?;
            let (tunnel, addr) = tunnel::join(&id)?;
            self.tunnel = Some(tunnel);
            link.addr = addr;
        }
        self.net = Some(Net::join(&link, &self.me, self.wake.clone()));
        self.role = Role::Joining;
        self.last_epoch = s.document_epoch;
        self.last_rev = s.revision;
        self.error = None;
        self.peers.clear();
        self.note(format!("Connecting to {}…", link.addr));
        Ok(())
    }

    /// Leave the session (a host ends it for everyone). The project stays open, unsaved.
    pub fn leave(&mut self, s: &mut Session) {
        if let Some(n) = self.net.take() {
            n.stop();
            self.note(if self.role == Role::Hosting { "Sharing stopped." } else { "Left the session." });
        }
        self.role = Role::Solo;
        self.tunnel = None;
        self.invite = None;
        self.active_path = None;
        self.saved_host = None;
        self.save_invite = None;
        self.local_of.clear();
        self.rebuild = false;
        self.force = false;
        self.install = false;
        self.viewers.clear();
        self.can_edit = true;
        self.mine.clear();
        self.pending.clear();
        self.undo.clear();
        self.redo.clear();
        self.peers.clear();
        self.wanted.clear();
        self.media_scan = None;
        self.waiters.clear();
        if s.external_history {
            s.external_history = false;
            s.external_history_requests.clear();
            s.history.clear();
        }
    }

    fn begin_history(&mut self, s: &mut Session) {
        self.undo.clear();
        self.redo.clear();
        s.history.clear();
        s.external_history = true;
        s.external_history_requests.clear();
        self.last_step = step_marker(s);
    }

    // ---- the frame loop -----------------------------------------------------------------------

    /// Run once per frame, before the editor's own logic.
    pub fn pump(&mut self, s: &mut Session) {
        let Some(net) = self.net.clone() else { return };
        // No project switch or Save As may expose a second document to old invitees.
        if s.document_epoch != self.last_epoch
            || (self.role == Role::Hosting && self.active_path != s.path)
            || (self.role == Role::Joining && (s.is_dirty() || s.revision != self.last_rev))
        {
            self.leave(s);
            self.note("Project changed. Sharing paused to protect your work.");
            return;
        }
        if matches!(self.role, Role::Hosting | Role::Guest) {
            self.local_changes(s, false);
            self.history_requests(s);
        }
        // 2. what arrived
        for m in net.drain() {
            self.inbound(s, &net, m);
            if self.role == Role::Solo {
                return;
            }
        }
        // 3. show the result (first sending anything still held back, so it is not lost)
        if self.role == Role::Guest && self.rebuild {
            self.rebuild = false;
            self.local_changes(s, true);
            let mut view = self.shared.clone();
            for (_, ops) in &self.pending {
                patch::apply_all(&mut view, ops);
            }
            if view != self.last_local || std::mem::take(&mut self.force) {
                self.install_view(s, &view);
            }
        }
        if self.role == Role::Hosting && self.install {
            self.install = false;
            self.local_changes(s, true);
            let shared = self.shared.clone();
            if shared != self.last_local || std::mem::take(&mut self.force) {
                self.install_view(s, &shared);
            }
        }
        if matches!(self.role, Role::Hosting | Role::Guest) {
            self.request_media(&net);
            self.presence(s, &net);
            s.external_can_undo_redo = (self.can_undo(), self.can_redo());
        }
    }

    /// Turn the editor's changes since the last sync into a change everyone gets.
    fn local_changes(&mut self, s: &Session, force: bool) {
        if s.revision == self.last_rev {
            return;
        }
        let marker = step_marker(s);
        let merged = marker == self.last_step;
        if merged && !force && self.last_send.elapsed() < SEND_EVERY {
            // a drag in progress: send at most every SEND_EVERY (the next frame picks it up)
            (self.wake)();
            return;
        }
        self.last_rev = s.revision;
        let now = self.to_shared(&s.project);
        if now == self.last_local {
            self.last_step = marker;
            return;
        }
        if self.role == Role::Guest && !self.can_edit {
            // watching only: put the shared project back
            self.last_local = now;
            self.force = true;
            self.rebuild = true;
            (self.wake)();
            return;
        }
        let mut before = BTreeSet::new();
        let mut after = BTreeSet::new();
        media_paths(&self.last_local, &mut before);
        media_paths(&now, &mut after);
        self.record_owned_media(after.difference(&before).cloned());
        let fwd = patch::diff(&self.last_local, &now);
        let inv = patch::diff(&now, &self.last_local);
        let label = step_label(s);
        // a continued gesture extends the last undo step instead of adding one
        match self.undo.last_mut() {
            Some(step) if merged => {
                step.fwd.extend(fwd.iter().cloned());
                let mut inv = inv;
                inv.extend(std::mem::take(&mut step.inv));
                step.inv = inv;
            }
            _ => {
                self.undo.push(Step { fwd: fwd.clone(), inv, label: label.clone() });
                if self.undo.len() > 300 {
                    self.undo.remove(0);
                }
            }
        }
        self.redo.clear();
        self.last_step = marker;
        self.last_local = now;
        self.my_presence.doing = label.clone();
        self.send_ops(fwd, label);
    }

    fn send_ops(&mut self, ops: Vec<Op>, label: String) {
        self.last_send = now_ms();
        let Some(net) = self.net.clone() else { return };
        if self.role == Role::Hosting {
            patch::apply_all(&mut self.shared, &ops);
            self.seq += 1;
            net.broadcast(&Msg::Commit { seq: self.seq, origin: self.me.clone(), local: 0, ops, label }, None);
        } else {
            let local = self.next_local;
            self.next_local += 1;
            self.pending.push_back((local, ops.clone()));
            net.send(0, Msg::Propose { local, ops, label });
        }
    }

    fn history_requests(&mut self, s: &mut Session) {
        let reqs = std::mem::take(&mut s.external_history_requests);
        if !self.can_edit {
            return;
        }
        for undo in reqs {
            let step = if undo { self.undo.pop() } else { self.redo.pop() };
            let Some(step) = step else { continue };
            let mut doc = self.last_local.clone();
            patch::apply_all(&mut doc, if undo { &step.inv } else { &step.fwd });
            let ops = patch::diff(&self.last_local, &doc);
            let label = format!("{} {}", if undo { "Undo" } else { "Redo" }, step.label);
            if undo {
                self.redo.push(step);
            } else {
                self.undo.push(step);
            }
            if ops.is_empty() {
                continue;
            }
            self.install_view(s, &doc);
            self.my_presence.doing = label.clone();
            self.send_ops(ops, label);
        }
    }

    fn inbound(&mut self, s: &mut Session, net: &Net, m: Inbound) {
        match m {
            Inbound::Msg(conn, msg) => {
                if net.is_host() {
                    self.host_msg(s, net, conn, msg);
                } else {
                    self.guest_msg(s, net, msg);
                }
            }
            Inbound::FileArrived { shared, local } => {
                self.note(format!("Received {}", file_name(&shared)));
                let stored = self.materialize_arrived_asset(&shared, &local);
                self.local_of.insert(shared.clone(), stored.clone());
                self.wanted.remove(&shared);
                for c in self.waiters.remove(&shared).unwrap_or_default() {
                    net.serve_file(c, shared.clone(), stored.clone());
                }
                // the editor opens the file now that it is here
                self.force = true;
                if self.role == Role::Hosting {
                    self.install = true;
                } else {
                    self.force = true;
                    self.rebuild = true;
                }
            }
            Inbound::Closed(conn, name) => {
                if net.is_host() {
                    if let Some(n) = name.filter(|n| !n.is_empty()) {
                        self.peers.remove(&n);
                        self.note(format!("{n} left"));
                        net.broadcast(&Msg::Gone { name: n }, None);
                    }
                    self.waiters.values_mut().for_each(|w| w.retain(|c| *c != conn));
                } else if self.role != Role::Solo {
                    let was = self.role;
                    self.leave(s);
                    let why = if was == Role::Joining { "Could not join." } else { "Disconnected from the host. You can keep editing on your own." };
                    self.error = Some(self.error.clone().map_or(why.to_string(), |e| format!("{why} {e}")));
                    self.note(why);
                }
            }
            Inbound::Error(e) => {
                self.note(e.clone());
                self.error = Some(e);
            }
        }
    }

    fn host_msg(&mut self, s: &mut Session, net: &Net, conn: u64, msg: Msg) {
        match msg {
            Msg::Hello { name, protocol, version } => {
                if protocol != net::PROTOCOL || version != net::VERSION {
                    net.send(conn, Msg::Denied { reason: net::VERSION_ERROR.into() });
                    return;
                }
                let base = if name.trim().is_empty() { "Guest".to_string() } else { name.trim().to_string() };
                let mut name = base.clone();
                let mut i = 2;
                while self.peers.contains_key(&name) {
                    name = format!("{base} {i}");
                    i += 1;
                }
                // everything the host did up to now is in the document the guest gets
                self.local_changes(s, true);
                let slot = self.next_slot;
                self.next_slot += 1;
                let info = PeerInfo { name: name.clone(), ..Default::default() };
                self.peers.insert(name.clone(), info.clone());
                if !self.guests_edit {
                    self.viewers.insert(name.clone());
                }
                let can_edit = self.may_edit(&name);
                net.send(
                    conn,
                    Msg::Welcome {
                        version: net::VERSION.into(),
                        doc: self.shared.clone(),
                        seq: self.seq,
                        slot,
                        you: name.clone(),
                        peers: self.peers(),
                        can_edit,
                    },
                );
                net.name_conn(conn, &name);
                net.broadcast(&Msg::Presence { info }, Some(conn));
                self.note(format!("{name} joined"));
            }
            Msg::Propose { local, ops, label } => {
                let Some(name) = self.peer_of(net, conn) else { return };
                if !self.may_edit(&name) {
                    net.send(conn, Msg::Snapshot { doc: self.shared.clone(), seq: self.seq });
                    return;
                }
                let mut next = self.shared.clone();
                patch::apply_all(&mut next, &ops);
                if let Err(e) = self.from_shared(&next, &CurrentStudioIds::default()) {
                    self.note(format!("{name}'s change was refused: {e}"));
                    net.send(conn, Msg::Snapshot { doc: self.shared.clone(), seq: self.seq });
                    return;
                }
                let ops = patch::diff(&self.shared, &next);
                self.shared = next;
                self.seq += 1;
                net.broadcast(&Msg::Commit { seq: self.seq, origin: name.clone(), local, ops, label: label.clone() }, None);
                if let Some(p) = self.peers.get_mut(&name) {
                    p.doing = label;
                }
                self.install = true;
            }
            Msg::Resync => net.send(conn, Msg::Snapshot { doc: self.shared.clone(), seq: self.seq }),
            Msg::Presence { mut info } => {
                let Some(name) = self.peer_of(net, conn) else { return };
                info.name = name.clone();
                self.peers.insert(name, info.clone());
                net.broadcast(&Msg::Presence { info }, Some(conn));
            }
            Msg::WantFile { path } => match self.file_to_send(&path) {
                Some(local) => net.serve_file(conn, path, local),
                None => {
                    let w = self.waiters.entry(path.clone()).or_default();
                    if !w.contains(&conn) {
                        w.push(conn);
                    }
                    // whoever imported it has it
                    net.broadcast(&Msg::WantFile { path }, Some(conn));
                }
            },
            _ => {}
        }
    }

    fn peer_of(&self, net: &Net, conn: u64) -> Option<String> {
        self.peers.keys().find(|n| net.conn_named(n) == Some(conn)).cloned()
    }

    fn guest_msg(&mut self, s: &mut Session, net: &Net, msg: Msg) {
        match msg {
            Msg::Welcome { version, doc, seq, slot, you, peers, can_edit } => {
                if self.role != Role::Joining {
                    return;
                }
                if version != net::VERSION {
                    self.leave(s);
                    self.error = Some(net::VERSION_ERROR.into());
                    return;
                }
                self.can_edit = can_edit;
                self.me = you;
                self.slot = slot;
                self.seq = seq;
                self.shared = doc;
                self.pending.clear();
                match self.from_shared(&self.shared, &CurrentStudioIds::default()) {
                    Ok(p) => {
                        s.install_shared(p);
                        self.role = Role::Guest;
                        self.last_local = self.to_shared(&s.project);
                        self.last_rev = s.revision;
                        self.last_epoch = s.document_epoch;
                        self.begin_history(s);
                        self.peers = peers.into_iter().map(|p| (p.name.clone(), p)).collect();
                        self.note("Joined. You're editing together now.");
                        if let Some(link) = self.save_invite.take() {
                            let name = s.project.name.chars().filter(|c| !c.is_control()).take(50).collect();
                            match (saved::Record::Invite { name, link }).save() {
                                Ok(_) => self.note("Saved. Use Receive → Reconnect next time."),
                                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
                                Err(_) => self.error = Some("Connected, but could not save this invite.".into()),
                            }
                        }
                    }
                    Err(e) => {
                        self.error = Some(e.clone());
                        self.note(e);
                        self.leave(s);
                    }
                }
            }
            Msg::Denied { reason } => {
                self.error = Some(reason.clone());
                self.note(reason);
                self.leave(s);
            }
            Msg::Commit { seq, origin, local, ops, label } => {
                if seq != self.seq + 1 {
                    if seq > self.seq {
                        net.send(0, Msg::Resync);
                    }
                    return;
                }
                self.seq = seq;
                patch::apply_all(&mut self.shared, &ops);
                if origin == self.me {
                    self.pending.retain(|(l, _)| *l != local);
                } else if let Some(p) = self.peers.get_mut(&origin) {
                    p.doing = label;
                }
                self.rebuild = true;
            }
            Msg::Snapshot { doc, seq } => {
                self.media_scan = None;
                self.shared = doc;
                self.seq = seq;
                if !self.pending.is_empty() {
                    self.note("Some of your latest changes could not be merged and were dropped.");
                }
                self.pending.clear();
                self.rebuild = true;
            }
            Msg::Presence { info } => {
                if info.name != self.me {
                    self.peers.insert(info.name.clone(), info);
                }
            }
            Msg::Access { can_edit } => {
                self.can_edit = can_edit;
                self.undo.clear();
                self.redo.clear();
                self.note(if can_edit { "You can edit now." } else { "The host set you to view only." });
            }
            Msg::Gone { name } => {
                self.peers.remove(&name);
                self.note(format!("{name} left"));
            }
            Msg::WantFile { path } => {
                if let Some(local) = self.file_to_send(&path) {
                    net.serve_file(0, path, local);
                }
            }
            _ => {}
        }
    }

    /// Materialize arrived content-addressed studio blobs into `studio_dir` (so Photo/Vector
    /// hosts find them by hash) and mirror arrived `.xmp` sidecars beside cached RAW files
    /// (regardless of whether the RAW or the sidecar arrives first).
    fn materialize_arrived_asset(&self, shared: &str, cached: &Path) -> PathBuf {
        if let Some(rel) = parse_studio_blob_key(shared)
            && let Some(dir) = self.effective_studio_dir()
        {
            let dest = dir.join(rel);
            if let Some(parent) = dest.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            if std::fs::copy(cached, &dest).is_ok() {
                return dest;
            }
        }
        if shared.to_ascii_lowercase().ends_with(".xmp") {
            let xmp_name = file_name(shared);
            for (other_shared, other_local) in &self.local_of {
                if !other_shared.starts_with(STUDIO_BLOB_PREFIX)
                    && stem_xmp_path(other_shared).is_some_and(|cand| cand.eq_ignore_ascii_case(shared))
                    && let Some(parent) = other_local.parent()
                {
                    let _ = std::fs::copy(cached, parent.join(xmp_name));
                }
            }
        } else if !shared.starts_with(STUDIO_BLOB_PREFIX)
            && let Some(xmp_shared) = stem_xmp_path(shared)
            && let Some(parent) = cached.parent()
        {
            for (other_shared, other_local) in &self.local_of {
                if other_shared.eq_ignore_ascii_case(&xmp_shared) {
                    let _ = std::fs::copy(other_local, parent.join(file_name(other_shared)));
                }
            }
        }
        cached.to_path_buf()
    }

    /// Where a shared media file or content-addressed studio blob is on this machine, if it is.
    fn file_here(&self, shared: &str) -> Option<PathBuf> {
        if let Some(l) = self.local_of.get(shared).filter(|l| l.is_file()) {
            return Some(l.clone());
        }
        if let Some(rel) = parse_studio_blob_key(shared) {
            if let Some(dir) = self.effective_studio_dir() {
                let direct = dir.join(rel);
                if direct.is_file() {
                    return Some(direct);
                }
                if let Some(hash) = rel.strip_prefix("tiles/").or_else(|| rel.strip_prefix("blobs/")).and_then(|s| s.strip_suffix(".zst")) {
                    let flat = dir.join(hash);
                    if flat.is_file() {
                        return Some(flat);
                    }
                } else {
                    let zst = dir.join("blobs").join(format!("{rel}.zst"));
                    if zst.is_file() {
                        return Some(zst);
                    }
                }
            }
            return None;
        }
        Path::new(shared).is_file().then(|| PathBuf::from(shared))
    }

    /// The file to send for `shared`: only media this person added or was sent, never just any
    /// path a collaborator names.
    fn file_to_send(&self, shared: &str) -> Option<PathBuf> {
        (self.mine.contains(shared) || self.local_of.contains_key(shared)).then(|| self.file_here(shared)).flatten()
    }

    /// Ask for the media files the shared project uses and this machine lacks.
    fn request_media(&mut self, net: &Net) {
        // Scan immediately on a new revision, and occasionally for external file
        // changes. Playback alone must not walk the document and stat every clip.
        if self.media_scan.is_some_and(|(seq, when)| seq == self.seq && when.elapsed() < Duration::from_secs(2)) {
            return;
        }
        self.media_scan = Some((self.seq, Instant::now()));
        let mut paths = BTreeSet::new();
        media_paths(&self.shared, &mut paths);
        for p in paths {
            if self.wanted.contains(&p) || self.file_here(&p).is_some() {
                continue;
            }
            // a copy from an earlier session
            let cached = net::cache_path(net.cache_dir(), &p);
            if cached.is_file() {
                let stored = self.materialize_arrived_asset(&p, &cached);
                self.local_of.insert(p, stored);
                self.force = true;
                if self.role == Role::Hosting {
                    self.install = true;
                } else {
                    self.force = true;
                    self.rebuild = true;
                }
                continue;
            }
            self.wanted.insert(p.clone());
            if net.is_host() {
                net.broadcast(&Msg::WantFile { path: p }, None);
            } else {
                net.send(0, Msg::WantFile { path: p });
            }
        }
    }

    fn presence(&mut self, s: &Session, net: &Net) {
        if self.last_presence.elapsed() < Duration::from_millis(200) {
            return;
        }
        self.last_presence = now_ms();
        let seq = s.state.active_sequence;
        let info = PeerInfo {
            name: self.me.clone(),
            playhead: seq.and_then(|q| s.state.playheads.get(&q)).map_or(0.0, |t| t.0 as f64 / cocut_engine::time::TICKS_PER_SECOND as f64),
            sequence: seq.and_then(|q| s.project.item(q)).map(|i| i.name.clone()).unwrap_or_default(),
            selected: s.state.selection.len(),
            doing: self.my_presence.doing.clone(),
        };
        if info == self.my_presence {
            return;
        }
        self.my_presence = info.clone();
        self.peers.insert(self.me.clone(), info.clone());
        if net.is_host() {
            net.broadcast(&Msg::Presence { info }, None);
        } else {
            net.send(0, Msg::Presence { info });
        }
    }
}

pub fn file_name(p: &str) -> &str {
    p.rsplit(['/', '\\']).next().unwrap_or(p)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// A shared document holding a Motion project JSON payload (legacy CoCut 3D shape):
    /// item 2 is a comp whose layer 5 has property uids up to 40.
    fn motion_doc() -> Value {
        json!({
            "next_id": 9,
            "motion": {
                "schema": 1,
                "next_id": 41,
                "items": {
                    "2": {"id": 2, "name": "Main", "kind": {"type": "Comp", "layers": [
                        {"id": 5, "name": "Red", "source": {"Solid": {"item": 3}},
                         "props": {"uid": 30, "match": "layer", "children": [{"node": "Prop", "uid": 40, "match": "opacity"}]}}
                    ]}},
                    "3": {"id": 3, "name": "Red Solid", "kind": {"type": "Solid"}}
                }
            }
        })
    }

    #[test]
    fn motion_next_id_is_stripped_and_slotted() {
        let mut v = motion_doc();
        strip_next_ids(&mut v);
        assert!(v.get("next_id").is_none());
        assert!(v["motion"].get("next_id").is_none(), "motion.next_id must not be shared");
        assert_eq!(v["motion"]["items"]["2"]["kind"]["layers"][0]["props"]["children"][0]["uid"], 40);

        let mut a = v.clone();
        let mut b = v.clone();
        restore_motion_next_id(&mut a, 0, 1);
        restore_motion_next_id(&mut b, 1, 1);
        let na = a["motion"]["next_id"].as_u64().unwrap();
        let nb = b["motion"]["next_id"].as_u64().unwrap();
        assert_eq!(na, 41, "slot 0 starts right above the largest id in use");
        assert_eq!(nb, 41 + ID_SLOT, "each person's new ids start one slot apart");
        // Never moves a counter backwards.
        let mut c = v.clone();
        restore_motion_next_id(&mut c, 0, 500);
        assert_eq!(c["motion"]["next_id"], 500);
        // No Motion project: nothing is added.
        let mut d = json!({"name": "x"});
        restore_motion_next_id(&mut d, 2, 1);
        assert_eq!(d, json!({"name": "x"}));
    }

    #[test]
    fn media_paths_collect_motion_footage() {
        let doc = json!({
            "media": [{"File": {"path": "/cut/a.mov"}}],
            "motion": {"items": {
                "4": {"id": 4, "kind": {"type": "Footage", "path": "/m/clip.mov", "kind": "Video", "has_video": true},
                      "proxy": {"footage": {"path": "/m/clip_proxy.mov", "kind": "Video", "sequence": []}, "enabled": true}},
                "6": {"id": 6, "kind": {"type": "Footage", "path": "/m/seq/f001.png", "kind": "Sequence",
                      "sequence": ["/m/seq/f001.png", "/m/seq/f002.png"]}},
                "7": {"id": 7, "kind": {"type": "Footage", "path": "", "kind": "Still"}},
                "8": {"id": 8, "kind": {"type": "Comp", "layers": [{"id": 9, "props": {"uid": 10, "children": [
                    {"node": "Prop", "uid": 11, "match": "lut", "value": {"t": "Str", "v": "/m/look.cube"}, "ui": {"kind": "File", "filters": ["cube"]}},
                    {"node": "Prop", "uid": 12, "match": "name", "value": {"t": "Str", "v": "not a file"}, "ui": {"kind": "Text"}},
                    {"node": "Prop", "uid": 13, "match": "ocio", "value": {"t": "Str", "v": ""}, "ui": {"kind": "File", "filters": []}}
                ]}}]}}
            }}
        });
        let mut out = BTreeSet::new();
        media_paths(&doc, &mut out);
        let want: BTreeSet<String> =
            ["/cut/a.mov", "/m/clip.mov", "/m/clip_proxy.mov", "/m/seq/f001.png", "/m/seq/f002.png", "/m/look.cube"].into_iter().map(String::from).collect();
        assert_eq!(out, want);
    }

    /// Two people edit the driver stack of one Motion property at the same time: one retunes
    /// the spring, the other stacks a wiggle. Drivers carry ids, so both edits survive, and the
    /// merged document still reads as a project.
    #[test]
    fn motion_drivers_merge_per_driver_between_people() {
        let mut s = Session::default();
        s.execute("file.newSequence", json!({"width": 320, "height": 180, "fps": 30})).unwrap();
        let comp = s.execute("file.newMotionComp", json!({"name": "M", "seconds": 2.0})).unwrap()["comp"].as_u64().unwrap();
        let run = |s: &mut Session, command: &str, params: Value| s.execute("motion.execute", json!({"command": command, "comp": comp, "params": params})).unwrap()["result"].clone();
        let solid = run(&mut s, "layer.newSolid", json!({"name": "S"}))["layer"].as_u64().unwrap();
        let spring = run(&mut s, "prop.addDriver", json!({"layer": solid, "path": "transform/position", "kind": "spring"}))["drivers"][0]["driver"].as_u64().unwrap();
        let shared = |s: &Session| {
            let mut v = serde_json::to_value(&*s.project).unwrap();
            strip_next_ids(&mut v);
            v
        };
        let base = shared(&s);
        run(&mut s, "prop.setDriver", json!({"layer": solid, "path": "transform/position", "driver": spring, "damping": 0.9}));
        let ana = shared(&s);
        s.undo().unwrap();
        // Ben's ids come from his own slot, as `restore_motion_next_id` gives a guest.
        s.motion_edit("Slot", |m| {
            m.next_id += ID_SLOT;
            Ok(())
        })
        .unwrap();
        let wiggle = run(&mut s, "prop.addDriver", json!({"layer": solid, "path": "transform/position", "kind": "wiggle", "amplitude": 9}))["drivers"][0]["driver"].as_u64().unwrap();
        assert!(wiggle >= ID_SLOT && wiggle != spring);
        let ben = shared(&s);

        let mut merged = base.clone();
        patch::apply_all(&mut merged, &patch::diff(&base, &ana));
        patch::apply_all(&mut merged, &patch::diff(&base, &ben));
        fn stacks(v: &Value, out: &mut Vec<Value>) {
            match v {
                Value::Object(o) => {
                    out.extend(o.get("drivers").cloned());
                    o.values().for_each(|c| stacks(c, out));
                }
                Value::Array(a) => a.iter().for_each(|c| stacks(c, out)),
                _ => {}
            }
        }
        let mut found = Vec::new();
        stacks(&merged, &mut found);
        assert_eq!(found.len(), 1, "one property is driven");
        assert_eq!(
            found[0],
            json!([
                {"uid": spring, "kind": "spring", "frequency": 3.0, "damping": 0.9, "amount": 1.0},
                {"uid": wiggle, "kind": "wiggle", "frequency": 2.0, "amplitude": 9.0, "octaves": 1, "seed": 0, "axes": [1.0, 1.0, 1.0]},
            ])
        );
        // Both add the first driver of an undriven property (Scale) at the same time: the
        // `drivers` array is not in the shared document yet, and both still keep theirs.
        let at = json!({"layer": solid, "path": "transform/scale"});
        let with = |kind: &str| {
            let mut p = at.clone();
            p["kind"] = json!(kind);
            p
        };
        let start = shared(&s);
        let pump = run(&mut s, "prop.addDriver", with("pump"))["drivers"][0]["driver"].as_u64().unwrap();
        let ana = shared(&s);
        s.undo().unwrap();
        s.motion_edit("Slot", |m| {
            m.next_id += ID_SLOT;
            Ok(())
        })
        .unwrap();
        let wig = run(&mut s, "prop.addDriver", with("wiggle"))["drivers"][0]["driver"].as_u64().unwrap();
        let ben = shared(&s);
        patch::apply_all(&mut merged, &patch::diff(&start, &ana));
        patch::apply_all(&mut merged, &patch::diff(&start, &ben));
        let mut found = Vec::new();
        stacks(&merged, &mut found);
        let ids = |v: &Value| v.as_array().unwrap().iter().map(|d| d["uid"].as_u64().unwrap()).collect::<BTreeSet<_>>();
        assert!(found.iter().any(|v| ids(v) == BTreeSet::from([pump, wig])), "both first drivers survive: {found:?}");
        // What a guest does with it: ids restored, then read as a project.
        let full = serde_json::to_value(&*s.project).unwrap();
        merged["next_id"] = full["next_id"].clone();
        restore_motion_next_id(&mut merged, 1, 1);
        let p: Project = serde_json::from_value(merged).expect("the merged document is a project");
        assert!(p.motion.is_some());
    }

    #[test]
    fn studio_next_ids_are_stripped_and_slotted_for_photo_vector_and_develop() {
        let mut doc = json!({
            "next_id": 50,
            "photo_docs": {
                "10": {
                    "name": "Thumb",
                    "width": 1280,
                    "height": 720,
                    "rev": 12345,
                    "manifest": {
                        "format_version": 1,
                        "document": {
                            "id": 1,
                            "next_id": 12,
                            "layers": [{"id": 7, "name": "Bg"}, {"id": 11, "name": "Text"}]
                        }
                    }
                }
            },
            "vector_docs": {
                "20": {
                    "name": "Logo",
                    "rev": 67890,
                    "raster_scale": 1.0,
                    "doc": {
                        "version": 2,
                        "next_id": 25,
                        "artboards": [{"id": 1, "name": "Main"}],
                        "layers": [{"id": 20, "kind": {"type": "layer", "children": [{"id": 24}]}}]
                    }
                }
            },
            "light_catalog": {
                "rev": 99999,
                "catalog": {
                    "photos": {"1": {"id": 1}, "15": {"id": 15}},
                    "albums": {"3": {"id": 3}},
                    "stacks": {"2": {"id": 2}},
                    "next_photo": 16,
                    "next_album": 4,
                    "next_stack": 3
                }
            }
        });

        strip_next_ids(&mut doc);
        assert!(doc.get("next_id").is_none());
        assert!(doc["photo_docs"]["10"].get("rev").is_none());
        assert!(doc["photo_docs"]["10"]["manifest"]["document"].get("next_id").is_none());
        assert!(doc["vector_docs"]["20"].get("rev").is_none());
        assert!(doc["vector_docs"]["20"]["doc"].get("next_id").is_none());
        assert!(doc["light_catalog"].get("rev").is_none());
        assert!(doc["light_catalog"]["catalog"].get("next_photo").is_none());
        assert!(doc["light_catalog"]["catalog"].get("next_album").is_none());
        assert!(doc["light_catalog"]["catalog"].get("next_stack").is_none());

        let cur = CurrentStudioIds::default();
        let mut host = doc.clone();
        let mut guest = doc.clone();
        restore_studio_next_ids(&mut host, 0, &cur);
        restore_studio_next_ids(&mut guest, 1, &cur);

        assert_eq!(host["photo_docs"]["10"]["manifest"]["document"]["next_id"], 12);
        assert_eq!(guest["photo_docs"]["10"]["manifest"]["document"]["next_id"], 12 + ID_SLOT);

        assert_eq!(host["vector_docs"]["20"]["doc"]["next_id"], 25);
        assert_eq!(guest["vector_docs"]["20"]["doc"]["next_id"], 25 + ID_SLOT);

        assert_eq!(host["light_catalog"]["catalog"]["next_photo"], 16);
        assert_eq!(guest["light_catalog"]["catalog"]["next_photo"], 16 + ID_SLOT);
        assert_eq!(host["light_catalog"]["catalog"]["next_album"], 4);
        assert_eq!(guest["light_catalog"]["catalog"]["next_album"], 4 + ID_SLOT);
        assert_eq!(host["light_catalog"]["catalog"]["next_stack"], 3);
        assert_eq!(guest["light_catalog"]["catalog"]["next_stack"], 3 + ID_SLOT);

        // Monotonic guard: counters never move backwards below current local values.
        let mut cur_hi = CurrentStudioIds::default();
        cur_hi.photo.insert("10".into(), 900);
        cur_hi.vector.insert("20".into(), 800);
        cur_hi.light_next_photo = 700;
        let mut keep = doc.clone();
        restore_studio_next_ids(&mut keep, 0, &cur_hi);
        assert_eq!(keep["photo_docs"]["10"]["manifest"]["document"]["next_id"], 900);
        assert_eq!(keep["vector_docs"]["20"]["doc"]["next_id"], 800);
        assert_eq!(keep["light_catalog"]["catalog"]["next_photo"], 700);
    }

    #[test]
    fn media_paths_discover_photo_vector_and_develop_assets_and_blobs() {
        let tile_hash = "a".repeat(64);
        let blob_hash = "b".repeat(64);
        let icc_hash = "c".repeat(64);
        let vec_hash = "d".repeat(32);

        let doc = json!({
            "photo_docs": {
                "10": {
                    "name": "Poster",
                    "width": 1000,
                    "height": 1000,
                    "manifest": {
                        "format_version": 1,
                        "document": {
                            "id": 1,
                            "icc_profile": icc_hash,
                            "layers": [
                                {"id": 2, "content": {"kind": "raster", "surface": {"tiles": [{"tx": 0, "ty": 0, "hash": tile_hash}]}}},
                                {"id": 3, "content": {"kind": "smart", "source": {"kind": "linked", "path": "/assets/hero.png"}}},
                                {"id": 4, "content": {"kind": "smart", "source": {"kind": "embedded", "file_name": "seal.png", "blob": blob_hash}}},
                                {"id": 5, "video": {"source": {"File": {"path": "/assets/overlay.mov"}}}}
                            ],
                            "metadata": {"linked_stamps": [{"path": "/assets/hero.png", "size": 12}]}
                        }
                    }
                }
            },
            "vector_docs": {
                "20": {
                    "name": "Brand",
                    "blobs": {
                        "img01": {"mime": "image/png", "hash": vec_hash, "len": 4096}
                    },
                    "doc": {
                        "layers": [
                            {"id": 1, "kind": {"type": "image", "key": "k1", "link": {"path": "/assets/texture.tif"}}},
                            {"id": 2, "kind": {"type": "placeddocument", "key": "k2", "link": {"path": "/assets/spec.pdf"}}},
                            {"id": 3, "kind": {"type": "image", "key": "k3", "link": "/assets/legacy.png"}}
                        ],
                        "svg_scripts": ["/assets/anim.js", "https://cdn.example.com/skip.js"]
                    }
                }
            },
            "light_catalog": {
                "catalog": {
                    "photos": {
                        "1": {
                            "id": 1,
                            "source": {"type": "file", "path": "/raw/IMG_0001.CR3"},
                            "sidecar_read_profile": "Camera Standard"
                        },
                        "2": {
                            "id": 2,
                            "source": {"type": "file", "path": "/raw/IMG_0002.NEF"},
                            "sidecar_path": "/raw/IMG_0002.NEF.xmp"
                        },
                        "3": {
                            "id": 3,
                            "source": {"type": "demo", "scene": 1}
                        }
                    }
                }
            }
        });

        let mut out = BTreeSet::new();
        media_paths(&doc, &mut out);

        let want: BTreeSet<String> = [
            format!("studio-blob:tiles/{tile_hash}.zst"),
            format!("studio-blob:blobs/{blob_hash}.zst"),
            format!("studio-blob:blobs/{icc_hash}.zst"),
            format!("studio-blob:{vec_hash}"),
            "/assets/hero.png".into(),
            "/assets/overlay.mov".into(),
            "/assets/texture.tif".into(),
            "/assets/spec.pdf".into(),
            "/assets/legacy.png".into(),
            "/assets/anim.js".into(),
            "/raw/IMG_0001.CR3".into(),
            "/raw/IMG_0001.xmp".into(),
            "/raw/IMG_0002.NEF".into(),
            "/raw/IMG_0002.NEF.xmp".into(),
        ]
        .into_iter()
        .collect();
        assert_eq!(out, want);

        // Path traversal keys must always be rejected.
        assert!(parse_studio_blob_key("studio-blob:../secret").is_none());
        assert!(parse_studio_blob_key("studio-blob:/abs/path").is_none());
        assert!(parse_studio_blob_key(r"studio-blob:tiles\bad.zst").is_none());
        assert!(parse_studio_blob_key("studio-blob:C:drive").is_none());
        assert_eq!(parse_studio_blob_key("studio-blob:tiles/abcd.zst"), Some("tiles/abcd.zst"));
    }

    #[test]
    fn canonical_studio_revs_match_across_peers_with_different_slots() {
        let wake: Wake = Arc::new(|| {});
        let mut host = Collab::new("Ana", wake.clone());
        let mut guest = Collab::new("Ben", wake);
        host.slot = 0;
        guest.slot = 1;

        let mut p = Project::default();
        let photo_id = cocut_engine::project::ItemId(10);
        let mut penv = cocut_engine::project::PhotoDocEnvelope::blank("Thumb", 1280, 720);
        penv.manifest = json!({"next_id": 5, "layers": [{"id": 1, "name": "Bg"}]});
        penv.touch();
        p.photo_docs.insert(photo_id, Arc::new(penv));

        let shared = host.to_shared(&p);
        let ph = host.from_shared(&shared, &CurrentStudioIds::default()).unwrap();
        let pg = guest.from_shared(&shared, &CurrentStudioIds::default()).unwrap();

        assert_eq!(ph.photo_docs[&photo_id].rev, pg.photo_docs[&photo_id].rev, "equal studio docs must carry identical rev across peers");
        assert_ne!(
            ph.photo_docs[&photo_id].manifest["next_id"],
            pg.photo_docs[&photo_id].manifest["next_id"],
            "each peer gets its own slotted next_id"
        );
    }
}
