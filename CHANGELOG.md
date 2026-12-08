# Changelog

Keep a changelog layout. Versions before 1.0 may change behavior between releases.

## Unreleased

### Fixed

- On a narrow window the page scrolls again, so Back restores that position, and the tab bar stays clear of the last controls.
- Report UI checks that did not run, including a missing tailnet address, without failing the run.
- On a narrow window, scroll the page content with the skip link, keyboard focus, and route changes, and restore that position on Back.
- Keep the mobile tab bar from covering the decision buttons at the bottom of a narrow window.
- Show Devices and Account while the other Settings sections are still loading.
- Move focus to a saved Timing status only when focus has already been lost.

### Changed

- Move Domains next to Agents and Settings, and place the desktop domain filter below the project selector.
- Keep the Settings tabs in place while switching sections or loading data, and move sign-out into the Account card.

### Added

- Settings can save a daemon port for a later `hboard restart`, from the machine that runs hboard.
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
