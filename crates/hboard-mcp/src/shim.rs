//! Stdio MCP shim. Reads `HBOARD_TOKEN` and `HBOARD_URL`, forwards tool calls over HTTP.

use serde_json::{json, Value};
use std::io::{BufRead, Write};

/// Protocol revisions this shim supports, newest first. Modern revision
/// 2026-07-28 uses per-request _meta versioning and server/discover; the
/// 2025-* and 2024-11-05 revisions use the initialize handshake.
/// Source: <https://modelcontextprotocol.io/specification/versioning> (read 2026-11-30).
pub const SUPPORTED_VERSIONS: &[&str] = &[
    "2026-07-28",
    "2025-11-25",
    "2025-06-18",
    "2025-03-26",
    "2024-11-05",
];

/// Optional protocol trace (`HBOARD_TRACE`=<path>): one JSON line per message,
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
            .map(std::string::ToString::to_string);
        let meta_keys: Vec<String> = msg
            .pointer("/params/_meta")
            .and_then(|m| m.as_object())
            .map_or_default(|o| o.keys().cloned().collect());
        let error_code = msg
            .pointer("/error/code")
            .and_then(serde_json::Value::as_i64);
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
        let _ = writeln!(f, "{line}");
    }

    fn record_parse_error(&mut self, direction: &str) {
        let Some(f) = &mut self.file else { return };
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
        let _ = writeln!(f, "{line}");
    }
}

fn unix_now() -> String {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or_else(|_| "0".into(), |d| d.as_secs().to_string())
}

/// S3: host and port of a URL. `http://[::1]:7878/x` -> ("`::1`", 7878);
/// `http://localhost` -> ("localhost", 80); https defaults to 443.
#[must_use]
pub fn url_host_port(url: &str) -> (String, u16) {
    let after_scheme = match url.find("://") {
        Some(i) => &url[i + 3..],
        None => url,
    };
    let end = after_scheme.find('/').unwrap_or(after_scheme.len());
    let hostport = &after_scheme[..end];
    let default_port: u16 = if url.starts_with("https") { 443 } else { 80 };
    if let Some(rest) = hostport.strip_prefix('[') {
        // Bracketed IPv6: [::1]:7878
        let close = rest.find(']').unwrap_or(rest.len());
        let host = &rest[..close];
        let port = rest[close + 1..]
            .strip_prefix(':')
            .and_then(|p| p.parse::<u16>().ok())
            .unwrap_or(default_port);
        (host.to_string(), port)
    } else {
        match hostport.rfind(':') {
            Some(i) if hostport[i + 1..].parse::<u16>().is_ok() => (
                hostport[..i].to_string(),
                hostport[i + 1..].parse().unwrap_or(default_port),
            ),
            _ => (hostport.to_string(), default_port),
        }
    }
}

/// S3: loopback hosts eligible for shim autostart (the URL's host must be
/// exactly one of these).
#[must_use]
pub fn is_loopback_host(host: &str) -> bool {
    matches!(host, "127.0.0.1" | "::1" | "localhost")
}

/// S3: the autostart decision, as its own function: the URL host is loopback
/// AND ~/.hboard/daemon.yaml exists in this HOME. Pure — no network contact.
#[must_use]
pub fn autostart_allowed(url: &str, home: &std::path::Path) -> bool {
    is_loopback_host(&url_host_port(url).0) && home.join(".hboard/daemon.yaml").exists()
}

/// Loopback TCP connect with a short timeout: does something answer here?
fn tcp_answers(url: &str) -> bool {
    use std::net::{TcpStream, ToSocketAddrs};
    use std::time::Duration;
    let (host, port) = url_host_port(url);
    let addr = format!("{host}:{port}");
    let sa = match addr.to_socket_addrs() {
        Ok(mut it) => match it.next() {
            Some(a) => a,
            None => return false,
        },
        Err(_) => return false,
    };
    TcpStream::connect_timeout(&sa, Duration::from_millis(300)).is_ok()
}

