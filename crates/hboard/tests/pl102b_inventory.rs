//! Contract coverage for the registered HTTP methods and MCP tools.

use std::collections::BTreeSet;

use hboard::api::server::OWNER_ROUTES;

#[test]
fn memory_inventory_covers_registered_http_and_mcp_surfaces() {
    let mut registered = BTreeSet::new();
    for (path, methods) in OWNER_ROUTES {
        for method in *methods {
            assert!(registered.insert(format!("HTTP {method} {path}")));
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
            assert!(registered.insert(format!("HTTP {} {path}", method.to_uppercase())));
        }
    }
    for tool in hboard_mcp::tools::tool_names() {
        assert!(registered.insert(format!("MCP {tool}")));
    }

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
