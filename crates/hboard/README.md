# HBoard v0

A self-hosted work board for AI agent sessions. A person opens agent sessions in
any MCP-capable harness; each session joins the board through the `hboard mcp`
shim, claims steps of configurable workflows, does the work, submits it, and an
independent verifier accepts or rejects it. A person approves gates in the web UI.

**Status**: v0. M1–M3 are the agreed scope and done. M4 (teams/landing), M5
(records/checks) and M6 (tailnet source check) were built beyond the agreed
scope and are experimental — see docs/CONFORMANCE.md.

## Security note

The daemon is meant to be reachable only over a Tailscale tailnet. It binds to
`127.0.0.1:7878` by default. If you expose it on a tailnet address, replace
Tailscale's default allow-all policy with one that lets only your machines reach
this port. Transport encryption is provided by the tailnet. HBoard never stores
provider credentials.

## Build

```bash
cargo fmt && cargo clippy --all-targets -- -D warnings && cargo test
```

## Commands

| Command | Does |
|---|---|
| `hboard daemon` | Run the owner daemon (engine, sweeper, HTTP API, web UI) |
| `hboard mcp` | The stdio MCP shim a harness starts (reads `HBOARD_TOKEN`) |
| `hboard init` | Create a minimal `.hboard/` and `~/.hboard/daemon.yaml`. `--domain` activates a template |
| `hboard validate` | Validate `.hboard/` configuration |
| `hboard token create --role <r> --machine <m>` | Create a role token (printed once, stored hashed) |
| `hboard token revoke --role <r> --machine <m>` | Revoke a token |
| `hboard grants <role> --harness claude-code\|codex [--out <path>]` | Per-role harness settings from roles.yaml |
| `hboard mcp-config --harness claude-code\|codex` | MCP server config that starts `hboard mcp` |
| `hboard status` | Print the needs-you list from the daemon |

## Wiring Claude Code

```fish
hboard init --domain code --param check="cargo test"
hboard mcp-config --harness claude-code > .mcp.json
hboard grants builder --harness claude-code --out .hboard/grants/builder.claude.json
set -x HBOARD_TOKEN (hboard token create --role builder --machine laptop)
claude --settings .hboard/grants/builder.claude.json
```

```bash
hboard init --domain code --param check="cargo test"
hboard mcp-config --harness claude-code > .mcp.json
hboard grants builder --harness claude-code --out .hboard/grants/builder.claude.json
export HBOARD_TOKEN=$(hboard token create --role builder --machine laptop)
claude --settings .hboard/grants/builder.claude.json
```

For Codex CLI, put the `hboard mcp-config --harness codex` output in
`~/.codex/config.toml` (or a trusted project's `.codex/config.toml`) and use
`hboard grants <role> --harness codex` for `enabled_tools`.

Generated grant files are a guardrail, not a security boundary — the harness
sandbox is what isolates. No token value is ever written into a file; it passes
through the environment.

## Two-machine tailnet setup

Run `hboard daemon` on computer A with `listen` set to its tailnet address in
`~/.hboard/daemon.yaml`. On computer B set `HBOARD_URL=http://<tailnet-ip>:7878`.
Replace Tailscale's default allow-all ACL with one that lets only your machines
reach the port. Log in to the web UI at that address with the UI secret
(`~/.hboard/ui-secret`, mode 0600).

## Token lifecycle

Tokens are printed once at creation and stored only as a SHA-256 hash. Revoke
with `hboard token revoke`; the next call with a revoked token fails.

## Backup

The board lives in one SQLite file (`~/.hboard/<project>/board.db`, WAL mode).
Copy it while the daemon is stopped, or use any SQLite online-backup tool.

## What is not tested

Real MCP harness sessions, a second physical machine and a live tailnet were
not exercised in CI; generated harness settings were checked against
documentation only. See docs/KNOWN_GAPS.md and docs/TEST_MATRIX.md.
