# Work order 12 progress

Base `14865f2bbf489709207a2b19e7a0d515ecc266d7` (`checkpoint/start-12`).
Reported at 2026-12-02T14:56:13Z. W12-1 only.

A missing pairing code stays 400 and a bad, used or expired code stays 403. Those HTML bodies are now a page: doctype, charset, viewport, the existing touch-target style, a title, an h1, one sentence, and a link to /app/. Unknown, used and expired share one sentence and do not print the code or the label. A JSON POST /pair keeps the previous bad_code body byte for byte. DN-40.

The test `pair_missing_and_spent_pages_and_json_post_unchanged` failed first on the old body `<p>Missing pairing code.</p>`, then passed. The pairing suite printed `ok. 20 passed`.

W12-1 is `0e53f26`. Production change in crates/hboard/src/api/server.rs: 32 insertions, 15 deletions. Under the 60-line stop.

`bash scripts/verify.sh` printed `VERIFY OK 696 tests (default 365 + failpoint 331)`. `bash scripts/e2e.sh` printed `E2E OK (temp entries newer than the marker 0 -> 0)`. Pid 1304 (`/Users/user/.cargo/bin/hboard daemon`, started Wed Dec 2 12:27:22 2026) was the only listener on 127.0.0.1:7878 for both. It was not stopped. HBOARD_URL was unset.

The S5 cell in docs/CONFORMANCE.md now says 20 tests. The two real-process tests are unchanged.
