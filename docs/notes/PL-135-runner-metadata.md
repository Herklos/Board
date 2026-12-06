# PL-135 · Runner declarations

Every configured runner queue request carries `X-HBoard-Runner-Adapter`,
`X-HBoard-Runner-Instance`, `X-HBoard-Runner-Daily-Starts`,
`X-HBoard-Runner-Cooldown-Seconds` and
`X-HBoard-Runner-Consecutive-Failures`, plus `X-HBoard-Runner-Daily-Tokens`
when configured. The daemon accepts only `t3`, `opencode` and `fake`, an
instance identifier of 1–64 ASCII letters, digits, hyphens or underscores,
and positive canonical decimal caps up to the largest safe JSON integer.
Duplicate declaration headers invalidate the observation.

The project-scoped queue bearer does not identify a role. To report metadata,
set `metadata_token_env` on the runner role mapping to the name of an
environment variable holding a daemon credential for that project and role.
For unattended OpenCode, the existing daemon credential is used by default;
if an agent scope credential is already present, the daemon can verify that
credential instead. The metadata credential is independent of queue admission.
Legacy clients and runners without a matching credential can still poll, but
do not publish runner metadata. No adapter credential is used for T3 metadata.

The daemon retains one accepted observation per configured project and role
in memory. `GET /v1/agents` exposes `roles[].runner` with `mode: "driven"`,
`adapter`, `adapter_instance`, `limits`, and `state`. A role is active while
its most recent accepted poll is younger than `2 × min(wait, 60s) + 5s`;
otherwise it is stopped. An invalid poll neither replaces nor refreshes an
observation. A role never observed in this daemon lifetime has no runner
object. There is no new route, persistence, or effect on queue results,
authorization, or quotas.

## Verification

| Criterion | Evidence |
|---|---|
| Runner sends declarations without changing its queue workflow | `runner_run_fake_holds_cap_and_exits_on_revocation`: the real runner binary publishes its instance and caps to the test daemon, starts only once at the configured cap, and stops polling after revocation. |
| Strict advisory validation and token scope | `runner_metadata_is_scoped_and_advisory`: no metadata from a bare queue token, a foreign role credential or malformed caps; valid metadata is visible only in its project. Malformed declarations still receive a successful queue response. |
| Queue waits and authorization unchanged | `runner_queue_wait_times_out_wakes_and_refuses_at_capacity` and `runner_queue_uses_join_family_resolution_and_rejects_revoked_tokens`. |
| Liveness and memory-only reset | The scoped integration test observes active then stopped. Chrome observes active, stopped and unreported roles, then sees the runner data disappear after restarting the same test daemon world. |
| PL-86 native rendering | **Demonstrated** with Chrome on the native daemon, without response interception. Instance, state, all four limits, literal start command, keyboard copy, and no horizontal overflow at 160/320/768 px were verified. The runner probe and browser traffic used GET only; the fixture setup issued owner POSTs to create disposable credentials. |

The new scoped integration test was run before production changes and
failed because the authorized observation returned `null` instead of
`"driven"`. The four targeted tests passed before the Chrome check was
converted to native data. Replay:

```sh
for test in runner_metadata_is_scoped_and_advisory \
  runner_queue_wait_times_out_wakes_and_refuses_at_capacity \
  runner_queue_uses_join_family_resolution_and_rejects_revoked_tokens \
  runner_run_fake_holds_cap_and_exits_on_revocation \
  runner_cli_reports_counts_and_redacts_authentication_errors; do
  cargo test -p hboard --test c8_projects "$test" -- --exact || exit
done
cargo build -p hboard --bin hboard
bash app/scripts/build.sh
bash app/scripts/e2e-ui.sh agent-runner
bun test app/scripts/agents.test.ts
```

The browser script prints the ephemeral HTTP/Chrome control ports, fixture
PIDs, and HTTP methods. No live adapter, paid credentials, workspace test
suite, or packaging gate is required for this check.
