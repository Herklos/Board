# 13. Domains: three role classes, work organised by domain

Status: PL-96 configuration and record storage implemented. The Domains screens
still use mock data. Interaction, permissions and token scope remain in the
follow-up tasks. Written on 2026-12-05 from the owner's domain architecture.

Plans 04 and 05 added a project-management trio and a product trio next to the dev trio, and the sidebar grew one entry per area (Product, Growth, Security, Ops). This plan replaces that growth with one idea: **a domain is configuration, not a new set of agents.**

## The model in one page

- **Three optional role classes, the same vocabulary in every domain.**
  - `manager`: finds subjects, maintains the board and decides what is ready. Includes `planner`, `roadmapper`, `releaser` and `strategist`.
  - `executor`: does the work (code, writing, publishing, deploying, actions). Today's `builder` and `designer`.
  - `validator`: checks whether an item is ready or done. `reviewer`, `challenger` and `critic` retain their existing per-role `independent_of` links.
- **A domain** is a named area of the project: `code`, `product`, `growth`, `security`, `ops`, and any the owner defines. It has its own rules for what "ready" and "done" mean, its own workflows and approvals, its own grants, tools, MCP servers and credential names, its own memory, decisions, goals, roadmap and usage.
- **Every item belongs to one domain or more.** Tasks, phases, epics, releases, decisions, goals, memory notes. An item with no domain gets the project's `default_domain`, so nothing is unscoped.
- **Dashboards are filters.** A domain dashboard is the project's data filtered by domain. The same filter is available on the board and on Needs you.

What does not change: the project is the unit of storage; a session belongs to one project; approvals and the independence rule work as today; the daemon never starts agents; HBoard never holds a provider credential.

## Decisions taken with the owner (2026-12-05)

1. Three classifications: manager, executor, validator. Role IDs, skill bindings and authorization remain unchanged in PL-97.
2. One session works in one domain (or a declared set, see decision 3). Contexts are not mixed inside a session.
3. An item may have several domains. That **extends** what the executor may do on it: the item's grants are the union of its domains' grants, capped by the role. A session may claim such an item only if it is allowed every one of the item's domains (see "Effective permission").
4. The sidebar becomes: Needs you (pending approvals), Project (the board, roadmap, releases), Domains, Agents, Settings. Product, Growth, Security and Ops leave the sidebar and become domains.

Open: where the domain filter of a session is set. Compared below, with a recommendation.

## The domain definition (`.hboard/domains.yaml`)

```yaml
default_domain: code
domains:
  code:
    title: Code
    icon: code            # from a closed list of glyphs, never free text
    summary: "Build and maintain the product."
    workflows: [coding-task]
    ready: "The spec row is approved and has acceptance criteria."
    done: "Tests pass and the validator reproduced the evidence."
    skills: { manager: plan, executor: build, validator: verify }
    grants:
      tools: [read, write, shell, test]
      reads: [spec_row, task, decision, persona, design]
      writes: [task]
    mcp: [hboard]
    credentials: []        # names only; values live with the harness, never in HBoard
  ops:
    title: Ops
    icon: cycle
    summary: "Deploy, publish, maintain and supervise."
    workflows: [deploy-release]
    ready: "The release is approved and the checklist is green."
    done: "The deploy is verified in the target environment."
    skills: { manager: plan-ops, executor: deploy, validator: verify-ops }
    grants: { tools: [read, write, shell], reads: [release, task], writes: [task] }
    mcp: [hboard]
    credentials: [DEPLOY_KEY_NAME]
```

`credentials` lists the names an instance of this domain needs. HBoard checks that the instance profile declares each name and never sees a value. This extends the existing rule that HBoard never touches provider credentials.

## Effective permission

For one call by a session on one item:

