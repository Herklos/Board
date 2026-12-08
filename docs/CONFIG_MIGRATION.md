# Configuration migration

## Domain templates

`hboard init` no longer copies the example role catalogue. It writes a minimal
`.hboard/` with an empty roles file, an empty teams file, and no domain
catalogue. The built-in `default` domain applies until you activate a
template. Existing projects are left as they are; nothing is migrated.

Activate the code template in one project with:

```sh
hboard init --domain code --param check="cargo test"
hboard domain add product --all-roles
```

`--param` is required when the project has no `Cargo.toml`, `package.json`,
`pyproject.toml`, or `go.mod`. Those files propose `cargo test`, `npm test`,
`pytest`, or `go test ./...`.

`check` is filled from `Cargo.toml`, `package.json`, `pyproject.toml`, or
`go.mod` when one of those files is present. Otherwise pass
`--param check=COMMAND`. See [DOMAIN_TEMPLATES.md](DOMAIN_TEMPLATES.md).

## Strict configuration keys

Before restarting after an upgrade, run `hboard validate` in each project.
If it reports E-CFG-079, correct misspellings (for example, `tols` to `tools`)
and remove unsupported keys. Previously, some unknown keys were silently ignored.

`hboard validate` and daemon startup also reject unknown top-level keys in
daemon.yaml (E-CFG-082). Rename misspellings such as `listen_all_interface`
to `listen_all_interfaces`, or remove unsupported keys before restarting.
