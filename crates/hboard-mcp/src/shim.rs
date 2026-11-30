//! Stdio MCP shim. Reads HBOARD_TOKEN and HBOARD_URL, forwards tool calls over HTTP.

use serde_json::{json, Value};
use std::io::{BufRead, Write};

/// Protocol revisions this shim supports, newest first. Modern revision
/// 2026-07-28 uses per-request _meta versioning and server/discover; the
/// 2025-* and 2024-11-05 revisions use the initialize handshake.
/// Source: https://modelcontextprotocol.io/specification/versioning (read 2026-11-30).
pub const SUPPORTED_VERSIONS: &[&str] = &[
    "2026-07-28",
    "2025-11-25",
    "2025-06-18",
    "2025-03-26",
    "2024-11-05",
];

/// Optional protocol trace (HBOARD_TRACE=<path>): one JSON line per message,
/// metadata only — never params values, tool arguments, results or the token.
struct Tracer {
    file: Option<std::fs::File>,
}

impl Tracer {
    fn new() -> Self {
        let path = match std::env::var("HBOARD_TRACE") {
            Ok(p) if !p.is_empty() => p,
            _ => return Tracer { file: None },
        };
        #[cfg(unix)]
        let file = {
            use std::os::unix::fs::OpenOptionsExt;
            std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .mode(0o600)
                .open(&path)
                .ok()
        };
        #[cfg(not(unix))]
        let file = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)
            .ok();
        Tracer { file }
    }

    fn record(&mut self, direction: &str, msg: &Value) {
        let Some(f) = &mut self.file else { return };
        let id_kind = match msg.get("id") {
            None => "none",
            Some(Value::Null) => "null",
            Some(Value::Number(_)) => "number",
            Some(_) => "string",
        };
        let method = msg
            .get("method")
            .and_then(|m| m.as_str())
            .unwrap_or("")
            .to_string();
        let kind = if msg.get("error").is_some() {
            "error"
        } else if !method.is_empty() {
            if id_kind == "none" {
                "notification"
            } else {
                "request"
            }
        } else {
            "result"
        };
        let version = msg
            .pointer("/params/_meta/io.modelcontextprotocol~1protocolVersion")
            .and_then(|v| v.as_str())
            .or_else(|| {
                msg.pointer("/params/protocolVersion")
                    .and_then(|v| v.as_str())
            })
            .or_else(|| msg.get("protocolVersion").and_then(|v| v.as_str()))
            .map(|s| s.to_string());
        let meta_keys: Vec<String> = msg
            .pointer("/params/_meta")
            .and_then(|m| m.as_object())
            .map(|o| o.keys().cloned().collect())
            .unwrap_or_default();
        let error_code = msg.pointer("/error/code").and_then(|c| c.as_i64());
        let line = json!({
            "ts": unix_now(),
            "direction": direction,
            "kind": kind,
            "method": method,
            "id_kind": id_kind,
            "protocol_version": version,
            "meta_keys": meta_keys,
            "error_code": error_code,
        });
        use std::io::Write;
        let _ = writeln!(f, "{}", line);
    }

    fn record_parse_error(&mut self, direction: &str) {
        let Some(f) = &mut self.file else { return };
        use std::io::Write;
        let line = json!({
            "ts": unix_now(),
            "direction": direction,
            "kind": "parse_error",
            "method": Value::Null,
            "id_kind": "unknown",
            "protocol_version": Value::Null,
            "meta_keys": [],
            "error_code": Value::Null,
        });
        let _ = writeln!(f, "{}", line);
    }
}

fn unix_now() -> String {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs().to_string())
        .unwrap_or_else(|_| "0".into())
}

