# 02. The Agents view

Status: planned. Daemon work for a Rust agent, screen for the UI agent.

## Goal

See which agents exist, which are connected now, what each one is for and what it is doing, from the phone or the desktop.

## Three different things, kept apart

| Thing | Meaning | Where it comes from | Trust |
| --- | --- | --- | --- |
| Role | A job: planner, builder, reviewer and the new PM and product roles. Has a description, tools, what it reads and writes, independence rule | `.hboard/roles.yaml` | The owner wrote it |
| Enrolled machine | A token minted for a role on a machine | The agents table (`hboard enroll`) | The owner created it |
| Session | A live harness that joined: harness, model, family, machine, last call | The sessions table | Declared by the session, so shown as declared |

The screen must never present a model name or any session-supplied text as verified. It is what the session said at join.

## Data

`roles.yaml` gains optional fields per role:

- `title`: a short label for the screen. Defaults to the role name.
- `description`: one or two sentences saying what the role does and does not do. Validated for length (at most 400 characters) and rendered as plain text, never as markup.
- `team`: already implied by `teams.yaml`; the screen derives it.

New owner route `GET /v1/agents?project=` returns, for each role:

- the role fields above, its tools, its `reads` and `writes`, `independent_of`;
- its enrolled machines: machine, created, last seen, revoked, and never a token or a hash;
- its live sessions: id, harness, declared model, declared family, machine, joined, last call, and the step it currently holds (if any), derived from leases;
- a health flag per session: active, quiet (no call for more than half the inactivity limit), or at risk (close to the limit that moves its step to needs_check);
- recent work: the last 10 steps and verdicts by sessions of this role, as ids and states.

Only roles listed in `roles.yaml` appear as roles. A session whose role is missing from the config is shown under "Unknown role" so it is noticed, not hidden.

## Screen

- List grouped by team. Each role is a card: title, description, number of live sessions, a dot for health.
- Detail: description, tools in plain words (read, write, run commands, run tests), what it can read and write, who it must be independent of, machines, sessions, recent work with links to the records.
- Empty and degraded states: no sessions yet ("Open a session with `hboard enroll`" with the command for the owner's shell), daemon unreachable, stale data indicator like the inbox.
- Polling: same visibility-aware rule as the inbox, a slower interval (10 s) because nothing here is time-critical. It must not reintroduce the heap growth tracked as U-009.
- Read-only. Revoking a machine stays in the CLI in phase 1; phase 2 may add Revoke with the same confirmation pattern as Devices.

## Acceptance

- A role with a long description, a role with none, an unknown role, a revoked machine, a quiet session and a session at risk all render in the fixture worlds without clipping at 160 px.
- Hostile text in a declared model name or a role description is shown as text and changes nothing.
- No response of `/v1/agents` contains a token, a token hash, the UI secret or a device token (a test greps the whole body).
- The route refuses a role token with `wrong_credential`.
- `hboard doctor` warns when a role has no description.

## Several projects

With one identity allowed in several projects, the view lists one row per identity with its projects, its role in each and its sessions per project and in total, and filters by project. Machines stay daemon-wide. See [08-multi-project-agents.md](08-multi-project-agents.md).
