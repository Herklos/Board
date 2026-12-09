# Changelog

Keep a changelog layout. Versions before 1.0 may change behavior between releases.

## Unreleased

### Fixed

- A new domain template lists a workflow as playable when its file is already on the board and names that workflow. A file under another name, and a domain workflow list that is already set, stay unchanged.
- Document that an activate or deactivate idempotency key is replayed only for the same route, template, project, and body, and that a rejected body does not keep the key.
- The Domains screen invites the owner to activate a template only when the catalogue has none activated for the current project.
- Copying the daemon in the first-run test syncs the file before executing it, and retries only when the executable is still busy.

### Added

- Show tags, dependency blocks, and related links on the board, roadmap, and record, and let the owner filter by tag and file those links with a new item.
- Let a project activate or remove domain templates from the Domains screen, including which agents to add. Activation tells the owner to restart hboard and does not restart it.

### Fixed

- If a specific address still cannot be bound and refuses connections, `E-RUN-038` reports once that the port is unavailable, likely reserved or blocked, and suggests setting another listen port. If the OS cannot allocate a port for `listen` with port `0`, `E-RUN-039` reports that no free port is available. « sous macOS un port réservé dont le connect expire retombe sur l'E-RUN-038 simple ; les tests réels de ce chemin ne tournent que sous Linux »
- `hboard up` and `hboard restart` read startup output from a per-spawn file, with new log output as a fallback for printing startup failures.
- `hboard init` prefers ports 20000 to 32000, below the usual ephemeral ranges, and falls back to an OS-assigned port after 64 attempts.
- Background `hboard up` reports a held database lock at once only when the recorded holder PID is not running. When the holder is running or its PID record is still empty or unreadable, it waits up to 10 s to attach to that daemon. Only that attach path may use the shared log and `daemon.addr` in place of a start file, as before. There is no drain retry: the daemon does not wait for an old daemon to finish shutting down. `hboard up` right after `hboard stop` may need a rerun.

## [0.2.1] - 2026-12-09

### Fixed

- Refuse a reverse `related_to` when the forward link is still published or still proposed, including while a pending edit has cleared it from the live record.
- Return `idempotency_conflict` when one key is reused across a single create and a grouped `links[].new` create, including a plain create that is not a task, a different `links` body, or a different predecessor list. A result stored without a request fingerprint still replays.
- Drop a resource lease when `claim_next` skips a candidate for `same_family`.
- Reject role tag fields on submit after control characters are removed from the evidence text and from object keys, including a literal control byte, a JSON escape, and a retry of an already used key.
- Refuse approval of a planning revision whose captured links reverse a published or pending `related_to`.
- Give a plain task create the same idempotency fingerprint as any other task create, and still replay a grouped result stored with the 0.2.0 fingerprint.
- Saving a daemon port from Settings works after the local login. The session created by that login on the daemon machine is accepted by `PATCH /v1/settings/address`. A paired device, an agent token, and a foreign origin are still refused. Sign in again after a restart before saving another port.

### Known limitations

- A client idempotency key that starts with `file:` or `decompose:` is treated as an internal key, so a grouped create can replay the result of a plain create made with the same key. Use other key prefixes.
- A planning create does not include its cited records and source in the idempotency fingerprint, so a retry with the same key and other citations replays the first result.
- A plain create can replay a grouped result stored by 0.2.0 without a request fingerprint.
- A reviewer of the same model family can claim a verifying step. The accept step still refuses it with `same_family`.
- The duplicate-key check for JSON objects does not decode `\u` escapes.

## [0.2.0] - 2026-12-08

### Fixed

- On a narrow screen the page scrolls, as in 0.1.0: Back restores that position, and the tab bar no longer covers the content.
- Report UI checks that did not run, including a missing tailnet address, without failing the run.
- Show Devices and Account while the other Settings sections are still loading.
- Move focus to a saved Timing status only when focus has already been lost.
- Reconcile interrupted daemon port edits with the audit log and restore the saved listener when committing the edit fails.
- Check whether a saved daemon port is occupied before accepting a new request for it. Report the active listener if the configuration file is missing.
- Validate linked records before grouped creation and bind retries to the original request.
- Store each related-record link once, preserve owner-managed tags on role-authored revisions, and keep draft memory out of link labels and tag counts.
- Bind board and roadmap cursors to their filters and resolve roadmap dependencies against the full project.

### Changed

- Domain activation resolves one canonical project root, keeps a single editor lock, and restores files when a directory sync fails after rename.
- Move Domains next to Agents and Settings, and place the desktop domain filter below the project selector.
- Keep the Settings tabs in place while switching sections or loading data, and move sign-out into the Account card.

### Added

- Records can depend on, block and relate to other records, and carry owner-managed tags. This is available through the API and agent tools in this release; the web UI for it follows in 0.2.1. A task with an unresolved dependency is not claimed by an agent.
- `scripts/upgrade-test.sh` checks a real v0.1.0 database against a candidate binary.
- Settings can save a daemon port for a later `hboard restart`, from the machine that runs hboard.
- Add owner routes to list, preview, activate, and deactivate domain templates. Activation still applies on the next restart.
- Stage a domain-template edit only after its idempotency key is recorded, and keep paths in conflicts inside the project.
- Refuse to deactivate a domain when an open record appears before the config write.
- Require an explicit project and refuse a symlinked config tree without rewriting the tree when a request is refused.
- Validate an activation before creating the settings database, and ignore symlinked manifests when suggesting a check command.
- Exercise L8's live-tree restore through the activation route when validation fails after the edit starts.
- Add a favicon and Apple touch icon using the sidebar logo.

### Upgrading from 0.1.0

- The database schema moves from 21 to 23 on first start. A copy is written to `board.db.pre-v21.bak` before migrating. Version 0.1.0 refuses a migrated database (`database_newer_than_binary`), so go back by restoring a backup, not by reinstalling.
- Tags stored in an unusual shape (a single value, a number or an object) stay in the record but are not listed by `GET /v1/tags`. A tab character inside a tag is kept.
- `hboard --help` does not mention downgrades.

## [0.1.0] - 2026-12-07

### Added

- Self-hosted daemon with SQLite storage and support for multiple projects. Sessions join through an MCP shim over stdio and claim work for their role and team.
- YAML configuration for roles, teams, workflows, guards, and retry loops. A running workflow keeps the configuration snapshot it started with.
- Independent verification across model families, human approval gates, and a web UI for filing work, answering questions, and reviewing approvals and holds.
- User-level CLI for project setup, daemon lifecycle, enrollment, and diagnostics. Browser pairing supports access from another device.
- Database backup and checked restore, backup mirroring, and NDJSON exports with a checksum manifest.
- Release CI builds and attests archives for macOS and Linux on both supported architectures and publishes them with SHA-256 checksums.
- A curl installer installs the CLI and runner together, optionally sets up a user service, and supports updates, executable rollback, and uninstall.
- MIT licence and third-party notices for bundled components.

### Known limitations

- Releases are not signed or notarized for macOS. Archives carry SHA-256 checksums and build provenance attestations.
- The Linux systemd service has not been exercised on a real host. The macOS launchd service has.
- The ACP adapter has been exercised against one real agent (OpenCode). Claude and Codex over ACP are not verified.
- OpenCode runner recovery needs `ps` (procps) and `lsof` on the host.
- The full list of open items is in [docs/KNOWN_GAPS.md](docs/KNOWN_GAPS.md).
