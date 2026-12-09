# CONFIG ERRORS — stable codes

Every configuration error starts with a stable `E-CFG-nnn` code. The integration test `config_errors_reference_covers_every_code`
requires every stable error code found in Rust sources to appear in this reference.

| Code | Cause | Fix |
|---|---|---|
| E-CFG-001 | A config file cannot be read or is not valid UTF-8 | Check the path and encoding; the message names the file |
| E-CFG-002 | YAML parse error in roles.yaml, teams.yaml, a workflow, or daemon.yaml | The message names the file and the serde_yaml line/column |
| E-CFG-010 | roles.yaml defines no roles | Add at least one role under `roles:` |
| E-CFG-011 | Two workflow files declare the same `name:` | Rename one workflow (and its team references) |
| E-CFG-012 | `trigger:` is neither `created` nor `schedule: <cron>` | Use `created` or `schedule: 0 9 * * mon` |
| E-CFG-013 | `trigger: schedule:` cron expression the parser rejects | Five fields: minute hour day-of-month month day-of-week, UTC only |
| E-CFG-014 | A workflow has an empty `flow:` | Add at least one step, gate, file or land entry |
| E-CFG-015 | The same step name appears twice in one flow | Rename one; gates may repeat, steps may not |
| E-CFG-016 | A step names a role that roles.yaml does not define | Add the role or fix the step's role prefix |
| E-CFG-017 | `max_loops` is below 1 | Set `max_loops: 1` or more |
| E-CFG-018 | `on_exhausted` is not `human` or `fail` | Use one of the two |
| E-CFG-019 | `requires` names an unknown guard | Use a name from the fixed list: spec_rows_approved, tests_pass, human.approve, verifier.accept, within_loop_limit, links_resolve, no_dependency_cycle, dates_ordered, epic_has_acceptance, release_content_done, schema_valid, references_resolve, tokens_valid, contrast_ok, no_orphan_tokens |
| E-CFG-020 | `requires: [human.approve]` but no earlier human.approve gate in the flow | Add the gate before the requiring step |
| E-CFG-021 | `requires: [verifier.accept]` but no verification stage precedes the entry | Add an independent-role step before it |
| E-CFG-022 | `on_reject` names a step that is not in this flow | Name an existing step |
| E-CFG-023 | `on_reject` does not name the entry immediately before | Make the loop target the previous step |
| E-CFG-024 | `on_reject` without `on_exhausted` (unbounded loop) | Add `on_exhausted: human` (or `fail`) and `max_loops` |
| E-CFG-025 | A step whose role has `independent_of` does not follow a step entry | Reorder the flow so it follows another step |
| E-CFG-026 | `uses` is malformed: not a non-empty list of resource names, a duplicate name, a name missing from resources.yaml, or `uses` on a gate/file/land entry | Make it a list of declared resource names on a step entry only |
| E-CFG-027 | A gate other than `human.approve` | Use `gate: human.approve` |
| E-CFG-028 | Gate `then.status` is empty | Set a status, e.g. `approved` |
| E-CFG-029 | A `file:` entry does not follow a step entry | Move it after a step |
| E-CFG-030 | `file:` target workflow's `applies_to` differs from the entry's `kind` | Match the kinds |
| E-CFG-031 | `file:` target workflow is listed by no team in teams.yaml | Add it to a team's `workflows:` |
| E-CFG-032 | `file:` names an unknown workflow | Fix the `into:` name |
| E-CFG-033 | `land:` names a role that does not exist | Add the role or fix `by:` |
| E-CFG-034 | Flow ends on a plain step (no gate, land, or loop-exhausted step) | End with a gate/land, or give the last step `on_reject` + `on_exhausted` |
| E-CFG-035 | A team references an unknown role | Fix the team's `roles:` list |
| E-CFG-036 | A team references an unknown workflow | Fix the team's `workflows:` list |
| E-CFG-037 | A role's `independent_of` names an unknown role | Fix the reference |
| E-CFG-038 | A role's `independent_of` names itself | Point at a different role |
| E-CFG-039 | A resource in resources.yaml has `capacity` below 1 | Set `capacity: 1` or more |
| E-CFG-040 | A resource in resources.yaml has `lease_minutes` below 1 | Set `lease_minutes: 1` or more |
| E-CFG-041 | `HBOARD_APP_DIR` is set but the folder has no `index.html` (daemon refuses to start) | Add an `index.html` to the folder or unset `HBOARD_APP_DIR` |
| E-CFG-042 | `public_url` in daemon.yaml is not an http/https URL with a host and no path, query or fragment | Use e.g. `public_url: https://host.tailnet.ts.net` |
| E-CFG-043 | `listen` is not loopback/tailnet and `listen_all_interfaces` is not set (daemon refuses to start, binds nothing) | Listen on 127.0.0.1/::1/100.64.0.0/10/fd7a:115c:a1e0::/48, or set `listen_all_interfaces: true` |
| E-CFG-044 | `device_idle_days` in daemon.yaml is below 1 (a paired device session would expire at once) | Set an integer >= 1, e.g. `device_idle_days: 90` |
| E-CFG-045 | A role title or description is not text or exceeds 400 characters | Use a YAML string with at most 400 characters, or omit the field |
| E-CFG-046 | Project override widens or changes a protected library role field | Narrow tools, reads or writes, add independence, or override role display text |
| E-CFG-047 | Project references an unknown library role | Use a name from the shared roles.yaml |
| E-CFG-048 | Project uses a shared role without an existing library directory | Set roles_library in daemon.yaml to the library directory |
| E-CFG-049 | Shared role is missing a nonblank description | Add a description to the library role |
| E-CFG-050 | A content route or the engine names an adapter that `adapters:` does not define, and the name is not `sqlite` | Name the adapter under `adapters:` or use `sqlite` |
| E-CFG-051 | A content group is routed to an adapter that lacks `durable_write`, `markdown_body`, or `typed_links` | Route that group to an adapter that reports the missing capability |
| E-CFG-052 | The engine adapter does not report transactions | Use an adapter that reports transactions, or `sqlite` |
| E-CFG-053 | A credential (`api_key`, `token`, `password`, `secret`, or `credential`) is written in the file | Name an environment variable instead, for example `api_key_env` |
| E-CFG-054 | A `content:` key is not `default`, `roadmap`, `product`, or a content kind those groups contain | Use a known group or kind |
| E-CFG-055 | An adapter's `type` is not built into this binary | Use `type: sqlite`. No other type is built |
| E-CFG-056 | `loop.max_tasks_per_session` is missing as an integer, or is outside 1..=1000 | Set an integer from 1 to 1000, or omit it (default 20) |
| E-CFG-057 | `loop.max_continues_without_progress` is missing as an integer, or is outside 1..=100 | Set an integer from 1 to 100, or omit it (default 3) |
| E-CFG-058 | `loop.idle_wait_minutes` is missing as an integer, or is outside 0..=10080 | Set an integer from 0 to 10080, or omit it (30 when the role has `independent_of`, otherwise 0) |
| E-CFG-059 | `loop.wait_seconds` is missing as an integer, or is outside 1..=300 | Set an integer from 1 to 300, or omit it (default 120) |
| E-CFG-060 | `loop` is not a mapping, or it contains a key other than the four limits | Use a mapping of the four known keys, or omit `loop` |
| E-CFG-061 | An inheritance source is absent from hosted project configuration | Name a project in `projects` |
| E-CFG-062 | A project inherits from itself | Name another project |
| E-CFG-063 | Inheritance rules form a cycle | Remove an edge in the cycle |
| E-CFG-064 | An inheritance kind is outside the product vocabulary | Use `vision`, `decision`, `persona`, `design`, or `experience` |
| E-CFG-065 | An inheritance rule has an empty kinds list | List at least one product kind |
| E-CFG-066 | A project lists a source more than once | Combine the kinds under one source rule |
| E-CFG-067 | An inheritance rule contains an unknown key | Use the keys `from` and `kinds` |
| E-CFG-070 | A domain references a workflow that is not configured | Fix or remove the named workflow in the named domain |
| E-CFG-076 | `duplicate entry` while parsing the domain catalog; the catalog is rejected | Remove the duplicate YAML key in the file named by the error |
| E-CFG-078 | A role declares an invalid class | Use `manager`, `executor`, or `validator`, or omit `class` |
| E-CFG-079 | Unknown key in roles, domains, teams, or workflows | Correct or remove the unknown key using the accepted keys in the diagnostic |
| E-CFG-080 | Malformed daemon `listen` address | Specify `HOST:PORT`, using brackets around an IPv6 address |
| E-CFG-081 | A project's repository or database path is not usable | Use a readable, traversable repository directory and a writable database file or location |
| E-CFG-082 | Unknown top-level key in daemon.yaml | Correct the key using the accepted names in the diagnostic, or remove it |