/// Run the shim loop on stdin/stdout.
pub async fn run_shim() -> Result<(), String> {
    let token = std::env::var("HBOARD_TOKEN").map_err(|_| "HBOARD_TOKEN is not set")?;
    let url = std::env::var("HBOARD_URL").unwrap_or_else(|_| "http://127.0.0.1:7878".into());
    let mut tracer = Tracer::new();
    let stdin = std::io::stdin();
    let stdout = std::io::stdout();
    let mut out = stdout.lock();

    for line in stdin.lock().lines() {
        let line = match line {
            Ok(l) => l,
            Err(_) => break, // stdin closed or error: exit cleanly
        };
        if line.trim().is_empty() {
            continue;
        }
        let parsed: Result<Value, _> = serde_json::from_str(&line);
        match &parsed {
            Ok(v) => tracer.record("in", v),
            Err(_) => tracer.record_parse_error("in"),
        }
        let is_notification = match &parsed {
            Ok(v) => v.get("id").is_none(),
            Err(_) => false, // malformed input gets an error reply
        };
        let resp = match &parsed {
            Ok(v) => handle(v, &token, &url).await,
            Err(_) => json!({
                "jsonrpc": "2.0", "id": Value::Null,
                "error": { "code": -32700, "message": "parse error: malformed JSON" }
            }),
        };
        // Never answer a notification (no id).
        if is_notification {
            continue;
        }
        tracer.record("out", &resp);
        let _ = writeln!(
            out,
            "{}",
            serde_json::to_string(&resp).unwrap_or_else(|_| "{}".to_string())
        );
        let _ = out.flush();
    }
    Ok(())
}

async fn handle(req: &Value, token: &str, url: &str) -> Value {
    let id = req.get("id").cloned().unwrap_or(Value::Null);
    let method = req.get("method").and_then(|m| m.as_str()).unwrap_or("");
    // Modern revisions carry protocol metadata in params._meta (RequestParams._meta
    // per the 2026-07-28 schema). The top-level _meta is not read.
    let params_meta = req.pointer("/params/_meta").cloned().unwrap_or(json!({}));
    let meta_version = params_meta
        .get("io.modelcontextprotocol/protocolVersion")
        .and_then(|v| v.as_str());
    let _client_caps = params_meta.get("io.modelcontextprotocol/clientCapabilities");
    let _client_info = params_meta.get("io.modelcontextprotocol/clientInfo");
    let modern = meta_version == Some("2026-07-28");
    if let Some(v) = meta_version {
        if !SUPPORTED_VERSIONS.contains(&v) {
            return json!({
                "jsonrpc": "2.0", "id": id,
                "error": {
                    "code": -32022,
                    "message": "Unsupported protocol version",
                    "data": { "supported": SUPPORTED_VERSIONS, "requested": v }
                }
            });
        }
    }
    let mut resp = handle_inner(req, token, url, id.clone(), method).await;
    // Under the modern revision, results MUST carry resultType; absent means "complete".
    if modern {
        if let Some(result) = resp.get_mut("result") {
            if let Some(obj) = result.as_object_mut() {
                obj.insert("resultType".to_string(), json!("complete"));
                let meta = obj.entry("_meta".to_string()).or_insert_with(|| json!({}));
                if let Some(m) = meta.as_object_mut() {
                    m.insert(
                        "io.modelcontextprotocol/serverInfo".to_string(),
                        json!({ "name": "hboard", "version": "0.1.0" }),
                    );
                }
            }
        }
    }
    resp
}

async fn handle_inner(req: &Value, token: &str, url: &str, id: Value, method: &str) -> Value {
    match method {
        "initialize" => {
            // Legacy handshake (revisions <= 2025-11-25): answer with the client's
            // version if supported, otherwise with our newest supported version.
            let requested = req
                .pointer("/params/protocolVersion")
                .and_then(|v| v.as_str())
                .unwrap_or("");
            let answered = if SUPPORTED_VERSIONS.contains(&requested) {
                requested.to_string()
            } else {
                SUPPORTED_VERSIONS[0].to_string()
            };
            json!({
                "jsonrpc": "2.0", "id": id,
                "result": {
                    "protocolVersion": answered,
                    "capabilities": { "tools": {} },
                    "serverInfo": { "name": "hboard", "version": "0.1.0" }
                }
            })
        }
        "server/discover" => {
            // Modern revision (2026-07-28): mandatory discovery RPC, also the
            // stdio backward-compatibility probe.
            json!({
                "jsonrpc": "2.0", "id": id,
                "result": {
                    "resultType": "complete",
                    "supportedVersions": SUPPORTED_VERSIONS,
                    "capabilities": { "tools": {} },
                    "_meta": {
                        "io.modelcontextprotocol/serverInfo": { "name": "hboard", "version": "0.1.0" }
                    }
                }
            })
        }
        "ping" => json!({ "jsonrpc": "2.0", "id": id, "result": {} }),
        "tools/list" => json!({
            "jsonrpc": "2.0", "id": id,
            "result": { "tools": tool_definitions() }
        }),
        "tools/call" => {
            let name = req
                .pointer("/params/name")
                .and_then(|v| v.as_str())
                .unwrap_or("");
            let args = req
                .pointer("/params/arguments")
                .cloned()
                .unwrap_or(json!({}));
            let key = uuid_v4();
            let resp = call_daemon(url, name, &args, token, &key).await;
            match resp {
                Ok(v) if v.get("ok").and_then(|o| o.as_bool()).unwrap_or(false) => json!({
                    "jsonrpc": "2.0", "id": id,
                    "result": { "content": [{ "type": "text", "text": serde_json::to_string_pretty(v.get("result").unwrap_or(&Value::Null)).unwrap_or_default() }] }
                }),
                Ok(v) => {
                    let e = v.get("error").cloned().unwrap_or(json!({}));
                    json!({
                        "jsonrpc": "2.0", "id": id,
                        "result": { "isError": true, "content": [{ "type": "text", "text": serde_json::to_string_pretty(&e).unwrap_or_default() }] }
                    })
                }
                Err(e) => json!({
                    "jsonrpc": "2.0", "id": id,
                    "result": { "isError": true, "content": [{ "type": "text", "text": format!("daemon unreachable: {}", e) }] }
                }),
            }
        }
        _ => {
            json!({ "jsonrpc": "2.0", "id": id, "error": { "code": -32601, "message": format!("method not found: {}", method) } })
        }
    }
}