1. The role supplies the existing tool, read and write caps.
2. Take the union of the item's domain grants. An omitted `grants` leaves the role cap unfiltered for the whole item. Within a declared `grants` block, omitted lists are empty. A project without a catalog has the built-in unrestricted `default` domain.
3. Intersect the allowance with the existing role authorization for the tool category and write kind. Item calls can return `domain_grant_denied` at call time. Item reads, lists and the shim's `tools/list` retain their existing visibility and role behavior. The catalog's `grants.reads` is documentation only. Calls without an item keep their existing authorization.
4. A session must hold every domain of an item to claim it. Queue scans skip other items. An explicit claim returns `domain_not_held` with the item and session domain names. Legacy sessions with no stored domains hold only the current project default.
5. The independence rule still applies per item.

A workflow `file` entry gives each child the source item's domains. An empty
legacy source uses the project default. Automated filing requires the union
of inherited grants to allow the child kind. Evidence item `domains`, if
supplied, must equal the inherited set or the call returns `invalid_domains`.
A denial rolls back the workflow transition and files no records.

Visibility is decided (D10, DN-128): retain role-based reads, including
references, `after` dependencies and aggregate views that span domains.

What this cannot limit: the harness's own shell, network and credentials. HBoard sees only its MCP tools and record kinds. That is why the session filter below is a real boundary only when paired with a separate harness profile per domain (plan 12, `runner.yaml`).

## Where the session's domain filter is set: options

| Option | What it is | For | Against |
| --- | --- | --- | --- |
| A. At token creation | `hboard enroll --domain ops` stores the allowed domains with the token in the daemon | Enforced by the daemon; the agent cannot widen it; owner decides once | Changing it means re-enrolling or editing the token; the runner cannot choose per instance |
| B. In `runner.yaml` | Each instance lists its `domains` and sends them at join | Easy to change; sits next to the harness profile | Client-side: a compromised or misconfigured client could ask for more |
| C. In `domains.yaml` | Each domain lists the roles or instances allowed | One file shows who serves what | A token is not tied to an instance, so it says nothing about who is calling |
| D. Two layers | The token carries the **allowed** domains (A). The session **narrows** them at join, from `HBOARD_DOMAINS` set by the runner or the enroll files (B). The daemon rejects a narrowing outside the allowed set | Authority is on the daemon side and owner-set; convenience on the runner side; matches how roles work today | Two places to look; needs a join parameter and a token field |

**Recommendation: D.** The filter is a security boundary, so the authority must be where the agent cannot edit it: the token, set by the owner with `hboard enroll`. The convenient choice per instance, which domain this session serves today, is a narrowing of that set at join, and the runner or the enrolled harness files write it. A token with no domains is refused (every token names at least one), and `hboard doctor` lists, per token, the allowed set and the sessions narrowing it. This reuses the existing path where a token's role is validated at join (plan 08) and records the effective set in the daemon. Legacy tokens receive only the validated project's default at their first daemon start after migration. Later catalog additions and default changes preserve that assignment.

PL-99 validates, stores and reports these scopes. PL-98 enforces the session scope on claims and applies the effective item permissions described above.

## The Domains screens

The sidebar entry **Domains** opens a list: one card per domain with its title, summary, open items, waiting approvals, agents serving it and usage. A card opens the domain dashboard, with tabs:

| Tab | What it shows | Source |
| --- | --- | --- |
| Overview | Counts, items waiting for the owner, the live sessions, the domain's goals and its latest decisions | Filters over existing data |
| Tasks | Items of the domain by state, with the same cards as the board | `GET` lists with a `domain` filter |
| Roadmap | Phases, epics, releases and milestones of the domain | Plan 04 kinds with a `domain` field |
| Decisions | Decisions that apply to the domain | Plan 05 kind `decision` |
| Goals | Objectives and how they are measured | New kind `goal` (approval flow like other content) |
| Memory | Notes the domain keeps for its agents, approved before use | New kind `memory`, same approval flow |
| Usage | Calls, tokens and runs by role and by day for the domain | Telemetry counters attributed to the session's domain |
| Config | Grants, tools, MCP servers, credential names, workflows, ready and done rules, who may serve it | `domains.yaml`, read only to begin with |

Rules for the screens: text from the daemon is shown as text; credential names are shown, values never exist; a change to grants, tools or MCP entries goes through the same approval flow as any content change (decision 8 of the plans README), and until that flow exists the Config tab is read-only and says the file to edit.

