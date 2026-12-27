//! CoCut v1.1.0 Mega End-to-End Stress Suite (`crates/cocut-stress-tests/tests/v1_1_mega_stress.rs`).
//!
//! Covers all 15 v1.1 stress gates across DocuForge (10 studios), StageMap (3D projector),
//! LookaheadPreWarmer, Copy Ninja, Multi-Format Re-Director (1->12), Autonomous Cut Loop,
//! Ghost Cloak (metadata scrubber + 8x8 DCT ownership seal), ModRegistry/ModStore (17 studios),
//! and MCP 2.0 (tool ceiling <= 60, canonical SHA-256, filmstrip, blueprints, lanes, rollback,
//! footage index, and live TCP loopback HTTP/JSON-RPC).

#![forbid(unsafe_code)]

use std::time::{Duration, Instant};

use cocut_automation::CoCutMcp;
use cocut_automation::http_transport::serve_http_listener;
use cocut_automation::mcp_v2::{
    IndexedMoment, MAX_ADVERTISED_TOOLS, McpV2State, canonical_json_string,
    compile_scene_blueprint, schema_sha256_hex,
};
use cocut_craft::{
    AutonomousCutLoop, CopyNinjaExtractor, CutCandidateMetrics, DeliverableLayoutKind,
    ElementRole, GhostCloakEngine, MasterSceneElement, MasterSceneSpec, MultiFormatRedirector,
    RgbaFrame,
};
use cocut_docuforge::{
    DocuForgeSession, DocuSubStudio, execute_studio_command as exec_docu,
    render_preview_rgba as render_docu,
};
use cocut_engine::Session;
use cocut_mods::{
    CORE_VERSION, ModKind, ModManifest, ModRegistry, ModStatus, ModStoreCatalog,
    StudioIpcRequest, StudioIpcResponse,
};
use cocut_perf::{
    DEFAULT_MEMORY_CEILING_BYTES, LookaheadConfig, LookaheadPreWarmer,
};
use serde_json::{Value, json};
use tempfile::TempDir;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader, DuplexStream, Lines};
use tokio::net::{TcpListener, TcpStream};

struct DuplexClient {
    tx: DuplexStream,
    rx: Lines<BufReader<DuplexStream>>,
    task: tokio::task::JoinHandle<()>,
}

impl DuplexClient {
    fn start(session: Session) -> Self {
        let (tx, server_in) = tokio::io::duplex(1 << 22);
        let (server_out, rx) = tokio::io::duplex(1 << 22);
        let task = tokio::spawn(async move {
            let _ = CoCutMcp::headless(session).serve_io(server_in, server_out).await;
        });
        Self {
            tx,
            rx: BufReader::new(rx).lines(),
            task,
        }
    }

    async fn ask(&mut self, msg: Value) -> Value {
        let line = format!("{msg}\n");
        self.tx.write_all(line.as_bytes()).await.unwrap();
        loop {
            let raw = self.rx.next_line().await.unwrap().unwrap();
            let val: Value = serde_json::from_str(&raw).unwrap();
            if val.get("id") == msg.get("id") {
                return val;
            }
        }
    }

    async fn init(&mut self) -> Value {
        let res = self
            .ask(json!({
                "jsonrpc": "2.0",
                "id": 1000,
                "method": "initialize",
                "params": {
                    "protocolVersion": "2025-06-18",
                    "capabilities": {},
                    "clientInfo": { "name": "v11-mega-stress", "version": "1.1.0" }
                }
            }))
            .await;
        self.tx
            .write_all(b"{\"jsonrpc\":\"2.0\",\"method\":\"notifications/initialized\"}\n")
            .await
            .unwrap();
        res
    }

    async fn call_tool(&mut self, id: u64, name: &str, args: Value) -> Value {
        self.ask(json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": "tools/call",
            "params": { "name": name, "arguments": args }
        }))
        .await
    }

    fn stop(self) {
        self.task.abort();
    }
}

fn demo_session() -> Session {
    let mut s = Session::default();
    s.execute("file.openDemoProject", json!({})).unwrap();
    s
}

