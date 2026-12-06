# PL-86 · Read-only runner presentation (DN-343)

The Agents list renders optional `roles[].runner` metadata from the selected
project's GET response. The expected fields are `mode` (`attach` or `driven`),
`adapter_instance`, `state` (`active` or `stopped`), and `limits`
(`daily_starts`, `cooldown_seconds`, `consecutive_failures`, `daily_tokens`). Missing or
unrecognized state displays as unknown. Role/session health is not runner
liveness. Limits are shown only when supplied.

PL-135 supplies metadata from authenticated polls of the existing runner queue.
The Agents view does not read runner configuration or derive runner state from
sessions. PL-86 is done: Chrome rendered the daemon's native response without
interception. See [PL-135 verification](PL-135-runner-metadata.md).

The command is the literal `hboard runner run`. Copy does not interpolate role
or adapter names, call the daemon, or start a process. Existing role editing on
the separate role detail page is unchanged.

Replay using an isolated fixture:

1. `cargo build -p hboard --bin hboard`
2. `bash app/scripts/build.sh`
3. `bash app/scripts/e2e-ui.sh agent-runner`
4. `bun test app/scripts/agents.test.ts`
