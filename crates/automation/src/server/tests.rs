use super::*;

#[test]
fn render_scale_zero_means_no_limit() {
    assert_eq!(render_scale(0, 1920, 1080), 1.0);
    assert_eq!(render_scale(960, 1920, 1080), 0.5);
    assert_eq!(render_scale(960, 640, 360), 1.0);
    assert_eq!(render_scale(960, 0, 0), 1.0);
}

#[tokio::test]
async fn headless_commands_and_render() {
    let mut s = Session::default();
    s.execute("file.openDemoProject", json!({})).unwrap();
    let m = CoCutMcp::headless(s);
    let v = m.run("sequence.addEditAllTracks", json!({"seconds": 2.0})).await.unwrap();
    assert!(v["cuts"].as_u64().unwrap() >= 2);
    let r = m.render_frame(Parameters(RenderParams { seconds: Some(1.0), max_side: Some(320) })).await.unwrap();
    assert_ne!(r.is_error, Some(true));
}

/// `render_frame` / `render_preview` are annotated read-only (#114): rendering at `seconds`
/// leaves the playhead, and the selection that follows it, where they were, and still renders
/// the frame at `seconds`.
#[tokio::test]
async fn rendering_at_a_time_does_not_move_the_playhead() {
    let m = CoCutMcp::headless(demo());
    m.run("sequence.selectionFollowsPlayhead", json!({"on": true})).await.unwrap();
    m.run("playhead.set", json!({"seconds": 1.0})).await.unwrap();
    let before = m.run("sequence.inspect", json!({})).await.unwrap();
    let png = |r: CallToolResult| serde_json::to_string(&r.content).unwrap();
    let at_playhead = png(m.render_frame(Parameters(RenderParams { seconds: None, max_side: Some(64) })).await.unwrap());
    for seconds in [5.0, 8.0] {
        let r = m.render_frame(Parameters(RenderParams { seconds: Some(seconds), max_side: Some(64) })).await.unwrap();
        assert_ne!(png(r), at_playhead, "renders the frame at {seconds} s");
        m.render_preview(Parameters(RenderParams { seconds: Some(seconds), max_side: Some(64) })).await.unwrap();
    }
    let after = m.run("sequence.inspect", json!({})).await.unwrap();
    assert_eq!(after["playhead"], before["playhead"]);
    assert_eq!(after["selection"], before["selection"]);
}

/// One request/response exchange over `serve_io`, as an MCP client sees it.
struct Client {
    tx: tokio::io::DuplexStream,
    rx: tokio::io::Lines<tokio::io::BufReader<tokio::io::DuplexStream>>,
}

impl Client {
    fn start(s: Session) -> Self {
        use tokio::io::AsyncBufReadExt;
        let (tx, server_in) = tokio::io::duplex(1 << 22);
        let (server_out, rx) = tokio::io::duplex(1 << 22);
        tokio::spawn(CoCutMcp::headless(s).serve_io(server_in, server_out));
        Self { tx, rx: tokio::io::BufReader::new(rx).lines() }
    }
    async fn send(&mut self, line: &str) {
        use tokio::io::AsyncWriteExt;
        self.tx.write_all(format!("{line}\n").as_bytes()).await.unwrap();
    }
    async fn next(&mut self) -> Value {
        serde_json::from_str(&self.rx.next_line().await.unwrap().unwrap()).unwrap()
    }
    async fn ask(&mut self, msg: Value) -> Value {
        self.send(&msg.to_string()).await;
        self.next().await
    }
    async fn init(&mut self) -> Value {
        let r = self.ask(json!({"jsonrpc":"2.0","id":0,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"t","version":"1"}}})).await;
        self.send(&json!({"jsonrpc":"2.0","method":"notifications/initialized"}).to_string()).await;
        r
    }
    async fn call(&mut self, id: u64, name: &str, arguments: Value) -> Value {
        self.ask(json!({"jsonrpc":"2.0","id":id,"method":"tools/call","params":{"name":name,"arguments":arguments}})).await
    }
}

/// #499: `media_import` takes `paths` (a required array), and forwards `bin` / `image_sequence` to `file.import`.
#[test]
fn media_import_schema_and_params() {
    let m = CoCutMcp::headless(Session::default());
    let def = m.tool_router.get("media_import").unwrap();
    let schema = Value::Object((*def.input_schema).clone());
    assert_eq!(schema["properties"]["paths"]["type"], "array", "{schema}");
    assert!(schema["required"].as_array().unwrap().iter().any(|r| r == "paths"), "{schema}");
    let p: MediaImportParams = serde_json::from_value(json!({"paths": ["/a.png"], "bin": 7, "image_sequence": true})).unwrap();
    assert_eq!(media_import_params(p), json!({"paths": ["/a.png"], "bin": 7, "imageSequence": true}));
    let p: MediaImportParams = serde_json::from_value(json!({"paths": ["/a.wav"]})).unwrap();
    assert_eq!(media_import_params(p), json!({"paths": ["/a.wav"]}));
    assert!(serde_json::from_value::<MediaImportParams>(json!({"text": "/a.wav"})).is_err());
}

fn demo() -> Session {
    let mut s = Session::default();
    s.execute("file.openDemoProject", json!({})).unwrap();
    s
}

/// Every listed tool has a title and the four hints, and the core tools are listed.
#[tokio::test(flavor = "multi_thread")]
async fn tools_are_titled_and_annotated() {
    let mut c = Client::start(demo());
    let init = c.init().await;
    assert_eq!(init["result"]["serverInfo"]["name"], "cocut");
    let tools = c.ask(json!({"jsonrpc":"2.0","id":1,"method":"tools/list"})).await["result"]["tools"].as_array().cloned().unwrap();
    for t in &tools {
        assert!(t["title"].is_string(), "{} has no title", t["name"]);
        for h in ["readOnlyHint", "destructiveHint", "idempotentHint", "openWorldHint"] {
            assert!(t["annotations"][h].is_boolean(), "{} lacks {h}", t["name"]);
        }
    }
    let names: Vec<&str> = tools.iter().filter_map(|t| t["name"].as_str()).collect();
    for want in ["command_list", "command_run", "command_batch", "doc_inspect", "render_preview", "project_inspect", "render_frame", "ui_click"] {
        assert!(names.contains(&want), "{want} not listed");
    }
    let ro = |n: &str| tools.iter().find(|t| t["name"] == n).map(|t| t["annotations"]["readOnlyHint"].clone());
    assert_eq!((ro("command_list"), ro("command_run")), (Some(json!(true)), Some(json!(false))));
}

