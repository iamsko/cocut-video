//! CoCut modular studio runtime: `mod.json` manifests, `mods/` registry, zero-second
//! `mods/custom-fx/` hot-reload, and JSON-line sidecar studio IPC.

#![forbid(unsafe_code)]
#![cfg_attr(
    not(test),
    deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::unimplemented, clippy::todo, clippy::unreachable)
)]

mod base64_util;
pub mod auto_updater;
pub mod custom_fx;
pub mod delta_update;
pub mod file_assoc;
pub mod ipc;
pub mod manifest;
pub mod pack_studio;
pub mod registry;
pub mod sidecar;
pub mod store;

pub use auto_updater::{
    DeltaUpdatePlan, ReleaseChecksumEntry, parse_sha256sums, plan_and_build_delta_update, verify_bytes_against_sums,
};
pub use base64_util::{decode_base64, encode_base64};
pub use custom_fx::{
    CustomFxAsset, CustomFxKind, CustomFxReloadReport, DEFAULT_ANAMORPHIC_GLOW_WGSL, DEFAULT_CYBER_DUOTONE_JSON, write_starter_custom_fx,
};
pub use delta_update::{CHUNK_SIZE_BYTES, ChunkRef, DeltaManifest, DeltaPatch, apply_binary_delta, compute_delta, sha256_hex};
pub use file_assoc::{
    FileAssocBundle, FileAssocSpec, PROJECT_EXTENSION, PROJECT_MIME_TYPE, generate_file_assoc_bundle, generate_linux_desktop_entry,
    generate_linux_mime_xml, generate_windows_registry_script,
};
pub use ipc::{IpcTransport, StudioIpcError, StudioIpcRequest, StudioIpcResponse, command_descriptor_json, filter_command_list_json};
pub use manifest::{CORE_VERSION, ModError, ModKind, ModManifest, ModResult};
pub use pack_studio::{
    CreatorPackBundle, PACK_EXTENSION, PackAssetEntry, PackAssetKind, build_pack_bundle, install_pack_into_dir,
    verify_pack_integrity,
};
pub use registry::{ModEntry, ModRegistry, ModStatus, default_user_mods_dir};
pub use sidecar::{SidecarConfig, SidecarModProcess, SidecarState};
pub use store::{InstalledModState, ModCatalogItem, ModCategory, ModSizeBadge, ModStoreCatalog, STORE_STATE_FILENAME, StoreState};

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use serde_json::json;
    use tempfile::TempDir;

    use super::{
        CORE_VERSION, CustomFxKind, IpcTransport, ModKind, ModManifest, ModRegistry, ModStatus, SidecarConfig, SidecarModProcess, SidecarState,
        StudioIpcError, StudioIpcRequest, StudioIpcResponse, decode_base64, encode_base64, filter_command_list_json, write_starter_custom_fx,
    };

    #[test]
    fn manifest_validation_accepts_compatible_and_rejects_bad_manifests() {
        let ok = ModManifest::studio_default(ModKind::Photo, "CoCut Photo Studio", "0.28.0", vec!["ipc-stdio".into(), "camera-3d".into()]);
        assert!(ok.validate_against(CORE_VERSION).is_ok());

        let mut future = ok.clone();
        future.min_core_version = "99.0.0".into();
        assert!(future.validate_against(CORE_VERSION).is_err());

        for bad_entry in ["../escape.exe", r"C:\Windows\cmd.exe", r"\\server\share\mod.exe", "/bin/sh", "mod.exe:ads", "."] {
            let mut traversal = ok.clone();
            traversal.entry = bad_entry.into();
            assert!(traversal.validate_against(CORE_VERSION).is_err(), "must reject entry `{bad_entry}`");
        }

        let mut bad_id = ok;
        bad_id.id = "bad id/with spaces".into();
        assert!(bad_id.validate_against(CORE_VERSION).is_err());

        let defaults = ModManifest::all_studio_defaults();
        assert_eq!(defaults.len(), 17);
        for m in &defaults {
            assert!(m.validate_against(CORE_VERSION).is_ok());
            let round: ModManifest = serde_json::from_str(&serde_json::to_string(m).unwrap()).unwrap();
            assert_eq!(&round, m);
        }
    }

    #[test]
    fn registry_discovers_installed_sidecars_and_bundled_fallbacks() {
        let exe_mods = TempDir::new().unwrap();
        let user_mods = TempDir::new().unwrap();

        let photo_dir = exe_mods.path().join("photo");
        std::fs::create_dir_all(&photo_dir).unwrap();
        let bin_name = ModKind::Photo.sidecar_binary_name().unwrap();
        let fake_bin = photo_dir.join(bin_name);
        std::fs::write(&fake_bin, b"stub-binary").unwrap();

        let manifest = ModManifest::studio_default(ModKind::Photo, "CoCut Photo Studio", "0.28.0", vec!["ipc-stdio".into()]);
        std::fs::write(photo_dir.join("mod.json"), serde_json::to_string_pretty(&manifest).unwrap()).unwrap();

        let reg = ModRegistry::with_roots(
            vec![exe_mods.path().to_path_buf(), user_mods.path().to_path_buf()],
            [ModKind::Photo, ModKind::Vector, ModKind::Develop],
        );

        assert_eq!(reg.studio_status(ModKind::Photo), ModStatus::InstalledSidecar);
        assert_eq!(reg.sidecar_binary_for(ModKind::Photo), Some(fake_bin));
        assert_eq!(reg.studio_status(ModKind::Vector), ModStatus::BundledInProcess);
        assert_eq!(reg.studio_status(ModKind::Develop), ModStatus::BundledInProcess);
        assert_eq!(reg.studio_status(ModKind::Motion), ModStatus::Unavailable);
        assert!(reg.diagnostics().is_empty());
    }

    #[test]
    fn custom_fx_hot_reload_tracks_add_update_and_remove() {
        let tmp = TempDir::new().unwrap();
        let mut reg = ModRegistry::with_roots(vec![tmp.path().to_path_buf()], []);

        let initial = reg.ensure_starter_custom_fx().unwrap();
        assert_eq!(initial.added.len(), 2);
        assert!(reg.find_custom_fx("anamorphic_glow").is_some_and(|a| a.kind == CustomFxKind::WgslShader && a.warning.is_none()));
        assert!(reg.find_custom_fx("custom.cyber_duotone").is_some_and(|a| a.kind == CustomFxKind::JsonRecipe && a.recipe.is_some()));

        // Second poll with no edits must report zero changes.
        let idle = reg.poll_custom_fx();
        assert!(!idle.has_changes());

        // Modify the JSON recipe (length + mtime change guarantees detection even on coarse filesystems).
        let recipe_path = tmp.path().join("custom-fx").join("cyber_duotone.json");
        std::thread::sleep(Duration::from_millis(15));
        let edited = r#"{ "id": "custom.cyber_duotone", "name": "Cyber Duotone v2", "params": { "contrast": 1.35 } }"#;
        std::fs::write(&recipe_path, edited).unwrap();

        let updated = reg.poll_custom_fx();
        assert_eq!(updated.updated, vec!["custom.cyber_duotone".to_string()]);
        assert_eq!(reg.find_custom_fx("custom.cyber_duotone").unwrap().name, "Cyber Duotone v2");

        // Remove the WGSL file and verify clean unload.
        std::fs::remove_file(tmp.path().join("custom-fx").join("anamorphic_glow.wgsl")).unwrap();
        let removed = reg.poll_custom_fx();
        assert_eq!(removed.removed, vec!["anamorphic_glow".to_string()]);
        assert!(reg.find_custom_fx("anamorphic_glow").is_none());
    }

    #[test]
    fn starter_custom_fx_does_not_overwrite_user_edits() {
        let tmp = TempDir::new().unwrap();
        let fx_dir = tmp.path().join("custom-fx");
        assert_eq!(write_starter_custom_fx(&fx_dir).unwrap(), 2);
        let wgsl = fx_dir.join("anamorphic_glow.wgsl");
        std::fs::write(&wgsl, "// custom user shader\n@fragment fn fs_main() -> vec4<f32> { return vec4<f32>(1.0); }").unwrap();
        assert_eq!(write_starter_custom_fx(&fx_dir).unwrap(), 0);
        assert!(std::fs::read_to_string(&wgsl).unwrap().contains("custom user shader"));
    }

    #[test]
    fn ipc_protocol_round_trips_all_request_and_response_variants() {
        let requests = [
            StudioIpcRequest::Ping,
            StudioIpcRequest::ListCommands { prefix: Some("photo.".into()) },
            StudioIpcRequest::ExecuteCommand {
                command: "photo.camera3d".into(),
                params: json!({"pitch": 12.5, "yaw": -8.0}),
                doc: Some(json!({"layers": []})),
            },
            StudioIpcRequest::RenderRgba {
                doc: Some(json!({"width": 64, "height": 64})),
                max_width: 1280,
                max_height: 720,
                artboard: Some(0),
                scale: Some(1.0),
                photo_id: None,
                comp_id: None,
                tick: None,
            },
            StudioIpcRequest::ExportDoc { format: Some("svg".into()), artboard: Some(0) },
            StudioIpcRequest::ImportDoc { doc: json!({"name": "Imported"}) },
            StudioIpcRequest::TrimCaches,
            StudioIpcRequest::SetLowSpec { enabled: true },
            StudioIpcRequest::Shutdown,
        ];

        for req in &requests {
            let line = req.to_json_line().unwrap();
            assert!(line.ends_with('\n'));
            assert_eq!(line.matches('\n').count(), 1);
            let decoded = StudioIpcRequest::from_json_line(&line).unwrap();
            assert_eq!(&decoded, req);
        }

        let pixels = vec![255u8, 128, 64, 255, 0, 10, 20, 128, 42];
        let b64 = encode_base64(&pixels);
        assert_eq!(decode_base64(&b64).unwrap(), pixels);

        let responses = [
            StudioIpcResponse::Pong { studio: ModKind::Vector, version: "0.28.0".into(), low_spec: true },
            StudioIpcResponse::Commands { count: 1, commands: vec![json!({"id": "vector.shapeBuilder"})] },
            StudioIpcResponse::CommandResult { result: json!({"ok": true}), doc: Some(json!({})), changed: true },
            StudioIpcResponse::RgbaFrame { width: 2, height: 1, rgba_base64: b64 },
            StudioIpcResponse::DocPayload { doc: json!({"id": 1}), text: Some("<svg/>".into()) },
            StudioIpcResponse::Ack { message: "caches trimmed".into() },
            StudioIpcResponse::err("not_found", "unknown command"),
        ];

        for resp in &responses {
            let line = resp.to_json_line().unwrap();
            assert_eq!(StudioIpcResponse::from_json_line(&line).unwrap(), *resp);
        }

        let (count, filtered) = filter_command_list_json(
            json!({"commands": [{"id": "photo.a"}, {"id": "vector.b"}, {"id": "photo.c"}]}),
            Some("photo."),
        );
        assert_eq!(count, 2);
        assert_eq!(filtered.len(), 2);
    }

    #[test]
    fn sidecar_falls_back_automatically_when_binary_missing() {
        let cfg = SidecarConfig {
            kind: ModKind::Develop,
            binary_path: None,
            max_restarts: 2,
            low_spec: true,
            transport: IpcTransport::Stdio,
        };
        let mut proc = SidecarModProcess::new(cfg);
        assert_eq!(proc.state(), SidecarState::FallbackInProcess);
        assert!(proc.should_fallback_in_process());
        let err = proc.request(&StudioIpcRequest::Ping).unwrap_err();
        assert!(matches!(err, StudioIpcError::SidecarUnavailable(ModKind::Develop)));
    }

    #[test]
    fn stress_test_1000_ipc_messages_round_trip_fast() {
        let start = Instant::now();
        let mut total_bytes = 0usize;
        for i in 0..1000u64 {
            let req = StudioIpcRequest::ExecuteCommand {
                command: "edit.beatSyncDetect".into(),
                params: json!({"seq": i, "bpmHint": 124.0, "sensitivity": 0.65}),
                doc: None,
            };
            let wire = req.to_json_line().unwrap();
            total_bytes += wire.len();
            let parsed = StudioIpcRequest::from_json_line(&wire).unwrap();
            assert_eq!(parsed, req);

            let resp = StudioIpcResponse::CommandResult {
                result: json!({"seq": i, "beats": [0.0, 0.5, 1.0, 1.5]}),
                doc: None,
                changed: i % 2 == 0,
            };
            let resp_wire = resp.to_json_line().unwrap();
            total_bytes += resp_wire.len();
            let parsed_resp = StudioIpcResponse::from_json_line(&resp_wire).unwrap();
            assert_eq!(parsed_resp, resp);
        }
        let elapsed = start.elapsed();
        assert!(total_bytes > 100_000);
        // 1,000 full request+response JSON-line round-trips must stay far under 2 seconds even on weak laptops.
        assert!(elapsed < Duration::from_secs(2), "1000 IPC round-trips took {elapsed:?}");
    }
}
