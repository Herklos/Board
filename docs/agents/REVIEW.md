# Review checklist

This file is the checklist for an independent review of a lot. A reviewer reads
it from the base branch (the branch the lot will merge into), never from the
lot's own branch, so a lot cannot edit the rules it is judged by. A change to
this file is a lot of its own and is reviewed against the version on `main`.

The reviewer is one engine for the whole lot: Codex `gpt-6.2-sol` at high effort
when its quota allows, `grok-4.5` at high effort only as the fallback. A lot is
not reviewed twice by two engines in sequence. If the primary reviewer is
unavailable, the fallback reviews and the report says so.

## How a round works

1. The reviewer receives: the base SHA, the lot SHA, the lot's prompt, the diff,
   this file, and **the previous round's open findings** (empty in round 1).
2. Every finding from the previous round is answered first: fixed (with the
   evidence), not fixed, or rejected (with the evidence). A fixed finding is
   re-checked in the code, not accepted on the implementer's word.
3. The reviewer runs the tests it names. A verdict says which `--exact` tests
   ran and their result. A verdict that ran nothing says "static only" in its
   first line, and it cannot clear a lot that writes data, files or
   configuration.
4. Output, one block per unit:

```
UNIT: <function, route, screen or file>
VERDICT: OK | FAIL (blocking) | FAIL (non blocking)
REASON: <what is wrong or why it holds>
EVIDENCE: <file:line and the command that shows it>
SCOPE: <files a fix would touch, or ->
```

5. A final line lists the units still failing and what was not verified.
   Three failed rounds on one unit stop the loop: the orchestrator re-plans.

## Always (every diff)

- The change does what the lot's prompt asks and nothing else. Files outside the
  allowed paths are a finding.
- A new test fails without the change. A test that asserts on a string captured
  before the action, on JSON key order, or on formatting is a finding.
- `cargo fmt --all --check` and `cargo clippy --workspace --all-targets -- -D warnings`
  pass, **including the test targets and the `failpoints` feature**. The
  repository forbids `unwrap` in production code, `[i]` indexing and `_ =>`
  on enums.
- Commits are authored and committed by Herklos alone, with no `Co-Authored-By`,
  `Claude-Session` or "Generated with" line.
- Errors carry no secret, token, absolute path outside the project or file
  content.
- A refused request writes nothing.

## Checks by what the diff touches

