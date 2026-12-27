//! CoCut v1.2.0 MCP 3.0 Zero-Waste Token Saver, Timelapse Reel, 18-Studio Presets
//! & StageMap WiFi Companion Stress Suite (`crates/cocut-stress-tests/tests/v1_2_mcp3_stress.rs`).

#![forbid(unsafe_code)]

use std::collections::BTreeMap;
use std::time::Instant;

use cocut_automation::CoCutMcp;
use cocut_automation::http_transport::serve_http_listener;
use cocut_automation::mcp_v3::{
    COMPACT_GATEWAY_TOOLS, CompiledRecipe, McpV3TokenEngine, TokenSavingsLedger,
    crop_rgba_roi, encode_toon_table, hamming_distance_u64, parse_roi_spec,
    snap_vision_tile_dim,
};
use cocut_craft::{
    CinemaCameraRig, CreationTimelapseRecorder, RgbaFrame, StudioLightingDesk,
    StudioLightingPreset, TimelapseConfig, TimelapseDuration, TimelapseExportFormat,
};
use cocut_engine::Session;
use serde_json::{Value, json};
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
                    "clientInfo": { "name": "v12-mcp3-stress", "version": "1.2.0" }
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

#[tokio::test(flavor = "multi_thread")]
async fn stress_01_compact_6_tool_gateway_and_80pct_reduction() {
    let mut full = DuplexClient::start(CoCutMcp::headless(demo_session()).with_compact_tools(false));
    full.init().await;
    let full_tools = full.ask(json!({"jsonrpc": "2.0", "id": 1, "method": "tools/list"})).await["result"]["tools"].clone();
    full.stop();

    let mut compact = DuplexClient::start(CoCutMcp::headless(demo_session()).with_compact_tools(true));
    compact.init().await;
    let compact_tools = compact.ask(json!({"jsonrpc": "2.0", "id": 2, "method": "tools/list"})).await["result"]["tools"].clone();

    let compact_arr = compact_tools.as_array().unwrap();
    assert_eq!(compact_arr.len(), 6);
    for name in COMPACT_GATEWAY_TOOLS {
        assert!(compact_arr.iter().any(|t| t["name"] == name), "missing gateway tool {name}");
    }

    let full_bytes = serde_json::to_string(&full_tools).unwrap().len();
    let compact_bytes = serde_json::to_string(&compact_tools).unwrap().len();
    let reduction = 1.0 - (compact_bytes as f64 / full_bytes as f64);
    assert!(reduction >= 0.80, "expected >=80% reduction, got {:.1}% ({compact_bytes} vs {full_bytes})", reduction * 100.0);

    // Full underlying routes remain callable even in compact mode.
    let seq = compact
        .ask(json!({"jsonrpc": "2.0", "id": 3, "method": "tools/call", "params": {"name": "sequence_inspect", "arguments": {}}}))
        .await;
    assert_eq!(seq["result"]["isError"], json!(false), "{seq}");
    let df = compact
        .ask(json!({"jsonrpc": "2.0", "id": 4, "method": "tools/call", "params": {"name": "docuforge_run", "arguments": {"command": "docu.listStudios"}}}))
        .await;
    assert_eq!(df["result"]["isError"], json!(false), "{df}");
    compact.stop();
}

#[test]
fn stress_02_discover_fast_1000_queries_sub_half_ms() {
    let eng = McpV3TokenEngine::new();
    let queries = [
        ("crime scene mannequin", Some("docuforge")),
        ("keystone homography", Some("stagemap")),
        ("beat sync cut", None),
        ("lip sync viseme", Some("anim2d")),
        ("token metrics", None),
    ];
    let start = Instant::now();
    for i in 0..1000usize {
        let (q, studio) = queries[i % queries.len()];
        let res = eng.discover_fast(q, studio, 3);
        assert!(res["matched"].as_u64().unwrap_or(0) >= 1, "query `{q}` returned 0 hits");
    }
    let avg_ms = start.elapsed().as_secs_f64() * 1000.0 / 1000.0;
    assert!(avg_ms < 0.5 || cfg!(debug_assertions), "avg discovery too slow: {avg_ms:.3} ms");
}

