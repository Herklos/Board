//! Contract coverage for the registered HTTP methods and MCP tools.

use std::collections::BTreeSet;

use hboard::api::server::OWNER_ROUTES;
use hboard::JsonField;

fn registered_surfaces() -> BTreeSet<String> {
    let mut registered = BTreeSet::new();
    for (path, methods) in OWNER_ROUTES {
        for method in *methods {
            assert!(
                registered.insert(format!("HTTP {method} {path}")),
                "duplicate owner route: {method} {path}"
            );
        }
    }

    // Axum does not expose its route table. Read the actual non-owner
    // registrations, failing closed if their syntax changes.
    let source = include_str!("../src/api/server.rs");
    let router = source
        .split_once("pub fn router(")
        .and_then(|(_, rest)| rest.split_once("\n}"))
        .map_or_else(|| panic!("router source moved"), |(body, _)| body);
    for unsupported in [".nest(", ".nest_service(", ".route_service("] {
        assert!(
            !router.contains(unsupported),
            "inventory must inspect new registration form {unsupported}"
        );
    }
    for registration in router.split(".route(").skip(1) {
        if registration.starts_with("path, mr)") {
            continue; // OWNER_ROUTES expansion.
        }
        let Some((path, handler)) = registration
            .strip_prefix('"')
            .and_then(|rest| rest.split_once("\", "))
        else {
            panic!("unrecognized route registration: {registration}");
        };
        let Some((chain, _)) = handler.split_once("))") else {
            panic!("unrecognized method router for {path}");
        };
        for call in chain.split(").") {
            let Some((method, _)) = call.split_once('(') else {
                panic!("unrecognized method registration: {call}");
            };
            assert!(
                registered.insert(format!("HTTP {} {path}", method.to_uppercase())),
                "duplicate HTTP route: {method} {path}"
            );
        }
    }
    for tool in hboard_mcp::tools::tool_names() {
        assert!(
            registered.insert(format!("MCP {tool}")),
            "duplicate MCP tool: {tool}"
        );
    }
    registered
}

#[test]
fn memory_inventory_covers_registered_http_and_mcp_surfaces() {
    let registered = registered_surfaces();
    let contract = include_str!("../../../docs/DOMAINS_API_CONTRACT.md");
    let Some((_, inventory)) = contract.split_once("## Où une note memory peut apparaître")
    else {
        panic!("missing memory inventory");
    };
    let mut documented = BTreeSet::new();
    for line in inventory
        .lines()
        .take_while(|line| !line.starts_with("## "))
    {
        if let Some((key, _)) = line
            .strip_prefix("| `")
            .and_then(|rest| rest.split_once("` |"))
        {
            if key.starts_with("HTTP ") || key.starts_with("MCP ") {
                assert!(documented.insert(key.to_owned()), "duplicate row: {key}");
            }
        }
    }
    assert_eq!(
        registered.difference(&documented).collect::<Vec<_>>(),
        Vec::<&String>::new(),
        "undocumented registrations"
    );
    assert_eq!(
        documented.difference(&registered).collect::<Vec<_>>(),
        Vec::<&String>::new(),
        "obsolete inventory rows"
    );
}