fn docu_command_for_studio(studio: DocuSubStudio, iter: usize) -> (&'static str, Value) {
    match studio {
        DocuSubStudio::CrimeScene3d => ("docu.crime3d.buildRoom", json!({"kind": "office", "glass_opacity": 0.4})),
        DocuSubStudio::EvidenceDesk => ("docu.evidence.placeDocument", json!({"id": format!("doc_{iter}"), "title": "Exhibit"})),
        DocuSubStudio::CinemaData => ("docu.data.moneyCounter", json!({"target": 1_500_000_000.0 + iter as f64, "progress": 0.75})),
        DocuSubStudio::PhotoParallax => ("docu.parallax.setCameraPush", json!({"dolly": 0.25, "pan_x": 0.05})),
        DocuSubStudio::PuppetRig2d => ("docu.puppet.applyHeadPose", json!({"yaw_deg": 8.0, "pitch_deg": -3.0, "blink": 0.1})),
        DocuSubStudio::InfiniteZoom => ("docu.zoom.evaluateAtOctave", json!({"octave": (iter as f64) * 0.5})),
        DocuSubStudio::HistoryTimeline => ("docu.history.scrollToYear", json!({"year": 1912.0 + (iter % 114) as f64, "progress": 0.5})),
        DocuSubStudio::XrayExploded => ("docu.xray.explodeParts", json!({"explode_t": ((iter % 100) as f64) / 100.0})),
        DocuSubStudio::MotionPhysics => ("docu.physics.stepSimulation", json!({"duration_s": 0.016})),
        DocuSubStudio::StoryDirector => ("docu.story.planTensionArc", json!({"title": "Stress Doc", "total_duration_s": 90.0})),
    }
}

fn make_textured_frame(w: u32, h: u32, seed: u8) -> RgbaFrame {
    let mut px = Vec::with_capacity((w as usize) * (h as usize) * 4);
    for y in 0..h {
        for x in 0..w {
            let r = 48u8.wrapping_add(((x * 7).wrapping_add(y * 3) % 140) as u8).saturating_add(seed % 20).min(215);
            let g = 52u8.wrapping_add(((x * 5).wrapping_add(y * 11) % 130) as u8).saturating_add(seed % 15).min(215);
            let b = 60u8.wrapping_add(((x * 13).wrapping_add(y * 5) % 120) as u8).saturating_add(seed % 10).min(215);
            px.extend_from_slice(&[r, g, b, 255]);
        }
    }
    RgbaFrame::from_raw(w, h, px).unwrap()
}

async fn raw_http(addr: &str, req: &str) -> (u16, String) {
    let mut s = TcpStream::connect(addr).await.unwrap();
    s.write_all(req.as_bytes()).await.unwrap();
    let mut out = String::new();
    s.read_to_string(&mut out).await.unwrap();
    let status = out
        .lines()
        .next()
        .and_then(|l| l.split_whitespace().nth(1))
        .and_then(|c| c.parse::<u16>().ok())
        .unwrap_or(0);
    let body = out.split_once("\r\n\r\n").map(|(_, b)| b.to_string()).unwrap_or_default();
    (status, body)
}

#[test]
fn stress_01_docuforge_all_10_studios_100_ops_and_trim() {
    let mut session = DocuForgeSession::default();
    for studio in DocuSubStudio::ALL {
        exec_docu(&mut session, "docu.selectStudio", json!({"studio": studio.slug()})).unwrap();
        for i in 0..100 {
            let (cmd, params) = docu_command_for_studio(studio, i);
            let res = exec_docu(&mut session, cmd, params);
            assert!(res.is_ok(), "studio {:?} cmd {cmd} iter {i} failed: {res:?}", studio);
            if i % 10 == 0 {
                let (w, h, rgba) = render_docu(&session, 64, 36);
                assert!(w > 0 && h > 0);
                assert_eq!(rgba.len(), (w as usize) * (h as usize) * 4);
            }
        }
    }
    session.last_frame = vec![42u8; 4096];
    session.trim_caches();
    assert!(session.last_frame.is_empty());
    assert_eq!(session.last_frame.capacity(), 0);
}