/// S3: with `HBOARD_AUTOSTART=1`, start the daemon when no daemon answers at
/// the URL — same binary, `daemon` subcommand (works when the shim runs as
/// `hboard mcp`) — only for a loopback URL with ~/.hboard/daemon.yaml present.
/// One line on stderr; stdout stays pure MCP. When `HBOARD_URL` is unset and
/// the daemon bound an ephemeral port (daemon.addr), the shim follows it.
/// Returns the URL the shim should use, if a daemon was started.
async fn maybe_autostart(url: &str) -> Option<String> {
    use std::time::Duration;
    if std::env::var("HBOARD_AUTOSTART").as_deref() != Ok("1") {
        return None;
    }
    let home = std::env::var_os("HOME").map(std::path::PathBuf::from)?;
    if !autostart_allowed(url, &home) {
        return None;
    }
    if tcp_answers(url) {
        return None; // a daemon is already running
    }
    let url_env_set = std::env::var("HBOARD_URL").is_ok();
    let exe = std::env::current_exe().ok()?;
    let child = std::process::Command::new(&exe)
        .arg("daemon")
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .ok()?;
    // Record the pid (mode 600) so tests and operators can stop exactly this
    // daemon later; it is not a secret.
    let pid_path = home.join(".hboard/autostart.pid");
    #[cfg(unix)]
    {
        use std::io::Write as _;
        use std::os::unix::fs::OpenOptionsExt;
        if let Ok(mut f) = std::fs::OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(true)
            .mode(0o600)
            .open(&pid_path)
        {
            let _ = writeln!(f, "{}", child.id());
        }
    }
    #[cfg(not(unix))]
    {
        let _ = std::fs::write(&pid_path, format!("{}\n", child.id()));
    }
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    while tokio::time::Instant::now() < deadline {
        if tcp_answers(url) {
            eprintln!("hboard: started daemon at {url}");
            return Some(url.to_string());
        }
        if !url_env_set {
            if let Ok(addr) = std::fs::read_to_string(home.join(".hboard/daemon.addr")) {
                let candidate = format!("http://{}", addr.trim());
                if candidate != url && tcp_answers(&candidate) {
                    eprintln!("hboard: started daemon at {candidate}");
                    return Some(candidate);
                }
            }
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    None
}

fn env_domains(value: &str) -> Vec<&str> {
    value
        .split(',')
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .collect::<std::collections::BTreeSet<_>>()
        .into_iter()
        .collect()
}

fn tool_arguments(req: &Value, name: &str) -> Value {
    let mut args = req
        .pointer("/params/arguments")
        .cloned()
        .unwrap_or_else(|| json!({}));
    if name == "join" {
        if let (Ok(value), Some(args)) = (std::env::var("HBOARD_DOMAINS"), args.as_object_mut()) {
            let domains = env_domains(&value);
            if !domains.is_empty() {
                args.insert("domains".into(), json!(domains));
            }
        }
    }
    args
}

/// Run the shim loop on stdin/stdout.
///
/// # Errors
///
/// Returns an error when `HBOARD_TOKEN` is not set.
pub async fn run_shim() -> Result<(), String> {
    let env_url = std::env::var("HBOARD_URL").unwrap_or_else(|_| "http://127.0.0.1:7878".into());
    run_shim_at(&env_url).await
}

/// Run the environment-authenticated shim against a caller-selected URL.
///
/// # Errors
///
/// Returns an error when `HBOARD_TOKEN` is not set.
pub async fn run_shim_at(url: &str) -> Result<(), String> {
    let token = std::env::var("HBOARD_TOKEN").map_err(|_err| "HBOARD_TOKEN is not set")?;
    // S3: HBOARD_AUTOSTART=1 may start the daemon first; stdout stays pure MCP.
    let started = maybe_autostart(url).await;
    // C8: optional project selection, sent as X-HBoard-Project.
    let project = std::env::var("HBOARD_PROJECT").ok();
    shim_loop(
        &token,
        started.as_deref().unwrap_or(url),
        project.as_deref(),
        false,
    )
    .await;
    Ok(())
}

/// Run with explicit credentials, without consulting credential environment
/// variables or starting a daemon.
pub async fn run_shim_with_credentials(token: &str, url: Option<&str>, project: Option<&str>) {
    shim_loop(token, url.unwrap_or("http://127.0.0.1:7878"), project, true).await;
}

fn contains_secret(value: &Value, token: &str) -> bool {
    match value {
        Value::String(value) => value.contains(token),
        Value::Array(values) => values.iter().any(|value| contains_secret(value, token)),
        Value::Object(entries) => entries
            .iter()
            .any(|(key, value)| key.contains(token) || contains_secret(value, token)),
        Value::Null | Value::Bool(_) | Value::Number(_) => false,
    }
}

async fn shim_loop(token: &str, url: &str, project: Option<&str>, protect_token: bool) {
    let mut tracer = Tracer::new();
    let stdin = std::io::stdin();
    let stdout = std::io::stdout();
    let mut out = stdout.lock();

    for line in stdin.lock().lines() {
        // stdin closed or error: exit cleanly
        let Ok(line) = line else { break };
        if line.trim().is_empty() {
            continue;
        }
        let parsed: Result<Value, _> = serde_json::from_str(&line);
        match &parsed {
            Ok(v) if !protect_token || !contains_secret(v, token) => tracer.record("in", v),
            Ok(_) => {}
            Err(_) => tracer.record_parse_error("in"),
        }
        let is_notification = match &parsed {
            Ok(v) => v.get("id").is_none(),
            Err(_) => false, // malformed input gets an error reply
        };
        let mut resp = match &parsed {
            Ok(v) => handle(v, token, url, project).await,
            Err(_) => json!({
                "jsonrpc": "2.0", "id": Value::Null,
                "error": { "code": -32700, "message": "parse error: malformed JSON" }
            }),
        };
        // Never answer a notification (no id).
        if is_notification {
            continue;
        }
        if protect_token && contains_secret(&resp, token) {
            let id = resp.get("id").filter(|id| !contains_secret(id, token));
            resp = json!({
                "jsonrpc": "2.0", "id": id,
                "error": { "code": -32603, "message": "response withheld" }
            });
        }
        tracer.record("out", &resp);
        let _ = writeln!(
            out,
            "{}",
            serde_json::to_string(&resp).unwrap_or_else(|_| "{}".to_string())
        );
        let _ = out.flush();
    }
}

async fn handle(req: &Value, token: &str, url: &str, project: Option<&str>) -> Value {
    let id = req.get("id").cloned().unwrap_or(Value::Null);
    let method = req.get("method").and_then(|m| m.as_str()).unwrap_or("");
    // Modern revisions carry protocol metadata in params._meta (RequestParams._meta
    // per the 2026-07-28 schema). The top-level _meta is not read.
    let params_meta = req
        .pointer("/params/_meta")
        .cloned()
        .unwrap_or_else(|| json!({}));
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
    let mut resp = handle_inner(req, token, url, project, id.clone(), method).await;
    // Under the modern revision, results MUST carry resultType; absent means "complete".
    if modern {
        if let Some(result) = resp.get_mut("result") {
            if let Some(obj) = result.as_object_mut() {
                obj.insert("resultType".to_string(), json!("complete"));
                let meta = obj.entry("_meta".to_string()).or_insert_with(|| json!({}));
                if let Some(m) = meta.as_object_mut() {
                    m.insert(
                        "io.modelcontextprotocol/serverInfo".to_string(),
                        json!({ "name": "hboard", "version": env!("CARGO_PKG_VERSION") }),
                    );
                }
            }
        }
    }
    resp
}

async fn handle_inner(
    req: &Value,
    token: &str,
    url: &str,
    project: Option<&str>,
    id: Value,
    method: &str,
) -> Value {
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
                SUPPORTED_VERSIONS
                    .first()
                    .copied()
                    .unwrap_or("")
                    .to_string()
            };
            json!({
                "jsonrpc": "2.0", "id": id,
                "result": {
                    "protocolVersion": answered,
                    "capabilities": { "tools": {} },
                    "serverInfo": { "name": "hboard", "version": env!("CARGO_PKG_VERSION") }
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
                        "io.modelcontextprotocol/serverInfo": { "name": "hboard", "version": env!("CARGO_PKG_VERSION") }
                    }
                }
            })
        }
        "ping" => json!({ "jsonrpc": "2.0", "id": id, "result": {} }),
        "tools/list" => {
            let tools = listed_tools(token, url, project).await;
            // Result-level cache hints. OpenCode 2.4.5 parses ttlMs and
            // cacheScope on the tools/list result, beside tools, not on
            // each tool. ttlMs 0 means do not cache: grants can change.
            // private: the list follows the tools granted to this role.
            json!({
                "jsonrpc": "2.0", "id": id,
                "result": {
                    "tools": tools,
                    "ttlMs": 0,
                    "cacheScope": "private"
                }
            })
        }
        "tools/call" => {
            let name = req
                .pointer("/params/name")
                .and_then(|v| v.as_str())
                .unwrap_or("");
            let args = tool_arguments(req, name);
            let key = uuid_v4();
            let resp = call_daemon(url, name, &args, token, project, &key).await;
            match resp {
                Ok(v)
                    if v.get("ok")
                        .and_then(serde_json::Value::as_bool)
                        .unwrap_or(false) =>
                {
                    if name == "join" {
                        if let Some(session_id) = v
                            .pointer("/result/session_id")
                            .and_then(|item| item.as_str())
                        {
                            let home = std::env::var("HOME").map_or_else(
                                |_| std::path::PathBuf::from("."),
                                std::path::PathBuf::from,
                            );
                            let _ = crate::session_file::write_joined_session(&home, session_id);
                        }
                    }
                    json!({
                        "jsonrpc": "2.0", "id": id,
                        "result": { "content": [{ "type": "text", "text": serde_json::to_string_pretty(v.get("result").unwrap_or(&Value::Null)).unwrap_or_default() }] }
                    })
                }
                Ok(v) => {
                    let e = v.get("error").cloned().unwrap_or_else(|| json!({}));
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

async fn listed_tools(token: &str, url: &str, project: Option<&str>) -> Vec<Value> {
    let mut tools = crate::tools::board_tool_definitions(crate::tools::experimental_enabled());
    if tools
        .iter()
        .any(|tool| tool.get("name").and_then(Value::as_str) == Some("wait_for_work"))
    {
        return tools;
    }
    if idle_waiting_on(token, url, project).await {
        if let Some(tool) = crate::tools::board_tool_definitions(true)
            .into_iter()
            .find(|tool| tool.get("name").and_then(Value::as_str) == Some("wait_for_work"))
        {
            tools.push(tool);
        }
    }
    tools
}

/// Fail open: a dead daemon leaves the default list unchanged.
async fn idle_waiting_on(token: &str, url: &str, project: Option<&str>) -> bool {
    let Ok(client) = reqwest::Client::builder()
        .timeout(std::time::Duration::from_millis(500))
        .build()
    else {
        return false;
    };
    let mut req = client
        .post(format!("{}/v1/loop/policy", url.trim_end_matches('/')))
        .bearer_auth(token)
        .header("Idempotency-Key", uuid_v4());
    if let Some(project) = project {
        req = req.header("X-HBoard-Project", project);
    }
    let Ok(resp) = req.json(&json!({})).send().await else {
        return false;
    };
    let Ok(body) = resp.json::<Value>().await else {
        return false;
    };
    body.pointer("/result/idle_wait_minutes")
        .and_then(Value::as_u64)
        .unwrap_or(0)
        > 0
}

async fn call_daemon(
    url: &str,
    tool: &str,
    args: &Value,
    token: &str,
    project: Option<&str>,
    key: &str,
) -> Result<Value, String> {
    let client = reqwest::Client::new();
    let mut req = client
        .post(format!("{}/v1/call/{}", url.trim_end_matches('/'), tool))
        .bearer_auth(token)
        .header("Idempotency-Key", key);
    if let Some(p) = project {
        req = req.header("X-HBoard-Project", p);
    }
    let resp = req.json(args).send().await.map_err(|e| e.to_string())?;
    resp.json::<Value>().await.map_err(|e| e.to_string())
}

fn uuid_v4() -> String {
    format!("{:032x}", rand::random::<u128>())
}

#[cfg(test)]
mod tools_list_contract {
    use super::handle;
    use serde_json::json;

    #[tokio::test]
    async fn tools_list_result_is_private_and_uncached() {
        let response = handle(
            &json!({"jsonrpc":"2.0","id":1,"method":"tools/list","params":{}}),
            "t",
            "http://127.0.0.1:1",
            None,
        )
        .await;
        let result = response.get("result").unwrap();
        assert!(result.get("ttlMs").is_some_and(serde_json::Value::is_u64));
        assert_eq!(
            result.get("ttlMs").and_then(serde_json::Value::as_u64),
            Some(0)
        );
        assert_eq!(
            result.get("cacheScope").and_then(serde_json::Value::as_str),
            Some("private")
        );
        let tools = result
            .get("tools")
            .and_then(serde_json::Value::as_array)
            .unwrap();
        assert_ne!(tools.len(), 0);
        for tool in tools {
            let mut keys: Vec<_> = tool.as_object().unwrap().keys().cloned().collect();
            keys.sort();
            assert_eq!(keys, ["description", "inputSchema", "name"]);
        }
    }
}

#[cfg(test)]
mod domain_tests {
    use super::env_domains;

    #[test]
    fn environment_domains_are_trimmed_and_deduplicated() {
        assert_eq!(env_domains(" product, code, code, "), ["code", "product"]);
        assert_eq!(env_domains("code,Code"), ["Code", "code"]);
        assert_eq!(env_domains(""), Vec::<&str>::new());
    }
}