async fn call_daemon(
    url: &str,
    tool: &str,
    args: &Value,
    token: &str,
    key: &str,
) -> Result<Value, String> {
    let client = reqwest::Client::new();
    let resp = client
        .post(format!("{}/v1/call/{}", url.trim_end_matches('/'), tool))
        .bearer_auth(token)
        .header("Idempotency-Key", key)
        .json(args)
        .send()
        .await
        .map_err(|e| e.to_string())?;
    resp.json::<Value>().await.map_err(|e| e.to_string())
}

fn uuid_v4() -> String {
    format!("{:032x}", rand::random::<u128>())
}

fn tool_definitions() -> Vec<Value> {
    let tool = |name: &str, desc: &str, props: Value| {
        json!({
            "name": name, "description": desc,
            "inputSchema": { "type": "object", "properties": props }
        })
    };
    vec![
        tool(
            "join",
            "Join the board. Call this first; keep the session id.",
            json!({
                "harness": {"type":"string"}, "model": {"type":"string"}, "model_family": {"type":"string"},
                "team": {"type":"string"}, "role": {"type":"string"}
            }),
        ),
        tool(
            "claim_next",
            "Claim the next queued step for your role and team.",
            json!({
                "session_id": {"type":"string"}, "record_id": {"type":"string"}
            }),
        ),
        tool(
            "heartbeat",
            "Renew the lease of a step you hold.",
            json!({
                "session_id": {"type":"string"}, "step_id": {"type":"string"}
            }),
        ),
        tool(
            "submit",
            "Submit a commit for a step you hold.",
            json!({
                "session_id": {"type":"string"}, "step_id": {"type":"string"},
                "commit": {"type":"string"}, "evidence": {"type":"string"}
            }),
        ),
        tool(
            "verify",
            "Verify a submitted step: accept, reject or blocked.",
            json!({
                "session_id": {"type":"string"}, "step_id": {"type":"string"}, "decision": {"type":"string"},
                "note": {"type":"string"}, "reason_code": {"type":"string"}, "failing_clause": {"type":"string"}
            }),
        ),
        tool(
            "request_approval",
            "Ask a person to approve. Never approve yourself.",
            json!({
                "session_id": {"type":"string"}, "step_id": {"type":"string"}, "summary": {"type":"string"}
            }),
        ),
        tool(
            "record_learning",
            "Record a learning.",
            json!({
                "session_id": {"type":"string"}, "text": {"type":"string"}, "record_id": {"type":"string"}
            }),
        ),
        tool(
            "read_item",
            "Read one record with its verdicts.",
            json!({
                "session_id": {"type":"string"}, "record_id": {"type":"string"}
            }),
        ),
        tool(
            "list_items",
            "List records by kind, status or team.",
            json!({
                "session_id": {"type":"string"}, "kind": {"type":"string"}, "status": {"type":"string"},
                "team": {"type":"string"}, "limit": {"type":"number"}
            }),
        ),
    ]
}