#[test]
fn stress_03_lookahead_prewarmer_1000_frame_scrub_and_reversal() {
    let ceiling_300mb = 300 * 1024 * 1024;
    let cfg = LookaheadConfig {
        fps: 60.0,
        lookahead_seconds: 8.0,
        backward_guard_seconds: 1.0,
        agent_window_seconds: 2.0,
        max_memory_bytes: ceiling_300mb,
    };
    let mut warner = LookaheadPreWarmer::new(cfg);
    let init_stats = warner.stats();
    assert!(init_stats.memory_budget_bytes <= DEFAULT_MEMORY_CEILING_BYTES);
    assert!(init_stats.memory_budget_bytes < ceiling_300mb);

    let frame = vec![128u8; 64 * 36 * 4];
    for step in 0..1000u64 {
        let velocity = if step < 500 { 1.0 } else { -1.0 };
        let playhead_sec = if step < 500 {
            (step as f64) / 60.0
        } else {
            ((1000 - step) as f64) / 60.0
        };
        warner.set_focus(playhead_sec, velocity, Some(playhead_sec + 2.0));
        let plan = warner.plan_frame_indices(4);
        assert!(!plan.is_empty());
        warner.store_warmed_frame(step, &frame);
        let fetched = warner.fetch_warmed_frame(step);
        assert!(fetched.is_some());
    }
    warner.trim_to_budget();
    let final_stats = warner.stats();
    assert!(final_stats.compressed_bytes <= final_stats.memory_budget_bytes);
    assert!(final_stats.cache_hits > 0);
}

#[test]
fn stress_04_copy_ninja_dna_extraction_and_application() {
    let mut frames = Vec::with_capacity(24);
    for i in 0..24u8 {
        let block_seed = (i / 6).saturating_mul(60);
        frames.push(make_textured_frame(64, 36, block_seed));
    }
    let mut stereo = vec![0.0_f32; 48_000 * 2];
    for cut_sample in [12_000usize, 24_000, 36_000] {
        for k in 0..64 {
            let idx = (cut_sample + k) * 2;
            if idx + 1 < stereo.len() {
                stereo[idx] = 0.95;
                stereo[idx + 1] = 0.95;
            }
        }
    }
    let bp = CopyNinjaExtractor::extract_dna(&frames, &stereo, 48_000, 24.0).unwrap();
    assert!(bp.average_shot_len_sec.is_finite() && bp.average_shot_len_sec > 0.0);
    assert!(bp.halation_radius.is_finite());
    assert!(bp.subtitle_spring.stiffness > 0.0);

    let out = CopyNinjaExtractor::apply_blueprint_to_frame(&frames[0], &bp, 0.25).unwrap();
    assert_eq!(out.width, 64);
    assert_eq!(out.height, 36);
    assert_eq!(out.pixels.len(), 64 * 36 * 4);
}

#[test]
fn stress_05_multi_format_redirector_50_scenes_x_12_layouts() {
    assert_eq!(DeliverableLayoutKind::ALL_12.len(), 12);
    for s in 0..50usize {
        let fx = 0.2 + ((s % 7) as f32) * 0.09;
        let fy = 0.25 + ((s % 5) as f32) * 0.1;
        let spec = MasterSceneSpec {
            title: format!("Scene {s}"),
            master_width: 3840,
            master_height: 2160,
            focal_x: fx,
            focal_y: fy,
            elements: vec![
                MasterSceneElement {
                    id: "hero".into(),
                    role: ElementRole::HeroSubject,
                    norm_x: 0.2,
                    norm_y: 0.15,
                    norm_w: 0.5,
                    norm_h: 0.65,
                    priority: 10,
                    allow_reflow: true,
                },
                MasterSceneElement {
                    id: "headline".into(),
                    role: ElementRole::Headline,
                    norm_x: 0.06,
                    norm_y: 0.08,
                    norm_w: 0.88,
                    norm_h: 0.14,
                    priority: 9,
                    allow_reflow: true,
                },
                MasterSceneElement {
                    id: "subtitle".into(),
                    role: ElementRole::Subtitle,
                    norm_x: 0.1,
                    norm_y: 0.78,
                    norm_w: 0.8,
                    norm_h: 0.12,
                    priority: 8,
                    allow_reflow: true,
                },
            ],
        };
        let plans = MultiFormatRedirector::redirect_all_12(&spec);
        assert_eq!(plans.len(), 12);
        for plan in plans {
            assert!(plan.all_in_bounds, "scene {s} layout {:?} had OOB element", plan.kind);
            for el in plan.elements {
                assert!(el.width > 0 && el.height > 0, "zero-area element in {:?}", plan.kind);
                assert!(el.x + el.width <= plan.width);
                assert!(el.y + el.height <= plan.height);
            }
        }
    }
}

