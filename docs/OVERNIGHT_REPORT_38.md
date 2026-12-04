# WO-28b Owner settings compatibility

The owner-only settings endpoint again reports the configured public URL,
data directory, daemon config path, project config and database paths, and
the roles library path. Paths are canonicalized and confined to the daemon
data directory. Timing entries still report saved and running values and
pending restart state. See [the settings contract](SETTINGS_UI_CONTRACT.md)
and [DN-114](DECISIONS.md#dn-114--preserve-owner-settings-metadata-alongside-timing).

The daemon integration tests verify the owner fields alongside timing and
check redaction in the timing response, audit and request rows, override
rows, and database file. The four former SQLite CLI tests passed with
`PATH=/nonexistent` using the existing bundled SQLite adapter.
