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

### Questions (N3)

- A leased step can ask a question. With a role that lists `coordinate`, the question stays open for that role. Otherwise it is passed straight to the person.
- The person lists and answers passed questions with `hboard questions` or POST `/v1/owner/questions/answer`. The inbox lists them under `questions` (`docs/N3_UI_CONTRACT.md`).
- Schema 12 adds the questions table. Migrations 10 and 11 stay content drift and session loops. A schema 9 database upgrades and keeps its rows.

### Packaging (N7)

- User-level install. No sudo. Default prefix is ~/.local (`--prefix` overrides it).
- Host-only archive under dist-release, named `hboard-<version>-<os>-<arch>.tar.gz`, with SHA256SUMS. The scripts do not tag, push, or publish.
- macOS launchd is covered by `crates/hboard/tests/n7_packaging.rs`. The Linux systemd runtime was not started on this host.

### Known gaps

See docs/KNOWN_GAPS.md (KC12 open). The field test with real harnesses remains
the owner's: docs/FIELD_TEST.md.
