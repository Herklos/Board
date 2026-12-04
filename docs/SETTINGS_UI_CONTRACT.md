# Owner timing settings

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
paths. Only the six timing keys above are editable. Timing entries,
audit records and the timing database are free of credentials, filesystem
paths and URLs.
`hboard status --json` returns `timing_overrides` as a list of saved
values that differ from their baseline, with `key`, `file_value` and
`value`. An unreadable database yields null for that list.
