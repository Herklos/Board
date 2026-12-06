# HBoard threat model

Scope: one owner, one daemon, several agent sessions (Claude Code / Codex CLI)
on the owner's machines, all on a tailnet. The board coordinates work; it is
not a sandbox. This document names what is defended, what is not, and which
test proves each row.

## Assets

- **Approval authority** — the UI secret and its cookie. Whoever holds it can
  approve spec changes and release holds.
- **Role tokens** — bearer tokens in the project database (hashed at rest).
  Whoever holds one can call board tools as that role.
- **The repository** — the daemon drives git on `repo_path` (trunk branch,
  worktrees, landings).
- **The database** — records, runs, steps, verdicts, approvals, events, agent
  token hashes, schedules.

## Actors

- A compromised or confused agent session (runs shell commands with the
  owner's rights).
- Malicious text written by an agent (item bodies, evidence, facts, notes)
  that is later read by another agent or shown to the owner.
- Another local user on the same machine.
- A network attacker on the tailnet.
- The owner's own mistake.

## Trust boundaries

`hboard mcp --env-file <path>` keeps the credential out of the MCP entry,
process arguments and inherited environment. The shim verifies Unix ownership
and exact permissions on the opened file and parent directory and never
evaluates assignments as shell code. This does not isolate the credential
from processes running as the same user, privileged users, or the configured
daemon, which receives the bearer token. Use a short-lived, scoped credential
and remove the private file after use.

- **Shim to daemon**: the stdio shim carries `HBOARD_TOKEN`; the daemon
  authenticates it per call (`/v1/call`). The shim itself is a thin pipe.
- **Browser to daemon**: the UI cookie authenticates the person; role tokens
  are refused on UI endpoints and vice versa. S4: every owner/UI route also
  checks the real peer address (loopback or tailnet only); `/v1/call` is the
  exception — it takes role tokens only and is not peer-gated, which is safe
  because the listen rule keeps the daemon on private networks. S5: the cookie
  carries a paired-device token, not the file secret; the file secret counts
  from loopback peers only, and `~/.hboard/devices.db` (mode 600, hashes
  only) is the second host secret next to `ui-secret`.
- **Dashboard entry points**. GET `/` checks the peer first and returns 403
  `source_not_allowed` for refused peers. With a real app it redirects allowed
  peers to `/app/` with 303 and `Cache-Control: no-store`, preserving the query.
  The app handles sign-in. There is no server-rendered board: the only
  server-rendered pages are `/login` and `/pair` (and the pairing notices).
- **Daemon to git**: the daemon is the single writer to the repository
  (one-writer rule, enforced by transactions and leases).
- **Landing proof**: the daemon uses argv-only, read-only Git plumbing
  against the configured project repository. Object IDs are validated before
  use, each invocation has a ten-second limit, and the proof path disables
  replacement objects, lazy fetch and Git transport protocols. The reported
  check command and conflict text are data. The daemon verifies the tree and
  reachability, and relies on the landing role for the reported check result.
- **Harness permission files**: guardrails, not boundaries (see below).

## Threat table

| # | Threat | Mitigation | Proof / status | Residual risk |
|---|--------|------------|----------------|---------------|
| 1 | Stolen role token used from another machine | Token stored only as SHA-256 (`hash_token`); per-call auth; per-token rate limit; tailnet-only listen by default; `hboard doctor` warns on non-loopback listen | `post_records_needs_ui_cookie_and_refuses_bearer`, `shim_refuses_person_only_call`, h2_limits rate tests, `doctor_non_loopback_listen_warns`; revoke/rotate arrives with B8 | A stolen token works until revoked, on the tailnet |
| 2 | Token replayed after leaving | Revocation takes effect on the next call; the lease it held expires normally | B8 tests `revoked_token_rejected_next_call` (pending B8) | Accepted until B8 lands |
| 3 | Stolen UI cookie used from a browser | HttpOnly + SameSite=Strict cookie; constant-time compare; every UI POST checks Origin/Host against the bound address; CSP + nosniff + no-store on every response | `post_wrong_origin_refused`, `post_without_cookie_refused`, `decide_changed_hash_refused`, `security_headers_on_every_page` | A tailnet device that can also read the cookie file is in scope of the owner |
| 4 | Approval clicked on stale text (TOCTOU) | The form carries `summary_hash`; decide refuses with 409 `summary_changed` if it differs | `decide_changed_hash_refused` | None known |
| 5 | CSRF from a foreign web page | SameSite=Strict + Origin/Host check on every UI POST (login, logout, records, decide, holds) | `post_wrong_origin_refused` (foreign Origin and foreign Host) | None known |
| 6 | XSS via agent-written text on the owner's screen | All untrusted text HTML-escaped at render; CSP `default-src 'none'` | `script_fixture_renders_escaped_on_every_page`, `security_headers_on_every_page` | None known |
| 7 | Prompt injection: an item body/evidence instructs the reading agent | Skills carry the "Untrusted text" paragraph; text is data | `skills_mark_agent_text_untrusted`; `kc12_hostile_text_is_data_and_changes_nothing` and `kc12_owner_file_route_and_call_surface` (DN-52: stored in the DN-2 form, no hold, no decided approval, no extra event) | Accepted: the model may still be fooled — the verifier independence below is the real control |
| 8 | A session approves its own work | Person-only tools exist only on UI endpoints; the shim refuses them; verifier must be a different model family | `shim_refuses_person_only_call`, `no_person_only_tool_names`, `same_family_verifier_refused`, `same_family_verifier_refused_by_actual_submitter` | None known |
| 9 | The bar (criterion) is edited mid-flight | Frozen bar + digest recorded at filing; verifier checks the digest | `bar_is_frozen`, `frozen_digest_stable`, `refreeze_changes_digest` | None known |
| 10 | A session lies about its check | Verifier re-runs the check; `tests_pass` guard refuses evidence without a passing check | `tests_pass_refuses_submit_without_passing_evidence` | Verifier and builder share the machine; a compromised machine can lie to both |
| 11 | Duplicate/racing calls corrupt state | Idempotency keys per call; one transaction per move; B7 concurrency stress | `idempotent_replay`, `claim_exactly_once_under_contention`, `double_approve_one_winner`, `no_busy_errors_reach_clients`, H1 crash matrix | None known |
| 12 | Daemon killed mid-move | Crash matrix with failpoints + SIGKILL at random times; replay converges | `crash_matrix`, `sigkill_at_random_times` (h1_crash.rs) | None known |
| 13 | Another local user reads secrets or the db | ui-secret, db, WAL sidecars and backups are mode 0600; export files 0600; logs never contain secrets | `doctor_ui_secret_mode_fails`, `doctor_db_mode_fails`, `logs_never_contain_secrets`, `export_*` tests | Root or the owner's own user can always read them — accepted |
| 14 | Network attacker outside the tailnet reaches the daemon | Default listen is 127.0.0.1; S4 refuses any non-loopback/non-tailnet listen before binding unless `listen_all_interfaces: true`; every owner/UI route checks the real peer address (403 `source_not_allowed` outside loopback+tailnet); 5 failed logins per peer per 60 s give 429 | `outside_tailnet_refused`, `route_table_from_refused_peers_gets_403_source_not_allowed`, `route_table_from_tailnet_peers_passes`, `daemon_refuses_wildcard_listen_before_binding`, `five_bad_logins_then_429_then_window_resets_and_success_resets`, `doctor_non_loopback_listen_warns` | `/v1/call/{tool}` is NOT peer-gated (role tokens only; the listen rule keeps it on private networks) |
| 15 | Backup file leaks tokens or board | Backup via VACUUM INTO, mode 0600, sha256 printed; restore refuses a locked db or newer schema | `backup_restore_round_trip_export_identical`, `restore_refuses_running_daemon_and_newer_schema`, `backup_while_writer_commits_passes_integrity` | Accepted: the backup is as sensitive as the db |
| 16 | Export leaks token hashes | Export never includes token hashes or secrets; verified against a fixture | `export_counts_match_db_and_no_token_hash` | None known |
| 17 | Stolen paired-device token (cookie or Bearer) | Only the SHA-256 hash is stored; revoke takes effect on the very next call (in-memory set updated synchronously); idle expiry after `device_idle_days`; device tokens are refused on `/v1/call` | `revoked_device_refused_on_next_call_cookie_and_bearer`, `idle_expired_device_refused`, `device_token_works_as_cookie_and_bearer_on_owner_routes` | A stolen token works until revoked or idle-expired, on loopback/tailnet |
| 18 | Intercepted pairing code | 128-bit random, valid 300 s, consumed exactly once (atomic UPDATE), only the hash stored; bad attempts share the login limiter (5/60 s per peer -> 429); the GET page never consumes and the query string is never logged | `pair_code_valid_299s_refused_at_301`, `pair_concurrent_posts_exactly_one_winner`, `pair_bad_codes_hit_the_limiter_429`, `pair_get_page_never_consumes_the_code`, `devices_db_file_holds_only_hashes_and_is_mode_600`, `logs_never_contain_secrets` (pair canaries) | A code read off a shoulder within 5 minutes, from an allowed peer |
| 19 | CSRF pairing from a foreign web page | POST /pair checks Origin/Host like every UI POST; the confirmation form carries the code as a hidden field over the same origin | `pair_post_rejects_role_token_and_foreign_origin` | None known |
| 20 | A backup mirror copy leaves the data directory | A set is the project snapshot (`VACUUM INTO`), an NDJSON tail of later events, and a manifest of schema version, binary version, last event id, file hashes, and row counts. Files are mode 0600, directories 0700. `devices` and the token store are omitted unless `include` lists them. The UI secret is never copied. A `command` target is an argv list, not a shell, and its environment is only `HBOARD_BACKUP_DIR` and `PATH` | `devices_and_tokens_are_opt_in_and_the_ui_secret_is_absent`, `failing_command_is_recorded_and_dir_still_succeeds`, `flipped_byte_is_refused` | `include` for `devices` or `tokens` copies credential material (device-session hashes, token hashes). That copy needs an encrypted target. A plain directory is readable by the same user. The mirror does not encrypt |
| 21 | A harness lies in its telemetry: invented token totals, host strings or call patterns | Token totals, `os`, `arch` and `harness_version` are optional self-reported fields: integers within a cap, strings cleaned to a short allow-list of characters and shown as text only. Call counts and presence come from the daemon's own clock and authenticated calls, counted against a fixed tool list, so an invented tool name or an unauthenticated caller adds nothing. Nothing about prompts, arguments, contents or addresses is stored | `host_text_is_sanitized_and_capped`, `report_ignores_wrong_types_and_never_zero_fills`, `directory_shows_uptime_usage_tokens_and_host_details`, `counters_flush_per_session_and_into_the_hourly_rollup` | The counters are advisory. A harness can overstate or understate tokens and its host. A compromised machine can make real calls to inflate counts. Nothing gates on them |

## Three facts, stated plainly

1. **Claude Code and Codex CLI run shell commands with the owner's rights.**
   HBoard is a coordination layer, not a sandbox. A compromised session can
   do anything the owner's user can do on that machine.
2. **The permission rules in generated grants are a guardrail, not a
   boundary.** They shape what a well-behaved harness offers; they do not
   stop a session that goes around them. The real controls are the frozen
   bar, the independent verifier and the person-only approval endpoint.
3. **Binding `listen` beyond loopback puts the approval UI on the network.**
   That is a deliberate owner decision: keep the daemon on loopback or a
   tailnet address, keep the UI secret secret, and know that anyone with the
   cookie and network access can approve.

## Not defended

- Physical access, root, or the owner's own account on the machines.
- A harness that ignores its permission files (see fact 2).
- Social engineering of the owner through the needs-you list.
- Supply-chain attacks on the harnesses themselves.

## Owner timing writes

The only editable keys are `lease_build_minutes`, `lease_review_minutes`,
`inactivity_minutes`, `max_leased_per_harness`, `approval_reminder_hours`
and `device_idle_days`. An owner credential and accepted origin are
required. Listen addresses, URLs, credentials, paths, adapters and
unknown keys are refused before writes. An invalid key or value rejects
the whole request. Timing events carry the actor identifier and numeric
values. Request identifiers and fingerprints are stored as hashes.

The owner-only settings view includes the configured public URL and
canonical paths confined to the daemon data directory. The timing entries,
audit records and timing database exclude credentials, paths and URLs.

## Owner role text writes

`PATCH /v1/roles/{name}` accepts `title` and `description` only, under the same
owner credential, origin and idempotency rules as timing writes. Tools, reads,
writes, independence and teams are an access boundary and cannot be written
here; naming one is refused before any write. A role override is display text:
it changes what the owner reads, not what a session may do. Each change is
audited with the actor, role, field and old and new text.
