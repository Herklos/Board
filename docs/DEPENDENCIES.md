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
- PL-84 enables `reqwest`'s `blocking` feature for the synchronous T3 runner
  transport, reusing the HTTP client instead of adding another client or
  converting the runner interface to async. This enables `futures-channel`
  and `futures-util` in reqwest, `futures-sink` in both futures crates, and
  `futures-io` and `memchr` in `futures-util`. Only `futures-io` is a new
  lockfile package; the others are new dependency edges to existing packages.
  These are upstream feature dependencies, not separate HBoard selections.
- PL-84 uses `base64` 0.22 directly for the unpadded URL-safe PKCE challenge.
  It reuses the already locked codec instead of hand-writing the encoding.
- PL-130 names `rustix` (1.1.6, features `fs` and `process`, unix only) as a direct dependency of `hboard` for the `--env-file` check of the MCP shim: `openat`/`statat` with `NOFOLLOW` on a verified parent directory descriptor, and the effective uid. It is already in the lockfile through other crates, so this adds no new package. Rejected: plain `std::fs` metadata checks, which leave a window between the check and the open, and `libc` calls by hand, which need unsafe code.
- hyper — HTTP/1 accept loop (`half_close`, header cap). Already pulled in by axum; named so the daemon can set the builder (DN-42).
- hyper-util — `TokioIo` only (`tokio` feature). Not `server-auto` and not `http2` (DN-42).
- tower-service — call the axum `Router` from that accept loop (DN-42).
- Hand-written five-field cron parser (cron_next in crates/hboard-core/src/engine/machine.rs) instead of croner, because croner 5.x requires chrono; the parser supports *, lists, ranges, steps and MON/JAN names.
- Removed 2026-11-30 (H5): `tracing` + `tracing-subscriber` — replaced by the in-tree JSON-lines logger in crates/hboard/src/log.rs (prompt 3 H5 requires no tracing crate; only 3 call sites existed).
