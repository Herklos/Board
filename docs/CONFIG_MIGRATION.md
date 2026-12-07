# Configuration migration

## Strict configuration keys

Before restarting after an upgrade, run `hboard validate` in each project.
If it reports E-CFG-079, correct misspellings (for example, `tols` to `tools`)
and remove unsupported keys. Previously, some unknown keys were silently ignored.

`hboard validate` and daemon startup also reject unknown top-level keys in
`daemon.yaml` (E-CFG-082). Rename misspellings such as `listen_all_interface`
to `listen_all_interfaces`, or remove unsupported keys before restarting.