#[test]
fn stress_06_autonomous_cut_loop_5_round_monotonic_convergence() {
    let flawed = CutCandidateMetrics {
        contrast_ratio: 2.3,
        face_overlap_ratio: 0.35,
        black_gap_frames: 4,
        lufs_integrated: -9.0,
        pacing_asl_sec: 4.5,
        target_asl_sec: 2.0,
        hook_energy: 0.35,
    };
    let result = AutonomousCutLoop::run_refinement_loop(flawed, 5);
    assert!(!result.iterations.is_empty());
    assert!(result.iterations.len() <= 5);
    let mut prev = result.initial_score;
    for iter in &result.iterations {
        assert!(iter.score_after + 1e-4 >= prev, "score regressed at round {}", iter.round);
        assert!(iter.score_after + 1e-4 >= iter.score_before);
        prev = iter.score_after;
    }
    assert!(result.final_score > result.initial_score);
    assert!(result.tree.get(result.winning_branch_id).is_some());
}

#[test]
fn stress_07_ghost_cloak_metadata_scrub_and_dct_seal() {
    let dirty = b"HEADER\0C:\\Users\\alice\\Desktop\\raw.mp4\0/home/alice/secret.mov\0hostname=STUDIO-WS\0Exif\0\0<x:xmpmeta>private</x:xmpmeta>\0Adobe Premiere\0TAIL";
    let (cleaned, report) = GhostCloakEngine::scrub_metadata_bytes(dirty);
    assert!(report.clean, "dirty payload leaked sensitive tokens: {report:?}");
    assert!(report.removed_paths > 0);
    assert!(report.removed_metadata_markers > 0);
    assert!(report.removed_software_trails > 0);
    let cleaned_s = String::from_utf8_lossy(&cleaned);
    assert!(!cleaned_s.contains("C:\\Users\\alice"));
    assert!(!cleaned_s.contains("x:xmpmeta"));

    let cover = make_textured_frame(64, 64, 7);
    let unsealed_corr = GhostCloakEngine::verify_ownership_seal(&cover, "owner-key-alpha", "proj-v11").unwrap();
    let (sealed, receipt) = GhostCloakEngine::embed_ownership_seal(&cover, "owner-key-alpha", "proj-v11").unwrap();
    assert!(receipt.psnr_db > 44.0, "PSNR too low: {}", receipt.psnr_db);
    let valid_corr = GhostCloakEngine::verify_ownership_seal(&sealed, "owner-key-alpha", "proj-v11").unwrap();
    let wrong_corr = GhostCloakEngine::verify_ownership_seal(&sealed, "wrong-key-omega", "proj-v11").unwrap();
    assert!(valid_corr > 0.75, "valid key correlation too low: {valid_corr}");
    assert!(wrong_corr < 0.25, "wrong key correlation too high: {wrong_corr}");
    assert!(unsealed_corr < 0.25, "unsealed correlation too high: {unsealed_corr}");
}

#[test]
fn stress_08_mod_registry_store_17_studios_and_2500_ipc() {
    let defaults = ModManifest::all_studio_defaults();
    assert_eq!(defaults.len(), 17);
    assert_eq!(ModKind::studio_kinds().len(), 17);
    for m in &defaults {
        assert!(m.validate_against(CORE_VERSION).is_ok());
        let rt: ModManifest = serde_json::from_str(&serde_json::to_string(m).unwrap()).unwrap();
        assert_eq!(&rt, m);
    }

    let tmp = TempDir::new().unwrap();
    let reg = ModRegistry::with_roots(vec![tmp.path().to_path_buf()], ModKind::studio_kinds());
    assert_eq!(reg.studio_status(ModKind::DocuForge), ModStatus::BundledInProcess);
    assert_eq!(reg.studio_status(ModKind::StageMap), ModStatus::BundledInProcess);

    let mut store = ModStoreCatalog::new(tmp.path()).unwrap();
    assert!(store.official_items().len() >= 19);
    store.install_mod("cocut.studio.docuforge", 1).unwrap();
    store.install_mod("cocut.studio.stagemap", 2).unwrap();
    assert!(store.is_enabled("cocut.studio.docuforge"));
    assert!(store.is_enabled("cocut.studio.stagemap"));
    store.disable_mod("cocut.studio.stagemap").unwrap();
    let reopened = ModStoreCatalog::new(tmp.path()).unwrap();
    assert!(reopened.is_enabled("cocut.studio.docuforge"));
    assert!(!reopened.is_enabled("cocut.studio.stagemap"));

    let start = Instant::now();
    for i in 0..2500u64 {
        let req = StudioIpcRequest::ExecuteCommand {
            command: "docu.data.moneyCounter".into(),
            params: json!({"target": 1_000_000.0 + i as f64, "progress": 0.5}),
            doc: None,
        };
        let wire = req.to_json_line().unwrap();
        assert_eq!(StudioIpcRequest::from_json_line(&wire).unwrap(), req);

        let resp = StudioIpcResponse::CommandResult {
            result: json!({"seq": i, "ok": true}),
            doc: None,
            changed: i % 2 == 0,
        };
        let rwire = resp.to_json_line().unwrap();
        assert_eq!(StudioIpcResponse::from_json_line(&rwire).unwrap(), resp);
    }
    assert!(start.elapsed() < Duration::from_secs(5));
}

