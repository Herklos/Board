# Changelog

Keep a changelog layout. The project is pre-release: `0.1.0-dev`.

## [0.1.0-dev] - unreleased

### Added

- Self-hosted daemon with SQLite storage and support for multiple projects. Sessions join through an MCP shim over stdio and claim work for their role and team.
- YAML configuration for roles, teams, workflows, guards, and retry loops. A running workflow keeps the configuration snapshot it started with.
- Independent verification across model families, human approval gates, and a web UI for filing work, answering questions, and reviewing approvals and holds.
- User-level CLI for project setup, daemon lifecycle, enrollment, and diagnostics. Browser pairing supports access from another device.
- Database backup and checked restore, backup mirroring, and NDJSON exports with a checksum manifest.
- Release CI builds and attests archives for macOS and Linux on both supported architectures and publishes them with SHA-256 checksums.
- A curl installer installs the CLI and runner together, optionally sets up a user service, and supports updates, executable rollback, and uninstall.
- MIT licence and third-party notices for bundled components.
