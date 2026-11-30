# CONFORMANCE — original build prompt sections vs what exists at acbe1ed

Status: done / partial / missing. A feature with no test is partial at best.

| Prompt section | Status | Evidence |
|---|---|---|
| 1 Mission | done | docs/CONFORMANCE.md |
| 2 Ground rules (12) | partial | rules enforced in engine; no person-only HTTP test yet (F1.1) |
| 3 Labels | done | M4/M5/M6 labelled experimental beyond scope (see Scope labels below) |
| 4 Vocabulary | done | terms used in code and docs |
| 5 Scope and milestones | partial | M1–M3 done; M4 stretch built; M5/M6 built beyond scope, experimental |
| 6 Stack and repo layout | partial | layout exists; rmcp not adopted (hand-written shim); grants prints to stdout (F1.2) |
| 7 Architecture | done | daemon + shim + HTTP API; crates/hboard/src/api/server.rs |
| 8 Data model | done | all tables in crates/hboard-sqlite/src/lib.rs |
| 9 Step lifecycle | partial | 7 states implemented; needs_check path tested (m3) |
| 10 Workflow config | partial | loader + validator exist; validator rules partially covered by tests (F2.1) |
| 11 MCP tools | partial | tools exist; shim lacks notification/ping/malformed handling (F1.4) |
| 12 Web UI / API / credentials | partial | needs-you page exists; no login page (F1.3); UI HTML in server.rs (F2.4) |
| 13 Verification and approvals | done | frozen bar, verdicts, independence — tests/m1.rs |
| 14 Leases, sweeper, crash safety | partial | sweeper idempotent; kill-restart of daemon process untested (F3) |
| 15 Session hygiene | done | hold/release/reopen/withdraw/refreeze — tests/m3.rs; grants stub (F1.2) |
| 16 Teams, handoffs, landing (M4) | done (beyond scope, experimental) | tests/m4.rs |
| 17 Records and checks (M5) | done (beyond scope, experimental) | tests/m5.rs |
| 18 Storage adapter | done | Store trait + SQLite; tests use it directly |
| 19 Testing and acceptance | partial | 30 tests pass; 11 section-19 names missing (F2.1) |
| 20 Skills | missing | no SKILL.md shipped (F2.2) |
| 21 Later items | done | not built |
| 22 Work and report | partial | final report lacked Decisions/Deviations |

## Scope labels

- M1–M3: agreed v0 scope, done.
- M4 (teams, handoffs, landing): stretch — built, experimental.
- M5 (records, rules, sentinels): out of scope for v0 — built, experimental.
- M6 (tailnet source check): out of scope for v0 — built, experimental.
