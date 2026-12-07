# PL-100 overnight report

Base `aff1e058f8fe150688df2f78c6260a0eaa7ce896` from `origin/main`.

## Route coverage

| Route | Domain filter |
| --- | --- |
| `GET /v1/board` | Record memberships |
| `GET /v1/needs-you` | Inbox entries with associated records |
| `GET /v1/needs-you/all` | Same membership match across hosted projects |
| `GET /v1/roadmap` | Phases and epics |
| `GET /v1/documents` | Product documents, including decisions |
| `GET /v1/releases` | Releases and their linked content lists |
| `GET /v1/owner/questions` | Passed questions attached to matching records |
| `GET /v1/domains` | Catalog for the selected project |
| `GET /v1/events` | Event stream with an independent sequence cursor |
| `GET /v1/canon/preview` | Generated canon preview addressed to one task or epic |
| Record, document, release details and document revision history | Already addressed to one record |
| Agents, settings, roles, about, status, tokens and devices | Identity, configuration and operational data |
| Landing, login and mutation routes | Domain filtering applies only to owner list reads |

The automated B1 documentation scan discovers the new contract automatically.
The release packaging script ships its own release instructions.

## Gate

| Check | Result |
| --- | --- |
| `cargo fmt --all -- --check` | Passed |
| `cargo clippy --workspace --all-targets -- -D warnings` | Passed |
| `cargo clippy -p hboard --all-targets --features failpoints -- -D warnings` | Passed |
| Workspace sweep | 669 passed, 0 failed, 2 ignored, 1 launchd case skipped in the repeat sweep |
| Failpoint sweep, 86 integration targets plus library, binary and doctests, one target at a time | 576 passed, 0 failed, 2 ignored, 1 launchd case skipped |
| Remaining stages of `bash scripts/verify.sh` | Dependency rules passed, daemon config check passed, 6 shim checks passed, cleanup checks passed |
| Final `cargo test -p hboard --test b1_readme` | 4 passed |

The initial workspace run used the script and stopped at a wire assertion.
The subsequent unskipped sweep continued far enough to reproduce the known
packaging failure. The later script stages were run by hand. The base of
the delivery branch was still the head of origin/main at the final fetch.

The unskipped workspace sweep reproduced
`n7_packaging::launchd_restarts_the_daemon_it_started` failing with
`Bootstrap failed: 5: Input/output error` under the macOS sandbox. The
repeat workspace and failpoint packaging sweeps skipped that case. The real
launchd restart remains unverified.

The first runs caught wire assertions in
`approval_projection_matches_the_value_bytes`,
`g1_approval_expands_step_and_record_missing_association_absent`,
`g3_record_hold_expands_record_team_and_ghost_holds_do_not`,
`slim_record_omits_title_for_malformed_fields` and
`pass_up_reaches_person_inbox`. The latter now checks the expanded question
record's exact bytes, including the final key. The smoke fixture initially
used the wrong phase kind and read the board title from the wrong field.
The documentation path check caught a runtime path formatted as a repository
path. Those cases and the Clippy errors were fixed before the final sweeps.

The sandbox denies execution of the system `ps` command, which is setuid on
this host. Its first workspace sweep failed
`restart_uses_launchctl_when_supervised`,
`restart_uses_systemctl_when_supervised`,
`restart_unsupervised_is_unchanged` and
`stop_under_supervisor_never_lies`. The final default workspace test command
skipped those four in the sandbox. The whole target was rerun outside that
sandbox under a temporary home for each feature set. The combined workspace
count includes each test once.

## Real daemon

The probe copied [the example catalog](../../examples/hboard/domains.yaml)
unchanged into a temporary project and started the daemon with a temporary
home and an ephemeral port. It filed all three tasks through the owner HTTP
route and seeded one record-targeted hold per task so that Needs you had an
entry for each. The recorded board and catalog JSON retains a subset of
fields. The inbox JSON is complete. A separate daemon-backed API test used
hostile title text and the fixture credential name to exercise catalog
serialization, as shown in the [API contract](../DOMAINS_API_CONTRACT.md).

### board code

```json
{"records":[{"id":"probe#rec-1f6ad6206c874237","kind":"task","status":"open","fields_json":"{\"cited\":[],\"criterion\":\"[test] domain smoke\",\"title\":\"Both\"}","domains":["code","product"]},{"id":"probe#rec-b9e5c588df3d2652","kind":"task","status":"open","fields_json":"{\"cited\":[],\"criterion\":\"[test] domain smoke\",\"title\":\"Code only\"}","domains":["code"]}]}
```

### board product

```json
{"records":[{"id":"probe#rec-1f6ad6206c874237","kind":"task","status":"open","fields_json":"{\"cited\":[],\"criterion\":\"[test] domain smoke\",\"title\":\"Both\"}","domains":["code","product"]},{"id":"probe#rec-6de213d7811b98c3","kind":"task","status":"open","fields_json":"{\"cited\":[],\"criterion\":\"[test] domain smoke\",\"title\":\"Product only\"}","domains":["product"]}]}
```

### board growth

```json
{"records":[]}
```

### needs-you code

```json
{"approvals":[],"needs_check":[],"holds":[{"reason":"Owner review","record":{"id":"probe#rec-1f6ad6206c874237","kind":"task","status":"open","title":"Both","workflow":"coding-task","domains":["code","product"]},"since":"2026-12-05T00:00:00Z","target":"probe#rec-1f6ad6206c874237","who":"person"},{"reason":"Owner review","record":{"id":"probe#rec-b9e5c588df3d2652","kind":"task","status":"open","title":"Code only","workflow":"coding-task","domains":["code"]},"since":"2026-12-05T00:00:00Z","target":"probe#rec-b9e5c588df3d2652","who":"person"}],"waiting_spec_rows":[],"drift":[],"questions":[],"stuck_sessions":[]}
```

### needs-you product

```json
{"approvals":[],"needs_check":[],"holds":[{"reason":"Owner review","record":{"id":"probe#rec-1f6ad6206c874237","kind":"task","status":"open","title":"Both","workflow":"coding-task","domains":["code","product"]},"since":"2026-12-05T00:00:00Z","target":"probe#rec-1f6ad6206c874237","who":"person"},{"reason":"Owner review","record":{"id":"probe#rec-6de213d7811b98c3","kind":"task","status":"open","title":"Product only","workflow":"coding-task","domains":["product"]},"since":"2026-12-05T00:00:00Z","target":"probe#rec-6de213d7811b98c3","who":"person"}],"waiting_spec_rows":[],"drift":[],"questions":[],"stuck_sessions":[]}
```

### needs-you growth

```json
{"approvals":[],"needs_check":[],"holds":[],"waiting_spec_rows":[],"drift":[],"questions":[],"stuck_sessions":[]}
```

### catalog

```json
{"default_domain":"code","domains":[{"name":"code","title":"Code","credentials":[],"items_open":2,"items_total":2,"waiting_approvals":2,"sessions_live":0,"papercuts_open":0},{"name":"product","title":"Product","credentials":[],"items_open":2,"items_total":2,"waiting_approvals":2,"sessions_live":0,"papercuts_open":0},{"name":"growth","title":"Growth","credentials":[],"items_open":0,"items_total":0,"waiting_approvals":0,"sessions_live":0,"papercuts_open":0},{"name":"security","title":"Security","credentials":[],"items_open":0,"items_total":0,"waiting_approvals":0,"sessions_live":0,"papercuts_open":0},{"name":"ops","title":"Ops","credentials":[],"items_open":0,"items_total":0,"waiting_approvals":0,"sessions_live":0,"papercuts_open":0}]}
```
