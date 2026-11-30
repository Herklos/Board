# DEPENDENCIES

- tokio — async runtime for daemon + shim
- axum — HTTP API and web UI
- rusqlite (bundled) — SQLite storage
- serde / serde_json / serde_yaml — serialization and config
- clap — CLI
- sha2 — token hashing, bar digests
- rand — token and id generation
- hex — encoding
- tracing / tracing-subscriber — structured logs
- reqwest — shim -> daemon HTTP calls