### Domain grants

The former empty-grants error (077) is retired. Omit `grants` to leave the
role cap unfiltered. An explicit `grants: {}` declares three empty allowlists.
Unknown tool categories and record kinds still receive the unknown-grant
error (072). The tool category list includes `land`.

At runtime, `domain_not_held` means an explicit claim needs a session that
holds every item domain. Explicit claims can also return `domain_grant_denied`
when the step has no usable submit or verification path. For item operations,
`domain_grant_denied` means the checked tool category
or write kind is absent from the item's allowance.

Workflow `file` entries require the child kind in the union of inherited
domain grants. Omit evidence-item `domains` or supply the same set as the
source inherits to the child. A mismatch returns `invalid_domains`; neither
that refusal nor a child grant refusal creates children or advances the run.

Runner queue errors:

- `runner_scope` (403): runner credentials cannot use any other HTTP route
  or MCP tool. The queue also refuses non-runner credentials.
- `runner_wait_limit` (429): all 32 long-poll slots are in use; retry later.
- `bad_queue_query` (400): a required query field is missing or malformed.
- `domain_not_held` (403): the hypothetical session requests a domain not
  covered by the runner credential.
- `unknown_model` (400): join cannot infer a model family; pass `model_family`.
- `bad_token` (401): the token is missing, unrecognized for the project, or revoked.

