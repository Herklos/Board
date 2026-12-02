# Overnight progress 8

- Start: 2026-12-02T07:24:21Z
- Base: origin/main at `3dcf9027ca50698c9a8490caaf4a1ef7e49f5cda` ("Clone e2e temp dirs instead of to_path_buf"), recorded at start. Parent history includes `9192f64` "Deny the workspace lint floor" (missing_docs/pedantic/indexing/as_conversions/print_stdout deny; `#[expect]` exception form).
- Baseline (last gate on `da9d324`, end of work order 7): `VERIFY OK 680 tests (357 default + 323 failpoint)`; `bash scripts/e2e.sh` = 13 E2E tests ok. Fresh baseline on `3dcf902` is run below before the first commit and never edited after writing.
- Work order: docs/WORK_ORDER_8.md (saved verbatim; `*_ORDER*` files are excluded from b1_readme by name).

| UTC | Item | Commit | Minutes | Tests | Notes |
| --- | --- | --- | --- | --- | --- |
| 2026-12-02T07:40Z | W8-1 | 6b9e73a | | 682 (358+324) | needs-you: one batched query for steps and records instead of one get_step+get_record per approval (and per record hold); test proves statement count is flat 2 -> 52 approvals (was 10 -> 110) |
| 2026-12-02T07:55Z | W8-2 | 3e79ba1 | | 682 (358+324) | F-002 closed: file/pair/devices/enroll all exit 2 with "start it with: hboard up" when no daemon answers (pre-check + request-error race path); e8 test tightened to assert exactly 2, failed pre-fix with exit 1 + raw reqwest error; README + FINDINGS_E2E updated |
| 2026-12-02T08:05Z | W8-3 | 767138f | | 684 (359+325) | TOUCH_TARGET_CSS (min 44px on button/input/select/textarea + nav links) in the head of /legacy (render_index) and /pair; /pair also got charset+viewport; tests: pair_page_controls_are_at_least_44px (s5_pair), assertion in ui_full_journey_form_posts (b4 /legacy, real daemon) |
| 2026-12-02T08:20Z | W8-4 | 043c880 | | 684 (359+325) gate; e2e: 3/3 incl. 50x100 | E2 redone: e2_50_agents_100_seeds_random_kill9 (#[ignore], via scripts/e2e.sh), 50 agents x 100 seeds (HBOARD_SEED base 7 + 0..99), kill -9 at seeded-random phases (before/after filing, mid-claim, after claims) with restart on the same db via new Fx::restart (keeps CleanDir guards); invariants: distinct step ids per seed, distinct claim-event step ids across the whole run, monotonic seq, filed count; ran 100 seeds in ~11-12 s, ok. e2_kill9 now uses restart() too |
| 2026-12-02T09:55Z | report | (this commit) | | 684 (359+325) | docs/OVERNIGHT_REPORT_8.md; scripts/e2e.sh on 043c880: all 10 files ok, E2E OK (hboard-* temp entries 184760 -> 184760) |
