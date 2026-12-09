# Changelog

Keep a changelog layout. Versions before 1.0 may change behavior between releases.

## Unreleased

### Changed

- Move Domains next to Agents and Settings, and place the desktop domain filter below the project selector.
- Keep the Settings tabs in place while switching sections or loading data, and move sign-out into the Account card.

### Added

- Add owner routes to list, preview, activate, and deactivate domain templates. Activation still applies on the next restart.
- Stage a domain-template edit only after its idempotency key is recorded, and keep paths in conflicts inside the project.
- Refuse to deactivate a domain when an open record appears before the config write.
- Require an explicit project and refuse a symlinked config tree without rewriting the tree when a request is refused.
- Validate an activation before creating the settings database, and ignore symlinked manifests when suggesting a check command.
- Exercise L8's live-tree restore through the activation route when validation fails after the edit starts.
- Add a favicon and Apple touch icon using the sidebar logo.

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
