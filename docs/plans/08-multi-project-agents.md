# 08. Agents across projects, shared roles and organization-level documents

Status: planned. Rust agents for identity, roles library, inheritance and canon; UI agent for the project-aware views. Written on 2026-12-02 after the owner's answers: one agent identity may work in several projects, and the owner wants both shared things (roles, documents) and fully independent projects.

## Requirement

1. An agent identity (one token) can work in several projects, whatever its domain: dev, project management or product are only roles.
2. Roles and product documents can be shared across projects (a brand, a design language, common personas, a standard builder role).
3. A project that shares nothing behaves exactly as today and can be exported, backed up and restored alone.

## Today (from DN C8 in `docs/DECISIONS.md` and the join check in the engine)

- One daemon hosts N projects. Each has its own store, engine, `.hboard/roles.yaml` and workflows.
- An agent row carries one `project`. A token from another project gets `wrong_project` at join. `hboard token revoke` already revokes in every project database. The shim picks the project with `HBOARD_PROJECT` and no tool schema depends on it.
- Token creation validates the role against that project's `roles.yaml`.
- Devices and their sessions are daemon-wide (`devices.db`), not project data.

## Rule that does not change

A session belongs to one project. Claims, leases, idempotency keys, the independence of the reviewer and the content mirror are all computed inside one project. Nothing in this plan lets one session read or write two projects. Sharing is done by identity (many sessions, one per project) and by explicit, read-only inheritance of approved content (below).

## 1. One identity, several projects

An agent identity is a name, one secret, and a list of `(project, role)` pairs.

- Creation: one token with a role per project, for example `--project octobot:builder --project web:reviewer` (exact flags are for the agent to settle). The secret is shown once, as today.
- Storage: the same token hash is inserted in the database of each listed project, with that project's role, which is validated against that project's roles. This reuses the existing authentication path and the existing "revoke in every project" behaviour.
- Join: the shim joins the project named by `HBOARD_PROJECT`. A project not in the identity's list still gets `wrong_project`. Each join is a session of that project.
- One shim per project, because the tool schemas carry no project argument (a C8 decision). `hboard enroll --project a --project b` writes one MCP entry per project, all with the same environment variable for the token, in the harness files it already writes.
- Roles can differ per project. The same identity may be builder in one project and reviewer in another. The independence rule is evaluated per record inside a project, so it is unchanged. An identity can never hold two roles in the same project.
- Consistency: separate SQLite files cannot be written in one transaction. Creation inserts into every project and, if one fails, revokes the ones already inserted and reports it. Revocation tries every project and reports any failure. `hboard doctor` compares the hash across project databases and flags a token present in some projects of its list and missing in others.
- Limits: `max_sessions_per_agent` is counted per project today and stays so. An identity in three projects can hold three times the sessions overall. The agents view shows the total.

**Alternative, not chosen:** a central identity store like the device store. It removes the cross-database consistency problem and gives one list of identities. It also moves token authentication away from the project store, which is a larger change than this one. It can be taken later without changing the commands. The agent that builds PL-50 may propose it with evidence.

## 2. A shared roles library

- A daemon-level library of roles, in a directory named in `daemon.yaml`. A project's `roles.yaml` can use a library role by name and add local changes.
- Local changes may only **narrow** (fewer reads, writes or tools, an added `independent_of`). Widening a library role in a project is refused at config load with a code. This keeps one place where "what a builder may do" is decided, and a project cannot quietly give itself more. Open question 21.
- A project without `use:` entries and a daemon without a library behave as today.
- Roles are configuration, loaded at daemon start. They are not approved content and do not go through the approval flow, as today.
- Descriptions (plan 02) come from the library role unless the project overrides them.

## 3. Organization-level documents

Chosen design: **the organization is an ordinary project.** A daemon may host a project (any name; `org` by convention) whose product documents are meant to be shared. Other projects inherit from it. No new engine concept is needed: the shared documents have records, revisions, the `product-change` workflow (plan 05), reviewers, the owner's gate, adapter routing, drift detection and the backup mirror, because they live in a normal project.

Configuration (proposed):

    projects:
      - name: org
      - name: octobot
        inherits:
          - from: org
            kinds: [vision, design, persona]
      - name: web
        inherits:
          - from: org
            kinds: [design]
      - name: scratch          # shares nothing

Rules:

1. **Read-only and explicit.** A project reads only the kinds it lists, only approved revisions, only from a project it names. Only content kinds can be inherited. Engine kinds (task, spec row) and anything else are refused at config load.
2. **No cycles.** A inheriting from B inheriting from A is refused at config load.
3. **Same canon rules.** Inherited documents enter canon selection (plan 05) with the same priority and budget rules, marked with their source project. A `drifted` or unapproved revision never enters.
4. **Override by approval.** A project may replace an inherited document for itself by creating its own document with an `overrides` link to the inherited one. That is a normal `product-change` in the project, with its bar, critic and owner gate. Canon then uses the project's document and hides the inherited one for that project only.
5. **Frozen at claim and self-contained.** When a task freezes its bar, the inherited extracts it uses are copied into the claiming project's store as immutable canon snapshots with their source project, revision and digest. A reviewer receives the snapshot. So a restored project, or a project whose source changes later, still has exactly what its in-flight work was given.
6. **Impact is visible.** Approving a change in the shared project shows the owner the list of projects that inherit that kind. Claimed tasks are not changed by it (rule 5). New claims after approval use the new revision.
7. **Who can change shared documents.** Only the shared project's own roles and its owner gate. A builder token of a consuming project cannot write there, and no inherited path gives write access. If a consuming project needs a change, it files a request item in its own project that the owner or the shared project's strategist picks up.
8. **Standalone.** A project with no `inherits` is unchanged. Restoring one project alone works: unresolved inherited sources are warned about by `hboard doctor` and excluded from new canon, while snapshots keep working.

## 4. What changes in the other plans

- **Plan 01 (navigation).** The project selector applies to Roadmap, Product, Agents and Settings. With several projects, Settings shows the inheritance and the roles library read-only.
- **Plan 02 (agents view).** One row per identity, with its projects and roles and a total of live sessions; filter by project; machines stay daemon-wide. Responses still contain no token or hash.
- **Plan 03 (storage).** Unchanged: routing and the mirror are per project, and the shared project is backed up like any other.
- **Plan 05 (canon).** Selection reads inherited approved revisions through a daemon-level read-only lookup (the daemon already hosts all engines), then snapshots them.
- **Needs you.** With several projects the owner would otherwise open each in turn. PL-56 proposes an inbox across projects, read-only aggregation of what already exists, each item still acted on inside its own project.

## Acceptance

- One token created for two projects authenticates and joins in each, with the role of that project, and gets `wrong_project` in a third. Revoking it refuses it in both on the next call. A token whose hash is missing from one listed project is reported by doctor.
- Creating for two projects where the second fails leaves no valid token in the first.
- A library role used by a project with a narrowing change loads; a widening change is refused with its code. A project without the library loads as today.
- Config with an inheritance cycle, an unknown source project, or an engine kind in `kinds` fails at load with a code.
- A builder in a consuming project cannot write a shared document, on the route and on MCP.
- Canon for a task includes an inherited persona and marks its source. An `overrides` link hides the inherited one for that project only. Claimed tasks keep their snapshots after the shared document changes. A project restored alone still shows its snapshots and doctor warns about the missing source.
- A project with no `inherits`, no `use:` and one-project tokens passes every existing test unchanged.