#[test]
fn stress_03_state_rev_delta_cursor_500_mutations() {
    let mut eng = McpV3TokenEngine::new();
    for i in 0..500usize {
        eng.record_delta("docuforge_run", "docuforge", &format!("step {i}"), vec!["scene".into()]);
    }
    assert_eq!(eng.state_rev, 501);
    let full = serde_json::to_string(&eng.diff_since(0)).unwrap();
    let tail = eng.diff_since(496);
    assert_eq!(tail["delta_count"], json!(5));
    let tail_s = serde_json::to_string(&tail).unwrap();
    let reduction = 1.0 - (tail_s.len() as f64 / full.len().max(1) as f64);
    assert!(reduction >= 0.70, "expected >=70% delta reduction, got {:.1}%", reduction * 100.0);
}

#[test]
fn stress_04_toon_table_compression_200_rows() {
    let headers = ["id", "studio", "start_sec", "duration_sec", "status"];
    let mut rows = Vec::with_capacity(200);
    let mut json_rows = Vec::with_capacity(200);
    for i in 0..200usize {
        let r = vec![
            format!("clip_{i:03}"),
            "docuforge".to_owned(),
            format!("{:.2}", i as f64 * 1.5),
            "1.50".to_owned(),
            "ready".to_owned(),
        ];
        json_rows.push(json!({
            "id": r[0],
            "studio": r[1],
            "start_sec": r[2],
            "duration_sec": r[3],
            "status": r[4],
        }));
        rows.push(r);
    }
    let pretty = serde_json::to_string_pretty(&json_rows).unwrap();
    let toon = encode_toon_table("clips", &headers, &rows);
    let reduction = 1.0 - (toon.len() as f64 / pretty.len().max(1) as f64);
    assert!(reduction >= 0.60, "expected >=60% TOON compression, got {:.1}%", reduction * 100.0);
}

#[test]
fn stress_05_vision_phash_skip_roi_crop_and_tile_snap() {
    let mut eng = McpV3TokenEngine::new();
    let mut frame_a = Vec::with_capacity(64 * 36 * 4);
    for y in 0..36u8 {
        for x in 0..64u8 {
            frame_a.extend_from_slice(&[x * 3, y * 5, 120, 255]);
        }
    }
    let (skip1, id1, h1, _) = eng.check_or_record_vision(64, 36, &frame_a, false);
    assert!(!skip1 && id1 == 1);
    let (skip2, id2, h2, dist) = eng.check_or_record_vision(64, 36, &frame_a, false);
    assert!(skip2 && id2 == 1 && dist == 0 && hamming_distance_u64(h1, h2) == 0);

    let frame_b: Vec<u8> = frame_a.iter().map(|b| 255u8.saturating_sub(*b)).collect();
    let (skip3, id3, _, _) = eng.check_or_record_vision(64, 36, &frame_b, false);
    assert!(!skip3 && id3 == 2);

    assert_eq!(snap_vision_tile_dim(200), 384);
    assert_eq!(snap_vision_tile_dim(480), 512);
    assert_eq!(snap_vision_tile_dim(720), 768);
    assert_eq!(snap_vision_tile_dim(1440), 1024);

    let roi = parse_roi_spec("8,4,20,12", 64, 36).unwrap();
    let (cw, ch, cropped) = crop_rgba_roi(64, 36, &frame_a, roi.0, roi.1, roi.2, roi.3);
    assert_eq!((cw, ch), (20, 12));
    assert_eq!(cropped.len(), 20 * 12 * 4);
}

#[test]
fn stress_06_project_and_budget_json_1000_rows_pagination() {
    let mut eng = McpV3TokenEngine::new();
    let big: Vec<Value> = (0..1000usize)
        .map(|i| json!({"id": i, "title": format!("Item number {i}"), "noise": "xxxxxxxxxxxx"}))
        .collect();
    let fields = vec!["id".to_owned(), "title".to_owned()];
    let p1 = eng.project_and_budget_json(&Value::Array(big), Some(&fields), Some(256), None);
    assert_eq!(p1["truncated"], json!(true));
    let mut cursor = p1["next_cursor"].as_str().map(str::to_owned);
    let mut seen = p1["items"].as_array().unwrap().len();
    let mut pages = 1usize;
    while let Some(cur) = cursor {
        let next = eng.project_and_budget_json(&Value::Null, None, Some(256), Some(&cur));
        seen += next["items"].as_array().unwrap().len();
        cursor = next["next_cursor"].as_str().map(str::to_owned);
        pages += 1;
        assert!(pages < 500);
    }
    assert_eq!(seen, 1000);
}

