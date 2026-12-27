//! Property-level patches between two JSON documents.
//!
//! Objects diff by key. Arrays whose elements are all objects with a unique `id` diff by id (an
//! element moved, edited, added or removed is one small op, and two people editing different clips
//! of one track merge cleanly). Any other value is replaced whole. Applying an op whose target is
//! gone (someone deleted that clip meanwhile) does nothing.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

/// One step of a path into a document.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Seg {
    /// An object member.
    K(String),
    /// The element of an id-keyed array whose `id` serializes to this text.
    Id(String),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Op {
    /// Put `value` at the path (a missing id-keyed element is appended).
    Set(Vec<Seg>, Value),
    Remove(Vec<Seg>),
    /// Reorder the id-keyed array at the path. Elements not named keep their order, after these.
    Order(Vec<Seg>, Vec<String>),
}

fn scalar_id(v: &Value) -> Option<String> {
    match v {
        Value::Number(_) => Some(v.to_string()),
        Value::String(s) if !s.is_empty() => Some(v.to_string()),
        _ => None,
    }
}

fn id_of(v: &Value) -> Option<String> {
    let obj = v.as_object()?;
    obj.get("id").and_then(scalar_id).or_else(|| obj.get("uid").and_then(scalar_id))
}

/// The ids of `a` when it is an id-keyed array (every element an object with a distinct id).
fn keyed(a: &[Value]) -> Option<Vec<String>> {
    if a.is_empty() {
        return None;
    }
    let ids: Option<Vec<String>> = a.iter().map(id_of).collect();
    let ids = ids?;
    let mut sorted = ids.clone();
    sorted.sort();
    sorted.dedup();
    (sorted.len() == ids.len()).then_some(ids)
}

/// The ops that turn `old` into `new`.
pub fn diff(old: &Value, new: &Value) -> Vec<Op> {
    let mut ops = Vec::new();
    let mut path = Vec::new();
    diff_at(old, new, &mut path, &mut ops);
    ops
}

fn diff_at(old: &Value, new: &Value, path: &mut Vec<Seg>, ops: &mut Vec<Op>) {
    if old == new {
        return;
    }
    match (old, new) {
        (Value::Object(a), Value::Object(b)) => {
            for (k, nv) in b {
                path.push(Seg::K(k.clone()));
                match a.get(k) {
                    Some(ov) => diff_at(ov, nv, path, ops),
                    // An id-keyed array that is left out of the document while empty (a
                    // property's drivers): its first elements are added one by one, so two
                    // people who each add the first one both keep theirs.
                    None if nv.as_array().is_some_and(|x| keyed(x).is_some()) => diff_at(&Value::Array(vec![]), nv, path, ops),
                    None => ops.push(Op::Set(path.clone(), nv.clone())),
                }
                path.pop();
            }
            for (k, ov) in a.iter().filter(|(k, _)| !b.contains_key(*k)) {
                path.push(Seg::K(k.clone()));
                match ov.as_array().filter(|x| keyed(x).is_some()) {
                    // The same array emptied again: its elements leave one by one, and one that
                    // someone else adds meanwhile stays. The empty array is dropped by the next
                    // document that leaves it out.
                    Some(_) => diff_at(ov, &Value::Array(vec![]), path, ops),
                    None => ops.push(Op::Remove(path.clone())),
                }
                path.pop();
            }
        }
        (Value::Array(a), Value::Array(b)) => {
            let (ka, kb) = (keyed(a), keyed(b));
            // an empty side takes the other side's keying, so adding the first clip is still keyed
            let keys = match (ka, kb) {
                (Some(x), Some(y)) => Some((x, y)),
                (Some(x), None) if b.is_empty() => Some((x, vec![])),
                (None, Some(y)) if a.is_empty() => Some((vec![], y)),
                _ => None,
            };
            let Some((ia, ib)) = keys else {
                ops.push(Op::Set(path.clone(), new.clone()));
                return;
            };
            for (id, ov) in ia.iter().zip(a) {
                if !ib.contains(id) {
                    path.push(Seg::Id(id.clone()));
                    ops.push(Op::Remove(path.clone()));
                    path.pop();
                    let _ = ov;
                }
            }
            for (id, nv) in ib.iter().zip(b) {
                path.push(Seg::Id(id.clone()));
                match ia.iter().position(|x| x == id) {
                    Some(i) => diff_at(&a[i], nv, path, ops),
                    None => ops.push(Op::Set(path.clone(), nv.clone())),
                }
                path.pop();
            }
            let kept: Vec<&String> = ia.iter().filter(|id| ib.contains(id)).collect();
            let added = ib.iter().any(|id| !ia.contains(id));
            let same_order = ib.iter().filter(|id| ia.contains(id)).eq(kept.iter().copied());
            if !same_order || added {
                ops.push(Op::Order(path.clone(), ib.clone()));
            }
        }
        (Value::Null, Value::Array(b)) if keyed(b).is_some() => diff_at(&Value::Array(vec![]), new, path, ops),
        _ => ops.push(Op::Set(path.clone(), new.clone())),
    }
}