/// Strict arguments, malformed JSON, batch, doc_inspect and render_preview over the raw line
/// protocol.
#[tokio::test(flavor = "multi_thread")]
async fn strict_arguments_and_parse_errors() {
    let mut c = Client::start(demo());
    c.init().await;
    let r = c.call(1, "command_list", json!({"filter": "razor", "enabled_only": true})).await;
    assert!(r["result"]["content"][0]["text"].as_str().unwrap().contains("timeline.razor"), "{r}");
    // an unknown argument names itself and the accepted ones
    let r = c.call(2, "command_list", json!({"filtr": "x"})).await;
    assert_eq!(r["error"]["code"], -32602, "{r}");
    let m = r["error"]["message"].as_str().unwrap();
    assert!(m.contains("\"filtr\"") && m.contains("filter") && m.contains("enabled_only"), "{m}");
    let r = c.call(3, "doc_inspect", json!({"verbose": true})).await;
    assert_eq!(r["error"]["code"], -32602, "{r}");
    // command params stay free-form
    let r = c.call(4, "command_run", json!({"id": "playhead.set", "params": {"seconds": 0.5}})).await;
    assert_eq!(r["result"]["isError"], false, "{r}");
    // malformed JSON: a parse error, and the server keeps serving
    c.send("{\"jsonrpc\": \"2.0\", \"id\": 5, BROKEN").await;
    let r = c.next().await;
    assert_eq!((r["error"]["code"].as_i64(), r["id"].is_null()), (Some(-32700), true), "{r}");
    let r = c.ask(json!({"jsonrpc":"2.0","id":6,"method":"ping"})).await;
    assert!(r["result"].is_object(), "{r}");
    // batch: stops at the first failure and reports both
    let r = c.call(7, "command_batch", json!({"steps": [{"id": "playhead.set", "params": {"seconds": 0.5}}, {"id": "no.such"}, {"id": "playhead.set"}]})).await;
    assert_eq!(r["result"]["isError"], true, "{r}");
    let v: Value = serde_json::from_str(r["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!((v["completed"].as_u64(), v["failed"].as_u64(), v["results"].as_array().map(Vec::len)), (Some(1), Some(1), Some(2)), "{v}");
    let r = c.call(8, "doc_inspect", json!({})).await;
    let v: Value = serde_json::from_str(r["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
    assert!(v["project"].is_object() && v["sequence"].is_object(), "{v}");
    let r = c.call(9, "render_preview", json!({"max_side": 64})).await;
    assert_eq!(r["result"]["content"][0]["type"], "image", "{r}");
}

/// `cocut://document` and `cocut://commands` are listed and readable as JSON.
#[tokio::test(flavor = "multi_thread")]
async fn resources_document_and_commands() {
    let mut c = Client::start(demo());
    let init = c.init().await;
    assert!(init["result"]["capabilities"]["resources"].is_object(), "{init}");
    assert!(init["result"]["instructions"].as_str().unwrap().contains("doc_inspect"), "{init}");
    let r = c.ask(json!({"jsonrpc":"2.0","id":1,"method":"resources/list"})).await;
    let uris: Vec<&str> = r["result"]["resources"].as_array().unwrap().iter().filter_map(|x| x["uri"].as_str()).collect();
    assert_eq!(uris, [DOCUMENT_URI, COMMANDS_URI, SELECTION_URI, MEMORY_URI, METRICS_URI, VAULT_URI, ACTIVITY_URI], "{r}");
    let r = c.ask(json!({"jsonrpc":"2.0","id":2,"method":"resources/read","params":{"uri":DOCUMENT_URI}})).await;
    assert_eq!(r["result"]["contents"][0]["mimeType"], "application/json", "{r}");
    let v: Value = serde_json::from_str(r["result"]["contents"][0]["text"].as_str().unwrap()).unwrap();
    assert!(v["project"].is_object() && v["sequence"].is_object(), "{v}");
    let r = c.ask(json!({"jsonrpc":"2.0","id":3,"method":"resources/read","params":{"uri":COMMANDS_URI}})).await;
    assert!(r["result"]["contents"][0]["text"].as_str().unwrap().contains("timeline.razor"), "{r}");
    let r = c.ask(json!({"jsonrpc":"2.0","id":4,"method":"resources/read","params":{"uri":SELECTION_URI}})).await;
    assert!(r["result"]["contents"][0]["text"].as_str().unwrap().contains("activeStudio"), "{r}");
    let r = c.ask(json!({"jsonrpc":"2.0","id":5,"method":"resources/read","params":{"uri":MEMORY_URI}})).await;
    assert!(r["result"]["contents"][0]["text"].as_str().unwrap().contains("palette_hex"), "{r}");
    let r = c.ask(json!({"jsonrpc":"2.0","id":6,"method":"resources/read","params":{"uri":METRICS_URI}})).await;
    assert!(r["result"]["contents"][0]["text"].as_str().unwrap().contains("state_rev"), "{r}");
    let r = c.ask(json!({"jsonrpc":"2.0","id":7,"method":"resources/read","params":{"uri":VAULT_URI}})).await;
    assert!(r["result"]["contents"][0]["text"].as_str().unwrap().contains("entries"), "{r}");
    let r = c.ask(json!({"jsonrpc":"2.0","id":8,"method":"resources/read","params":{"uri":ACTIVITY_URI}})).await;
    assert!(r["result"]["contents"][0]["text"].as_str().unwrap().contains("recent_activity"), "{r}");
    let r = c.ask(json!({"jsonrpc":"2.0","id":9,"method":"resources/read","params":{"uri":"cocut://nope"}})).await;
    assert!(r["error"]["code"].is_i64(), "{r}");
}

/// MCP 2026-07-28 clients (current Claude Code) negotiate per request and reject list and read
/// results without `resultType`, `ttlMs` and `cacheScope`; sessions that negotiated an older
/// revision through `initialize` get the old shape.
#[tokio::test(flavor = "multi_thread")]
async fn modern_clients_get_result_type_and_cache_hints() {
    let mut c = Client::start(Session::default());
    let meta = json!({
        "io.modelcontextprotocol/protocolVersion": "2026-07-28",
        "io.modelcontextprotocol/clientInfo": {"name": "t", "version": "1"},
        "io.modelcontextprotocol/clientCapabilities": {},
    });
    let r = c.ask(json!({"jsonrpc":"2.0","id":1,"method":"server/discover","params":{"_meta":meta}})).await;
    assert!(r["result"]["supportedVersions"].as_array().unwrap().contains(&json!("2026-07-28")), "{r}");
    for (id, method, params) in [
        (2, "tools/list", json!({"_meta": meta})),
        (3, "resources/list", json!({"_meta": meta})),
        (4, "resources/read", json!({"_meta": meta, "uri": DOCUMENT_URI})),
    ] {
        let r = c.ask(json!({"jsonrpc":"2.0","id":id,"method":method,"params":params})).await;
        assert_eq!(r["result"]["resultType"], "complete", "{method}: {r}");
        assert!(r["result"]["ttlMs"].is_u64(), "{method}: {r}");
        assert!(matches!(r["result"]["cacheScope"].as_str(), Some("public" | "private")), "{method}: {r}");
    }
    let mut c = Client::start(Session::default());
    c.init().await;
    for (id, method, params) in [(2, "tools/list", json!({})), (3, "resources/list", json!({})), (4, "resources/read", json!({"uri": DOCUMENT_URI}))] {
        let r = c.ask(json!({"jsonrpc":"2.0","id":id,"method":method,"params":params})).await;
        assert!(r["result"].is_object() && r["result"].get("resultType").is_none() && r["result"].get("ttlMs").is_none(), "{method}: {r}");
    }
}

/// docs/agents.md § Long exports: a blocking export reports `notifications/progress` for its
/// token (none without one), answers `ping` meanwhile, and `notifications/cancelled` stops
/// it, deletes the partial file and sends no response.
#[tokio::test(flavor = "multi_thread")]
async fn export_progress_and_cancel() {
    let dir = std::env::temp_dir().join(format!("cocut-mcp-progress-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut c = Client::start(demo());
    c.init().await;
    let export = |id: u64, name: &str, token: Option<Value>, seconds: f64| {
        let path = dir.join(name).to_string_lossy().to_string();
        let params = json!({"path": path, "format": "h264", "width": 640, "height": 360, "audio": false, "range": "custom", "startSeconds": 0, "endSeconds": seconds, "wait": true});
        let mut call =
            json!({"jsonrpc":"2.0","id":id,"method":"tools/call","params":{"name":"command_run","arguments":{"id":"file.exportMedia","params":params}}});
        if let Some(t) = token {
            call["params"]["_meta"] = json!({"progressToken": t});
        }
        call.to_string()
    };
    // no token: no notifications, the same response as before
    c.send(&export(1, "quiet.mp4", None, 0.5)).await;
    let m = c.next().await;
    assert_eq!((m["id"].as_u64(), &m["result"]["isError"]), (Some(1), &json!(false)), "{m}");
    // progress, strictly increasing, with a total; ping answered while the export runs. The
    // job is polled every 100 ms, so a fast machine finishes a short export within one poll:
    // a longer one is tried until the export outlasts a few polls.
    let (mut notes, mut pong) = (0, false);
    for (attempt, seconds) in [1.0, 4.0, 16.0].into_iter().enumerate() {
        let (id, ping, name) = (20 + attempt as u64, 30 + attempt as u64, format!("a{attempt}.mp4"));
        c.send(&export(id, &name, Some(json!("tok")), seconds)).await;
        let (mut last, mut pinged) = (-1.0, false);
        (notes, pong) = (0, false);
        let done = loop {
            let m = c.next().await;
            if m["method"] == "notifications/progress" {
                assert_eq!(m["params"]["progressToken"], "tok", "{m}");
                let p = m["params"]["progress"].as_f64().unwrap();
                assert!(p > last && m["params"]["total"].as_f64().unwrap() >= p, "{m}");
                last = p;
                notes += 1;
                if !pinged {
                    pinged = true;
                    c.send(&json!({"jsonrpc": "2.0", "id": ping, "method": "ping"}).to_string()).await;
                }
            } else if m["id"] == ping {
                pong = true;
            } else if m["id"] == id {
                break m;
            }
        };
        assert_eq!(done["result"]["isError"], false, "{done}");
        assert!(notes >= 1, "a finished export reports its progress at least once");
        assert!(dir.join(&name).exists());
        if notes >= 2 && pong {
            break;
        }
        // the ping's answer is still on its way: read it so it cannot be taken for a later reply
        while pinged && !pong {
            pong = c.next().await["id"] == ping;
        }
        pong = false;
    }
    assert!(notes >= 2 && pong, "{notes} notifications, ping answered during the export: {pong}");
    // cancel after the first notification: no response, no partial file
    c.send(&export(4, "b.mp4", Some(json!(7)), 20.0)).await;
    loop {
        let m = c.next().await;
        assert_ne!(m["id"], 4, "finished before the cancel: {m}");
        if m["method"] == "notifications/progress" {
            break;
        }
    }
    c.send(r#"{"jsonrpc":"2.0","method":"notifications/cancelled","params":{"requestId":4}}"#).await;
    // The export stops at its next frame, which a slow machine (software rendering in a CI
    // container) can be well into: wait until the job has finished, not for a fixed time.
    let (t0, mut id) = (std::time::Instant::now(), 100u64);
    let last = loop {
        id += 1;
        c.send(&json!({"jsonrpc":"2.0","id":id,"method":"tools/call","params":{"name":"command_run","arguments":{"id":"jobs.list"}}}).to_string()).await;
        let m = loop {
            let m = c.next().await;
            assert_ne!(m["id"], 4, "no response for a cancelled request: {m}");
            if m["id"] == id {
                break m;
            }
        };
        let jobs: Value = serde_json::from_str(m["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
        let last = jobs.as_array().and_then(|a| a.last()).cloned().unwrap_or_default();
        if last["finished"] == true {
            break last;
        }
        assert!(t0.elapsed().as_secs() < 30, "the cancelled export is still running: {jobs}");
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    };
    assert_eq!(last["result"]["error"], "cancelled", "{last}");
    while dir.join("b.mp4").exists() {
        assert!(t0.elapsed().as_secs() < 30, "partial file still there");
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    // and still no response for the cancelled request
    c.send(r#"{"jsonrpc":"2.0","id":5,"method":"ping"}"#).await;
    loop {
        let m = c.next().await;
        assert_ne!(m["id"], 4, "no response for a cancelled request: {m}");
        if m["id"] == 5 {
            break;
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// A command that panicked used to poison the session lock, and every later call failed with
/// "session lock poisoned" until the server was restarted.
#[tokio::test(flavor = "multi_thread")]
async fn a_poisoned_session_lock_keeps_serving() {
    let m = CoCutMcp::headless(demo());
    let Backend::Headless(s) = &*m.backend else { panic!("headless backend") };
    let s = s.clone();
    let _ = std::thread::spawn(move || {
        let _g = s.lock().unwrap();
        panic!("a command panicked");
    })
    .join();
    let v = m.run("sequence.inspect", json!({})).await.unwrap();
    assert!(v.is_object(), "{v}");
    let r = m.render_frame(Parameters(RenderParams { seconds: Some(0.5), max_side: Some(64) })).await.unwrap();
    assert_ne!(r.is_error, Some(true));
}

/// `doc_inspect` composes `project.inspect` and `sequence.inspect` as two separate round
/// trips to the app. If the active sequence changes between them (another client, or the
/// app's own UI, switching tabs in that window), an unscoped `sequence.inspect` answers for
/// whichever sequence is active *now*, not the one `project.inspect` just reported, so the
/// pair comes back inconsistent (#1477, reproduced with a real bridge client and a flipping
/// `sequence.open` in `race_test.py`: ~300/300 calls mismatched). Pinning the second call to
/// the id the first one reported keeps `sequence`, when not null, always describing the
/// sequence `project.activeSequence` names.
#[tokio::test]
async fn doc_inspect_pins_the_sequence_to_the_reported_active_id() {
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap().to_string();
    tokio::spawn(async move {
        let (s, _) = listener.accept().await.unwrap();
        let (r, mut w) = s.into_split();
        let mut lines = tokio::io::BufReader::new(r).lines();
        while let Ok(Some(line)) = lines.next_line().await {
            let req: Value = serde_json::from_str(&line).unwrap();
            let result = match req["params"]["command"].as_str().unwrap_or_default() {
                "project.inspect" => json!({"activeSequence": 21}),
                // The app's own active sequence has since moved on to 54; only an explicit
                // `item` still gets 21's data (an unscoped call would wrongly answer for 54).
                "sequence.inspect" => json!({"id": req["params"]["params"]["item"].as_i64().unwrap_or(54)}),
                _ => Value::Null,
            };
            let line = format!("{}\n", json!({"id": req["id"], "ok": true, "result": result}));
            w.write_all(line.as_bytes()).await.unwrap();
        }
    });
    let m = CoCutMcp::bridge(&addr).unwrap();
    let v = m.document().await.unwrap();
    assert_eq!(v["project"]["activeSequence"], json!(21), "{v}");
    assert_eq!(v["sequence"]["id"], json!(21), "sequence must describe the reported active id, not whatever is active now: {v}");
}

/// `activeSequence` is a `u64` (`ItemId`'s representation; `item_p` parses the `item` param
/// with `u64_p`), so an id above `i64::MAX` must still round-trip through `document()`:
/// reading it with `as_i64` would silently return `None` and make `sequence` go null instead
/// of inspecting the (valid) id project.inspect reported.
#[tokio::test]
async fn doc_inspect_handles_an_active_sequence_id_above_i64_max() {
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt};
    const HUGE: u64 = i64::MAX as u64 + 1;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap().to_string();
    tokio::spawn(async move {
        let (s, _) = listener.accept().await.unwrap();
        let (r, mut w) = s.into_split();
        let mut lines = tokio::io::BufReader::new(r).lines();
        while let Ok(Some(line)) = lines.next_line().await {
            let req: Value = serde_json::from_str(&line).unwrap();
            let result = match req["params"]["command"].as_str().unwrap_or_default() {
                "project.inspect" => json!({"activeSequence": HUGE}),
                // Echoes back whatever `item` it was actually asked for, so the test can
                // check that `document()` asked for `HUGE` rather than nothing at all.
                "sequence.inspect" => json!({"id": req["params"]["params"]["item"]}),
                _ => Value::Null,
            };
            let line = format!("{}\n", json!({"id": req["id"], "ok": true, "result": result}));
            w.write_all(line.as_bytes()).await.unwrap();
        }
    });
    let m = CoCutMcp::bridge(&addr).unwrap();
    let v = m.document().await.unwrap();
    assert_eq!(v["project"]["activeSequence"].as_u64(), Some(HUGE), "{v}");
    assert_eq!(v["sequence"]["id"].as_u64(), Some(HUGE), "an id above i64::MAX must still be inspected, not dropped to a null sequence: {v}");
}

/// Bridge `render_frame` with `seconds` moves the app's single playhead, screenshots the single
/// Program monitor and moves the playhead back. Parallel calls (the tool is annotated read-only and
/// idempotent, so clients send them that way) interleaved those steps and got each other's frames
/// (#3837). Each call has to return the frame at its own time.
#[tokio::test]
async fn parallel_bridge_render_frames_each_return_their_own_frame() {
    use base64::Engine as _;
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt};
    let playhead = Arc::new(std::sync::atomic::AtomicI64::new(200));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap().to_string();
    let app_playhead = playhead.clone();
    tokio::spawn(async move {
        while let Ok((s, _)) = listener.accept().await {
            let playhead = app_playhead.clone();
            tokio::spawn(async move {
                let (r, mut w) = s.into_split();
                let mut lines = tokio::io::BufReader::new(r).lines();
                while let Ok(Some(line)) = lines.next_line().await {
                    let req: Value = serde_json::from_str(&line).unwrap();
                    let params = &req["params"]["params"];
                    let result = match (req["method"].as_str().unwrap_or_default(), req["params"]["command"].as_str().unwrap_or_default()) {
                        (_, "sequence.inspect") => json!({"playhead": playhead.load(std::sync::atomic::Ordering::SeqCst)}),
                        (_, "playhead.set") => {
                            let t = params["seconds"].as_f64().map(|x| x as i64).or_else(|| params["time"].as_i64()).unwrap_or(0);
                            playhead.store(t, std::sync::atomic::Ordering::SeqCst);
                            Value::Null
                        }
                        ("ui.screenshot", _) => {
                            // the monitor shows whatever the playhead is at when the screenshot is taken
                            tokio::time::sleep(std::time::Duration::from_millis(30)).await;
                            let shade = playhead.load(std::sync::atomic::Ordering::SeqCst) as u8;
                            let img = image::RgbaImage::from_pixel(1, 1, image::Rgba([shade, 0, 0, 255]));
                            img.save(req["params"]["path"].as_str().unwrap()).unwrap();
                            Value::Null
                        }
                        _ => Value::Null,
                    };
                    let line = format!("{}\n", json!({"id": req["id"], "ok": true, "result": result}));
                    w.write_all(line.as_bytes()).await.unwrap();
                }
            });
        }
    });
    let m = CoCutMcp::bridge(&addr).unwrap();
    let call = |seconds: f64| m.render_frame(Parameters(RenderParams { seconds: Some(seconds), max_side: Some(640) }));
    let results = tokio::join!(call(5.0), call(20.0), call(35.0), call(50.0));
    for (res, want) in [(results.0, 5u8), (results.1, 20), (results.2, 35), (results.3, 50)] {
        let v = serde_json::to_value(res.unwrap()).unwrap();
        let png = base64::engine::general_purpose::STANDARD.decode(v["content"][0]["data"].as_str().unwrap()).unwrap();
        let px = image::load_from_memory(&png).unwrap().to_rgba8().get_pixel(0, 0).0;
        assert_eq!(px[0], want, "frame at {want} s came from another call's playhead");
    }
    assert_eq!(playhead.load(std::sync::atomic::Ordering::SeqCst), 200, "the playhead must end where it started");
}

/// A client that floods malformed lines and never reads its output stalls its own input: parse
/// errors wait for the writer instead of piling up in memory without bound.
#[tokio::test(flavor = "multi_thread")]
async fn unread_parse_errors_stall_the_input() {
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt};
    let (mut tx, server_in) = tokio::io::duplex(4096);
    let (server_out, rx) = tokio::io::duplex(4096);
    tokio::spawn(CoCutMcp::headless(Session::default()).serve_io(server_in, server_out));
    // Each 2-byte line answers with a ~100-byte error: far more than the pipes, the read buffer and the queue hold.
    const LINES: usize = 1 << 16;
    let junk = "x\n".repeat(LINES);
    // The write stays in this task and is polled alongside the reads; a spawned task would drop `tx` on
    // completion and end the server while replies are still queued.
    let mut write = std::pin::pin!(tx.write_all(junk.as_bytes()));
    // With the output unread the server stops reading, so the write stays pending.
    let early = tokio::time::timeout(std::time::Duration::from_millis(500), &mut write).await;
    assert!(early.is_err(), "the server kept reading input while its output was not read: {early:?}");
    // Reading the output lets the input drain, and the pending write completes.
    let drain = async {
        let mut lines = tokio::io::BufReader::new(rx).lines();
        let first: Value = serde_json::from_str(&lines.next_line().await.unwrap().unwrap()).unwrap();
        assert_eq!(first["error"]["code"], -32700, "{first}");
        for n in 1..LINES {
            let got = lines.next_line().await.unwrap();
            assert!(got.is_some(), "replies stopped after {n} of {LINES}");
        }
    };
    let both = tokio::time::timeout(std::time::Duration::from_secs(120), async { tokio::join!(write, drain) });
    let (written, ()) = both.await.expect("the drain stalled: input stopped being read");
    written.expect("the pending write completes once the output is read");
}

/// When the output fails, the reader stops: the server ends instead of waiting on an input whose replies cannot be delivered.
#[tokio::test(flavor = "multi_thread")]
async fn failed_output_stops_the_reader() {
    use tokio::io::AsyncWriteExt;
    let (mut tx, server_in) = tokio::io::duplex(4096);
    let (server_out, rx) = tokio::io::duplex(4096);
    drop(rx);
    let server = tokio::spawn(CoCutMcp::headless(Session::default()).serve_io(server_in, server_out));
    tx.write_all(b"x\n").await.unwrap(); // `tx` stays open: only a failed output can end the server
    let ended = tokio::time::timeout(std::time::Duration::from_secs(30), server).await;
    assert!(ended.is_ok(), "the server kept reading after its output failed");
}

// ---- live mode: the open window through the CoCut Launcher's switch ----

use crate::bridge::tests::{TOKEN, agent_server};
use crate::live::LiveConfig;

/// A live session over the data folder `dir`, with the launcher's switch given by `allowed` and no
/// app to start.
fn live(dir: &std::path::Path, allowed: fn(&cocut_engine::autosave::Integrations) -> bool) -> CoCutMcp {
    let mut config = LiveConfig::new(dir.to_path_buf(), Box::new(|| Ok(Session::default())));
    config.allowed = allowed;
    config.default_folder = Some(dir.join("Agents"));
    CoCutMcp::live(config)
}

/// Publishes a window at `addr` in `dir`, as the app's agent link does: the token file and the
/// connection file naming it.
fn publish(dir: &std::path::Path, addr: &str) {
    let token_file = dir.join("agent-token");
    std::fs::write(&token_file, TOKEN).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&token_file, std::fs::Permissions::from_mode(0o600)).unwrap();
    }
    let port = addr.rsplit_once(':').unwrap().1.parse().unwrap();
    craft::control::agents::write_connection(dir, &craft::control::agents::Connection::new(port, token_file, "CoCut test")).unwrap();
}

/// Settings ▸ AI Integrations saved in `dir`, as the app saves them.
fn save_agent_settings(dir: &std::path::Path, settings: Value) {
    std::fs::write(dir.join("preferences.json"), json!({"integrations": settings}).to_string()).unwrap();
}

/// Switch on and the app open: tool calls land in its window, found through the connection file.
#[tokio::test]
async fn live_calls_go_to_the_open_window_while_the_switch_allows() {
    let dir = tempfile::tempdir().unwrap();
    let (addr, seen) = agent_server(TOKEN).await;
    publish(dir.path(), &addr);
    let m = live(dir.path(), |_| true);
    let r = m.ui_inspect().await.unwrap();
    assert_ne!(r.is_error, Some(true), "{r:?}");
    assert!(seen.lock().await.iter().any(|line| line["method"] == "ui.inspect"));
}

/// Switch off: the app doesn't listen (`cocut_ui_egui::agents` tests that side), so the session
/// works without a window and says why the window tools can't run, without asking to open the app.
#[tokio::test]
async fn live_without_the_switch_works_without_a_window() {
    let dir = tempfile::tempdir().unwrap();
    save_agent_settings(dir.path(), json!({"whenAppClosed": "error"}));
    let m = live(dir.path(), |_| false);
    assert!(m.run("command.list", json!({})).await.unwrap().is_array());
    let r = m.ui_inspect().await.unwrap();
    assert_eq!(r.is_error, Some(true));
    assert!(serde_json::to_string(&r.content).unwrap().contains("open CoCut window"), "{r:?}");
}

/// Switch on but the app closed (a connection file a crashed launch left, nothing listening): the
/// closed-app choice saved in CoCut's preferences decides.
#[tokio::test]
async fn live_with_the_app_closed_follows_the_saved_choice() {
    let dir = tempfile::tempdir().unwrap();
    let gone = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().to_string();
    publish(dir.path(), &gone);

    save_agent_settings(dir.path(), json!({"whenAppClosed": "error"}));
    let err = live(dir.path(), |_| true).run("command.list", json!({})).await.unwrap_err().to_string();
    assert!(err.contains("CoCut"), "{err}");

    save_agent_settings(dir.path(), json!({"whenAppClosed": "headless"}));
    assert!(live(dir.path(), |_| true).run("command.list", json!({})).await.unwrap().is_array());
}

/// `agent_folders` tells the folders the window gives agents (the person's, else the default
/// agent folder) and that CoCut doesn't hold agents to them.
#[tokio::test]
async fn agent_folders_names_the_saved_folders_and_that_they_are_not_enforced() {
    let dir = tempfile::tempdir().unwrap();
    let mine = dir.path().join("mine");
    save_agent_settings(dir.path(), json!({"readRoot": mine.to_string_lossy()}));
    let m = live(dir.path(), |_| true);
    let r = m.agent_folders().await.unwrap();
    let text = r.content[0].as_text().unwrap().text.clone();
    let v: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(v["read_folder"], json!(mine.to_string_lossy()));
    assert_eq!(v["write_folder"], json!(dir.path().join("Agents").to_string_lossy()), "an empty setting is the default agent folder");
    assert_eq!(v["confined"], json!(false));
}

/// MCP `initialize` instructions, `tools/list`, `command_list`, and live studio tool calls
/// immediately expose all 5 Creative Suite studios (Video/Edit, Motion/3D, Photo, Vector, Develop/RAW).
#[tokio::test(flavor = "multi_thread")]
async fn creative_suite_instructions_and_tools_expose_all_five_studios() {
    let mut c = Client::start(demo());
    let init = c.init().await;
    let instructions = init["result"]["instructions"].as_str().expect("initialize returns instructions");

    for studio_term in ["Video/Edit", "Motion/3D", "Photo", "Vector", "Develop"] {
        assert!(instructions.contains(studio_term), "instructions missing studio `{studio_term}`: {instructions}");
    }
    for cmd in [
        "file.newMotionComp",
        "file.newPhotoDoc",
        "file.newVectorDoc",
        "file.newPhotoLibrary",
        "clip.addSpeedRamp",
        "motion.commands",
        "motion.execute",
        "photo.commands",
        "photo.execute",
        "vector.commands",
        "vector.execute",
        "light.commands",
        "light.execute",
        "studio.placePhotoOnTimeline",
        "studio.placeVectorOnTimeline",
        "studio.placeDevelopedOnTimeline",
        "studio.sendRawToPhoto",
        "studio.tracePhotoToVector",
        "studio.sendVectorToMotion3D",
    ] {
        assert!(instructions.contains(cmd), "instructions missing entry command `{cmd}`: {instructions}");
    }

    let tools = c.ask(json!({"jsonrpc":"2.0","id":1,"method":"tools/list"})).await["result"]["tools"]
        .as_array()
        .cloned()
        .expect("tools/list returns array");
    let tool_names: Vec<&str> = tools.iter().filter_map(|t| t["name"].as_str()).collect();
    for want in [
        "new_motion_comp",
        "new_photo_doc",
        "new_vector_doc",
        "new_photo_library",
        "motion_commands",
        "motion_execute",
        "photo_commands",
        "photo_execute",
        "vector_commands",
        "vector_execute",
        "light_commands",
        "light_execute",
        "studio_place_photo_on_timeline",
        "studio_place_vector_on_timeline",
        "studio_place_developed_on_timeline",
        "studio_send_raw_to_photo",
        "studio_trace_photo_to_vector",
        "studio_send_vector_to_motion_3d",
    ] {
        assert!(tool_names.contains(&want), "tools/list missing `{want}`; got {tool_names:?}");
    }

    // Exercise first-class studio MCP tools end-to-end and verify `doc_inspect` surfaces them.
    let photo_res = c.call(2, "new_photo_doc", json!({"name": "Thumbnail", "width": 320, "height": 180, "place": false})).await;
    assert_eq!(photo_res["result"]["isError"], false, "{photo_res}");
    let vec_res = c.call(3, "new_vector_doc", json!({"name": "Logo", "width": 256.0, "height": 256.0, "place": false})).await;
    assert_eq!(vec_res["result"]["isError"], false, "{vec_res}");
    let lib_res = c.call(4, "new_photo_library", json!({})).await;
    assert_eq!(lib_res["result"]["isError"], false, "{lib_res}");
    for (id, tool) in [(5, "motion_commands"), (6, "photo_commands"), (7, "vector_commands"), (8, "light_commands")] {
        let r = c.call(id, tool, json!({})).await;
        assert_eq!(r["result"]["isError"], false, "{tool}: {r}");
        let body: Value = serde_json::from_str(r["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
        assert!(body["count"].as_u64().unwrap_or(0) > 0, "{tool} returned empty command list: {body}");
    }

    let doc_res = c.call(9, "doc_inspect", json!({})).await;
    let doc_json: Value = serde_json::from_str(doc_res["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
    let studios = &doc_json["project"]["studios"];
    assert_eq!(studios["photoDocs"].as_array().map(Vec::len), Some(1), "{studios}");
    assert_eq!(studios["vectorDocs"].as_array().map(Vec::len), Some(1), "{studios}");
    assert_eq!(studios["hasLightCatalog"], json!(true), "{studios}");
    assert!(doc_json["project"]["brandKit"].is_object(), "{doc_json}");
}

/// All 60+ v0.28 studio pro tools, `mods/` hot-reload workshop tools, and Global Brand Kit /
/// Command Palette metadata are immediately discoverable in `initialize` instructions, `tools/list`,
/// `studio_pro_tools`, and `brand_kit_inspect`.
#[tokio::test(flavor = "multi_thread")]
async fn pro_studio_tools_mods_and_brand_kit_discovery() {
    let mut c = Client::start(demo());
    let init = c.init().await;
    let instructions = init["result"]["instructions"].as_str().expect("initialize returns instructions");

    for term in [
        "studio_pro_tools",
        "brand_kit_inspect",
        "mods_list",
        "mods.list",
        "mods_reload_custom_fx",
        "mods.reloadCustomFx",
        "mods_write_custom_fx",
        "mods.writeCustomFx",
        "Ctrl+K",
        "edit.beatSyncDetect",
        "edit.kineticCaptions",
        "edit.screenStudioPolish",
        "vfx.extrude3d",
        "vfx.particles",
        "shape.smartMorph",
        "photo.mockup3d",
        "photo.subjectCutout",
        "photo.paletteAndContrast",
        "vector.shapeBuilder",
        "vector.autoLayout",
        "vector.taperOffsetCorners",
        "light.filmEmulate",
        "light.exportCubeLut",
        "light.presetRecipeXmp",
    ] {
        assert!(instructions.contains(term), "instructions missing `{term}`");
    }

    let tools = c.ask(json!({"jsonrpc":"2.0","id":1,"method":"tools/list"})).await["result"]["tools"]
        .as_array()
        .cloned()
        .expect("tools/list returns array");
    let tool_names: Vec<&str> = tools.iter().filter_map(|t| t["name"].as_str()).collect();
    for want in ["studio_pro_tools", "brand_kit_inspect", "mods_list", "mods_reload_custom_fx", "mods_write_custom_fx"] {
        assert!(tool_names.contains(&want), "tools/list missing `{want}`; got {tool_names:?}");
    }

    // Schema checks for new tools.
    let m = CoCutMcp::headless(Session::default());
    let write_schema = Value::Object((*m.tool_router.get("mods_write_custom_fx").unwrap().input_schema).clone());
    let req = write_schema["required"].as_array().unwrap();
    assert!(req.iter().any(|r| r == "filename") && req.iter().any(|r| r == "content"), "{write_schema}");

    // Read-only `inspection_only()` exposes read-only discovery tools and excludes mutating mod writers.
    let ro = CoCutMcp::headless(Session::default()).inspection_only();
    assert!(ro.tool_router.has_route("studio_pro_tools"));
    assert!(ro.tool_router.has_route("brand_kit_inspect"));
    assert!(ro.tool_router.has_route("mods_list"));
    assert!(!ro.tool_router.has_route("mods_write_custom_fx"));
    assert!(!ro.tool_router.has_route("mods_reload_custom_fx"));

    // Full pro catalog returns all 123 studio tools across 11 studios + 3 mods tools = 126 entries.
    let cat_res = c.call(2, "studio_pro_tools", json!({})).await;
    assert_eq!(cat_res["result"]["isError"], false, "{cat_res}");
    let cat: Value = serde_json::from_str(cat_res["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
    assert!(cat["totalCatalogTools"].as_u64().unwrap() >= 120, "{cat}");
    assert_eq!(cat["countsByStudio"]["edit"], json!(14), "{cat}");
    assert_eq!(cat["countsByStudio"]["motion"], json!(11), "{cat}");
    assert_eq!(cat["countsByStudio"]["photo"], json!(12), "{cat}");
    assert_eq!(cat["countsByStudio"]["vector"], json!(11), "{cat}");
    assert_eq!(cat["countsByStudio"]["develop"], json!(12), "{cat}");
    assert_eq!(cat["countsByStudio"]["sound"], json!(6), "{cat}");
    assert_eq!(cat["countsByStudio"]["3d"], json!(12), "{cat}");
    assert_eq!(cat["countsByStudio"]["anim2d"], json!(9), "{cat}");
    assert_eq!(cat["countsByStudio"]["layout"], json!(9), "{cat}");
    assert_eq!(cat["countsByStudio"]["nodelab"], json!(12), "{cat}");
    assert_eq!(cat["countsByStudio"]["board"], json!(15), "{cat}");
    assert_eq!(cat["countsByStudio"]["mods"], json!(3), "{cat}");
    assert_eq!(cat["commandPalette"]["shortcut"], json!("Ctrl+K"), "{cat}");

    // Filtering by studio & query narrows results cleanly.
    let vec_cat_res = c.call(3, "studio_pro_tools", json!({"studio": "vector", "query": "layout"})).await;
    let vec_cat: Value = serde_json::from_str(vec_cat_res["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(vec_cat["matched"], json!(1), "{vec_cat}");
    assert_eq!(vec_cat["tools"][0]["command"], json!("vector.autoLayout"), "{vec_cat}");

    // Brand Kit inspection returns the project's Global Brand Kit payload.
    let bk_res = c.call(4, "brand_kit_inspect", json!({})).await;
    assert_eq!(bk_res["result"]["isError"], false, "{bk_res}");
    let bk: Value = serde_json::from_str(bk_res["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
    assert!(bk["brandKit"].is_object(), "{bk}");
}

/// `mods_list`, `mods_reload_custom_fx`, and `mods_write_custom_fx` work both as first-class MCP
/// tools and via `command_run` (`mods.list`, `mods.reloadCustomFx`, `mods.writeCustomFx`),
/// hot-reloading `.wgsl` / `.json` assets in 0 seconds and rejecting unsafe paths or bad JSON.
#[tokio::test(flavor = "multi_thread")]
async fn mods_workshop_tools_hot_reload_and_validate_inputs() {
    let dir = tempfile::tempdir().unwrap();
    let m = CoCutMcp::headless(demo()).with_mods_roots(vec![dir.path().to_path_buf()]);

    // Seed starter custom-fx via `mods_reload_custom_fx`.
    let reload = m
        .mods_reload_custom_fx(Parameters(ReloadCustomFxParams {
            ensure_starters: Some(true),
            refresh_all: Some(false),
        }))
        .await
        .unwrap();
    assert_ne!(reload.is_error, Some(true), "{reload:?}");
    let reload_json: Value = serde_json::from_str(reload.content[0].as_text().unwrap().text.as_str()).unwrap();
    assert_eq!(reload_json["customFxCount"], json!(2), "{reload_json}");

    // Write a new custom WGSL shader and confirm immediate 0-second hot-reload.
    let write_wgsl = m
        .mods_write_custom_fx(Parameters(WriteCustomFxParams {
            filename: "prism_shift.wgsl".into(),
            content: "@fragment fn fs_main() -> vec4<f32> { return vec4<f32>(1.0); }".into(),
            overwrite: Some(true),
        }))
        .await
        .unwrap();
    assert_ne!(write_wgsl.is_error, Some(true), "{write_wgsl:?}");
    let wgsl_json: Value = serde_json::from_str(write_wgsl.content[0].as_text().unwrap().text.as_str()).unwrap();
    assert_eq!(wgsl_json["asset"]["id"], json!("prism_shift"), "{wgsl_json}");

    // Write a JSON recipe via `command_run` (`mods.writeCustomFx`) and verify via `mods.list`.
    let write_recipe = m
        .run(
            "mods.writeCustomFx",
            json!({
                "filename": "noir_film.json",
                "content": r#"{"id":"custom.noir_film","name":"Noir Film","params":{"contrast":1.3}}"#,
            }),
        )
        .await
        .unwrap();
    assert_eq!(write_recipe["asset"]["id"], json!("custom.noir_film"), "{write_recipe}");

    let listed = m.run("mods.list", json!({})).await.unwrap();
    assert_eq!(listed["customFxCount"], json!(4), "{listed}");
    assert_eq!(listed["studios"]["photo"], json!("bundled-in-process"), "{listed}");

    // Security & validation: reject path traversal and malformed JSON cleanly.
    let bad_path = m
        .mods_write_custom_fx(Parameters(WriteCustomFxParams {
            filename: "../escape.wgsl".into(),
            content: "@fragment fn fs_main() {}".into(),
            overwrite: Some(true),
        }))
        .await
        .unwrap();
    assert_eq!(bad_path.is_error, Some(true), "{bad_path:?}");

    let bad_json = m
        .mods_write_custom_fx(Parameters(WriteCustomFxParams {
            filename: "broken.json".into(),
            content: "{ not valid json".into(),
            overwrite: Some(true),
        }))
        .await
        .unwrap();
    assert_eq!(bad_json.is_error, Some(true), "{bad_json:?}");
}

/// MCP 2.0: exact `<= 60` advertised tool ceiling, byte-identical `BTreeMap` SHA-256 schema
/// determinism, explicit JSON Schema `enum`s, all 8 new studio tools + 14 MCP 2.0 tools,
/// hidden alias tools remain callable, and `atomic_pipeline` rolls back cleanly on error.
#[tokio::test(flavor = "multi_thread")]
async fn mcp_v2_tool_ceiling_canonical_schemas_and_atomic_rollback() {
    let mut c = Client::start(demo());
    let init = c.init().await;
    let instr = init["result"]["instructions"].as_str().unwrap();
    for term in [
        "CoCut 1.3.0",
        "MCP 4.0",
        "xray_inspect_frame",
        "assert_visual_state",
        "cocut://vault",
        "cocut://activity",
        "CoCut 1.2.0",
        "MCP 3.0",
        "--compact-tools",
        "DocuForge",
        "StageMap",
        "MCP 2.0",
        "Copy Ninja",
        "--http",
        "whiteboard_run",
        "typeforge_run",
        "cartography_run",
        "assetvault_run",
        "creatorpack_run",
        "craft_superpower_run",
        "doc_inspect",
        "mods.list",
        "mods.reloadCustomFx",
        "mods.writeCustomFx",
    ] {
        assert!(instr.contains(term), "instructions missing `{term}`");
    }

    let list1 = c.ask(json!({"jsonrpc":"2.0","id":1,"method":"tools/list"})).await["result"]["tools"].clone();
    let list2 = c.ask(json!({"jsonrpc":"2.0","id":2,"method":"tools/list"})).await["result"]["tools"].clone();
    let tools = list1.as_array().unwrap();
    assert_eq!(tools.len(), crate::mcp_v2::MAX_ADVERTISED_TOOLS, "expected exact 60 advertised tools, got {}", tools.len());
    assert_eq!(crate::mcp_v2::schema_sha256_hex(&list1), crate::mcp_v2::schema_sha256_hex(&list2));

    let names: Vec<&str> = tools.iter().filter_map(|t| t["name"].as_str()).collect();
    for want in [
        "soundforge_run",
        "scene3d_run",
        "animate2d_run",
        "layoutdeck_run",
        "nodelab_run",
        "storyboard_run",
        "docuforge_run",
        "stagemap_run",
        "observe_workspace",
        "inspect_live_selection",
        "inspect_sensory_telemetry",
        "atomic_pipeline",
        "mcp_diagnostics_stress",
        "apply_scene_blueprint",
        "agent_checkout_lane",
        "verify_cut_quality",
        "style_bible_memory",
        "search_footage_by_moment",
        "propose_variants",
        "learn_from_last_edits",
        "export_director_pack",
        "agent_burst_render",
    ] {
        assert!(names.contains(&want), "tools/list missing `{want}`");
    }

    // Strict JSON Schema enums present on new studio tools & craft_superpower_run.
    for (tool_name, prop) in [
        ("docuforge_run", "command"),
        ("stagemap_run", "command"),
        ("soundforge_run", "command"),
        ("craft_superpower_run", "feature"),
    ] {
        let t = tools.iter().find(|t| t["name"] == tool_name).unwrap();
        assert!(t["inputSchema"]["properties"][prop]["enum"].is_array(), "{tool_name}.{prop} missing enum");
    }

    // Hidden alias tool stays callable directly via tools/call.
    let seq_call = c.call(10, "sequence_inspect", json!({})).await;
    assert_eq!(seq_call["result"]["isError"], json!(false), "{seq_call}");

    // New studios & Slice B craft superpowers dispatch cleanly.
    let df = c.call(11, "docuforge_run", json!({"command": "docu.listStudios"})).await;
    assert_eq!(df["result"]["isError"], json!(false), "{df}");
    let sm = c.call(12, "stagemap_run", json!({"command": "list"})).await;
    assert_eq!(sm["result"]["isError"], json!(false), "{sm}");
    let mf = c.call(13, "craft_superpower_run", json!({"feature": "multi_format_redirector"})).await;
    assert_eq!(mf["result"]["isError"], json!(false), "{mf}");
    let gc = c.call(14, "craft_superpower_run", json!({"feature": "ghost_cloak", "action": "scrub"})).await;
    assert_eq!(gc["result"]["isError"], json!(false), "{gc}");

    // Observe workspace JPEG filmstrip_4 returns an image/jpeg payload.
    let obs = c.call(15, "observe_workspace", json!({"mode": "filmstrip_4", "format": "jpeg", "max_side": 320})).await;
    assert_eq!(obs["result"]["isError"], json!(false), "{obs}");
    assert_eq!(obs["result"]["content"][0]["mimeType"], json!("image/jpeg"), "{obs}");

    // Diagnostics stress reports <= 60 tools and byte-identical schema determinism.
    let diag = c.call(16, "mcp_diagnostics_stress", json!({"iterations": 25})).await;
    assert_eq!(diag["result"]["isError"], json!(false), "{diag}");
    let diag_v: Value = serde_json::from_str(diag["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(diag_v["withinToolCeiling"], json!(true), "{diag_v}");
    assert_eq!(diag_v["byteIdentical"], json!(true), "{diag_v}");

    // Atomic pipeline rolls back playhead mutation when a later step fails.
    let before_ph = c.call(17, "inspect_live_selection", json!({})).await;
    let before_v: Value = serde_json::from_str(before_ph["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
    let tx = c
        .call(
            18,
            "atomic_pipeline",
            json!({
                "label": "rollback-test",
                "steps": [
                    {"id": "playhead.set", "params": {"seconds": 4.25}},
                    {"id": "no.such.command"}
                ]
            }),
        )
        .await;
    assert_eq!(tx["result"]["isError"], json!(true), "{tx}");
    let tx_v: Value = serde_json::from_str(tx["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(tx_v["rolledBack"], json!(true), "{tx_v}");
    let after_ph = c.call(19, "inspect_live_selection", json!({})).await;
    let after_v: Value = serde_json::from_str(after_ph["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(after_v["playhead"], before_v["playhead"]);
}
