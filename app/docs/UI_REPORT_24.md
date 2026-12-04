# UI-16 planning diff, token comparison, Timing and approvals

Branch `ui/pm-diff-timing`, based on `origin/main` after `2cfd258`. The daemon fields come from WO-27
(`pm_diff`, `proposed`) and WO-28 (`timing`, `PATCH /v1/settings`, `docs/SETTINGS_UI_CONTRACT.md`).

## What changed

1. **Planning diff in Needs you.** An approval that carries `pm_diff` shows a "What changes" block above
   the decision buttons: a one-line explanation, a count line ("1 line removed, 2 lines added."), then one
   row per line with its own marker column (`-` or `+`), a red or green wash, and the text wrapped inside the
   box. The text is plain: it is cleaned, cut at 300 lines and 4000 characters a line (the rest is counted),
   and never interpreted. An approval without the field, or a daemon that sends none, renders as before.
   Code: `app/ui/inbox.ts` (`presentDiff`), the `pm-diff` block in `InboxView`.
2. **Token comparison on the Theme page.** A design document with `proposed.fields.tokens` shows a text
   summary of every token that differs (`color.light.accent: #1d4ed8 → #0b6b63`, bounded to 40 lines), then
   the approved and proposed previews side by side, stacked when narrow, switched together by the Light and Dark
   buttons. It is drawn client side only: no request is sent, the proposal styles its own box only, colours must be
   six-digit hex and the font a plain family name. Proposed tokens the preview refuses are still listed in the
   summary. Without `proposed` the page is as before (`theme-preview`, "Approved preview").
   Code: `app/ui/product.ts` (`tokenSet`, `tokenChanges`), `ThemeScreen` and `ThemePreview`.
3. **Timing and approvals.** `Settings > Timing` replaces "Not available from this daemon." with the six
   keys of the contract: an input with its unit, the range check, a source pill (Default, File, Set in app),
   the contract's "applies at restart" note, and "Restart required. Running with N" when `restart_required`
   is true, plus a banner counting saved changes that wait for a restart. Save changes sends one
   `PATCH /v1/settings` with an `Idempotency-Key` for the edited keys only; nothing saves while typing.
   Reset to file values sends `null` for each key set in the app. A key the contract does not list, or one the
   daemon marks not editable, is shown read only with its source. A daemon without `timing` still shows the old
   line; `timing_error` is shown as a notice. The refusal is worded from the daemon's code and key (see below).
   Code: `app/ui/timing.ts`, `app/ui/settings.ts`, `saveTiming` in `app/ui/app.ts`, `TimingScreen`.
   An Idempotency-Key belongs to one request body: a retry of the same body reuses it, any other body or any
   save after a success gets a new one.
4. **Mock, worlds, checks.** See the table.

## Verified

| Check | What it covers |
|---|---|
| `bun test` (74+ tests) | `presentDiff`, `presentTheme`/`tokenChanges`, `presentTiming`, `timingRefusal`, `saveSettings` request shape |
| `exact test web` (16 contract tests) | diff above the buttons, theme comparison and absence, Timing rows, save, range refusal, old daemon |
| `check-pm-diff.ts` (in `check-web`) | solo-day, hostile, degraded at 160, 320, 390, 768, 1280 px: markers, fills, wrapping inside the box, no script or image, diff above Approve, an approval without a diff unchanged |
| `check-theme-compare.ts` (in `check-web`) | side by side at 768 and up, stacked at 390 and below, Dark switches both, no request on preview, hostile tokens, no proposal, refused colours |
| `check-timing.ts` (in `check-web`) | five widths: values, sources, restart note, no clipped text, controls 44 px or more, no save while typing, Save pixel `11,107,99`; validation; daemon refusal; lost connection then retry with the same label; new label per body; conflict and server refusal; reset; hostile and degraded; old daemon; tab order |
| `check-accessibility.ts` | `/app/settings/timing` added to the keyboard-order and 320 px list |
| `check-planning.ts` (real daemon) | a new milestone's diff (only added lines), an edit of it (removed then added), a release date moved from 2026-12-20 to 2026-12-27 (one removed, one added line), a pending design edit shown beside the approved tokens once its gate opens |
| `check-settings.ts` (real daemon, solo-day, many-projects, hostile, degraded) | the six timing keys, a save read back from `GET /v1/settings` (value, source `app`, `restart_required`, `running_value`), reload, a daemon refusal for 99999, replay and conflict of one key, reset to file value; degraded shows "unavailable" |
| `check-layout.ts solo-day --assert-width` (real daemon, 10 sizes) | all screens; new `planning-approval` and `settings-timing` assertions (diff above buttons, markers, added-line fill `227,241,239`, controls 44 px, Save pixel `11,107,99`, Reset white) |
| `e2e-ui.sh world` x4 | solo-day, hostile, degraded, many-projects verified |

`bash app/scripts/ui-verify.sh` is green three times in a row at the last commit (see the final message for the
count). The daemon binary was built from this tree with `cargo build --locked -p hboard`.

`check-decisions.ts` fails on `origin/main` before this branch (the `crowded` world lists question cards between
the approvals it expects); it fails the same way here and is not changed.

## What differs from the artboards

- **Timing.** The page title is "Timing" (the app names each settings page) and the card heading "Timing and
  approvals". Every key says "Applies at restart ..." as the contract states; the artboard's "Applies without
  restart" does not exist in WO-28. The daemon's unit for the harness limit is "leases", so the label is "Leases per
  harness". Row help text is worded from the daemon's config comments. The restart banner and per-row restart
  note are added. Source pills use the existing palette (Default and File on `ground` with a border, Set in app on
  `accent-wash`).
- **Recent changes** lists only what was saved from the open page. The daemon audits every change but does not
  return the rows, so there is no "by phone-paul, yesterday" (request filed in `UI_API_REQUESTS.md`).
- **Refusals.** The daemon refuses with a code and a key and no sentence. The app words each code in the contract.
  A value outside the range is also stopped before it is sent.
- **Reset to file values** is one button (as in the artboard) and resets all keys set in the app. There is no
  per-row reset.
- **Planning diff.** The header badges "Based on approved revision r3" and "Proposed by planner · laptop-a" are
  absent: Needs you does not send the base revision or the proposer. The daemon sends changed lines only, so there
  are no grey context lines. "Why" is the existing Agent notes block, below the diff. The explanation and the
  count line are added.
- **Theme** has no artboard. The comparison follows the existing Theme page.

## Not done, and why

- No per-key Save: the artboard and the contract both save with one request, and the daemon applies a request as a
  whole.
- Nothing can restart the daemon from the page, and the page says so.
