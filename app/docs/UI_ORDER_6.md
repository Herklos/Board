# HBoard UI order 6 (UI agent): resume after the pairing fix

Written go for the items below. Save as `app/docs/UI_ORDER_6.md`. Branch `ui/Z`, never `git push origin main`, same rules as orders 4 and 5. Your stop on U-008 was correct: a P1 in the daemon that blocks onboarding is a real stop condition, and the reproduction (native click in Chrome, `Origin: null`, `403 foreign_origin`) is exactly what our tests missed. Thank you; that finding is the most valuable one of this round.

## 1 Wait for the fix, then rebase

The Rust agent fixes U-008 in work order 9 (W9-1: it changes the referrer policy of the daemon pages so that Chrome sends the real origin). Do not work around it in the UI. Poll `origin/main` (`git fetch`) every 10 minutes for a commit named `W9-1`; while waiting, do the work below that does not depend on pairing: nothing in this list does, because every check needs a paired device. So: wait, up to 60 minutes. If it has not landed by then, stop and report; do not start Z7 to Z9 against a daemon that cannot pair.

When it lands: rebase `ui/Z` on `origin/main`, rebuild (`bash app/scripts/setup.sh` if needed, `bash app/scripts/build.sh`, `cargo build --release`), run `ui-verify.sh`, then:

1. Run `bash app/scripts/e2e-ui.sh sessions` and record that U-008 now passes: the native Pair click, the native `/login` form, and the native approve and decline buttons on `/legacy`, each in real Chrome, each ending where it should. Make this permanent: your seed and session helpers must pair through the **native click**, not through the request API, so this cannot regress unnoticed. Say in the report which of the three native forms were also broken before the fix (check on the pre-fix daemon if you still have the binary; otherwise say not checked).
2. Re-measure the pair button and the `/legacy` controls (44 px) and `/legacy` at 160 px (U-002, U-003, U-004) against the new main; close or keep the findings accordingly.

## 2 Then the unfinished work, in this order

Order 4 and 5 caps still apply to what is left (about 450 minutes).

1. **Z2-rest** (30 min): the 552 cells not yet rendered, 200 % user font size, dark mode, reduced motion, pixel contrast on inbox, approval and hold screens.
2. **Z1 gaps** (15 min): aged approvals through `sqlite3` on the stopped daemon's temp home (5 rows, `created_at` minus 90 000 s), then check the reminder wording and order on the overnight inbox at 360 px.
3. **Z7 security corpus** (75 min), the full corpus of order 4 in every field the app shows.
4. **Z3 leftovers** (20 min): live summary replacement while the page is open, keyboard Enter repeats, a row-by-row comparison of the inbox after each action against the daemon's `needs-you`.
5. **Z4 leftovers** (20 min): daemon killed and restarted with the page open, automatic recovery and request counts per minute.
6. **Z5 full run** (45 min): the 20-minute soak with a hidden tab, a scrolled list and focus, and end measurements. Investigate U-007 (arrivals over 5 s: is the poll interval itself 5 s plus jitter? report the interval from the code, the measured distribution, and whether the target is wrong or the code is) and U-009 (force a garbage collection before the heap numbers and compare with and without the detail screen open; a DOM count that rises 53 % in 17 iterations deserves a bisect to the component that retains nodes). Fix U-009 if it is a real retention and under 40 lines.
7. **Z6 rest** (45 min): sign-in on desktop and phone, used and expired codes, deep links signed in and out, sign out in one tab with another open, revoking one of two devices, daemon restart, restore; cookie attributes; no secret in the URL, console, storage or screenshots.
8. **Z8 forms** (30 min) and **Z9 speed** (30 min) as written in order 4.
9. **U-006** (Live indicator stays on while the inbox read fails): fix it, it is under 20 lines and in your area.

## 3 Report

`app/docs/UI_REPORT_6.md`: findings by severity with ids, the coverage table with no `B` or `N2` cells left (each is `R` or a real reason), the Z5 and Z9 tables, "For the Rust agent" list with commands, claims check re-run on the pushed branch with commit timestamps. Push the branch when done. I will review it and merge it myself.
