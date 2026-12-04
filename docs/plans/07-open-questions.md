# 07. Open questions

Status: four answered on 2026-12-02 (marked Decided), the rest waiting for the owner. Each question has a proposed default, so an agent can start the parts that do not depend on the answer. An answer is recorded as a DN entry in `docs/DECISIONS.md` by the agent that lands the work.

| # | Question | Proposed default | Blocks |
| --- | --- | --- | --- |
| 1 | Settings: read-only first, or editable from the app from the start? | PL-03 shipped read-only. WO-28 implements the PL-06 timing allow-list, with an audit event per change and application at restart. | Answered in WO-28 |
| 2 | **Decided: no.** Owner edits have no "Save and approve" shortcut | The owner proposes, the flow runs (check, review), the owner approves | PL-23 |
| 3 | **Decided: yes.** Role names `roadmapper`, `releaser`, `challenger` and `strategist`, `designer`, `critic` | Defaults in `hboard init`; roles stay free per project | PL-22, PL-31 |
| 4 | Where does Sign out live? | In Settings, with the device list | PL-04 |
| 5 | Phone navigation | Needs you, Board, Roadmap, More (Product, Agents, Settings under More) | PL-04, PL-26 |
| 6 | Typed link format | The vocabulary in plan 04, stored in `links_json` | PL-20 |
| 7 | Anytype: can the API run with no desktop app (a headless host)? Rate limits? How is last-edited time exposed? How long does an API key live? | Unknown. The adapter stays experimental until an agent has checked the current documentation and a real instance | PL-16 |
| 8 | Anytype API version pinning | Pin the version in the adapter config and refuse a mismatch with a clear error | PL-16 |
| 9 | **Decided: yes.** N6 is re-scoped to a GitHub content adapter, as in plan 03 | The agent that lands PL-17 updates the N6 entry in `docs/BACKLOG.md` | PL-17 |
| 10 | **Decided: yes if needed.** Shared HTTP client dependency for Anytype, GitHub and a future S3 target | Added only when an adapter needs it, once, in one crate, with a line in `docs/DEPENDENCIES.md`. The owner notes that Anytype also has an MCP server; see the note below before choosing | PL-16, PL-17, PL-42 |
| 11 | Canon budget and always-on rules | 4,000 tokens; the vision's principles and non-goals always on; per-project override | PL-32 |
| 12 | Contrast rule for design tokens | WCAG AA, 4.5 for normal text | PL-31 |
| 13 | Token format | HBoard schema first, export to the W3C design tokens format and CSS variables after checking the current specification | PL-34 |
| 14 | Backup targets in v1 | `dir` and `command` only | PL-14 |
| 15 | Backup contents | Project databases by default. The device and token stores are opt-in and should then go to an encrypted target | PL-14 |
| 16 | Backup retention and schedule | Nightly snapshot, tail every 15 minutes, keep 7 daily and 4 weekly | PL-14 |
| 17 | Release checklist template: one per project, or one per release type? | One per project at first | PL-22 |
| 18 | Does HBoard ever push tags or publish packages itself? | No. Steps hold evidence supplied by a person or a build agent | PL-22 |
| 19 | Notifications on approvals and mirror failures | Later (PL-40); the first version only shows them in Needs you and Settings | PL-40 |
| 20 | Several projects: one portfolio view? | Later (PL-41). Needs you across projects comes sooner (PL-56) | PL-41 |
| 21 | Library roles: may a project widen a role, or only narrow it? | Narrow only. Widening is refused at config load | PL-52 |
| 22 | Identity storage: replicate the hash in each project database, or a central identity store? | Replicate (smaller change). A central store stays possible later | PL-50 |
| 23 | Which kinds can be inherited, and whole kinds or single documents? | Whole content kinds in the config; single-document selection later | PL-53 |
| 24 | Can a project override an inherited document? | Yes, by its own document with an approved `overrides` link | PL-53 |
| 25 | Does the shared project need a conventional name? | No. Any hosted project can be a source. `org` is only a suggestion | PL-53 |
| 26 | Session limit across projects | Keep per project; the agents view shows the total | PL-50 |
| 27 | `hboard run`: replace the process (`exec`) or start a child and wait? | `exec` on Unix, so nothing sits between the person and the harness | PL-60 |
| 28 | Which harnesses are built in | Claude Code and Codex, others through the generic entry | PL-60, PL-63 |
| 29 | Headless runs on a Claude subscription | Refused by default; API key required. Your decision after reading the grey zone in plan 09 | PL-65 |
| 30 | Tmux layout for `--all` | Yes when tmux is present, printed commands otherwise | PL-62 |
| 31 | Initial prompt text for a started role | A short fixed text per role from `roles.yaml` (title and description), no free-form instructions from the daemon | PL-60 |
| 32 | Loop defaults: 20 tasks per session, 3 rounds without progress, stop at an empty queue | As in plan 10; tune after the field test | PL-70 |
| 33 | **Decided: on by default for reviewers.** Idle waiting for a reviewer staying alive for new work | 30 minutes for roles with `independent_of`, 0 for other roles, overridable per role | PL-73 |
| 34 | How far to push unattended loops on a subscription, given the grey zone described in plans 09 and 10 | Keep the conservative defaults; use an API key for long unattended work | PL-70 |
| 35 | Where hooks are written (user level or project level) | The role's own directory created by enroll, so nothing global changes | PL-72 |
| 36 | **Decided: the current default is named `attach`, and several adapters are possible.** Word for the new axis: "session adapter", because `harness` already means the agent program in the code (`Session.harness`, `max_leased_per_harness`) | Keep `harness` for the program, say "session adapter" for the axis; overrule if you prefer another word | PL-81 |
| 37 | **Decided: study T3 Code, not OpenCode, as the first driving adapter.** Build it only after the spike says the token and MCP config can reach a thread | Spike first (PL-80); `opencode` and `acp` stay later (PL-44, PL-45) | PL-80, PL-84 |
| 38 | A new `runner` token kind with read-only queue counts, or reuse an agent token for the runner | New kind: it cannot join, claim or write. Adds an auth surface, so it needs your go | PL-82 |
| 39 | Runner limits | One live driven session per role, 20 starts per day per role, 5 minutes cooldown after a failure, stop after 3 failures in a row | PL-83 |
| 40 | T3 permission mode and authentication route for the runner | Supervised, official MCP with OAuth on localhost; decided after the spike | PL-80, PL-84 |
| 41 | Unattended Claude on a subscription through a driven session | Refused unless opted in per role, same stance as questions 29 and 34 | PL-85 |
| 42 | Where the runner configuration lives | `~/.hboard/runner.yaml`, owner level, never in a repository, secrets by environment variable name only | PL-83 |
| 43 | Try the official features (background sessions, Desktop scheduled tasks, usage-limit auto-continue) before building any runner | Yes: PL-77 field test first; the runner and the `t3` adapter stay on hold until it shows what is missing | PL-77, PL-83 |

## Anytype through its MCP server instead of its REST API

The owner pointed out that Anytype has an MCP server. It is a separate program that wraps the same REST API, so it does not remove the need for the Anytype app or its API key. For the PL-16 agent to weigh before building:

- Through the REST API, the daemon needs an HTTP client (one dependency, or a loopback-only client over the standard library for a local Anytype).
- Through the MCP server, the daemon would need an MCP client and would have to start and supervise another process (probably a Node one). That adds a runtime and a failure mode, and tool results meant for a model are a poor fit for exact digests and typed fields.
- Recommendation: REST API from the daemon. Use the MCP server for people and agents who want to browse Anytype, not for the publish path. This was not tested; the agent re-checks both against the current documentation.

## Things I could not verify from here

- Anytype's REST API details are from its public documentation as read on 2026-12-02. Behaviour with no desktop app, rate limits and drift signals were not confirmed.
- The W3C design tokens format is still a community group specification; check the published state before relying on field names.
- The fit of `roadmap_phase` and its two workflows with the new `phase` kind has not been checked against the shipped example files. The first agent on PL-20 reads them before choosing between extending and migrating.
