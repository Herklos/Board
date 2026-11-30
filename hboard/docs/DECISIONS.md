# DECISIONS

Choices made where the spec was silent:

1. **Timestamps without chrono**: hand-rolled civil-date conversion for ISO 8601 strings to avoid an extra dependency. Only second precision is used.
2. **No ORM / no transactions trait method**: the `Store` trait is dyn-compatible (no generics); each engine move is a sequence of store calls. SQLite is still the single writer.
3. **`hboard grants` generates JSON to stdout** in v0 rather than writing a file; the person redirects it.
4. **Scheduled runs enqueue a synthetic record** (`<project>#sched-<id>`); full cron parsing is deferred — the sweeper advances `next_fire_at` by 24h as a placeholder.
5. **UI login**: the UI secret is checked via an `hboard_ui` cookie; v0 has no login page, the secret is pasted via cookie in real deployment.