/// Where `seg` points inside `v`, if it exists.
fn child_mut<'a>(v: &'a mut Value, seg: &Seg) -> Option<&'a mut Value> {
    match (v, seg) {
        (Value::Object(m), Seg::K(k)) => m.get_mut(k),
        (Value::Array(a), Seg::Id(id)) => a.iter_mut().find(|e| id_of(e).as_deref() == Some(id.as_str())),
        _ => None,
    }
}

fn parent_mut<'a>(doc: &'a mut Value, path: &[Seg]) -> Option<&'a mut Value> {
    let mut cur = doc;
    for seg in path {
        cur = child_mut(cur, seg)?;
    }
    Some(cur)
}

/// Apply `op` to `doc`. Returns false when its target no longer exists (the op is dropped).
pub fn apply(doc: &mut Value, op: &Op) -> bool {
    match op {
        Op::Set(path, value) => {
            let Some((last, parent)) = path.split_last() else {
                *doc = value.clone();
                return true;
            };
            if parent_mut(doc, parent).is_none() {
                // An element for an id-keyed array that its owner leaves out while empty: the
                // array is made here. Anything else that is missing was deleted; the op is dropped.
                let (Seg::Id(_), Some((Seg::K(k), owner))) = (last, parent.split_last()) else { return false };
                let Some(Value::Object(m)) = parent_mut(doc, owner) else { return false };
                if m.contains_key(k) {
                    return false;
                }
                m.insert(k.clone(), Value::Array(vec![]));
            }
            let Some(p) = parent_mut(doc, parent) else { return false };
            match (p, last) {
                (Value::Object(m), Seg::K(k)) => {
                    m.insert(k.clone(), value.clone());
                    true
                }
                (Value::Array(a), Seg::Id(id)) => {
                    match a.iter_mut().find(|e| id_of(e).as_deref() == Some(id.as_str())) {
                        Some(e) => *e = value.clone(),
                        None => a.push(value.clone()),
                    }
                    true
                }
                (p @ Value::Null, Seg::K(k)) => {
                    let mut m = Map::new();
                    m.insert(k.clone(), value.clone());
                    *p = Value::Object(m);
                    true
                }
                (p @ Value::Null, Seg::Id(_)) => {
                    *p = Value::Array(vec![value.clone()]);
                    true
                }
                _ => false,
            }
        }
        Op::Remove(path) => {
            let Some((last, parent)) = path.split_last() else { return false };
            let Some(p) = parent_mut(doc, parent) else { return false };
            match (p, last) {
                (Value::Object(m), Seg::K(k)) => m.remove(k).is_some(),
                (Value::Array(a), Seg::Id(id)) => {
                    let n = a.len();
                    a.retain(|e| id_of(e).as_deref() != Some(id.as_str()));
                    a.len() != n
                }
                _ => false,
            }
        }
        Op::Order(path, ids) => {
            let Some(Value::Array(a)) = parent_mut(doc, path) else { return false };
            let mut rest = std::mem::take(a);
            let mut out = Vec::with_capacity(rest.len());
            for id in ids {
                if let Some(i) = rest.iter().position(|e| id_of(e).as_deref() == Some(id.as_str())) {
                    out.push(rest.remove(i));
                }
            }
            out.extend(rest);
            *a = out;
            true
        }
    }
}

