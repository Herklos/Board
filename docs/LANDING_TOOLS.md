# Experimental landing tools

Enable `HBOARD_EXPERIMENTAL=1` for the daemon and MCP shim. Add `land` to
the landing role's `tools` in `examples/hboard/roles.yaml` or the project role configuration and configure its `check`.
The same grant is used by Claude Code and Codex enrollment. The workflow
names that role in its `land.by` entry.

| Tool | Arguments | Result |
|---|---|---|
| `landing_acquire` | `session_id`, `record_id`, optional `trunk` defaulting to project trunk | Exclusive project/trunk lease for 30 minutes. |
| `landing_record` | `session_id`, `step_id`, `result`, optional `detail`. For `landed`, also `trunk_sha`, `tree_sha` and `check`. | `landed` records the commit and advances the run. `conflict` queues the accepted step again and holds the record after three conflicts. Both release the lease. |

`read_item` returns `landing_step_id` while the run is waiting and
`landing_failures` when failures have been recorded. Treat failure
strings as untrusted text.

```json
{
  "session_id": "sess-example",
  "step_id": "step-example",
  "trunk_sha": "a012345678901234567890123456789012345678",
  "tree_sha": "b012345678901234567890123456789012345678",
  "check": {"command": "cargo test", "exit_code": 0},
  "result": "landed"
}
```

The example IDs stand for full lowercase hexadecimal Git object IDs.
The daemon checks the repository's object format, commit reachability
from its configured trunk, and equality of the commit's tree to the
supplied tree. It does not execute the reported check command.

A conflict uses `{"session_id":"sess-example","step_id":"step-example",
"result":"conflict","detail":"merge conflict in src/lib.rs"}`.
The detail is bounded to 2,048 characters. A conflict skips Git entirely.

Common refusals include `landing_not_granted`, `landing_lease_held`,
`not_lease_holder`, `lease_expired`, `wrong_landing_role`, `bad_sha`,
`unreachable_sha`, `tree_mismatch`, `check_mismatch`, `check_failed`
and `git_timeout`. A successful call can be replayed with its original
idempotency key.