#[test]
fn stress_07_compiled_recipes_100_executions() {
    let mut eng = McpV3TokenEngine::new();
    eng.save_recipe(CompiledRecipe {
        name: "docu_lower_third".into(),
        description: "Add lower-third caption and color pass".into(),
        placeholders: vec!["title".into(), "color".into()],
        steps_json: json!([
            {"cmd": "caption.add", "text": "{{title}}", "color": "{{color}}"}
        ]),
    })
    .unwrap();
    for i in 0..100usize {
        let mut vars = BTreeMap::new();
        vars.insert("title".into(), format!("Chapter {i}"));
        vars.insert("color".into(), "#3B82F6".into());
        let compiled = eng.call_recipe("docu_lower_third", &vars).unwrap();
        let text = compiled.to_string();
        assert!(text.contains(&format!("Chapter {i}")));
        assert!(text.contains("#3B82F6"));
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn stress_08_http_batch_jsonrpc_and_metrics_loopback() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap().to_string();
    let server = CoCutMcp::headless(demo_session()).with_compact_tools(true);
    let task = tokio::spawn(serve_http_listener(server, listener));

    let batch = json!([
        {
            "jsonrpc": "2.0",
            "id": 1,
            "method": "initialize",
            "params": {
                "protocolVersion": "2025-06-18",
                "capabilities": {},
                "clientInfo": { "name": "batch-stress", "version": "1.2.0" }
            }
        },
        {"jsonrpc": "2.0", "id": 2, "method": "tools/list"},
        {"jsonrpc": "2.0", "id": 3, "method": "tools/call", "params": {"name": "doc_inspect", "arguments": {}}}
    ])
    .to_string();
    let req = format!(
        "POST /mcp HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{batch}",
        batch.len()
    );
    let (st, body) = raw_http(&addr, &req).await;
    assert_eq!(st, 200);
    let arr: Vec<Value> = serde_json::from_str(&body).unwrap();
    assert_eq!(arr.len(), 3);
    assert_eq!(arr[1]["result"]["tools"].as_array().unwrap().len(), 6);
    assert_eq!(arr[2]["result"]["isError"], json!(false));

    let (mst, mbody) = raw_http(&addr, "GET /metrics HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n").await;
    assert_eq!(mst, 200);
    let metrics: Value = serde_json::from_str(&mbody).unwrap();
    assert!(metrics.get("ledger").is_some(), "{metrics}");

    task.abort();
}

#[test]
fn stress_09_token_savings_ledger_cumulative_80pct() {
    let mut ledger = TokenSavingsLedger::default();
    for i in 0..100usize {
        ledger.record_exchange(24_000, 2_400, 120, i % 3 == 0);
    }
    assert_eq!(ledger.total_calls, 100);
    assert!(ledger.savings_pct >= 80.0, "savings_pct too low: {}", ledger.savings_pct);
    assert!(ledger.vision_skips > 30);
    assert!(ledger.tokens_saved > 0);
}

#[test]
fn stress_10_timelapse_build_process_reel_all_4_formats() {
    let mut rec = CreationTimelapseRecorder::new(TimelapseConfig {
        base_interval_ms: 0,
        ..TimelapseConfig::default()
    });
    for i in 0..6u64 {
        let frame = RgbaFrame::filled(32, 18, [(i * 40) as u8, 90, 180, 255]).unwrap();
        let _ = rec.record(i * 1500, format!("Step {i}"), &frame).unwrap();
    }
    for fmt in TimelapseExportFormat::ALL {
        let manifest = rec.build_process_reel(TimelapseDuration::S15, 24, fmt, "v1.2 Demo Reel").unwrap();
        assert_eq!(manifest.format, fmt);
        assert!(manifest.frame_count > 0);
        assert!(manifest.estimated_bytes > 0);
        assert!(manifest.y4m_header.starts_with("YUV4MPEG2"));
        assert_eq!(manifest.eased_source_indices.len(), manifest.frame_count);
    }
}

#[test]
fn stress_11_lighting_presets_6_and_camera_rigs_18_studios() {
    assert_eq!(StudioLightingPreset::ALL.len(), 6);
    for preset in StudioLightingPreset::ALL {
        let desk = StudioLightingDesk::from_preset(preset);
        assert!(!preset.label().is_empty());
        let _ = format!("{desk:?}");
    }
    let all_18_slugs = [
        "sequence", "composition", "photo", "vector", "develop", "sculpt3d",
        "soundforge", "animate2d", "layoutdeck", "nodelab", "storyboard", "whiteboard",
        "typeforge", "cartography", "assetvault", "creatorpack", "docuforge", "stagemap",
    ];
    for slug in all_18_slugs {
        let rig = CinemaCameraRig::for_studio_slug(slug);
        let _ = format!("{rig:?}");
    }
}