## What exists

PL-96 validates the optional catalog and stores at least one domain per record.
See [DN-117](../DECISIONS.md#dn-117--store-record-domains-as-memberships).
PL-100 exposes the [owner domains API](../DOMAINS_API_CONTRACT.md).

The sidebar and the Domains screens are sketched in the app with fixed sample domains (code, product, growth, security, ops) and no daemon data. Each screen carries a Draft banner. Nothing is connected. The existing Product screens (documents, theme) and the Project screens (board, roadmap, releases) are unchanged and reachable from the sketch.

## Tasks (proposals)

| Id | Owner | Size | After | What | Done when |
| --- | --- | --- | --- | --- | --- |
| PL-96 | R | M | none | Done. Optional catalog with coded validation and a membership table backfilled to the project default | Validator, daemon restart, single-statement reads and mirror restore tests |
| PL-97 | R | M | PL-96 | Done. Optional manager, executor and validator classifications for skill selection, metrics and display; existing role identities and permissions stay unchanged. Authority consolidation is deferred to PL-97b and requires per-skill caps. | Both shipped configurations classify every role and preserve the permission baseline. Class validation, doctor warnings and owner serialization are covered by tests. |
| PL-98 | R | M | PL-96 | Done. Effective permission, strict multi-domain claims, and inherited workflow filing | Exhaustive permission and claim tests, workflow and product regressions, and [five tagged daemon loops and the verification gate](../OVERNIGHT_REPORT_45.md) |
| PL-98b | R | M | PL-98 | Done. Claims enforce the write or verification grants required by the step (D11c, DN-129) | Claim and planner regression tests |
| PL-99 | R | S | PL-96 | Done. Token allowed domains (`hboard enroll --domain`, stored with the token) and narrowing at join (`HBOARD_DOMAINS`), refused outside the allowed set; doctor lists both | Tests for refusal, narrowing and one-time assignment of legacy tokens to the configured default |
| PL-100 | R | M | PL-96 | Done. `GET /v1/domains` (config summary and counts) and a `domain` filter on the list endpoints (records, roadmap, decisions, needs-you) | Contract doc, tests, old clients unaffected |
| PL-101 | R | S | PL-99 | Done. The domains usage API and `hboard usage` report 30 UTC days of calls and tokens by session role and domain, and runs by item domain | Counters match fixture sessions and items before and after a real-daemon restart |
| PL-102 | R | M | PL-96 | Done. Kinds `goal` and `memory` with the approval flow; memory handed to executors and validators as extracts chosen by deterministic code, as for product documents | Flow tests; a memory note is not served before approval |
| PL-103 | U | M | PL-100 | Domains screens on real data, replacing the sample data | Browser checks on a fixture world with two domains; narrow widths; hostile text |
| PL-104 | U | S | PL-100 | Domain filter on the board, roadmap and Needs you | Filter state in the address; counts match the API |
| PL-105 | R | S | PL-99, PL-88 | `domains` per instance in `runner.yaml` (plan 12), written to `HBOARD_DOMAINS` and checked against the token | Fake-adapter test; a wider request is refused |
| PL-106 | R | M | PL-96 | Done. Kind `papercut` and the MCP tool `report_papercut`, with caps, a daily cap per session, a refusal code for secret-looking text, domains from the item or the session, and the existing approval flow | Tool and flow tests; oversize and secret-pattern refusals; text shown as text; old clients unaffected |
| PL-107 | R | S | PL-96 | Done. `hboard export evals --domain` as JSON lines of rejected items with their reasons, optional papercuts | Golden-file test; no token or secret in the output; empty domain gives an empty file and a clear message |
| PL-108 | R | S | PL-101 | Done. Optional `skill` name and digest at join, stored per session, usage by skill in the agents API | Old sessions without it unchanged; two digests of one skill are told apart in a real-daemon test |
| PL-109 | R | M | PL-100, PL-101 | Done. Read-only validator metrics per domain and period (verdicts, accepted-then-owner-rejected, and D9 reversals) in the API and CLI | Counts match a fixture history; the definition is written down in the contract doc |
| PL-109-UI | R | M | PL-109 | Validator metrics in the Usage tab; reviewer owns this after PL-109 merges | Usage tab displays the read-only API metrics |

## Learning loop (added 2026-12-05)

Prompted by a public account of how another company runs its agent skills (a LinkedIn post, figures not verified): agents report their own failures, rejected work becomes a test set, and each skill is measured. HBoard keeps the data and the approval; the owner runs any evaluation outside it. Nothing here lets a skill, role or domain change itself: an improvement is a proposed item, approved like any other change, with its evaluation result attached.

Four pieces, in order of cost:

1. **Papercut (PL-106).** A kind `papercut` and one MCP tool, `report_papercut`, available to all three roles. A papercut says: which skill or step, what happened, the context in a few sentences, a suggested fix, a severity from a closed list. It carries the domains of the item being worked, or the session's domains when there is none. It goes through the usual flow: filed, triaged by the manager, approved by the owner if it asks for a change, closed. Limits: text capped (about 1,000 characters per field), a daily cap per session, shown as text only, and refused with a code when it looks like a key or token. The skill tells the agent not to paste prompts, tool arguments, file contents or secrets; the daemon cannot prove it, so the rule from the telemetry contract (never store those) is stated again in the tool description and checked by tests on the obvious patterns.
2. **Evaluation export (PL-107).** `hboard export evals --domain <name> [--since <date>]` writes JSON lines, run by the owner on their machine: for each item the validator rejected, or the owner rejected, the record id, domain, title, criterion, the rejection reason, the role and step, and timestamps. Papercuts can be included with a flag. No tokens, no session secrets. HBoard runs no evaluation; the file feeds whatever the owner uses.
3. **Skill identity in the session (PL-108).** An optional `skill` (directory name and a content digest) sent at join, stored with the session, and shown in usage by skill. It lets the owner compare calls, tokens and rejections between two versions of a skill, or with and without one. Reported by the harness, so advisory, like the other telemetry.
4. **Validator metrics (PL-109).** The API and CLI report domain verdicts per period, owner declines after acceptance, and D9 retry outcomes. An unchanged retry counts as a reversal when both commit and evidence are known. A retry with an observed change counts as a productive catch. See DN-170 and DN-171. The Usage tab is PL-109-UI.

What this deliberately leaves out: a skill generator, automatic skill edits, an evaluation runner, and a tool gateway to cut MCP tokens. HBoard's own shim exposes a small tool set; the lever that matters here is keeping each domain's `mcp` list short, so only that domain's servers are loaded.

A measurement caveat that argues for per-domain and per-model figures: a cost saving that held for one skill in the source account made another skill, code review, cost more and score lower than the strongest model alone. So the Usage tab reports by role, domain and model, and no default is tuned from one skill's result.

## Risks

- **Classification of the trios.** PL-97 keeps each existing role and its domain restrictions. Any later authority consolidation belongs to PL-97b and requires per-skill caps.
- **A generic validator may approve without skill.** The ready and done rules and the validator's skill per domain must be concrete, with the evidence the validator has to reproduce.
- **Several domains on one item widen permissions by design.** The claim rule (a session must hold every domain) is what keeps this from being an escalation path. It also means some items need a broader session; the owner decides which.
- **The filter is not a sandbox.** It limits HBoard's tools and records. Shell, network and credentials are limited by the harness profile and the machine.

## Open questions

1. Is `default_domain` a single project-wide value, or may it depend on the record kind?
2. Who may create a domain: only by editing `domains.yaml`, or also from the app through an approved change?
3. Should memory notes be per domain only, or can a project-level memory exist as a domain of its own (`general`)?
4. Do goals need measures from outside HBoard (a metric read from somewhere), or are they text with a state?
5. Decided (D9, DN-127). Report reversals separately per domain: a rejection followed by acceptance with the same evidence digest and commit SHA is neither a productive catch nor a first-pass acceptance. Measurement only.