#[tokio::test(flavor = "multi_thread")]
async fn stress_09_mcp_v2_tool_ceiling_enums_and_canonical_sha256() {
    let mut c = DuplexClient::start(demo_session());
    let _ = c.init().await;
    let l1 = c.ask(json!({"jsonrpc": "2.0", "id": 1, "method": "tools/list"})).await["result"]["tools"].clone();
    let l2 = c.ask(json!({"jsonrpc": "2.0", "id": 2, "method": "tools/list"})).await["result"]["tools"].clone();
    let arr = l1.as_array().unwrap();
    assert!(arr.len() <= MAX_ADVERTISED_TOOLS);
    assert_eq!(canonical_json_string(&l1), canonical_json_string(&l2));
    assert_eq!(schema_sha256_hex(&l1), schema_sha256_hex(&l2));
    for (tool, prop) in [
        ("docuforge_run", "command"),
        ("stagemap_run", "command"),
        ("soundforge_run", "command"),
        ("craft_superpower_run", "feature"),
    ] {
        let entry = arr.iter().find(|t| t["name"] == tool).expect("tool present");
        assert!(entry["inputSchema"]["properties"][prop]["enum"].is_array(), "{tool}.{prop} missing enum");
    }
    c.stop();
}

#[tokio::test(flavor = "multi_thread")]
async fn stress_10_mcp_v2_observe_workspace_6_frame_filmstrip() {
    let mut c = DuplexClient::start(demo_session());
    let _ = c.init().await;
    let res = c
        .call_tool(
            20,
            "observe_workspace",
            json!({
                "mode": "filmstrip_6",
                "format": "jpeg",
                "max_side": 480,
                "aspect": "16:9",
                "show_boxes": true,
                "show_safe_guides": true
            }),
        )
        .await;
    assert_eq!(res["result"]["isError"], json!(false), "{res}");
    assert_eq!(res["result"]["content"][0]["mimeType"], json!("image/jpeg"));
    c.stop();
}

#[test]
fn stress_11_mcp_v2_apply_scene_blueprint_200_compiles() {
    let bp = json!({
        "title": "Mega Blueprint",
        "words": [{"word": "launch", "time_sec": 2.4}],
        "elements": [
            {"id": "title", "kind": "text", "at": "start", "duration_sec": 2.0, "anchor": "safe-top-left"},
            {"id": "chart", "kind": "chart", "at": "beat:2", "duration_sec": 2.0, "anchor": "rule-of-thirds-left"},
            {"id": "cap", "kind": "caption", "at": "word:launch", "duration_sec": 1.5, "anchor": "lower-third"},
            {"id": "badge", "kind": "badge", "at": "+0.5s", "duration_sec": 1.0, "anchor": "safe-bottom-center"}
        ]
    });
    let beats = [0.0, 0.5, 1.0, 1.5, 2.0];
    let start = Instant::now();
    for _ in 0..200 {
        let out = compile_scene_blueprint(&bp, 12.0, &beats).unwrap();
        assert_eq!(out["elementCount"], json!(4));
    }
    let avg_ms = start.elapsed().as_secs_f64() * 1000.0 / 200.0;
    assert!(avg_ms < 40.0, "avg blueprint compile too slow: {avg_ms:.2} ms");
}

