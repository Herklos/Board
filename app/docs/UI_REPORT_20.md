# UI report 20: questions up a chain (UI-14)

Branch `ui/questions` from `origin/main` 880c20f (UI-12, UI-13, UI-17, UI-18 and UI-19 merged). Contract: `docs/N3_UI_CONTRACT.md`. Daemon gaps: `app/docs/UI_API_REQUESTS.md`, section "N3 · Questions (UI-14)".

## What was built

- **Needs you, Questions section.** Rendered above the filter row in the list column. Each passed question shows the asking session, the record (with the existing record link), the step, the age, and the question text as plain text. An absent or empty `questions` renders nothing and no error. The empty-inbox text no longer shows while questions exist.
- **Answer.** One form open at a time. A visible limit line (8 KiB, 8192 bytes). Blank answers and answers over 8192 UTF-8 bytes are refused in the app before any request. Otherwise the app posts `{question_id, answer}` to `POST /v1/owner/questions/answer` with the project query. No `Idempotency-Key`, because the contract does not require one. On success the question leaves the list. A 409 or 404 shows the daemon's rule and reloads the inbox. The daemon returns the first stored answer for an answered question with HTTP 200; when that differs from the text sent, the app shows "already answered" with the stored answer and reloads.
- **Record detail.** Renders `questions` on the record when the response has them, read only, with state labels and any answer. The current owner record endpoint sends no questions, so nothing shows today (daemon gap N3-1).
- **Errors.** Loading, retry, unauthorised (session refresh), refused, rate limited and store errors reuse the existing copy patterns. The app uses the owner cookie only, never a role token. No question text or answer is stored in browser storage.
- **Badge.** There is no badge in the app. The inbox shows counts only on the filter buttons (All, Approvals, Holds). Questions are counted in their own heading, not in All, which matches how stuck sessions are handled today.

Files: `app/ui/questions.ts` (new), `app/ui/app.contract`, `app/ui/app.ts`, `app/ui/api.ts`, `app/ui/inbox.ts`, `app/ui/board.ts`, `app/ui/strings.ts`, `app/ui/app.test.contract`, `app/scripts/mock-daemon.ts`, `app/scripts/world.ts`, `app/scripts/check-questions.ts` (new), `app/scripts/check-layout.ts`, `app/scripts/check-accessibility.ts`, `app/scripts/questions.test.ts` (new), `app/docs/UI_API_REQUESTS.md`, this report.

## Worlds and mock

- Real daemon: passed and open questions are seeded in `solo-day` (2 passed, 1 open), `overnight` (3, 1), `crowded` (40, 5), `hostile` (4, 1), `multilingual` (4, 1) and `degraded` (1, 0). `empty` has none. Each question sits on a record that the fixture does not otherwise claim, so existing record counts do not change. Each question gets its own builder session, because one session hits the daemon's claim limit. A coordinator role (`coordinate`) and `HBOARD_EXPERIMENTAL=1` are set only for these worlds.
- Mock: the same counts. The fixture header `no-questions` omits the `questions` key, as a daemon before N3 does.

## Gate and checks

| Command | Ran | Result |
| --- | --- | --- |
| `bun test scripts/*.test.ts` (app/) | yes | 61 pass, 0 fail (50 on main, plus 11 new in `questions.test.ts`) |
| `bun scripts/check-source.ts ui` | yes | Matched WCAG contrast for 18 token pairs |
| Real daemon, API scenario (ask, pass_up, answer, second answer, `read_item`) in solo-day, overnight, hostile and degraded | yes, as a throwaway script in /tmp, not committed | Each world: passed count matches the plan; answer returns 200; repeat returns the first answer; `read_item` shows `answered` with the text |
| `bun scripts/world.ts solo-day` | yes | Verified real world: solo-day |
| Syntax of edited scripts (`bun build --no-bundle`) | yes | parses |
| `bun exact.mjs test web` (Exact contract tests) | **no** | Blocked, see below |
| `bash scripts/ui-verify.sh`, `check-questions.ts`, `check-layout.ts`, `check-accessibility.ts` | **no** | Need the Exact build and Chrome |

Notes on the blocked run. `exact-env.sh` requires Bun 1.4.2 and this machine has 1.4.4. I tried to fetch 1.4.2 from GitHub to run the Exact build; the environment denied executing the downloaded binary, and I did not retry or work around it. The Exact checkout was copied into `app/.exact` (without its target directory) so the tool set is in place once Bun 1.4.2 is installed.

The daemon was built with `CARGO_TARGET_DIR=/home/claude/board/target`. The scratch scenario needed a stub `app/dist/index.html`, which I removed afterwards. No `crates/` file changed.

## Not verified

- The Exact contract compiles and its tests pass. The new contract code (QuestionsSection, the record questions block, the inbox wiring) follows the existing component and action patterns, but I have not compiled it.
- `check-questions.ts` (the browser flow: Escape, blank and oversize refusal, success, answered elsewhere, hostile text as text) has not run.
- Layout at 160, 320, 768 and 1280 px, and the Tab order in `check-accessibility.ts` (the expected stops were updated for the two mock questions), have not run.
- `check-questions.ts` also asserts that no `img` element appears in the questions list for hostile text; this has not run.

## Gaps filed (UI_API_REQUESTS.md)

- N3-1: owner record detail has no `questions`.
- N3-2: pass_up's note is checked for length and then discarded; no `pass_up_note` is sent.
- N3-3: the asker's role is not sent (only `asked_by_session`).
- N3-4: an answer to an already-answered question returns 200 with the first answer, not a refusal.