## MCP shim credential file

These startup errors are written to stderr without the path, assignment text,
or credential values.

| Code | Resolution |
|---|---|
| `E-MCP-001` | Remove inherited `HBOARD_TOKEN` before using `--env-file`. |
| `E-MCP-002` | Supply an absolute path. |
| `E-MCP-003` | Use an accessible, regular, non-symlink file owned by the effective user with mode `0600`. |
| `E-MCP-004` | Use an accessible parent directory owned by the effective user with mode `0700`. |
| `E-MCP-005` | Use readable UTF-8 assignment lines. The shim does not evaluate shell code. |
| `E-MCP-006` | Use only `HBOARD_TOKEN`, `HBOARD_URL`, and `HBOARD_PROJECT`. |
| `E-MCP-007` | Provide a nonempty `HBOARD_TOKEN` in the file. |
| `E-MCP-008` | File mode requires a platform where the shim can verify Unix ownership and permissions. |

## Owner-local runner

Runner diagnostics disclose only the code, never the source YAML, credentials,
URLs, or parser details.

| Code | Meaning |
|---|---|
| E-RUN-001 | Owner home or runner configuration is missing or inaccessible, or the stop marker is inaccessible. An unconfigured runner names the expected configuration file in the owner’s HBoard directory. |
| E-RUN-002 | Runner YAML does not match the closed configuration schema. |
| E-RUN-003 | Adapter or queue URL is not a bare HTTP(S) origin. Put no credentials, query, fragment, or path in it. |
| E-RUN-004 | An adapter secret or OAuth client ID reference is not an environment variable name, or `max_seconds` is not an OpenCode adapter setting in the range 1–600. |
| E-RUN-005 | Mapping has an unknown adapter, invalid identifier, or non-absolute working directory. |
| E-RUN-006 | A role limit is zero, or `daily_tokens` is not a positive integer on a role mapped to OpenCode. |
| E-RUN-007 | The working directory's role declaration is unreadable, malformed, or missing the mapped role. |
| E-RUN-010 | Role mapping is missing a valid `model_family`. |
| E-RUN-011 | Queue token reference is missing or invalid, or the referenced environment variable does not contain a usable token. |
| E-RUN-012 | Queue client could not be initialized. |
| E-RUN-013 | Queue token was not recognized or was revoked. |
| E-RUN-014 | Queue access was forbidden. |
| E-RUN-015 | Credential is not scoped to the runner queue. |
| E-RUN-016 | Credential does not hold a requested domain. |
| E-RUN-017 | Transient queue failure, including transport errors, queue saturation or daemon errors. |
| E-RUN-018 | Queue request was permanently rejected. |

