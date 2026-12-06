# PL-86 · Read-only runner presentation (DN-343)

The Agents list renders optional `roles[].runner` metadata from the selected
project's GET response. The expected fields are `mode` (`attach` or `driven`),
`adapter_instance`, `state` (`active` or `stopped`), and `limits`
(`daily_starts`, `cooldown_seconds`, `consecutive_failures`). Missing or
unrecognized state displays as unknown. Role/session health is not runner
liveness. Limits are shown only when supplied.

The current daemon does not publish this role metadata. The runner's private
configuration is not authoritative for a remote daemon, and the Agents view does
not read it or derive a runner state from sessions. The browser check injects
metadata into the real test daemon's GET response; this verifies rendering,
not the availability of the metadata in production. PL-86 remains open on
the metadata producer.

The command is the literal `hboard runner run`. Copy does not interpolate role
or adapter names, call the daemon, or start a process. Existing role editing on
the separate role detail page is unchanged.

Replay using an isolated fixture:

1. `cargo build -p hboard --bin hboard`
2. `bash app/scripts/build.sh`
3. `bash app/scripts/e2e-ui.sh agent-runner`
4. `bun test app/scripts/agents.test.ts`