pub fn apply_all(doc: &mut Value, ops: &[Op]) {
    for op in ops {
        apply(doc, op);
    }
}

/// Replace every string equal to a key of `map` with its value (media paths between machines).
pub fn map_strings(v: &mut Value, map: &dyn Fn(&str) -> Option<String>) {
    match v {
        Value::String(s) => {
            if let Some(n) = map(s) {
                *s = n;
            }
        }
        Value::Array(a) => a.iter_mut().for_each(|e| map_strings(e, map)),
        Value::Object(m) => m.values_mut().for_each(|e| map_strings(e, map)),
        _ => {}
    }
}

/// `map_strings` over the values an op carries (paths in ops never hold media paths).
pub fn map_op_strings(op: &mut Op, map: &dyn Fn(&str) -> Option<String>) {
    if let Op::Set(_, v) = op {
        map_strings(v, map);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn roundtrip(a: Value, b: Value) {
        let ops = diff(&a, &b);
        let mut c = a.clone();
        apply_all(&mut c, &ops);
        assert_eq!(c, b, "ops {ops:?}");
    }

    #[test]
    fn diffs_reproduce_the_new_document() {
        roundtrip(json!({"a": 1, "b": {"c": [1, 2]}}), json!({"a": 2, "b": {"c": [2]}, "d": null}));
        let t1 = json!({"items": [{"id": 1, "s": 0}, {"id": 2, "s": 5}]});
        roundtrip(t1.clone(), json!({"items": [{"id": 2, "s": 5}, {"id": 1, "s": 9}]}));
        roundtrip(t1.clone(), json!({"items": [{"id": 1, "s": 0}, {"id": 3, "s": 1}, {"id": 2, "s": 5}]}));
        roundtrip(t1.clone(), json!({"items": []}));
        roundtrip(json!({"items": []}), t1);
    }

    #[test]
    fn edits_to_different_clips_merge() {
        let base = json!({"items": [{"id": 1, "s": 0}, {"id": 2, "s": 5}]});
        let ana = json!({"items": [{"id": 1, "s": 3}, {"id": 2, "s": 5}]});
        let ben = json!({"items": [{"id": 1, "s": 0}, {"id": 2, "s": 5}, {"id": 7, "s": 10}]});
        let mut doc = base.clone();
        apply_all(&mut doc, &diff(&base, &ana));
        apply_all(&mut doc, &diff(&base, &ben));
        assert_eq!(doc, json!({"items": [{"id": 1, "s": 3}, {"id": 2, "s": 5}, {"id": 7, "s": 10}]}));
    }

    #[test]
    fn an_edit_to_a_deleted_clip_is_dropped() {
        let base = json!({"items": [{"id": 1, "s": 0}, {"id": 2, "s": 5}]});
        let ana = json!({"items": [{"id": 2, "s": 5}]});
        let ben = json!({"items": [{"id": 1, "s": 8}, {"id": 2, "s": 5}]});
        let mut doc = base.clone();
        apply_all(&mut doc, &diff(&base, &ana));
        apply_all(&mut doc, &diff(&base, &ben));
        assert_eq!(doc, ana);
    }

    #[test]
    fn uid_keyed_arrays_merge_per_property() {
        let base = json!({"children": [{"uid": 1, "v": 0}, {"uid": 2, "v": 5}]});
        let ana = json!({"children": [{"uid": 1, "v": 3}, {"uid": 2, "v": 5}]});
        let ben = json!({"children": [{"uid": 1, "v": 0}, {"uid": 2, "v": 5}, {"uid": 7, "v": 10}]});
        let mut doc = base.clone();
        apply_all(&mut doc, &diff(&base, &ana));
        apply_all(&mut doc, &diff(&base, &ben));
        assert_eq!(doc, json!({"children": [{"uid": 1, "v": 3}, {"uid": 2, "v": 5}, {"uid": 7, "v": 10}]}));
        // `id` wins over `uid` when an object has both.
        assert_eq!(id_of(&json!({"id": 4, "uid": 9})), Some("4".into()));
    }

    /// An id-keyed array that a document leaves out while it is empty (a Motion property's
    /// `drivers`) still merges per element when it first appears and when it empties.
    #[test]
    fn omitted_keyed_arrays_merge_their_first_and_last_elements() {
        let base = json!({"props": [{"uid": 1, "v": 0}]});
        let ana = json!({"props": [{"uid": 1, "v": 0, "drivers": [{"uid": 10, "kind": "spring"}]}]});
        let ben = json!({"props": [{"uid": 1, "v": 0, "drivers": [{"uid": 20, "kind": "wiggle"}]}]});
        roundtrip(base.clone(), ana.clone());
        let mut doc = base.clone();
        apply_all(&mut doc, &diff(&base, &ana));
        apply_all(&mut doc, &diff(&base, &ben));
        // Both are there; the one whose edit arrives last names its own order, so it leads.
        assert_eq!(doc, json!({"props": [{"uid": 1, "v": 0, "drivers": [{"uid": 20, "kind": "wiggle"}, {"uid": 10, "kind": "spring"}]}]}));
        // Ana removes her driver (the array leaves her document) while Ben retunes his.
        let both = doc.clone();
        let ana = json!({"props": [{"uid": 1, "v": 0, "drivers": [{"uid": 20, "kind": "wiggle"}]}]});
        let ben = json!({"props": [{"uid": 1, "v": 0, "drivers": [{"uid": 20, "kind": "wiggle", "amplitude": 5}, {"uid": 10, "kind": "spring"}]}]});
        apply_all(&mut doc, &diff(&both, &ana));
        apply_all(&mut doc, &diff(&both, &ben));
        assert_eq!(doc, json!({"props": [{"uid": 1, "v": 0, "drivers": [{"uid": 20, "kind": "wiggle", "amplitude": 5}]}]}));
        // The last driver goes while someone else adds one: the new one stays.
        let one = doc.clone();
        let ana = json!({"props": [{"uid": 1, "v": 0}]});
        let ben = json!({"props": [{"uid": 1, "v": 0, "drivers": [{"uid": 20, "kind": "wiggle", "amplitude": 5}, {"uid": 30, "kind": "orbit"}]}]});
        apply_all(&mut doc, &diff(&one, &ana));
        apply_all(&mut doc, &diff(&one, &ben));
        assert_eq!(doc["props"][0]["drivers"], json!([{"uid": 30, "kind": "orbit"}]));
        // Alone, emptying leaves an empty array, which reads the same as none.
        let mut alone = one.clone();
        apply_all(&mut alone, &diff(&one, &ana));
        assert_eq!(alone, json!({"props": [{"uid": 1, "v": 0, "drivers": []}]}));
        // An element for an array whose owner was deleted is still dropped.
        let mut gone = json!({"props": []});
        apply_all(&mut gone, &diff(&base, &json!({"props": [{"uid": 1, "v": 0, "drivers": [{"uid": 10}]}]})));
        assert_eq!(gone, json!({"props": []}));
        // A plain array or value that appears or goes is still set and removed whole.
        roundtrip(json!({"a": 1}), json!({"a": 1, "list": [1, 2], "x": {"y": 1}}));
        roundtrip(json!({"a": 1, "list": [1, 2], "x": {"y": 1}}), json!({"a": 1}));
    }

    #[test]
    fn null_id_falls_back_to_uid_and_string_ids_key_arrays() {
        assert_eq!(id_of(&json!({"id": null, "uid": 5})), Some("5".into()));
        assert_eq!(id_of(&json!({"id": "", "uid": 7})), Some("7".into()));
        assert_eq!(id_of(&json!({"id": "pat-1"})), Some("\"pat-1\"".into()));
        // Number 1 and string "1" never collide.
        assert_ne!(id_of(&json!({"id": 1})), id_of(&json!({"id": "1"})));

        let base = json!({"patterns": [{"id": "pat-a", "name": "Dots"}, {"id": "pat-b", "name": "Grid"}]});
        let ana = json!({"patterns": [{"id": "pat-a", "name": "Fine Dots"}, {"id": "pat-b", "name": "Grid"}]});
        let ben = json!({"patterns": [{"id": "pat-a", "name": "Dots"}, {"id": "pat-b", "name": "Grid"}, {"id": "pat-c", "name": "Stripes"}]});
        let mut doc = base.clone();
        apply_all(&mut doc, &diff(&base, &ana));
        apply_all(&mut doc, &diff(&base, &ben));
        assert_eq!(
            doc,
            json!({"patterns": [{"id": "pat-a", "name": "Fine Dots"}, {"id": "pat-b", "name": "Grid"}, {"id": "pat-c", "name": "Stripes"}]})
        );
    }

    #[test]
    fn photo_layers_and_group_children_merge_by_id() {
        let base = json!({
            "layers": [
                {"id": 1, "name": "Background", "visible": true, "opacity": 1.0, "content": {"kind": "raster"}},
                {"id": 2, "name": "Hero Group", "visible": true, "opacity": 1.0, "content": {
                    "kind": "group",
                    "expanded": true,
                    "children": [
                        {"id": 3, "name": "Subject", "opacity": 1.0, "visible": true},
                        {"id": 4, "name": "Shadow", "opacity": 0.5, "visible": true}
                    ]
                }}
            ]
        });
        // Ana tweaks Subject opacity and Background visibility.
        let ana = json!({
            "layers": [
                {"id": 1, "name": "Background", "visible": false, "opacity": 1.0, "content": {"kind": "raster"}},
                {"id": 2, "name": "Hero Group", "visible": true, "opacity": 1.0, "content": {
                    "kind": "group",
                    "expanded": true,
                    "children": [
                        {"id": 3, "name": "Subject", "opacity": 0.75, "visible": true},
                        {"id": 4, "name": "Shadow", "opacity": 0.5, "visible": true}
                    ]
                }}
            ]
        });
        // Ben renames Shadow, toggles Subject visibility, and adds a top-level Title layer.
        let ben = json!({
            "layers": [
                {"id": 1, "name": "Background", "visible": true, "opacity": 1.0, "content": {"kind": "raster"}},
                {"id": 2, "name": "Hero Group", "visible": true, "opacity": 1.0, "content": {
                    "kind": "group",
                    "expanded": true,
                    "children": [
                        {"id": 3, "name": "Subject", "opacity": 1.0, "visible": false},
                        {"id": 4, "name": "Soft Shadow", "opacity": 0.5, "visible": true}
                    ]
                }},
                {"id": 1048581, "name": "Title", "visible": true, "opacity": 1.0, "content": {"kind": "text", "text": "Hello"}}
            ]
        });
        let mut doc = base.clone();
        apply_all(&mut doc, &diff(&base, &ana));
        apply_all(&mut doc, &diff(&base, &ben));
        assert_eq!(doc["layers"].as_array().unwrap().len(), 3);
        assert_eq!(doc["layers"][0]["visible"], json!(false));
        assert_eq!(doc["layers"][1]["content"]["children"][0]["opacity"], json!(0.75));
        assert_eq!(doc["layers"][1]["content"]["children"][0]["visible"], json!(false));
        assert_eq!(doc["layers"][1]["content"]["children"][1]["name"], json!("Soft Shadow"));
        assert_eq!(doc["layers"][2]["id"], json!(1048581));
    }

    #[test]
    fn vector_artboards_layers_and_nodes_merge_by_id() {
        let base = json!({
            "artboards": [
                {"id": 1, "name": "Desktop", "rect": {"x0": 0.0, "y0": 0.0, "x1": 1440.0, "y1": 900.0}}
            ],
            "layers": [
                {"id": 10, "name": "Layer 1", "kind": {"type": "layer", "children": [
                    {"id": 11, "name": "Logo", "opacity": 1.0, "kind": {"type": "path"}},
                    {"id": 12, "name": "Badge", "opacity": 1.0, "kind": {"type": "path"}}
                ]}}
            ]
        });
        // Ana renames artboard 1 and edits node 11 opacity.
        let ana = json!({
            "artboards": [
                {"id": 1, "name": "Web Hero", "rect": {"x0": 0.0, "y0": 0.0, "x1": 1440.0, "y1": 900.0}}
            ],
            "layers": [
                {"id": 10, "name": "Layer 1", "kind": {"type": "layer", "children": [
                    {"id": 11, "name": "Logo", "opacity": 0.8, "kind": {"type": "path"}},
                    {"id": 12, "name": "Badge", "opacity": 1.0, "kind": {"type": "path"}}
                ]}}
            ]
        });
        // Ben adds artboard 2 and adds node 1048589 inside layer 10.
        let ben = json!({
            "artboards": [
                {"id": 1, "name": "Desktop", "rect": {"x0": 0.0, "y0": 0.0, "x1": 1440.0, "y1": 900.0}},
                {"id": 2, "name": "Mobile", "rect": {"x0": 1460.0, "y0": 0.0, "x1": 1850.0, "y1": 844.0}}
            ],
            "layers": [
                {"id": 10, "name": "Layer 1", "kind": {"type": "layer", "children": [
                    {"id": 11, "name": "Logo", "opacity": 1.0, "kind": {"type": "path"}},
                    {"id": 12, "name": "Badge", "opacity": 1.0, "kind": {"type": "path"}},
                    {"id": 1048589, "name": "CTA", "opacity": 1.0, "kind": {"type": "path"}}
                ]}}
            ]
        });
        let mut doc = base.clone();
        apply_all(&mut doc, &diff(&base, &ana));
        apply_all(&mut doc, &diff(&base, &ben));
        assert_eq!(doc["artboards"].as_array().unwrap().len(), 2);
        assert_eq!(doc["artboards"][0]["name"], json!("Web Hero"));
        assert_eq!(doc["artboards"][1]["name"], json!("Mobile"));
        let children = doc["layers"][0]["kind"]["children"].as_array().unwrap();
        assert_eq!(children.len(), 3);
        assert_eq!(children[0]["opacity"], json!(0.8));
        assert_eq!(children[2]["id"], json!(1048589));
    }

    #[test]
    fn develop_photos_masks_and_albums_merge_by_id() {
        let base = json!({
            "photos": {
                "1": {
                    "id": 1,
                    "rating": 3,
                    "develop": {"light": {"exposure": 0.0, "contrast": 0.0}, "masks": null}
                }
            },
            "albums": [
                {"id": 1, "name": "Selects", "photos": [1]}
            ]
        });
        // Ana adjusts exposure and adds mask 10 on photo 1.
        let ana = json!({
            "photos": {
                "1": {
                    "id": 1,
                    "rating": 3,
                    "develop": {
                        "light": {"exposure": 0.65, "contrast": 0.0},
                        "masks": [{"id": 10, "name": "Sky", "visible": true, "adjust": {"exposure": -0.5}}]
                    }
                }
            },
            "albums": [
                {"id": 1, "name": "Selects", "photos": [1]}
            ]
        });
        // Ben adjusts contrast, adds mask 20 on photo 1, and adds album 1048578.
        let ben = json!({
            "photos": {
                "1": {
                    "id": 1,
                    "rating": 5,
                    "develop": {
                        "light": {"exposure": 0.0, "contrast": 18.0},
                        "masks": [{"id": 20, "name": "Subject", "visible": true, "adjust": {"clarity": 12.0}}]
                    }
                }
            },
            "albums": [
                {"id": 1, "name": "Selects", "photos": [1]},
                {"id": 1048578, "name": "Finals", "photos": [1]}
            ]
        });
        let mut doc = base.clone();
        apply_all(&mut doc, &diff(&base, &ana));
        apply_all(&mut doc, &diff(&base, &ben));
        assert_eq!(doc["photos"]["1"]["rating"], json!(5));
        assert_eq!(doc["photos"]["1"]["develop"]["light"]["exposure"], json!(0.65));
        assert_eq!(doc["photos"]["1"]["develop"]["light"]["contrast"], json!(18.0));
        let mask_ids: Vec<u64> = doc["photos"]["1"]["develop"]["masks"]
            .as_array()
            .unwrap()
            .iter()
            .map(|m| m["id"].as_u64().unwrap())
            .collect();
        assert!(mask_ids.contains(&10) && mask_ids.contains(&20), "both masks survive: {mask_ids:?}");
        assert_eq!(doc["albums"].as_array().unwrap().len(), 2);
    }
}
