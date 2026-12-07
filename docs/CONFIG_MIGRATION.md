# Configuration migration

## Strict configuration keys

Before restarting after an upgrade, run `hboard validate` in each project.
If it reports E-CFG-079, correct misspellings (for example, `tols` to `tools`)
and remove unsupported keys. Previously, some unknown keys were silently ignored.
