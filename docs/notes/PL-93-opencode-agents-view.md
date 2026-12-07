# PL-93 · OpenCode in Agents

The existing queue GET may carry `x-hboard-runner-server-state` (`up`,
`idle`, `down`) and `x-hboard-runner-version` (three decimal components,
at most 32 ASCII bytes). Only the OpenCode adapter publishes them. The
daemon accepts them only on an OpenCode observation authenticated for
the same configured project and role. Missing, duplicate and invalid
values are ignored independently. These values do not change the queue
response, authorization, quotas, database or schema.

The runner samples its existing adapter lifecycle before polling. It
reuses the version checked during server readiness or the pinned version
in the existing PL-122 record after recovery confirms server identity.
No new process, network probe or disk write is needed for reporting.
The daemon keeps the observations in memory for the existing PL-135
liveness window. Agents shows `inconnu` for unavailable or expired
fields; it copies the literal `hboard runner run` without executing it.
See DN-359–DN-361.

## Verification

- `cargo test -p hboard --test c8_projects runner_metadata_is_scoped_and_advisory -- --exact`:
  failed before implementation (missing `up`), then passed. Checks role
  and project scope, field validation, adapter isolation and unchanged
  queue responses.
- `cargo test -p hboard --test c8_projects opencode_runner_publishes_observed_server_status -- --exact`:
  runner observes `down` before work and `up` with the confirmed version
  after starting a session against a fake server.
- `cargo build -p hboard`, then `bash app/scripts/build.sh` and
  `HBOARD_E2E_TRACE=1 bash app/scripts/e2e-ui.sh agent-runner`:
  native daemon responses, no interception. Checks `up`, `idle`, `down`,
  malformed declarations, the literal clipboard text, restart reset and
  no horizontal scroll at 160, 320 and 768 CSS pixels. Browser and queue
  traffic are GET only; fixture token creation uses POST.
- With the same build and trace setting, `bash app/scripts/e2e-ui.sh domains`
  and `bash app/scripts/e2e-ui.sh validator-usage` pass; both report GET-only
  browser traffic. `bun test app/scripts/agents.test.ts` checks presentation,
  including stale and malformed data.

The Chrome fixture supplies synthetic poll declarations. The runner
integration uses a fake OpenCode server. Neither demonstrates a real
OpenCode process or provider.
