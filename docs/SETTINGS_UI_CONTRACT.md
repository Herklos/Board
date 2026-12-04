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
