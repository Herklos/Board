# Owner settings

## Timing

`GET /v1/settings` returns the `timing` object. Each entry has a
`value` from the saved override, file or default, and a corresponding
`source` of `app`, `file` or `default`. The `running_value` is the
effective value captured at daemon startup. `restart_required` is true
exactly when `value` differs from `running_value`.

If the settings database is unreadable, `timing_error` explains that
the response shows file or default values. The running values remain
available independently.

| Key | Unit | Inclusive range | When it applies |
| --- | --- | --- | --- |
| `lease_build_minutes` | minutes | 1–10,080 | Applies at restart to new builder leases. |
| `lease_review_minutes` | minutes | 1–10,080 | Applies at restart to new review leases. |
| `inactivity_minutes` | minutes | 1–10,080 | Applies at restart to the inactivity sweeper. |
| `max_leased_per_harness` | leases | 1–100 | Applies at restart to the next claim check. |
| `approval_reminder_hours` | hours | 1–8,760 | Applies at restart to approval reminder ordering. |
| `device_idle_days` | days | 1–365 | Applies at restart to device session expiry. |

Send `PATCH /v1/settings` with an owner credential, an accepted
`Origin` and an `Idempotency-Key` of 1–128 characters. The body is a
nonempty JSON object. Set a key to an integer in its range, or to
`null` to remove its override. Read settings again after a successful
`{"ok":true}` response to see the saved source and restart state.

| HTTP status | Error code | Meaning |
| --- | --- | --- |
| 400 | `bad_idempotency_key` | Supply a nonblank key within the length limit. |
| 400 | `invalid_settings_object` | Send a nonempty object. |
| 422 | `setting_not_editable` | The key is outside the timing allow-list. |
| 422 | `setting_range` | The value is outside the inclusive bounds. |
| 422 | `setting_type` | Supply an integer or null. |
| 409 | `idempotency_conflict` | The owner already used this request key for a different body. |

Errors identifying a setting carry its name in `error.key`. A replay
of a successful request is accepted without creating another event.
Every changed override is audited with the actor, time, key, old and new
values. Validation and persistence apply to the entire request.

The owner settings response keeps its earlier read-only fields, including
the public URL, data directory, daemon config path and confined project
paths. The six timing keys above are editable through `PATCH /v1/settings`. Timing entries,
audit records and the timing database are free of credentials, filesystem
paths and URLs.
`hboard status --json` returns `timing_overrides` as a list of saved
values that differ from their baseline, with `key`, `file_value` and
`value`. An unreadable database yields null for that list.


## Daemon address

Use `hboard init --port N` to choose a fixed loopback port on first
initialization. Choose an available TCP port from 1024 through 65535.
Without `--port`, initialization selects a free port. If `~/.hboard/daemon.yaml`
already exists, use the address endpoint to change it.

`GET /v1/settings` includes the saved listener as `daemon_address`. The
top-level `listen` still reports the running listener. If the file
cannot be read, the block reports the running address.

```json
{"daemon_address":{"listen":"127.0.0.1:8123","url":"http://127.0.0.1:8123","file":"daemon.yaml"}}
```

Send `PATCH /v1/settings/address` with `{"port":8123}`, an accepted
`Origin` (or `Host` when `Origin` is absent) and an `Idempotency-Key`
of 1–128 bytes. Authenticate from loopback. The `hboard_ui` cookie may
be the UI file secret, or the session minted by `POST /login` with that
secret on loopback. That login session is the local owner until the
daemon process stops, and only when the browser sends it as the
`hboard_ui` cookie. The same token in `Authorization` is refused with
`local_owner_required`. A bearer the shared authenticator rejects
(an unknown token or an agent token) keeps that authenticator's
`wrong_credential`. A paired-device cookie and a login session
presented from somewhere other than loopback cannot change the listener.
After a restart, sign in again on the daemon machine before saving a port.

The endpoint keeps the configured host and checks the resulting address
against the listen policy. It probes the requested port unless the
daemon itself holds it on the configured host. The port must still be
available when the daemon restarts. The edit replaces the saved
`listen` line atomically and preserves the file mode, comments and
other settings. A block mapping that uses the default listener can gain
a `listen` line. Edit a flow mapping by hand.

```json
{"ok":true,"restart_required":true,"restart_command":"hboard restart","url":"http://127.0.0.1:8123"}
```

The same key and body replay the original response. A changed port
creates one audit event with the actor, time, old port and new port.
A request for the port already saved leaves the file unchanged. If the
latest audit does not cover that port, the request records a reconciled
event before returning success. This lets either the original key or a
fresh key recover an edit interrupted after the file was saved. The
daemon continues serving its current address until explicitly restarted.

| HTTP status | Error code | Meaning |
| --- | --- | --- |
| 400 | `bad_idempotency_key` | Supply a nonblank key within the length limit. |
| 403 | `local_owner_required` | Use the UI file secret, or the loopback login session in the `hboard_ui` cookie. A bearer that is a valid device token is this refusal. |
| 403 | `source_not_allowed`, `wrong_credential`, `device_expired`, `foreign_origin` | The peer, a bearer the shared authenticator rejects, an expired device cookie, or the origin check rejected the request. |
| 409 | `idempotency_conflict` | The owner already used this key for a different body. |
| 409 | `port_in_use` | Another listener occupies the requested address. |
| 409 | `daemon_config_unavailable` | The daemon file is unavailable or cannot be edited in place. The error message identifies the file and the line to edit manually. |
| 409 | `daemon_config_changed` | The daemon file changed during the request. Review it before retrying. |
| 422 | `invalid_port` | Supply only an integer `port` from 1024 through 65535. |
| 422 | `E-CFG-043` | The resulting listen address fails the listen policy. |
| 422 | `port_unavailable` | The daemon could not bind the requested address. |
