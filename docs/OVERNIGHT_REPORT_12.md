# Overnight report 12

Work started at `14865f2` (`checkpoint/start-12`), which is the accepted tip of work orders 10 and 11. The owner re-ran the gate there (`VERIFY OK 694 tests (default 364 + failpoint 330)`). This order does not redo that work.

| Item | Commit | Checkpoint | Result |
|---|---|---|---|
| W12-1 | `0e53f26` | `checkpoint/W12-1` | Missing and spent pairing links are a page. JSON POST /pair is unchanged. |
| report | this commit | `checkpoint/end-12` | Gate, e2e, and the push. |

## Daemon during the runs

Pid 1304, `/Users/user/.cargo/bin/hboard daemon`, started Wed Dec 2 12:27:22 2026, was the only listener on 127.0.0.1:7878 before `bash scripts/verify.sh` and after `bash scripts/e2e.sh`. It was not stopped. No second daemon was started. HBOARD_URL was unset in the shell that launched both.

```text
VERIFY OK 696 tests (default 365 + failpoint 331)
E2E OK (temp entries newer than the marker 0 -> 0)
```

The new total is the 694 line plus one hboard test counted in both passes.

## W12-1

DN-40. Production change in crates/hboard/src/api/server.rs against `14865f2`: `git diff --numstat` is 32 insertions and 15 deletions. Under the 60-line stop. No new dependency and no script.

`GET /pair` with no code stays 400. The body is a page with the same head as the confirmation page (doctype, charset, viewport, `TOUCH_TARGET_CSS`), title and h1 "Pairing link", the sentence "This pairing link is incomplete.", and `<nav><a href="/app/">Open HBoard</a>`. The existing `nav a` rule is what makes the link 44 px.

A bad, used or expired code stays 403. `GET /pair` and an HTML `POST /pair` (a form post, or Accept containing text/html) share one sentence: "This pairing link was already used or has expired. Ask for a new one with hboard pair." The page does not print the code, the label, or which of the three it was. The test asserts the three GET bodies are equal, and that a form post of a spent code returns that same body.

A JSON `POST /pair` is the previous body, byte for byte:

```text
{"error":{"code":"bad_code","next":"Run `hboard pair` again on the daemon host.","rule":"This pairing code is invalid, used or expired."},"ok":false}
```

The rate-limit 429 is still that JSON, and it is returned before the HTML branch. Cookie clearing, the 303 for a live code, the confirmation form, the limiter, and the security headers are unchanged. GET still does not consume a code.

The test is `pair_missing_and_spent_pages_and_json_post_unchanged` in crates/hboard/tests/s5_pair.rs. It runs over real TCP. On the old handler it failed because the body was `<p>Missing pairing code.</p>`. After the change the pairing suite printed `ok. 20 passed`.

Replay on the pushed tree:

```sh
cargo test -p hboard --test s5_pair pair_missing_and_spent_pages_and_json_post_unchanged -- --exact
```

docs/CONFORMANCE.md now counts 20 tests in that file, still including 2 real-process tests. The sentence that a live cookie renders the confirmation page is still true. The notice page is the missing and refused case.

Board-ui was not changed. The new page does not contain the words "This pairing code".
