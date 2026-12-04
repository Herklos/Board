# Owner timing settings

`GET /v1/settings` returns the `timing` object. Each entry has a
`value` from the saved override, file or default, and a corresponding
`source` of `app`, `file` or `default`. The `running_value` is the
effective value captured at daemon startup. `restart_required` is true
exactly when `value` differs from `running_value`.

If the settings database is unreadable, `timing_error` explains that
the response shows file or default values. The running values remain
available independently.
