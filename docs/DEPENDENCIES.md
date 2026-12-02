# DEPENDENCIES

- tokio — async runtime for daemon + shim
- axum — HTTP API and web UI
- rusqlite (bundled) — SQLite storage
- serde / serde_json / serde_yaml — serialization and config
- clap — CLI
- sha2 — token hashing, bar digests, H6 backup SHA-256 (now also in hboard-sqlite; no new external crate)
- rand — token and id generation
- hex — encoding
- (tracing / tracing-subscriber removed by H5, see below)
- reqwest — shim -> daemon HTTP calls
- hyper — HTTP/1 accept loop (`half_close`, header cap). Already pulled in by axum; named so the daemon can set the builder (DN-42).
- hyper-util — `TokioIo` only (`tokio` feature). Not `server-auto` and not `http2` (DN-42).
- tower-service — call the axum `Router` from that accept loop (DN-42).
- Hand-written five-field cron parser (cron_next in crates/hboard-core/src/engine/machine.rs) instead of croner, because croner 5.x requires chrono; the parser supports *, lists, ranges, steps and MON/JAN names.
- Removed 2026-11-30 (H5): `tracing` + `tracing-subscriber` — replaced by the in-tree JSON-lines logger in crates/hboard/src/log.rs (prompt 3 H5 requires no tracing crate; only 3 call sites existed).
