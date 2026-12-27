//! Two editor sessions sharing one project over a real (loopback) connection.

use cocut_collab::{Collab, Role};
use cocut_engine::Session;
use serde_json::json;
use std::sync::Arc;
use std::time::{Duration, Instant};

fn clips(s: &Session) -> usize {
    s.active_sequence().map_or(0, |q| q.all_tracks().map(|t| t.items.len()).sum())
}

fn pump_until(peers: &mut [(&mut Collab, &mut Session)], mut done: impl FnMut(&[(&mut Collab, &mut Session)]) -> bool) {
    let t = Instant::now();
    while t.elapsed() < Duration::from_secs(20) {
        for (c, s) in peers.iter_mut() {
            c.pump(s);
        }
        if done(peers) {
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    panic!("timed out");
}

#[test]
fn edits_flow_both_ways_and_undo_is_per_person() {
    let wake: cocut_collab::net::Wake = Arc::new(|| {});
    let mut hs = Session::default();
    hs.execute("file.openDemoProject", json!({})).expect("demo");
    let mut host = Collab::new("Ana", wake.clone());
    let link = host.host(&mut hs, Some("127.0.0.1")).expect("host").to_string();

    let mut gs = Session::default();
    let mut guest = Collab::new("Ben", wake);
    guest.join(&mut gs, &link).expect("join");
    {
        let mut peers = [(&mut host, &mut hs), (&mut guest, &mut gs)];
        pump_until(&mut peers, |p| p[1].0.role() == Role::Guest);
    }
    let start = clips(&hs);
    assert!(start > 0);
    assert_eq!(clips(&gs), start, "the guest got the project");

    // the guest cuts: the host sees it
    gs.execute("sequence.addEdit", json!({"seconds": 1.5})).expect("cut");
    let after_guest = clips(&gs);
    assert!(after_guest > start);
    {
        let mut peers = [(&mut host, &mut hs), (&mut guest, &mut gs)];
        pump_until(&mut peers, |p| clips(p[0].1) == after_guest);
    }

    // the host cuts elsewhere: both cuts survive on both sides
    hs.execute("sequence.addEdit", json!({"seconds": 4.0})).expect("cut");
    let both = clips(&hs);
    assert!(both > after_guest);
    {
        let mut peers = [(&mut host, &mut hs), (&mut guest, &mut gs)];
        pump_until(&mut peers, |p| clips(p[1].1) == both);
    }

    // the guest undoes its own cut only
    gs.execute("edit.undo", json!({})).expect("undo");
    {
        let mut peers = [(&mut host, &mut hs), (&mut guest, &mut gs)];
        pump_until(&mut peers, |p| clips(p[0].1) == both - (after_guest - start) && clips(p[1].1) == clips(p[0].1));
    }
    assert_eq!(hs.project.items.len(), gs.project.items.len());
}

#[test]
fn a_watcher_cannot_change_the_project() {
    let wake: cocut_collab::net::Wake = Arc::new(|| {});
    let mut hs = Session::default();
    hs.execute("file.openDemoProject", json!({})).expect("demo");
    let mut host = Collab::new("Ana", wake.clone());
    host.guests_edit = false;
    let link = host.host(&mut hs, Some("127.0.0.1")).expect("host").to_string();
    let mut gs = Session::default();
    let mut guest = Collab::new("Ben", wake);
    guest.join(&mut gs, &link).expect("join");
    {
        let mut peers = [(&mut host, &mut hs), (&mut guest, &mut gs)];
        pump_until(&mut peers, |p| p[1].0.role() == Role::Guest);
    }
    let start = clips(&hs);
    assert!(!guest.can_edit());
    gs.execute("sequence.addEdit", json!({"seconds": 1.5})).expect("cut");
    {
        let mut peers = [(&mut host, &mut hs), (&mut guest, &mut gs)];
        pump_until(&mut peers, |p| clips(p[1].1) == start);
    }
    assert_eq!(clips(&hs), start);

    // given editing, the next cut goes through
    host.set_can_edit("Ben", true);
    {
        let mut peers = [(&mut host, &mut hs), (&mut guest, &mut gs)];
        pump_until(&mut peers, |p| p[1].0.can_edit());
    }
    gs.execute("sequence.addEdit", json!({"seconds": 1.5})).expect("cut");
    let mut peers = [(&mut host, &mut hs), (&mut guest, &mut gs)];
    pump_until(&mut peers, |p| clips(p[0].1) > start);
}

/// Goes out to iroh's public network, so it needs the internet: run with `--ignored`.
#[test]
#[ignore = "needs the internet"]
fn an_invite_link_joins_through_the_tunnel() {
    let wake: cocut_collab::net::Wake = Arc::new(|| {});
    let mut hs = Session::default();
    hs.execute("file.openDemoProject", json!({})).expect("demo");
    let mut host = Collab::new("Ana", wake.clone());
    host.host(&mut hs, Some("127.0.0.1")).expect("host");
    let link = host.share_online().expect("online");
    // the host needs a moment to publish itself
    std::thread::sleep(Duration::from_secs(5));
    let mut gs = Session::default();
    let mut guest = Collab::new("Ben", wake);
    guest.join(&mut gs, &link).expect("join");
    let mut peers = [(&mut host, &mut hs), (&mut guest, &mut gs)];
    pump_until(&mut peers, |p| p[1].0.role() == Role::Guest);
}

#[test]
fn invites_require_the_exact_app_version() {
    use cocut_collab::net::{JoinLink, VERSION, VERSION_ERROR};
    let token = "a".repeat(64);
    for path in [format!("p2p/room/{token}"), format!("localhost:47800/{token}")] {
        let link = format!("cocut://v{VERSION}/{path}");
        assert_eq!(JoinLink::parse(&link).expect("same version").to_string(), link);
        for old in [format!("cocut://{path}"), format!("cocut://v0.21.1/{path}")] {
            assert_eq!(JoinLink::parse(&old).err().as_deref(), Some(VERSION_ERROR));
        }
    }
}

#[test]
fn changing_project_stops_sharing_and_unsaved_edits_block_join() {
    let wake: cocut_collab::net::Wake = Arc::new(|| {});
    let mut hs = Session::default();
    let mut host = Collab::new("Host", wake.clone());
    let link = host.host(&mut hs, Some("127.0.0.1")).unwrap().to_string();
    let mut gs = Session::default();
    let mut guest = Collab::new("Guest", wake);
    gs.revision += 1;
    assert!(guest.join(&mut gs, &link).is_err());
    assert_eq!(guest.role(), Role::Solo);
    assert!(gs.is_dirty());
    hs.document_epoch += 1;
    host.pump(&mut hs);
    assert_eq!(host.role(), Role::Solo);
    assert!(host.net().is_none());
    host.host(&mut hs, Some("127.0.0.1")).unwrap();
    hs.path = Some("other.fcproj".into());
    host.pump(&mut hs);
    assert_eq!(host.role(), Role::Solo);
}

#[test]
fn concurrent_photo_layer_edits_merge_and_undo_is_per_person() {
    use cocut_engine::project::{ItemId, PhotoDocEnvelope};

    let wake: cocut_collab::net::Wake = Arc::new(|| {});
    let doc_id = ItemId(10);
    let mut hs = Session::default();
    hs.edit("Init Photo", |p, _| {
        let mut env = PhotoDocEnvelope::blank("Thumbnail", 1280, 720);
        env.manifest = json!({
            "format_version": 1,
            "document": {
                "id": 1,
                "next_id": 5,
                "layers": [
                    {"id": 1, "name": "Background", "opacity": 1.0, "visible": true},
                    {"id": 2, "name": "Subject", "opacity": 1.0, "visible": true}
                ]
            }
        });
        env.touch();
        p.photo_docs.insert(doc_id, Arc::new(env));
        Ok(())
    })
    .unwrap();

    let mut host = Collab::new("Ana", wake.clone());
    let link = host.host(&mut hs, Some("127.0.0.1")).expect("host").to_string();
    let mut gs = Session::default();
    let mut guest = Collab::new("Ben", wake);
    guest.join(&mut gs, &link).expect("join");
    {
        let mut peers = [(&mut host, &mut hs), (&mut guest, &mut gs)];
        pump_until(&mut peers, |p| p[1].0.role() == Role::Guest);
    }

    let guest_next = gs.project.photo_docs[&doc_id].manifest["document"]["next_id"].as_u64().unwrap();
    let host_next = hs.project.photo_docs[&doc_id].manifest["document"]["next_id"].as_u64().unwrap();
    assert!(guest_next > host_next + 1000, "guest photo next_id is in its own slot");

    // Concurrent edits before pumping: Ana edits layer 1, Ben edits layer 2 and adds a new layer.
    hs.edit("Ana Layer 1", |p, _| {
        let env = Arc::make_mut(p.photo_docs.get_mut(&doc_id).unwrap());
        env.manifest["document"]["layers"][0]["opacity"] = json!(0.4);
        env.touch();
        Ok(())
    })
    .unwrap();

    gs.edit("Ben Layer 2 + Accent", |p, _| {
        let env = Arc::make_mut(p.photo_docs.get_mut(&doc_id).unwrap());
        env.manifest["document"]["layers"][1]["opacity"] = json!(0.7);
        env.manifest["document"]["layers"]
            .as_array_mut()
            .unwrap()
            .push(json!({"id": guest_next, "name": "Accent", "opacity": 0.9, "visible": true}));
        env.touch();
        Ok(())
    })
    .unwrap();

    let layers_of = |s: &Session| s.project.photo_docs[&doc_id].manifest["document"]["layers"].as_array().unwrap().clone();
    {
        let mut peers = [(&mut host, &mut hs), (&mut guest, &mut gs)];
        pump_until(&mut peers, |p| {
            let hl = layers_of(p[0].1);
            let gl = layers_of(p[1].1);
            hl.len() == 3 && gl.len() == 3 && hl[0]["opacity"] == json!(0.4) && gl[0]["opacity"] == json!(0.4)
        });
    }
    assert_eq!(layers_of(&hs)[1]["opacity"], json!(0.7));
    assert_eq!(layers_of(&gs)[1]["opacity"], json!(0.7));
    assert_eq!(hs.project.photo_docs[&doc_id].rev, gs.project.photo_docs[&doc_id].rev);

    // Per-person Undo: Ben undoes only his edit; Ana's layer 1 opacity (0.4) stays intact!
    gs.execute("edit.undo", json!({})).expect("guest undo");
    {
        let mut peers = [(&mut host, &mut hs), (&mut guest, &mut gs)];
        pump_until(&mut peers, |p| layers_of(p[0].1).len() == 2 && layers_of(p[1].1).len() == 2);
    }
    assert_eq!(layers_of(&hs)[0]["opacity"], json!(0.4), "Ana's edit survives Ben's undo");
    assert_eq!(layers_of(&gs)[0]["opacity"], json!(0.4), "Ana's edit survives Ben's undo on guest");
    assert_eq!(layers_of(&hs)[1]["opacity"], json!(1.0), "Ben's layer 2 edit reverted");
}

#[test]
fn concurrent_vector_node_edits_merge_and_undo_is_per_person() {
    use cocut_engine::project::{ItemId, VectorDocEnvelope};

    let wake: cocut_collab::net::Wake = Arc::new(|| {});
    let doc_id = ItemId(20);
    let mut hs = Session::default();
    hs.edit("Init Vector", |p, _| {
        let mut env = VectorDocEnvelope::blank("Brand");
        env.doc = json!({
            "version": 2,
            "next_id": 15,
            "artboards": [{"id": 1, "name": "Logo"}],
            "layers": [{
                "id": 10,
                "name": "Art",
                "kind": {
                    "type": "layer",
                    "children": [
                        {"id": 11, "name": "Mark", "opacity": 1.0, "kind": {"type": "path"}},
                        {"id": 12, "name": "Wordmark", "opacity": 1.0, "kind": {"type": "path"}}
                    ]
                }
            }]
        });
        env.touch();
        p.vector_docs.insert(doc_id, Arc::new(env));
        Ok(())
    })
    .unwrap();

    let mut host = Collab::new("Ana", wake.clone());
    let link = host.host(&mut hs, Some("127.0.0.1")).expect("host").to_string();
    let mut gs = Session::default();
    let mut guest = Collab::new("Ben", wake);
    guest.join(&mut gs, &link).expect("join");
    {
        let mut peers = [(&mut host, &mut hs), (&mut guest, &mut gs)];
        pump_until(&mut peers, |p| p[1].0.role() == Role::Guest);
    }

    let guest_next = gs.project.vector_docs[&doc_id].doc["next_id"].as_u64().unwrap();
    let host_next = hs.project.vector_docs[&doc_id].doc["next_id"].as_u64().unwrap();
    assert!(guest_next > host_next + 1000, "guest vector next_id is slotted");

    // Concurrent edits: Ana edits node 11, Ben edits node 12 and adds a new node.
    hs.edit("Ana Edit Mark", |p, _| {
        let env = Arc::make_mut(p.vector_docs.get_mut(&doc_id).unwrap());
        env.doc["layers"][0]["kind"]["children"][0]["name"] = json!("Primary Mark");
        env.doc["layers"][0]["kind"]["children"][0]["opacity"] = json!(0.85);
        env.touch();
        Ok(())
    })
    .unwrap();

    gs.edit("Ben Edit Wordmark + CTA", |p, _| {
        let env = Arc::make_mut(p.vector_docs.get_mut(&doc_id).unwrap());
        env.doc["layers"][0]["kind"]["children"][1]["name"] = json!("Tagline");
        env.doc["layers"][0]["kind"]["children"]
            .as_array_mut()
            .unwrap()
            .push(json!({"id": guest_next, "name": "CTA", "opacity": 1.0, "kind": {"type": "path"}}));
        env.touch();
        Ok(())
    })
    .unwrap();

    let nodes_of = |s: &Session| s.project.vector_docs[&doc_id].doc["layers"][0]["kind"]["children"].as_array().unwrap().clone();
    {
        let mut peers = [(&mut host, &mut hs), (&mut guest, &mut gs)];
        pump_until(&mut peers, |p| {
            let hn = nodes_of(p[0].1);
            let gn = nodes_of(p[1].1);
            hn.len() == 3 && gn.len() == 3 && hn[0]["name"] == json!("Primary Mark") && gn[0]["name"] == json!("Primary Mark")
        });
    }
    assert_eq!(nodes_of(&hs)[1]["name"], json!("Tagline"));
    assert_eq!(nodes_of(&gs)[1]["name"], json!("Tagline"));
    assert_eq!(hs.project.vector_docs[&doc_id].rev, gs.project.vector_docs[&doc_id].rev);

    // Host undoes her own edit: node 11 reverts, Ben's edits survive on both peers.
    hs.execute("edit.undo", json!({})).expect("host undo");
    {
        let mut peers = [(&mut host, &mut hs), (&mut guest, &mut gs)];
        pump_until(&mut peers, |p| nodes_of(p[0].1)[0]["name"] == json!("Mark") && nodes_of(p[1].1)[0]["name"] == json!("Mark"));
    }
    assert_eq!(nodes_of(&hs).len(), 3, "Ben's added node survives Ana's undo");
    assert_eq!(nodes_of(&gs)[1]["name"], json!("Tagline"), "Ben's rename survives Ana's undo");
}

#[test]
fn concurrent_develop_grading_edits_merge_and_undo_is_per_person() {
    use cocut_engine::project::LightCatalogEnvelope;

    let wake: cocut_collab::net::Wake = Arc::new(|| {});
    let mut hs = Session::default();
    hs.edit("Init Develop", |p, _| {
        let mut env = LightCatalogEnvelope::default();
        env.catalog = json!({
            "photos": {
                "1": {
                    "id": 1,
                    "rating": 3,
                    "develop": {
                        "light": {"exposure": 0.0, "contrast": 0.0},
                        "masks": []
                    }
                }
            },
            "albums": {
                "1": {"id": 1, "name": "Selects", "photos": [1]}
            },
            "next_photo": 2,
            "next_album": 2,
            "next_stack": 1
        });
        env.touch();
        p.light_catalog = Some(Arc::new(env));
        Ok(())
    })
    .unwrap();

    let mut host = Collab::new("Ana", wake.clone());
    let link = host.host(&mut hs, Some("127.0.0.1")).expect("host").to_string();
    let mut gs = Session::default();
    let mut guest = Collab::new("Ben", wake);
    guest.join(&mut gs, &link).expect("join");
    {
        let mut peers = [(&mut host, &mut hs), (&mut guest, &mut gs)];
        pump_until(&mut peers, |p| p[1].0.role() == Role::Guest);
    }

    let guest_album = gs.project.light_catalog.as_ref().unwrap().catalog["next_album"].as_u64().unwrap();
    assert!(guest_album > 1000, "guest next_album is slotted");

    // Concurrent Develop edits: Ana grades exposure + adds Sky mask; Ben grades contrast + adds Subject mask + Finals album.
    hs.edit("Ana Exposure + Sky", |p, _| {
        let env = Arc::make_mut(p.light_catalog.as_mut().unwrap());
        env.catalog["photos"]["1"]["develop"]["light"]["exposure"] = json!(0.8);
        env.catalog["photos"]["1"]["develop"]["masks"]
            .as_array_mut()
            .unwrap()
            .push(json!({"id": 10, "name": "Sky", "visible": true}));
        env.touch();
        Ok(())
    })
    .unwrap();

    gs.edit("Ben Contrast + Subject + Album", |p, _| {
        let env = Arc::make_mut(p.light_catalog.as_mut().unwrap());
        env.catalog["photos"]["1"]["develop"]["light"]["contrast"] = json!(22.0);
        env.catalog["photos"]["1"]["develop"]["masks"]
            .as_array_mut()
            .unwrap()
            .push(json!({"id": 20, "name": "Subject", "visible": true}));
        env.catalog["albums"][guest_album.to_string()] = json!({"id": guest_album, "name": "Finals", "photos": [1]});
        env.touch();
        Ok(())
    })
    .unwrap();

    let masks_len = |s: &Session| s.project.light_catalog.as_ref().unwrap().catalog["photos"]["1"]["develop"]["masks"].as_array().unwrap().len();
    {
        let mut peers = [(&mut host, &mut hs), (&mut guest, &mut gs)];
        pump_until(&mut peers, |p| {
            masks_len(p[0].1) == 2
                && masks_len(p[1].1) == 2
                && p[0].1.project.light_catalog.as_ref().unwrap().catalog["photos"]["1"]["develop"]["light"]["contrast"] == json!(22.0)
                && p[1].1.project.light_catalog.as_ref().unwrap().catalog["photos"]["1"]["develop"]["light"]["exposure"] == json!(0.8)
        });
    }
    assert_eq!(hs.project.light_catalog.as_ref().unwrap().catalog["albums"].as_object().unwrap().len(), 2);
    assert_eq!(hs.project.light_catalog.as_ref().unwrap().rev, gs.project.light_catalog.as_ref().unwrap().rev);

    // Guest undoes only his own Develop edit: Ana's exposure (0.8) and Sky mask survive!
    gs.execute("edit.undo", json!({})).expect("guest undo");
    {
        let mut peers = [(&mut host, &mut hs), (&mut guest, &mut gs)];
        pump_until(&mut peers, |p| masks_len(p[0].1) == 1 && masks_len(p[1].1) == 1);
    }
    let hc = &hs.project.light_catalog.as_ref().unwrap().catalog;
    let gc = &gs.project.light_catalog.as_ref().unwrap().catalog;
    assert_eq!(hc["photos"]["1"]["develop"]["light"]["exposure"], json!(0.8));
    assert_eq!(gc["photos"]["1"]["develop"]["light"]["exposure"], json!(0.8));
    assert_eq!(hc["photos"]["1"]["develop"]["light"]["contrast"], json!(0.0));
    assert_eq!(hc["albums"].as_object().unwrap().len(), 1);
}

#[test]
fn studio_blobs_sync_over_encrypted_link_between_peers() {
    use cocut_engine::project::{ItemId, PhotoDocEnvelope, StudioBlob, VectorDocEnvelope};

    let nonce = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
    let pid = std::process::id();
    let root = std::env::temp_dir().join(format!("cocut_collab_studio_blobs_{pid}_{nonce}"));
    let host_studio = root.join("host_studio");
    let guest_studio = root.join("guest_studio");
    std::fs::create_dir_all(host_studio.join("tiles")).unwrap();
    std::fs::create_dir_all(&guest_studio).unwrap();

    // Unique per-run hashes so we never hit a prior session's cache.
    let tile_hash = format!("{:032x}{:032x}", nonce, u128::from(pid));
    let vec_hash = format!("{:032x}", nonce ^ 0x55aa_55aa_u128);
    let tile_bytes = b"zstd-photo-tile-payload-v1";
    let vec_bytes = b"\x89PNG\r\n\x1a\nvector-embedded-blob";
    std::fs::write(host_studio.join("tiles").join(format!("{tile_hash}.zst")), tile_bytes).unwrap();
    std::fs::write(host_studio.join(&vec_hash), vec_bytes).unwrap();

    let wake: cocut_collab::net::Wake = Arc::new(|| {});
    let mut hs = Session::default();
    hs.edit("Add Studio Blobs", |p, _| {
        let mut penv = PhotoDocEnvelope::blank("Paint", 512, 512);
        penv.manifest = json!({
            "format_version": 1,
            "document": {
                "id": 1,
                "layers": [{"id": 1, "content": {"kind": "raster", "surface": {"tiles": [{"tx": 0, "ty": 0, "hash": tile_hash}]}}}]
            }
        });
        penv.touch();
        p.photo_docs.insert(ItemId(10), Arc::new(penv));

        let mut venv = VectorDocEnvelope::blank("Sticker");
        venv.doc = json!({"version": 2, "next_id": 2, "artboards": [{"id": 1}], "layers": []});
        venv.blobs.insert("img1".into(), StudioBlob { mime: "image/png".into(), hash: vec_hash.clone(), len: vec_bytes.len() as u64 });
        venv.touch();
        p.vector_docs.insert(ItemId(20), Arc::new(venv));
        Ok(())
    })
    .unwrap();

    let mut host = Collab::new("Ana", wake.clone());
    host.set_studio_dir(Some(host_studio.clone()));
    let link = host.host(&mut hs, Some("127.0.0.1")).expect("host").to_string();

    let mut gs = Session::default();
    let mut guest = Collab::new("Ben", wake);
    guest.set_studio_dir(Some(guest_studio.clone()));
    guest.join(&mut gs, &link).expect("join");

    let guest_tile = guest_studio.join("tiles").join(format!("{tile_hash}.zst"));
    let guest_vec = guest_studio.join(&vec_hash);
    {
        let mut peers = [(&mut host, &mut hs), (&mut guest, &mut gs)];
        pump_until(&mut peers, |_| guest_tile.is_file() && guest_vec.is_file());
    }

    assert_eq!(std::fs::read(&guest_tile).unwrap(), tile_bytes);
    assert_eq!(std::fs::read(&guest_vec).unwrap(), vec_bytes);
    assert_eq!(guest.studio_blob_local(&format!("tiles/{tile_hash}.zst")), Some(guest_tile));
    assert_eq!(guest.studio_blob_local(&vec_hash), Some(guest_vec));

    host.leave(&mut hs);
    guest.leave(&mut gs);
    let _ = std::fs::remove_dir_all(&root);
}