| The diff touches | Check |
| --- | --- |
| Files written or removed under a project (`.hboard/`, `daemon.yaml`, configuration) | Rollback restores the whole tree, compared before and after, not just the new files. A rollback never removes a directory that existed before. The target or a parent may be a **symbolic link**: it is not followed out of the project and not replaced. A failure after a rename restores the old content. Directory sync after rename. Two writers at once. |
| A command that installs several things (`init --domain a,b`) | All names are validated before the first write. A late failure leaves no partial install. A parameter error cannot arrive after files exist. |
| Paths from configuration (`config_dir`, `repo_path`, `roles_library`) | Relative and absolute forms, and the form the daemon loads. The command validates the same directory and with the same loader (`load_with_library`) as the daemon and `hboard validate`. |
| A command or route that reads a project's data | It resolves the project it was asked about, never the implicit default. Opening the database must not migrate it or change its permissions when the command only reads. Records are filtered by project. |
| Text-edited YAML | A valid file with comments, `{}` or flow style survives. Merging is done on the parsed value or refused with a message that names the file and the line to edit by hand. A duplicate is found by the field the validator compares (`name:`), not by file name. |
| Values substituted into a file | Quotes, `{{`, newlines and colons in a value cannot produce an invalid or different YAML or shell line. |
| Interactive prompts | End of input is a refusal, not an answer. A default is shown, and never applied on end of input. |
| An idempotency key | The key space of the client and of internal calls are separate. A replay returns the stored result only if the request content matches. A result stored by an older version (no request hash) still replays. A key reused with other content is `idempotency_conflict`. Nothing but a newly created record is modified on a replay. |
| Links between records | A symmetric relation is stored once. The invariant is enforced where a link becomes published: a draft or proposal for the reverse link may be accepted at submit, but approval must refuse it (test both steps). Direct writes are refused at write time. A malformed element rejects the whole request before the first write and names its index. Created children get the same validation as a normal create of their kind. A missing target is reported as missing. Cycles. |
| Authorization of a field (tags and the like) | The check runs on the **normalised** name and on every route that can set it: create, linked create, proposal, submit evidence, workflow filing, approval copy. A role cannot change it through a document revision. The owner can. |
| Normalisation (labels, keys, names) | One function normalises on write, on read, in SQL and in comparison. Historical shapes (scalar, object, null, mixed array, uppercase, tabs) neither fail a migration nor an unrelated write. |
| A SQLite migration or trigger | Run it on a database created by the previous release with odd historical data. It does not fail on any stored shape. The index is rebuilt the same way it is maintained. Backup and restore still work. |
| A list, cursor or filter | A cursor encodes route, project and every filter and is refused with other filters (`invalid_cursor`). A filter never changes how a *blocker* or a count is evaluated: compute on the unfiltered set, filter the display. |
| Drafts, pending approvals, `memory` records | Titles, labels, tags and counts of unapproved content do not leak through links, catalogues or counts. |
| Order of side effects (file then commit, commit then file) | Name the crash points. After a crash, a retry with the same or a new key converges and the audit matches the file. |
| A network port or address | Probe the port the process does not already hold. Compare to the **active** listener, not the saved one. The saved file may be missing, indented or in flow style. |
| A pending proposal or draft next to a published record | A pending proposal is counted when it checks the reverse of a link, a duplicate or a cycle, not only published records. Publishing in both directions through two proposals is refused. |
| The same idempotency key used by two different request kinds (single create, bulk create with `links[].new`) | A stored result is replayed only for the request kind and content that produced it. A bulk request never returns a single create's result with no child created. Otherwise `idempotency_conflict`. |
| Leases or resource claims in `claim_next` | A candidate that is skipped (unassigned family, blocked, held back) leaves no lease behind. Compare the lease table before and after a refused claim. |
| A route that needs the local owner | Test it with the real credentials the documented flow produces (the browser session after the documented local login), not with a test shortcut. A 403 the documented flow cannot avoid is a blocker. Also test a remote origin and a network retry. |
| An HTTP route | It is in the surface inventory test. Methods other than the intended ones answer 405. HEAD works on a GET route without a custom handler. Public routes answer the same without a session. The security headers and the CSP fit every resource the page loads (images, fonts). |
| The embedded or fallback web bundle | The route works with the real bundle **and** with `app/placeholder`. A redirect never points at a 404. |
| `app/ui/app.contract` | Content is not hidden while data it does not use is loading. No layout shift between loading and loaded. Mobile: nothing sticky covers a control; nested scrolling keeps back navigation, skip link and focus working; 100dvh. Keyboard path complete. Touch targets at least 44 px at 390 px. |
| A check script (`app/scripts/check-*`) | It runs from `ui-verify.sh` or another gate step. It fails loudly. A skipped control is printed in a "Not run" section, never silent. It still fails when the feature is broken on purpose (the lot shows that). |
| A test | It does not rely on timing or on a shared lock. Lint rules apply to it. A rollback test compares trees, not "no error". A removal test uses a project with roles and records. |
| A script or demo that uses a command whose output changed | Demos, quick starts, README and tests that call `hboard init` or similar still work. `b1_readme` passes last. |
| A release or install file | Run the one-liner flow with a temporary prefix and `HOME`. The real `~/.hboard`, `~/.local/bin` and port 7878 are never touched. |

## What a reviewer must not do

- Fix the code. Report; the implementer fixes.
- Accept "tests pass" without naming them.
- Clear a unit it could not run by reading only the code, when the unit writes data
  or files: mark it "not verified" and block the lot.
