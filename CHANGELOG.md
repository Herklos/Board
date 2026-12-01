# Changelog

Keep a changelog layout. The project is pre-release: `0.1.0-dev`.

## [0.1.0-dev] - unreleased

### Phase C (config-driven engine, conformance, one real process)

- Config-driven engine: roles/teams/workflows are data; validator with stable
  `E-CFG-###` error codes (docs/CONFIG_ERRORS.md).
- One daemon, several projects (C8); UI login; `POST /v1/records`; `hboard
  file`; `hboard mcp-config --harness codex` prints TOML.
- Browser forms with shared JSON/urlencoded extractor and 303 redirects (C12).
- Shim protocol negotiation for MCP revisions 2024-11-05 to 2026-07-28,
  `params._meta` handling, `HBOARD_TRACE` protocol trace (methods and versions
  only, never tokens or arguments).
- Store conformance suite in hboard-core behind a `testing` feature; the
  SQLite adapter passes it; workspace of four crates (hboard, hboard-core,
  hboard-sqlite, hboard-mcp) with compiler-enforced dependency rules.

### Phase H (hardening)

- Limits and per-token rate control (H2); JSON-lines logging with no secrets
  (H5); graceful shutdown on SIGTERM with lock file and WAL checkpoint (H3);
  crash matrix with failpoints and SIGKILL replay (H1); seeded invariant test
  I1-I9 over hundreds of seeds (H4); validator mutation tests (B2) and config
  error catalogue (B3); clock robustness pins (B6); concurrency stress (B7).
- NDJSON export with manifest and SHA-256 per file (H10); backup via VACUUM
  INTO and checked restore (H6); `hboard doctor` health checks, exit 0/1/2
  (H7); `hboard status` screen and owner-only `/v1/status` (B5).
- Web surface hardening: full security header set on every response, UI
  cookie HttpOnly + SameSite=Strict, Origin/Host check on every UI POST,
  summary_hash on the approval form, skills mark agent text untrusted (H8);
  full UI journey test on a real daemon (B4); docs/THREAT_MODEL.md (H9).
- `hboard --version` / `hboard-mcp --version` print semver, short git sha
  (dirty flag) and schema version (H11).

### Known gaps

See docs/KNOWN_GAPS.md (KC12 open). The field test with real harnesses remains
the owner's: docs/FIELD_TEST.md.