| E-RUN-020 | Adapter billing declaration missing. Set `billing: api_key`, `subscription`, or `local`. |
| E-RUN-021 | Unknown adapter billing declaration. Use one of the three supported values. |
| E-RUN-022 | Unattended Claude on a subscription requires a per-role opt-in after reviewing Anthropic's terms (plans 09 and 11). |
| E-RUN-023 | An unverified adapter requires `acknowledged_untested: true` on the role. |
| E-RUN-024 | Doctor could not get a successful adapter health response. |
| E-RUN-025 | Doctor found an adapter version different from its pin. |
| E-RUN-026 | Doctor could not compare a pinned adapter version because health did not report a version. |
| E-RUN-027 | The installed sibling runner could not produce a usable doctor report. |

| E-RUN-030 | The OpenCode HTTP transport is unavailable. |
| E-RUN-031 | The OpenCode server does not report exactly 1.19.6. Use the pinned version, or rerun the [PL-87 probe](notes/PL-87-opencode-serve.md) before revising the pin. |
| E-RUN-080 | Doctor could not find an executable `opencode` on the owner's PATH. Install the pinned version and make it available to the runner. |
| E-RUN-081 | Doctor found an OpenCode version other than the exact pin. Use the pinned version, or rerun the [PL-87 probe](notes/PL-87-opencode-serve.md) before revising the pin. |
| E-RUN-082 | Doctor could not read the OpenCode version within the deadline. Check that `opencode --version` works on the owner's PATH. |
| E-RUN-083 | `invalid OpenCode configuration`: doctor rejected the rendered configuration; no config file was written. Check the mapped role's configuration, including ordered allow/deny rules and token interpolation. |
| E-RUN-084 | `invalid OpenCode state file`: doctor could not validate the published state. Check its owner-only permissions, JSON fields, and OpenCode version pin. |
| E-RUN-085 | `stale OpenCode state file`: doctor warns that the recorded process is no longer current. Check whether the runner still owns a live process matching the record. |
| E-RUN-086 | `OpenCode health unreachable`: doctor's direct loopback health probe failed. Check whether the recorded OpenCode server is reachable on its published port. |
| E-RUN-087 | `OpenCode health accepts unauthenticated requests`: doctor failed because the unauthenticated health probe succeeded. Check loopback authentication; the probe must receive HTTP 401. |
| E-RUN-088 | `unexpected OpenCode health status`: doctor received neither HTTP 401 nor a success response. Check the response from the published server's health endpoint. |
| E-RUN-032 | OpenCode does not report the `hboard` MCP server connected. |
| E-RUN-033 | OpenCode rejected the request or returned an unexpected response. |
| E-RUN-034 | The OpenCode instance configuration is invalid or could not be written. |
| E-RUN-035 | The OpenCode server could not be started or stopped. |
| E-RUN-036 | The runner could not write the OpenCode permission journal. |
| E-RUN-037 | Multiple OpenCode sessions match the runner in the instance directory. |
| E-RUN-050 | The drive registry does not recognize an adapter kind. Use `fake` or `opencode`. |
| E-RUN-051 | OpenCode requires a nonempty agent MCP token in the named `secret_env`, distinct from the runner queue token. |
| E-RUN-052 | The runner could not acquire the owner runtime directory and lock. Check for an existing runner. |
| E-RUN-053 | The runner could not check the stop marker or append its lifecycle journal. |
| E-RUN-054 | The adapter did not confirm session termination during shutdown. |
| E-RUN-055 | OpenCode requires a resolvable, dedicated working directory per role and a resolvable runner executable path. |
| E-RUN-090 | OpenCode server capacity is full. The role rechecks the queue without counting a failure. |
| E-RUN-091 | OpenCode lifecycle settings are invalid. Set the server limit to 1–64 and idle seconds to 5–86400. |
| E-RUN-092 | OpenCode server RSS could not be sampled. The runner continues without the measurement. |
| E-RUN-056 | A role worker could not start or join. |
| E-RUN-070 | Instance domains are empty, malformed, or conflict with mapping domains. |
| E-RUN-071 | The daemon did not confirm the requested agent scope. |
| E-RUN-072 | The agent scope was confirmed, but the launcher cannot forward it. |
| E-RUN-073 | The runner could not publish the owner-only OpenCode state file. Check whether the child is still running and whether the runner can atomically write state in its runtime directory. |
| E-RUN-100 | The runner could not establish its private runtime storage or read/write the private OpenCode usage ledger. |
| E-RUN-101 | The durable intent and quota record is unreadable, invalid, or has an unknown version. Quota is not reset. |
| E-RUN-102 | The runner could not atomically update its durable intent and quota record. |
| E-RUN-104 | A previous start has an unknown outcome. It remains charged against quota and the role observes its cooldown. |
| E-RUN-105 | Doctor ignored a legacy flat OpenCode state file. |
| E-RUN-106 | OpenCode process identity or state could not be verified. |
| E-RUN-107 | The adapter session was lost after restart. The runner counts a failure. |
| E-RUN-108 | An OpenCode launch may have survived without publishing a verifiable process record. The runner defers that role instead of launching a duplicate. |
| E-RUN-120 | Local process or socket inspection failed. No recovery signal was sent; check the availability and output of the inspection tools. |
| E-RUN-121 | OpenCode recovery identity was not confirmed, or the launch fence matched ambiguous survivors. The role was deferred without signalling them. |
| E-RUN-122 | The OpenCode recovery stop or its state cleanup failed. The runner does not launch a replacement in that recovery attempt. |
| E-RUN-123 | The runner could not remove the launch fence after a recovery stop. |
| E-RUN-124 | The previous OpenCode server was stopped because its loopback password was obsolete. The role can start a replacement when the queue allows it. |
| E-RUN-125 | An unpublished OpenCode server was found behind the launch fence and stopped. The role can start a replacement when the queue allows it. |
| E-RUN-126 | T3 loopback OAuth pairing or authenticated transport failed. Check the loopback origin, pairing credential environment reference and requested scope. The credential and remote error body are not displayed. |
| E-RUN-127 | The configured T3 build or MCP `serverInfo.version` did not match the pinned build. One leading lowercase `v` is optional; the remaining value must match exactly. The build pin is separate from the MCP protocol pin. |
| E-RUN-128 | The T3 MCP initialize response did not negotiate the pinned protocol `2025-06-18`. |
| E-RUN-129 | T3 interrupt was refused, unsupported on this connection, or not acknowledged. This does not confirm thread termination. |
| E-RUN-130 | The T3 MCP transport rejected a previously assigned session ID. The connection is invalidated and operations are not replayed. This does not confirm thread termination. |
| E-RUN-131 | The T3 target is missing or invalid. Configure a T3 project ID, explicit provider and model, and a matching role harness. |
| E-RUN-132 | T3 did not return a usable thread reference or observation. The runner does not infer a stopped thread from a failed read. |
| E-RUN-133 | T3 stop is unsupported. An interrupt acknowledgement is not proof of stop. |
| E-RUN-134 | T3 doctor could not resolve a usable pairing credential or a non-empty OAuth client ID from the configured environment variable. Pairing also fails with this code if the configured client ID variable is missing, empty, or not valid UTF-8. |
| E-RUN-135 | T3 doctor did not verify the server build, authenticated MCP reachability, or OAuth scopes (warning). |
| E-RUN-136 | T3 OAuth revocation failed or a single same-bearer MCP probe did not return HTTP `401` (warning). The runner preserves its original exit result and does not retry. See the [T3 owner guide](T3_GETTING_STARTED.md#pair-check-and-run) for manual cleanup. |
| E-RUN-137 | The T3 session reached its local duration limit (warning). The runner requests interruption and ends the session locally without confirming or recording a stop. Later work must launch a new thread. |
| E-RUN-138 | T3 rejected an OAuth authorization or token request using the configured client. Check the client registration, redirect URI, and pairing credential. The runner does not register a replacement. |
| E-RUN-139 | An OpenCode turn reached the adapter's `max_seconds` limit (default 600). The runner requests abort and closes the turn locally even if abort is not confirmed. |
| E-RUN-140 | The OpenCode role reached `limits.daily_tokens`. The runner defers new turns until the next UTC day and requests abort if it observes the limit during a turn. |
| E-RUN-141 | The ACP executable is missing or the command or an argument is empty or contains a NUL or newline. |
| E-RUN-142 | An ACP frame was invalid, the stream ended, the response timed out, or the negotiated protocol version was not 1. |
| E-RUN-143 | ACP `session/request_permission` had no reject option. The client cancelled the request and did not select an allow option. |
| E-RUN-144 | The runner sent `session/cancel` or hit `max_seconds` and closed the turn locally. This does not show that the model stopped. |
| E-RUN-145 | ACP doctor could not finish a dry `initialize` against the configured executable. |
| E-RUN-146 | Reported ACP usage reached `limits.daily_tokens`. Usage the agent does not report is not counted, so this limit does not trip until a `usage_update` arrives. For ACP this limit is the observed context size, not billed tokens. |
| E-RUN-147 | The ACP MCP credential file was missing, not mode 0600, not in a mode 0700 directory, or the token appeared in `session/new`. The runner names `hboard mcp --env-file` and deletes the file when the child stops. |
| E-RUN-148 | An ACP role environment allowlist entry is not a valid name, or the child received a variable from the parent that the role did not list. The default list is `PATH`, `HOME`, `LANG`, and `TERM`. The doctor ignores the platform names `LC_CTYPE`, `__CF_USER_TEXT_ENCODING`, `CPATH`, `LIBRARY_PATH`, `MANPATH`, and `SDKROOT`. |
| E-RUN-149 | An ACP role has no `agent_token_env`, or that variable is missing or empty, so the session does not start. The error names the role and the variable and does not print the value. The same code rejects a malformed variable name and an `agent_token_env` field on an adapter that does not read it. The runner does not mint the token. |

## Command-line rendering

The `hboard` binary prints one error line: `<path>: <CODE>: <message> -> <next>`.
`-` stands in when no path applies. The message keeps the sentence the command
already used.

| Code | Meaning |
|---|---|
| E-CLI-001 | The command stopped with an error that has no more specific code. The message is that error's text. |
| E-CLI-003 | Status could not read the UI secret because the daemon has never been started. |
| E-CLI-004 | A filesystem call failed. The line names the path. |
| E-RUN-038 | The listen address is already in use, or a specific address refused connections and still could not be bound. The error reports once that the port is unavailable, likely reserved or blocked. Set another listen port in `~/.hboard/daemon.yaml`, then run `hboard up`. |
| E-RUN-039 | The daemon could not bind its listen address. If binding port `0` reports that the address is in use, no free port could be allocated. Free some local connections or set a fixed listen port. |

A daemon that encounters a held database lock exits with code 3.
Background `hboard up` reports a held database lock at once only when the recorded holder PID is not running. When the holder is running or its PID record is still empty or unreadable, it waits up to 10 s to attach to that daemon. Only that attach path may use the shared log and `daemon.addr` in place of a start file, as before.
`hboard up` and `hboard restart` read startup output from a per-spawn file and fall back to new log output when printing startup failures.
There is no drain retry: the daemon does not wait for an old daemon to finish shutting down. `hboard up` right after `hboard stop` may need a rerun.

`hboard init` prefers ports 20000 to 32000, below the usual ephemeral ranges, and falls back to an OS-assigned port after 64 attempts.

## Record links and tags

These codes are returned by record writes and filtered reads. They are not
configuration-file codes.

| Code | Cause | Fix |
|---|---|---|
| `link_self` | `related_to` targets the record that stores the link | Remove the self link |
| `duplicate_link` | The same `related_to` target is repeated | Keep one link |
| `link_target_missing` | The link target is not a record | File the target first |
| `unknown_link_type` | The type is outside the vocabulary, or `new` is used with a type other than `depends_on` or `related_to` | Use `part_of`, `depends_on`, `targets`, `ships_in`, `informs`, or `related_to` |
| `dependency_cycle` | The resulting `depends_on` graph contains a cycle | Remove a `depends_on` link |
| `too_large` | One request has more than 30 links or more than 10 new records | Split the request |
| `idempotency_conflict` | A grouped creation key already belongs to a different request | Retry with the original request or use a new key. |
| `invalid_cursor` | A board or roadmap cursor belongs to a different project, domain, or tag | Request the first page with the desired filters. |
| `invalid_tag` | A tag is empty, longer than 32 characters, uses another character, or the record would have more than 12 tags. `error.key` is the offending label | Send 1 to 32 characters from `a-z`, `0-9`, `-`, `_`, `/`, `:` |
| `invalid_tag_filter` | `tag` is repeated or contains a comma | Send one `tag` parameter |
| `tags_owner_only` | A role supplied a tag field on a write (HTTP 403) | Leave tags unset so the owner can manage them. |
