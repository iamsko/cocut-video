//! CoCut v1.3.0 MCP 4.0 X-Ray Ground-Truth Vision, Cross-Project Vault, Live Co-Pilot,
//! InstantRender 2s Segment Cache, PackStudio `.cocut-pack` & 64 KiB Delta Auto-Updater
//! End-to-End Stress Suite (`crates/cocut-stress-tests/tests/v1_3_mcp4_speed_stress.rs`).

#![forbid(unsafe_code)]

use std::collections::BTreeMap;
use std::time::Instant;

use cocut_automation::CoCutMcp;
use cocut_automation::http_transport::serve_http_listener;
use cocut_automation::mcp_v3::COMPACT_GATEWAY_TOOLS;
use cocut_automation::mcp_v4::{
    CrossProjectVault, McpV4Engine, VaultEntry, VisualAssertionSpec, VisualVerdict,
    evaluate_visual_assertions, xray_inspect_frame,
};
use cocut_engine::Session;
use cocut_export::{
    DEFAULT_SEGMENT_SECS, InstantRenderCache, SegmentKey, SegmentPlanAction,
};
use cocut_mods::{
    CHUNK_SIZE_BYTES, PACK_EXTENSION, PackAssetKind, apply_binary_delta, build_pack_bundle,
    install_pack_into_dir, parse_sha256sums, plan_and_build_delta_update, sha256_hex,
    verify_bytes_against_sums, verify_pack_integrity,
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
    fn start(server: CoCutMcp) -> Self {
        let (tx, server_in) = tokio::io::duplex(1 << 22);
        let (server_out, rx) = tokio::io::duplex(1 << 22);
        let task = tokio::spawn(async move {
            let _ = server.serve_io(server_in, server_out).await;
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

    async fn init(&mut self) {
        let _ = self
            .ask(json!({
                "jsonrpc": "2.0",
                "id": 900,
                "method": "initialize",
                "params": {
                    "protocolVersion": "2025-06-18",
                    "capabilities": {},
                    "clientInfo": { "name": "v13-mcp4-stress", "version": "1.3.0" }
                }
            }))
            .await;
        self.tx
            .write_all(b"{\"jsonrpc\":\"2.0\",\"method\":\"notifications/initialized\"}\n")
            .await
            .unwrap();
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

fn solid_rgba(w: u32, h: u32, color: [u8; 4]) -> Vec<u8> {
    color.repeat((w * h) as usize)
}

fn fill_rect(buf: &mut [u8], w: u32, h: u32, x0: u32, y0: u32, rw: u32, rh: u32, color: [u8; 4]) {
    let x_end = x0.saturating_add(rw).min(w);
    let y_end = y0.saturating_add(rh).min(h);
    for y in y0..y_end {
        for x in x0..x_end {
            let off = ((y * w + x) * 4) as usize;
            buf[off..off + 4].copy_from_slice(&color);
        }
    }
}

fn crisp_centered_frame(w: u32, h: u32) -> Vec<u8> {
    let mut buf = solid_rgba(w, h, [11, 13, 18, 255]);
    // Centered crisp card kept cleanly inside both 16:9 edges and 9:16 safe margins.
    let rw = w / 2;
    let rh = h / 2;
    let x0 = (w - rw) / 2;
    let y0 = (h - rh) / 2;
    fill_rect(&mut buf, w, h, x0, y0, rw, rh, [236, 239, 244, 255]);
    // High-contrast cobalt inner emblem so texture/palette/sharpness are rich.
    fill_rect(&mut buf, w, h, x0 + rw / 4, y0 + rh / 4, rw / 2, rh / 2, [59, 130, 246, 255]);
    buf
}

fn parse_tool_json(resp: &Value) -> Value {
    let text = resp["result"]["content"][0]["text"].as_str().unwrap_or("{}");
    serde_json::from_str(text).unwrap_or(Value::Null)
}

// 1. Solid black/blank & clipped white frames -> CriticalFail (score < 20)
#[test]
fn stress_01_xray_catches_black_and_clipped_white() {
    let black = solid_rgba(320, 180, [0, 0, 0, 255]);
    let br = xray_inspect_frame(320, 180, &black, None, Some("16:9"));
    assert_eq!(br.verdict, VisualVerdict::CriticalFail);
    assert!(br.score < 20, "expected black score < 20, got {}", br.score);
    assert!(br.is_blank_or_black);
    assert!(br.issues.iter().any(|i| i.code == "BLANK_OR_BLACK"));

    let white = solid_rgba(320, 180, [255, 255, 255, 255]);
    let wr = xray_inspect_frame(320, 180, &white, None, Some("16:9"));
    assert_eq!(wr.verdict, VisualVerdict::CriticalFail);
    assert!(wr.score < 20, "expected clipped white score < 20, got {}", wr.score);
    assert!(wr.is_clipped_white);
    assert!(wr.issues.iter().any(|i| i.code == "CLIPPED_WHITE"));

    // Degenerate zero-dim and truncated buffers must never panic.
    let zero = xray_inspect_frame(0, 0, &[], None, None);
    assert_eq!(zero.verdict, VisualVerdict::CriticalFail);
    let trunc = xray_inspect_frame(64, 64, &[1, 2, 3], None, None);
    assert_eq!(trunc.verdict, VisualVerdict::CriticalFail);
}

// 2. Crisp centered graphic (Pass, >= 75) & low-contrast muddy frame
#[test]
fn stress_02_xray_scores_crisp_centered_and_muddy_frames() {
    let crisp = crisp_centered_frame(320, 180);
    let cr = xray_inspect_frame(320, 180, &crisp, None, Some("9:16"));
    assert_eq!(cr.verdict, VisualVerdict::Pass, "summary: {}", cr.compact_summary);
    assert!(cr.score >= 75, "expected crisp score >= 75, got {}", cr.score);
    assert!(cr.estimated_contrast_ratio >= 3.0);
    assert!(cr.sharpness_score >= 2.0);
    assert!(cr.safe_zone_9x16_clean);
    assert!(cr.edge_clipped_sides.is_empty());
    assert!(!cr.dominant_palette_hex.is_empty());

    // Low-contrast muddy mid-gray frame (detectable foreground, WCAG contrast < 3.0).
    let mut muddy = solid_rgba(320, 180, [110, 110, 110, 255]);
    fill_rect(&mut muddy, 320, 180, 80, 45, 160, 90, [126, 126, 126, 255]);
    let mr = xray_inspect_frame(320, 180, &muddy, None, Some("16:9"));
    assert_ne!(mr.verdict, VisualVerdict::Pass);
    assert!(mr.score < cr.score);
    assert!(mr.issues.iter().any(|i| i.code == "LOW_CONTRAST"));
}

// 3. Pixel-diff detects no_visual_effect_warning & exact changed_bbox / pixel_changed_pct
#[test]
fn stress_03_xray_pixel_diff_no_effect_and_changed_bbox() {
    let frame_a = crisp_centered_frame(320, 180);
    let same = xray_inspect_frame(320, 180, &frame_a, Some(&frame_a), Some("16:9"));
    assert!(same.no_visual_effect_warning);
    assert_eq!(same.pixel_changed_pct, Some(0.0));
    assert_eq!(same.changed_bbox, None);

    let mut frame_b = frame_a.clone();
    fill_rect(&mut frame_b, 320, 180, 20, 30, 40, 20, [245, 158, 11, 255]);
    let diff = xray_inspect_frame(320, 180, &frame_b, Some(&frame_a), Some("16:9"));
    assert!(!diff.no_visual_effect_warning);
    assert_eq!(diff.changed_bbox, Some([20, 30, 40, 20]));
    let expected_pct = (800.0f32 / (320.0 * 180.0)) * 100.0;
    let measured = diff.pixel_changed_pct.unwrap_or(0.0);
    assert!(
        (measured - expected_pct).abs() < 0.05,
        "expected ~{expected_pct:.2}%, got {measured:.2}%"
    );
}

// 4. 3x3 clutter grid separates empty vs busy quadrants
#[test]
fn stress_04_xray_3x3_clutter_grid_empty_vs_busy() {
    let mut buf = solid_rgba(300, 180, [14, 16, 22, 255]);
    // High-frequency checkerboard exclusively inside bottom-right (BR, index 8) quadrant.
    for y in 125..175u32 {
        for x in 205..295u32 {
            let white = ((x + y) % 2) == 0;
            let col = if white { [240, 244, 250, 255] } else { [12, 14, 20, 255] };
            let off = ((y * 300 + x) * 4) as usize;
            buf[off..off + 4].copy_from_slice(&col);
        }
    }
    let report = xray_inspect_frame(300, 180, &buf, None, Some("16:9"));
    assert!(report.quadrant_clutter_3x3[8] > 0.15, "BR clutter too low: {:?}", report.quadrant_clutter_3x3);
    assert!(report.quadrant_clutter_3x3[0] < 0.01, "TL clutter should be empty: {:?}", report.quadrant_clutter_3x3);
    assert_ne!(report.safest_text_quadrant, "BR");
}

// 5. evaluate_visual_assertions fails with exact repair commands and passes when fixed
#[test]
fn stress_05_visual_assertions_fail_with_repairs_and_pass_fixed() {
    let spec = VisualAssertionSpec {
        not_blank: true,
        min_contrast: Some(3.0),
        min_pixel_change_pct: Some(0.5),
        no_edge_clip: true,
        safe_zone_9x16: true,
        min_sharpness: Some(2.0),
        min_score: Some(75),
    };

    let black = solid_rgba(320, 180, [0, 0, 0, 255]);
    let bad_report = xray_inspect_frame(320, 180, &black, Some(&black), Some("9:16"));
    let bad_res = evaluate_visual_assertions(&bad_report, &spec);
    assert!(!bad_res.passed);
    assert!(!bad_res.failed_checks.is_empty());
    assert!(bad_res.repair_commands.iter().any(|c| c == "timeline.verifyTrackVisibility"));
    assert!(bad_res.repair_commands.iter().any(|c| c.contains("color.contrast")));
    assert!(bad_res.repair_commands.iter().any(|c| c == "edit.verifyTargetLayerAndTime"));

    // Fixed crisp centered graphic modified from black background.
    let fixed = crisp_centered_frame(320, 180);
    let good_report = xray_inspect_frame(320, 180, &fixed, Some(&black), Some("9:16"));
    let good_res = evaluate_visual_assertions(&good_report, &spec);
    assert!(
        good_res.passed,
        "expected fixed frame to pass, failed: {:?}, summary: {}",
        good_res.failed_checks,
        good_report.compact_summary
    );
    assert!(good_res.repair_commands.is_empty());
}

// 6. cocut_observe image_mode="on_issue" omits base64 image on clean frames (>=85% savings) & attaches JPEG on CriticalFail
#[tokio::test(flavor = "multi_thread")]
async fn stress_06_cocut_observe_on_issue_token_savings_and_critical_jpeg() {
    let crisp = crisp_centered_frame(320, 180);
    let clean_report = xray_inspect_frame(320, 180, &crisp, None, Some("16:9"));
    assert_eq!(clean_report.verdict, VisualVerdict::Pass);
    assert!(!McpV4Engine::should_send_image("on_issue", &clean_report));
    assert!(McpV4Engine::should_send_image("always", &clean_report));
    assert!(!McpV4Engine::should_send_image("none", &clean_report));

    let black = solid_rgba(320, 180, [0, 0, 0, 255]);
    let critical_report = xray_inspect_frame(320, 180, &black, None, Some("16:9"));
    assert_eq!(critical_report.verdict, VisualVerdict::CriticalFail);
    assert!(McpV4Engine::should_send_image("on_issue", &critical_report));

    // Verify real MCP server `cocut_observe` behavior over duplex stdio.
    let mut client = DuplexClient::start(CoCutMcp::headless(demo_session()).with_compact_tools(true));
    client.init().await;

    let always_resp = client
        .ask(json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "tools/call",
            "params": {
                "name": "cocut_observe",
                "arguments": { "mode": "single", "format": "jpeg", "image_mode": "always", "force_full": true }
            }
        }))
        .await;
    assert_eq!(always_resp["result"]["isError"], json!(false), "{always_resp}");
    let always_content = always_resp["result"]["content"].as_array().unwrap();
    let img_block = always_content.iter().find(|c| c["type"] == "image").expect("expected image block on image_mode=always");
    let img_b64_len = img_block["data"].as_str().unwrap_or("").len();
    assert!(img_b64_len > 200, "expected real JPEG base64 payload, got {img_b64_len} bytes");

    let none_resp = client
        .ask(json!({
            "jsonrpc": "2.0",
            "id": 2,
            "method": "tools/call",
            "params": {
                "name": "cocut_observe",
                "arguments": { "mode": "single", "format": "jpeg", "image_mode": "none" }
            }
        }))
        .await;
    assert_eq!(none_resp["result"]["isError"], json!(false), "{none_resp}");
    let none_content = none_resp["result"]["content"].as_array().unwrap();
    assert!(!none_content.iter().any(|c| c["type"] == "image"), "image_mode=none must omit image block");
    let none_payload = parse_tool_json(&none_resp);
    assert_eq!(none_payload["imageSent"], json!(false));
    assert!(none_payload.get("xray").is_some());

    // Measure compact X-Ray receipt savings vs full base64 JPEG payload (>= 85% token reduction).
    let xray_summary_len = none_payload["xraySummary"].as_str().unwrap_or("").len();
    let reduction = 1.0 - (xray_summary_len as f64 / img_b64_len.max(1) as f64);
    assert!(
        reduction >= 0.85,
        "expected >= 85% token reduction (summary={xray_summary_len}B vs jpeg_b64={img_b64_len}B), got {:.1}%",
        reduction * 100.0
    );

    client.stop();

    // On a fresh empty project (no sequence / flat dark frame), image_mode="on_issue" must attach JPEG image.
    let mut blank_client = DuplexClient::start(CoCutMcp::headless(Session::default()).with_compact_tools(true));
    blank_client.init().await;
    let issue_resp = blank_client
        .ask(json!({
            "jsonrpc": "2.0",
            "id": 3,
            "method": "tools/call",
            "params": {
                "name": "cocut_observe",
                "arguments": { "mode": "single", "format": "jpeg", "image_mode": "on_issue" }
            }
        }))
        .await;
    assert_eq!(issue_resp["result"]["isError"], json!(false), "{issue_resp}");
    let issue_content = issue_resp["result"]["content"].as_array().unwrap();
    assert!(issue_content.iter().any(|c| c["type"] == "image"), "on_issue must attach JPEG when frame has defects");
    blank_client.stop();
}

// 7. cocut_exec with verify_after_edit: true returns inline compact X-Ray receipt
#[tokio::test(flavor = "multi_thread")]
async fn stress_07_cocut_exec_verify_after_edit_inline_xray() {
    let mut client = DuplexClient::start(CoCutMcp::headless(demo_session()).with_compact_tools(true));
    client.init().await;

    let resp = client
        .ask(json!({
            "jsonrpc": "2.0",
            "id": 10,
            "method": "tools/call",
            "params": {
                "name": "cocut_exec",
                "arguments": {
                    "cmd": "playhead.set",
                    "params": { "seconds": 1.0 },
                    "verify_after_edit": true
                }
            }
        }))
        .await;
    assert_eq!(resp["result"]["isError"], json!(false), "{resp}");
    let payload = parse_tool_json(&resp);
    assert!(payload.get("state_rev").is_some(), "missing state_rev: {payload}");
    let xr = payload.get("xray").expect("missing inline xray receipt");
    assert!(xr.get("score").and_then(Value::as_u64).is_some_and(|s| s <= 100));
    assert!(xr.get("verdict").and_then(Value::as_str).is_some());
    assert!(xr.get("summary").and_then(Value::as_str).is_some_and(|s| !s.is_empty()));
    assert!(xr.get("issues").and_then(Value::as_u64).is_some());
    client.stop();
}

// 8. Cross-Project Vault Memory persists & searches hooks/SFX/B-roll across reloads
#[test]
fn stress_08_cross_project_vault_persist_and_search_across_reloads() {
    let tmp = TempDir::new().unwrap();
    let vault_path = tmp.path().join("vault.json");

    let mut vault = CrossProjectVault::new();
    vault.upsert(VaultEntry {
        id: "hook:cold_open_glitch".into(),
        category: "hook".into(),
        label: "Cold Open Glitch Reveal".into(),
        tags: vec!["retention".into(), "tiktok".into(), "fast".into()],
        payload: json!({"duration_sec": 1.8, "transition": "rgb_split"}),
        uses: 0,
    });
    vault.upsert(VaultEntry {
        id: "sfx:sub_drop_boom".into(),
        category: "sfx".into(),
        label: "Sub-Bass Impact Drop".into(),
        tags: vec!["tension".into(), "boom".into()],
        payload: json!({"hz": 48, "gain_db": -3.5}),
        uses: 0,
    });
    vault.upsert(VaultEntry {
        id: "broll:tokyo_rain_neon".into(),
        category: "broll".into(),
        label: "Tokyo Rain Neon Alley".into(),
        tags: vec!["night".into(), "cyber".into(), "establishing".into()],
        payload: json!({"aspect": "16:9", "fps": 24}),
        uses: 0,
    });
    vault.record_use("hook:cold_open_glitch");
    vault.record_use("hook:cold_open_glitch");
    vault.save(&vault_path).unwrap();

    let reloaded = CrossProjectVault::load_or_default(&vault_path);
    assert_eq!(reloaded.len(), 3);
    assert_eq!(reloaded.get("hook:cold_open_glitch").unwrap().uses, 2);

    let hook_hits = reloaded.search("glitch retention", Some("hook"), 5);
    assert_eq!(hook_hits.len(), 1);
    assert_eq!(hook_hits[0].id, "hook:cold_open_glitch");

    let sfx_hits = reloaded.search("boom", Some("sfx"), 5);
    assert_eq!(sfx_hits.len(), 1);
    assert_eq!(sfx_hits[0].id, "sfx:sub_drop_boom");

    let broll_hits = reloaded.search("tokyo night", None, 5);
    assert_eq!(broll_hits.len(), 1);
    assert_eq!(broll_hits[0].id, "broll:tokyo_rain_neon");
}

// 9. Live Co-Pilot Activity Feed + Pause/Resume/Approve/Reject checkpoints via loopback HTTP
#[tokio::test(flavor = "multi_thread")]
async fn stress_09_live_copilot_activity_and_control_http_loopback() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap().to_string();
    let server = CoCutMcp::headless(demo_session()).with_compact_tools(true);
    let task = tokio::spawn(serve_http_listener(server, listener));

    let batch = json!([
        {
            "jsonrpc": "2.0",
            "id": 1,
            "method": "tools/call",
            "params": {
                "name": "cocut_memory",
                "arguments": {
                    "op": "vault_upsert",
                    "id": "hook:v13_test",
                    "category": "hook",
                    "label": "Fast Zoom Hook",
                    "tags": ["zoom", "opener"],
                    "payload": { "scale": 1.18 }
                }
            }
        },
        {
            "jsonrpc": "2.0",
            "id": 2,
            "method": "tools/call",
            "params": {
                "name": "cocut_qa",
                "arguments": {
                    "op": "checkpoint",
                    "checkpoint_id": "cp_approve",
                    "description": "Apply balanced LUT",
                    "planned_steps": ["color.applyLut"]
                }
            }
        },
        {
            "jsonrpc": "2.0",
            "id": 3,
            "method": "tools/call",
            "params": {
                "name": "cocut_qa",
                "arguments": {
                    "op": "checkpoint",
                    "checkpoint_id": "cp_reject",
                    "description": "Delete unused track",
                    "planned_steps": ["track.delete"]
                }
            }
        }
    ])
    .to_string();
    let post_mcp = format!(
        "POST /mcp HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{batch}",
        batch.len()
    );
    let (st_mcp, _) = raw_http(&addr, &post_mcp).await;
    assert_eq!(st_mcp, 200);

    // GET /vault
    let (st_v, body_v) = raw_http(&addr, "GET /vault HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n").await;
    assert_eq!(st_v, 200);
    let vault_val: Value = serde_json::from_str(&body_v).unwrap();
    assert_eq!(vault_val["count"], json!(1));
    assert!(body_v.contains("hook:v13_test"));

    // GET /activity
    let (st_a, body_a) = raw_http(&addr, "GET /activity HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n").await;
    assert_eq!(st_a, 200);
    let act: Value = serde_json::from_str(&body_a).unwrap();
    assert!(act["activity_count"].as_u64().unwrap_or(0) >= 3);
    assert_eq!(act["pending_checkpoints"].as_array().unwrap().len(), 2);

    // POST /copilot/control: pause, resume, approve, reject
    for (body_json, check_fn) in [
        (json!({"action": "pause"}), "pause"),
        (json!({"action": "resume"}), "resume"),
        (json!({"action": "approve", "checkpoint_id": "cp_approve"}), "approve"),
        (json!({"action": "reject", "checkpoint_id": "cp_reject"}), "reject"),
    ] {
        let s = body_json.to_string();
        let req = format!(
            "POST /copilot/control HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{s}",
            s.len()
        );
        let (st, resp_body) = raw_http(&addr, &req).await;
        assert_eq!(st, 200, "control {check_fn} failed: {resp_body}");
        let v: Value = serde_json::from_str(&resp_body).unwrap();
        match check_fn {
            "pause" => assert_eq!(v["paused"], json!(true)),
            "resume" => assert_eq!(v["paused"], json!(false)),
            "approve" => assert_eq!(v["checkpoint"]["status"], json!("approved")),
            "reject" => assert_eq!(v["checkpoint"]["status"], json!("rejected")),
            _ => {}
        }
    }

    task.abort();
}

// 10. MCP 4.0 tool ceiling (default <= 60, compact == 6), 7 resources, deterministic BTreeMap SHA-256
#[tokio::test(flavor = "multi_thread")]
async fn stress_10_mcp4_tool_ceiling_7_resources_and_btree_sha256() {
    let mut full_a = DuplexClient::start(CoCutMcp::headless(demo_session()).with_compact_tools(false));
    full_a.init().await;
    let tools_a = full_a.ask(json!({"jsonrpc": "2.0", "id": 1, "method": "tools/list"})).await["result"]["tools"]
        .as_array()
        .unwrap()
        .clone();
    let resources = full_a.ask(json!({"jsonrpc": "2.0", "id": 2, "method": "resources/list"})).await["result"]["resources"]
        .as_array()
        .unwrap()
        .clone();
    full_a.stop();

    assert!(tools_a.len() <= 60, "default tool ceiling exceeded: {}", tools_a.len());
    assert_eq!(resources.len(), 7, "expected 7 MCP 4.0 resources, got {}", resources.len());
    for uri in ["cocut://vault", "cocut://activity"] {
        assert!(resources.iter().any(|r| r["uri"] == uri), "missing resource {uri}");
    }

    let mut full_b = DuplexClient::start(CoCutMcp::headless(demo_session()).with_compact_tools(false));
    full_b.init().await;
    let tools_b = full_b.ask(json!({"jsonrpc": "2.0", "id": 3, "method": "tools/list"})).await["result"]["tools"]
        .as_array()
        .unwrap()
        .clone();
    full_b.stop();

    let canonical_sha = |tools: &[Value]| -> String {
        let mut map = BTreeMap::new();
        for t in tools {
            if let Some(name) = t["name"].as_str() {
                map.insert(name.to_owned(), t.clone());
            }
        }
        sha256_hex(serde_json::to_string(&map).unwrap().as_bytes())
    };
    assert_eq!(canonical_sha(&tools_a), canonical_sha(&tools_b));

    let mut compact = DuplexClient::start(CoCutMcp::headless(demo_session()).with_compact_tools(true));
    compact.init().await;
    let compact_tools = compact.ask(json!({"jsonrpc": "2.0", "id": 4, "method": "tools/list"})).await["result"]["tools"]
        .as_array()
        .unwrap()
        .clone();
    compact.stop();
    assert_eq!(compact_tools.len(), 6);
    for name in COMPACT_GATEWAY_TOOLS {
        assert!(compact_tools.iter().any(|t| t["name"] == name), "missing compact tool {name}");
    }
}

// 11. InstantRenderCache 20-minute timeline (600 x 2s segments, 1 edited) -> >99% hit, >10x speedup, bounded LRU
#[test]
fn stress_11_instant_render_cache_600_segments_and_lru_cap() {
    assert!((DEFAULT_SEGMENT_SECS - 2.0).abs() < f64::EPSILON);
    let mut cache = InstantRenderCache::new(1024 * 1024); // 1 MiB cap
    let mut keys = Vec::with_capacity(600);
    for idx in 0..600u32 {
        let hash = InstantRenderCache::compute_segment_hash(&[b"seg", &idx.to_le_bytes(), b"v1"]);
        let key = SegmentKey {
            segment_index: idx,
            start_tick: (idx as i64) * 2000,
            end_tick: ((idx as i64) + 1) * 2000,
            width: 1920,
            height: 1080,
            fps_num: 24,
            fps_den: 1,
            codec: "h264".into(),
            content_hash: hash,
        };
        cache.put_segment(key.clone(), vec![(idx & 0xFF) as u8; 512]);
        keys.push(key);
    }
    assert_eq!(cache.segment_count(), 600);
    assert!(cache.bytes_resident() <= 1024 * 1024);

    // Edit only segment #300.
    keys[300].content_hash = InstantRenderCache::compute_segment_hash(&[b"seg", &300u32.to_le_bytes(), b"v2-edited"]);
    let plan = cache.plan_export(&keys);
    assert_eq!(plan.total_segments, 600);
    assert_eq!(plan.copy_through_segments, 599);
    assert_eq!(plan.dirty_segments, 1);
    assert!(plan.cache_hit_ratio > 0.99, "hit ratio too low: {}", plan.cache_hit_ratio);
    assert!(plan.estimated_speedup_x > 10.0, "speedup too low: {}", plan.estimated_speedup_x);
    assert_eq!(plan.items[300].action, SegmentPlanAction::RenderDirty);
    assert_eq!(plan.items[0].action, SegmentPlanAction::CopyThrough);

    // Verify bounded LRU eviction cap.
    let mut tiny = InstantRenderCache::new(1024);
    for i in 0..10u32 {
        let k = SegmentKey {
            segment_index: i,
            start_tick: (i as i64) * 2000,
            end_tick: ((i as i64) + 1) * 2000,
            width: 1280,
            height: 720,
            fps_num: 24,
            fps_den: 1,
            codec: "h264".into(),
            content_hash: InstantRenderCache::compute_segment_hash(&[&i.to_le_bytes()]),
        };
        tiny.put_segment(k, vec![i as u8; 256]);
        assert!(tiny.bytes_resident() <= 1024);
    }
    assert!(tiny.segment_count() <= 4);
}

// 12. PackStudio .cocut-pack creation, SHA-256 verification, tamper & traversal rejection, install
#[test]
fn stress_12_pack_studio_bundle_verify_tamper_traversal_install() {
    assert_eq!(PACK_EXTENSION, "cocut-pack");
    let raw_assets: [(&str, PackAssetKind, &[u8]); 5] = [
        ("shaders/obsidian.wgsl", PackAssetKind::NodeLabShader, b"@fragment fn fs() -> vec4<f32> { return vec4<f32>(0.2, 0.5, 0.9, 1.0); }"),
        ("blueprints/hook.json", PackAssetKind::CopyNinjaBlueprint, br#"{"name":"hook"}"#),
        ("rooms/archive.json", PackAssetKind::DocuForgeRoom, br#"{"room":"evidence"}"#),
        ("illusions/portal.json", PackAssetKind::StageMapIllusion, br#"{"mode":"portal"}"#),
        ("recipes/lower_third.json", PackAssetKind::McpRecipe, br#"{"cmd":"caption.add"}"#),
    ];
    let bundle = build_pack_bundle(
        "obsidian-fx-pack",
        "Obsidian FX Pack",
        "CoCut Studio",
        "1.3.0",
        &raw_assets,
    )
    .unwrap();
    assert!(verify_pack_integrity(&bundle).is_ok());

    // Tampered asset payload must be rejected.
    let mut bad_asset = bundle.clone();
    bad_asset.assets[0].data_base64.push_str("AAAA");
    assert!(verify_pack_integrity(&bad_asset).is_err());

    // Tampered bundle SHA-256 must be rejected.
    let mut bad_hash = bundle.clone();
    bad_hash.bundle_sha256 = "0".repeat(64);
    assert!(verify_pack_integrity(&bad_hash).is_err());

    // Path traversal, absolute path, ADS colon, and backslash escapes must be rejected.
    for bad_path in ["../escape.wgsl", "/etc/passwd", "mod:ads.json", r"dir\escape.json"] {
        let res = build_pack_bundle(
            "bad-pack",
            "Bad Pack",
            "Attacker",
            "1.0.0",
            &[(bad_path, PackAssetKind::McpRecipe, b"{}")],
        );
        assert!(res.is_err(), "expected traversal rejection for `{bad_path}`");
    }

    let tmp = TempDir::new().unwrap();
    let installed = install_pack_into_dir(&bundle, tmp.path()).unwrap();
    assert_eq!(installed.len(), 5);
    for path in installed {
        assert!(path.exists(), "installed file missing: {}", path.display());
        assert!(path.starts_with(tmp.path().join("packs").join("obsidian-fx-pack")));
    }
}

// 13. Delta Auto-Updater SHA256SUMS.txt parsing, digest check & 64 KiB patch round-trip (>= 60% savings)
#[test]
fn stress_13_delta_updater_sha256sums_and_64k_patch_roundtrip() {
    let mut old_bin = vec![0u8; CHUNK_SIZE_BYTES * 16]; // 1 MiB
    for (i, b) in old_bin.iter_mut().enumerate() {
        let chunk = i / CHUNK_SIZE_BYTES;
        *b = ((chunk * 31 + (i % 251)) & 0xFF) as u8;
    }
    let mut new_bin = old_bin.clone();
    // Mutate only chunk #7.
    let start = CHUNK_SIZE_BYTES * 7;
    for b in &mut new_bin[start..start + 4096] {
        *b ^= 0x5A;
    }

    let (plan, patch) = plan_and_build_delta_update("1.2.0", "1.3.0", &old_bin, &new_bin).unwrap();
    assert!(plan.use_delta);
    assert!(plan.savings_pct >= 60.0, "expected >=60% savings, got {:.1}%", plan.savings_pct);
    assert_eq!(plan.target_sha256, sha256_hex(&new_bin));

    let rebuilt = apply_binary_delta(&old_bin, &patch).unwrap();
    assert_eq!(rebuilt, new_bin);

    let sums_text = format!(
        "# CoCut v1.3.0 checksums\n{}  CoCut.exe\n{} *CoCut-linux-x64\nmalformed line skipped\n",
        sha256_hex(&new_bin),
        sha256_hex(&old_bin),
    );
    let entries = parse_sha256sums(&sums_text);
    assert_eq!(entries.len(), 2);
    assert!(verify_bytes_against_sums("CoCut.exe", &new_bin, &entries).is_ok());
    assert!(verify_bytes_against_sums("CoCut-linux-x64", &old_bin, &entries).is_ok());

    let mut corrupted = new_bin.clone();
    corrupted[0] ^= 0xFF;
    assert!(verify_bytes_against_sums("CoCut.exe", &corrupted, &entries).is_err());
}

// 14. 500-frame X-Ray Vision throughput benchmark (< 3 ms avg per 320x180 frame, finite values, 0 panics)
#[test]
fn stress_14_xray_500_frame_throughput_benchmark() {
    let frame_a = crisp_centered_frame(320, 180);
    let mut frame_b = frame_a.clone();
    fill_rect(&mut frame_b, 320, 180, 120, 70, 64, 32, [16, 185, 129, 255]);

    let t0 = Instant::now();
    for i in 0..500usize {
        let (cur, prev) = if (i % 2) == 0 {
            (&frame_a, Some(frame_b.as_slice()))
        } else {
            (&frame_b, Some(frame_a.as_slice()))
        };
        let r = xray_inspect_frame(320, 180, cur, prev, Some("16:9"));
        assert!(r.score <= 100);
        assert!(r.mean_luma.is_finite());
        assert!(r.luma_std_dev.is_finite());
        assert!(r.sharpness_score.is_finite());
        assert!(r.estimated_contrast_ratio.is_finite());
        assert!(r.quadrant_clutter_3x3.iter().all(|v| v.is_finite()));
    }
    let avg_ms = (t0.elapsed().as_secs_f64() * 1000.0) / 500.0;
    assert!(
        avg_ms < 3.0,
        "X-Ray throughput too slow: {avg_ms:.3} ms avg over 500 frames (budget < 3.0 ms)"
    );
}