#[tokio::test]
async fn runner_scope_covers_registered_http_and_mcp_surfaces(
) -> Result<(), Box<dyn std::error::Error>> {
    use hboard_core::engine::clock::real_clock;
    use hboard_core::engine::machine::{Engine, EngineConfig};
    use hboard_core::store::{Agent, Store};
    use std::sync::Arc;

    let clock = real_clock();
    let store = Arc::new(hboard_sqlite::SqliteStore::in_memory()?);
    let token = "hb-runner-fixture-scope";
    let config = EngineConfig::default();
    store.create_agent(&Agent {
        id: "runner-fixture".into(),
        role: "runner".into(),
        machine: "fixture".into(),
        token_hash: hboard::tokens::hash_token(token),
        last_seen_at: None,
        project: config.project.clone(),
        created_at: None,
        revoked_at: None,
        memberships: None,
    })?;
    let project = config.project.clone();
    let engine = Arc::new(Engine::new(store, Arc::clone(&clock), config));
    let state = Arc::new(hboard::api::server::ApiState::single(
        engine,
        clock,
        String::new(),
    ));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let base = format!("http://{}", listener.local_addr()?);
    let app = hboard::api::server::router(state);
    let server = tokio::spawn(async move { axum::serve(listener, app).await });
    let client = reqwest::Client::new();
    let mut routes = 0;
    let mut tools = Vec::new();
    for surface in registered_surfaces() {
        let (method, path) = if let Some(http) = surface.strip_prefix("HTTP ") {
            let Some((method, path)) = http.split_once(' ') else {
                return Err("invalid inventory row".into());
            };
            if path == "/v1/runner/queue" {
                let response = client
                    .get(format!("{base}{path}"))
                    .query(&[
                        ("project", project.as_str()),
                        ("role", "builder"),
                        ("team", "fixture"),
                        ("model_family", "fixture"),
                    ])
                    .bearer_auth(token)
                    .send()
                    .await?;
                assert_eq!(response.status(), reqwest::StatusCode::OK);
                assert!(!response.text().await?.contains(token));
                continue;
            }
            routes += 1;
            let mut path = path.to_owned();
            while let Some((prefix, rest)) = path.split_once('{') {
                let Some((_, suffix)) = rest.split_once('}') else {
                    return Err("invalid route parameter".into());
                };
                path = format!("{prefix}fixture{suffix}");
            }
            (method.parse()?, path)
        } else if let Some(tool) = surface.strip_prefix("MCP ") {
            tools.push(tool.to_owned());
            continue;
        } else {
            return Err("invalid inventory row".into());
        };
        let response = client
            .request(method, format!("{base}{path}"))
            .bearer_auth(token)
            .send()
            .await?;
        assert_eq!(
            response.status(),
            reqwest::StatusCode::FORBIDDEN,
            "{surface}"
        );
        let body = response.text().await?;
        assert!(!body.contains(token), "{surface}");
        let value: serde_json::Value = serde_json::from_str(&body)?;
        assert_eq!(
            value.json_field("error").json_field("code"),
            "runner_scope",
            "{surface}"
        );
    }
    check_runner_shim(&base, token, &tools).await?;
    assert!(routes > 0 && !tools.is_empty());
    eprintln!(
        "checked {routes} HTTP refusals and {} MCP tools",
        tools.len()
    );
    server.abort();
    Ok(())
}

async fn check_runner_shim(
    base: &str,
    token: &str,
    tools: &[String],
) -> Result<(), Box<dyn std::error::Error>> {
    use std::process::Stdio;
    use tokio::io::AsyncWriteExt as _;

    let mut child = tokio::process::Command::new(env!("CARGO_BIN_EXE_hboard"))
        .arg("mcp")
        .env("HBOARD_URL", base)
        .env("HBOARD_TOKEN", token)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()?;
    let mut input = child.stdin.take().ok_or("missing MCP stdin")?;
    for (id, tool) in tools.iter().enumerate() {
        let line = serde_json::json!({"jsonrpc": "2.0", "id": id, "method": "tools/call", "params": {"name": tool, "arguments": {}}});
        input.write_all(format!("{line}\n").as_bytes()).await?;
    }
    drop(input);
    let output = child.wait_with_output().await?;
    assert!(output.status.success(), "MCP shim failed");
    assert!(
        !String::from_utf8_lossy(&output.stderr).contains(token),
        "MCP logs disclosed the credential"
    );
    let stdout = std::str::from_utf8(&output.stdout)?;
    assert!(
        !stdout.contains(token),
        "MCP replies disclosed the credential"
    );
    assert_eq!(
        stdout.lines().count(),
        tools.len(),
        "one MCP reply is required per tool"
    );
    for (id, (line, tool)) in stdout.lines().zip(tools).enumerate() {
        let reply: serde_json::Value = serde_json::from_str(line)?;
        assert_eq!(reply.json_field("id"), id, "{tool}: reply ID");
        assert_eq!(
            reply.json_field("result").json_field("isError"),
            true,
            "{tool}"
        );
        let error: serde_json::Value = serde_json::from_str(
            reply
                .pointer("/result/content/0/text")
                .ok_or("missing MCP error")?
                .as_str()
                .ok_or("missing MCP error")?,
        )?;
        assert_eq!(error.json_field("code"), "runner_scope", "{tool}");
    }
    Ok(())
}
