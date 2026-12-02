# UI order 11 · Roadmap, Releases and Product

Base `018c01e` with UI-10 through `f7cd99d` merged. The app uses one navigation
list for Needs you, Board, Roadmap, Releases, Product, Agents and Settings.
The existing `/devices` redirect and Board New item entry point are preserved.

## Shipped

- Roadmap groups phases and epics into Now, Next and Later. It shows task
  progress, size, blockers, milestones, and typed dependencies. The release
  filter uses the epics linked to each release. The roadmap read includes epics
  without an assigned phase.
- Releases shows state, date, linked epics and tasks, checklist progress, and
  the daemon's notes reference. The release detail also shows its dependencies.
- Planning proposals use the owner filing and change routes. New items have
  inputs for their core fields. The form accepts structured fields and typed
  links and preserves them when editing a record. The daemon controls workflow
  selection, validation, review, and the approval gate.
- Product groups five document kinds, shows pending and drifted status, and
  displays approved document content with revision history and line diffs.
  An accepted decision opens a proposal for a successor with `supersedes`.
- Theme reads each design document's approved tokens and applies them to a local
  sample with light and dark palettes. It uses the role colors, type, spacing,
  radius, and elevation. The mode controls only change browser state.

## Daemon gaps

The new entries in [UI_API_REQUESTS.md](UI_API_REQUESTS.md) record three limits.
Needs you shows the gate and its existing evidence. The PM diff needs the
before and after revision bound to that gate. The Theme comparison needs the
proposed tokens. An initial release in the example project needs a planning
workflow that can accept an owner draft before accepted contents link to it.
The browser passes through an explicit project workflow and shows daemon
refusals.

## Verification

- `bash app/scripts/ui-verify.sh` built the pinned Exact bundle and passed 66
  Contract, Bun, and packaged-browser checks.
- `bash app/scripts/e2e-ui.sh planning` used real Chrome and a temp-home daemon.
  It clicked through release filing and detail, Roadmap filtering, milestone
  filing and editing, and the proposal's Needs you gate after challenger
  review. The release fixture used the example `release-run` workflow and left
  its final gate pending.
- The same run filed a design, checked draft and pending views, revised the
  approved document, and read the resulting history diff. It simulated
  external drift with a mismatched published digest in the temporary database.
  It toggled approved light and dark values in Chrome, detected zero requests
  during the mode changes, and confirmed that a pending token edit still used
  the approved colors. Layout assertions covered 160, 320, and 1280 CSS pixels,
  including long titles and empty and error states. It also checked missing
  IDs and recovery after a failed Roadmap read.
- `bash app/scripts/e2e-ui.sh settings` and `bash app/scripts/e2e-ui.sh agents`
  passed the UI-10 real-daemon regressions. The UI TypeScript sources also
  passed a strict check against the generated Contract types.

The browser could not open a pending PM diff or a proposed-theme comparison
because the daemon lacks those fields. The test used daemon calls to advance
review and approve product revisions. It did not click those approval buttons
or run the release checklist to completion. The Rust executable was built with
`cargo build --locked` for the daemon tests. This order changes app files only.
