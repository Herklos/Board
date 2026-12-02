HBoard UI order 5 (UI agent): continue where order 4 stopped

Written go for Z2-rest, Z3 to Z9 and Z1-gaps. Save as app/docs/UI_ORDER_5.md. Same branch ui/Z (keep pushing to it, never git push origin main), same ownership and rules as order 4. Rebase ui/Z on origin/main (now da9d324; I checked, it merges cleanly) before you start and record the commit. Checkpoints checkpoint/ui-Z3 and so on. Report app/docs/UI_REPORT_5.md, findings keep going into app/docs/UI_FINDINGS.md.

1 You stopped too early

Order 4 told you to log daemon-side defects in "For the Rust agent" and keep working. The stop conditions were P0, a reachable secret, disk space, a hang, a dependency, or a fix that must change crates/ for a P0/P1. U-002 is a P2 cosmetic width issue; it is not a stop. As a result Z3 to Z9 (decisions and races, failure injection, live updates, pairing and deep links, the security corpus, forms, speed), which are the most valuable items, did not run. From now on: a daemon-owned P2 or P3 is logged and the run continues. Only the listed stop conditions stop you. The Rust agent is fixing U-002/U-003/U-004 in parallel (work order 8, W8-3); do not wait for it.

I verified on my side: the branch merges cleanly into main, FIX-001 touches only app/ui and the scripts, and ui-verify.sh passed 52 tests for you. Good.

2 What to do, in this order
Z2-rest (30 min). Run the 552 combinations marked N2 (overnight 768 and 1280 and the last two screens at 844, then crowded, hostile, multilingual, many-projects, degraded). Treat /legacy and /pair as known: record their numbers, do not abort on them. Add the three Z2 items that did not run: user font size 200 % (set the browser font size, not the viewport), dark mode, reduced motion. A complete contrast check from real rendered pixels for the inbox, approval and hold screens (screenshot, sample foreground and background under each text node), not only from styles.
Z1 gaps (15 min). Aged approvals: stop the daemon on the temp home, UPDATE approvals SET created_at = created_at - 90000 on 5 pending rows with sqlite3 (the column exists since schema 6), restart, and check the reminder wording in the inbox. If sqlite3 is not installed, say so and skip. The invalid eighth project: accept the daemon refusing to start (E-CFG-010) and say so in the report instead of NOT RUN. Degraded: build it by deleting optional fields from the stored rows the same way if the schema allows, otherwise leave the note.
Z3 to Z9 exactly as written in order 4, the caps unchanged (630 minutes total across the order, of which Z1 and part of Z2 are already spent: you have about 540 left). If time runs out, do them in this priority: Z3 decisions and races, Z7 security corpus, Z4 failure injection, Z6 sign-in and deep links, Z5 live updates, Z8 forms, Z9 speed.
3 Extra things I want checked
The inbox on the overnight world at 360 px: reminders (the 5 aged approvals) sorted before newer ones, each approval reachable with one thumb, and the decision buttons never under or next to a text field that opens the keyboard.
Two paired devices, one decision: the second device must see already_decided handled in words, not as a raw error code.
Pairing page: report the real measured size of the Pair button after the Rust agent's fix lands (run e2e-ui.sh layout solo-day 320 pair again at the end against a fresh origin/main build).
The app/.work/ screenshots stay out of git; check git status is clean before you push.
4 Report

As in order 4 section 6, plus: the coverage table with N2 cells replaced by R or a real reason; the Z5 and Z9 tables; the findings list; "For the Rust agent" with commands; claims check re-run on the pushed branch with commit timestamps.