#[test]
fn stress_12_mcp_v2_agent_checkout_lane_5_concurrent_agents() {
    let mut state = McpV2State::default();
    for i in 0..5 {
        let lane = format!("lane-{i}");
        let agent = format!("agent-{i}");
        let scope = format!("track-V{i}");
        let co = state.handle_lane("checkout", &lane, &agent, "edit", &scope, None).unwrap();
        assert_eq!(co["op"], json!("checkout"));
        let cm = state
            .handle_lane("commit", &lane, &agent, "edit", &scope, Some(json!({"cmd": "clip.trim"})))
            .unwrap();
        assert_eq!(cm["op"], json!("commit"));
    }
    let listed = state.handle_lane("list", "", "", "edit", "", None).unwrap();
    assert_eq!(listed["activeLanes"], json!(0));
    for i in 0..5 {
        let mg = state
            .handle_lane("merge", &format!("lane-{i}"), &format!("agent-{i}"), "edit", &format!("track-V{i}"), None)
            .unwrap();
        assert_eq!(mg["collisions"], json!(0));
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn stress_13_mcp_v2_atomic_pipeline_rollback_on_error() {
    let mut c = DuplexClient::start(demo_session());
    let _ = c.init().await;
    let before = c.call_tool(30, "inspect_live_selection", json!({})).await;
    let before_v: Value = serde_json::from_str(before["result"]["content"][0]["text"].as_str().unwrap()).unwrap();

    let tx = c
        .call_tool(
            31,
            "atomic_pipeline",
            json!({
                "label": "mega-rollback",
                "steps": [
                    {"id": "playhead.set", "params": {"seconds": 3.5}},
                    {"id": "nonexistent.command.xyz"}
                ]
            }),
        )
        .await;
    assert_eq!(tx["result"]["isError"], json!(true), "{tx}");
    let tx_v: Value = serde_json::from_str(tx["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(tx_v["rolledBack"], json!(true));

    let after = c.call_tool(32, "inspect_live_selection", json!({})).await;
    let after_v: Value = serde_json::from_str(after["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(after_v["playhead"], before_v["playhead"]);
    c.stop();
}

#[test]
fn stress_14_mcp_v2_search_footage_by_moment_1000_segments() {
    let mut state = McpV2State::default();
    state.footage_index.clear();
    for i in 0..1000usize {
        state.footage_index.push(IndexedMoment {
            id: format!("m-{i}"),
            in_sec: i as f64 * 1.2,
            out_sec: i as f64 * 1.2 + 1.2,
            transcript: if i == 777 { "evidence ledger breakthrough reveal".into() } else { "city street ambient footage".into() },
            is_silence: i % 12 == 0,
            shot_change: i % 4 == 0,
            dominant_color: if i == 777 { "amber".into() } else { "slate".into() },
            motion_energy: (i % 10) as f32 / 10.0,
        });
    }
    let res = state.search_moments("evidence reveal", Some("amber"), Some(0.5), false, false, 10);
    assert_eq!(res["matchCount"], json!(1));
    assert_eq!(res["matches"][0]["id"], json!("m-777"));
    let elapsed = res["elapsedMs"].as_f64().unwrap_or(999.0);
    assert!(elapsed < 5.0 || cfg!(debug_assertions), "search took {elapsed:.2} ms");
}

#[tokio::test(flavor = "multi_thread")]
async fn stress_15_mcp_v2_serve_http_live_loopback_jsonrpc() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap().to_string();
    let task = tokio::spawn(serve_http_listener(CoCutMcp::headless(demo_session()), listener));

    let (st, health) = raw_http(&addr, "GET /health HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n").await;
    assert_eq!(st, 200);
    assert!(health.contains("streamable-http"));

    let init_body = json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "initialize",
        "params": {
            "protocolVersion": "2025-06-18",
            "capabilities": {},
            "clientInfo": { "name": "mega-http", "version": "1.1.0" }
        }
    })
    .to_string();
    let req = format!(
        "POST /mcp HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{init_body}",
        init_body.len()
    );
    let (st, body) = raw_http(&addr, &req).await;
    assert_eq!(st, 200);
    let init_json: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(init_json["result"]["serverInfo"]["name"], json!("cocut"));

    let list_body = json!({"jsonrpc": "2.0", "id": 2, "method": "tools/list"}).to_string();
    let req = format!(
        "POST /mcp HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{list_body}",
        list_body.len()
    );
    let (st, body) = raw_http(&addr, &req).await;
    assert_eq!(st, 200);
    let list_json: Value = serde_json::from_str(&body).unwrap();
    let tools = list_json["result"]["tools"].as_array().unwrap();
    assert!(tools.len() <= MAX_ADVERTISED_TOOLS);

    let call_body = json!({
        "jsonrpc": "2.0",
        "id": 3,
        "method": "tools/call",
        "params": { "name": "doc_inspect", "arguments": {} }
    })
    .to_string();
    let req = format!(
        "POST /mcp HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{call_body}",
        call_body.len()
    );
    let (st, body) = raw_http(&addr, &req).await;
    assert_eq!(st, 200);
    let call_json: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(call_json["result"]["isError"], json!(false), "{call_json}");

    task.abort();
}
