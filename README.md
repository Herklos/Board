# Board

Contains **HBoard v0** (in `crates/hboard/`) — a self-hosted work board for AI agent
sessions. A person opens agent sessions in any MCP-capable harness; sessions
join the board, claim workflow steps, submit work, and an independent verifier
accepts or rejects it. A person approves gates in the web UI.

**Status**: v0. M1–M3 are the agreed scope; M4 (teams/landing), M5 (records)
and M6 (tailnet source check) are experimental additions — see
`docs/CONFORMANCE.md`.

**Security**: the daemon is meant to be reachable only over a Tailscale
tailnet; it binds to 127.0.0.1 by default. See `docs/ARCHITECTURE.md` and `docs/CONFORMANCE.md`.

See `docs/ARCHITECTURE.md` and `docs/CONFORMANCE.md` for install, build and the full command list.
