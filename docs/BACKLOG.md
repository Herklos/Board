# BACKLOG — features not built, kept from the old prompt 3

These items were specified in the original phase N prompt and are not built. Each is an owner decision: none starts without a written go that names it. The text below is the original specification, copied unchanged (N6 and N7 need an owner decision on dependencies or packaging; N9 predates the Exact UI in app/ and must be re-read against it; N13 needs field notes from docs/FIELD_TEST.md).

Rules that applied to every N item: each new MCP tool ships with experimental: true so the default tools/list stays at 10 tools; each new table comes with a migration and a fixture upgrade test; each new invariant is added to the invariant test in the same commit.

N3. Questions up a chain: ask.
N3 specification:
- New table questions(id, project, record_id, step_id, asked_by_session, state, question, answer, answered_by, created_at, answered_at) where state is open, passed, answered or withdrawn.
- New tools, all experimental: true: ask {step_id, question, key} (gate All); answer_question {question_id, answer, key} and pass_up {question_id, note, key} (new gate Coordinate, granted to a role whose tools list in roles.yaml contains coordinate). Update ToolGate, board_tools_for, grants and scripts/probe-shim.* together.
- Flow: ask creates an open question that only coordinator sessions can answer. If the config has no role with coordinate, the question goes straight to passed. pass_up makes it passed, which puts it in the person's inbox in the web UI. The person answers there with a form (cookie required). The asking step stays leased; the answer shows in the asker's next read_item under questions. The needs-you list shows only passed questions.
- Limits from H2 apply (question 2 KiB, answer 8 KiB, at most 5 open questions per step).
- Tests: ask_reaches_coordinator_first, pass_up_reaches_person_inbox, ask_without_coordinator_goes_to_person, answer_visible_in_read_item, non_coordinator_cannot_answer, person_answer_requires_cookie.

N3 status: N3 done (daemon side); UI pending

Locked items

- N6, a GitHub issues adapter as its own crate hboard-github. It must pass the store conformance suite unchanged, and the fields it cannot hold are listed in its docs. It needs an HTTPS client, so it needs an owner decision on the dependency.
- N7, packaging without CI: scripts/release.fish and .sh, an install script, example systemd and launchd units. Acceptance: on a fresh machine it installs, hboard doctor is clean, and the daemon starts under its service manager.

N7 status: partial. macOS launchd is covered by tests/n7_packaging.rs: the user agent loads, doctor exits 0 for that dist-embedded binary, and launchd starts a new pid after the first one stops. The Linux systemd runtime was not started on this host. systemd-analyze is absent here, so that lint is skipped.
- N9, a phone-friendly web UI. Acceptance: the needs-you list and the approval page pass a 390 pixel wide layout check. Needs N8.
- N13, fixes from docs/FIELD_NOTES.md. Needs the notes the owner returns after the field test. Each recorded failure gets a numbered entry in docs/KNOWN_GAPS.md, a test that reproduces it where possible, and a fix in its own commit.

N13 status: blocked. No field notes yet. docs/FIELD_NOTES.md sections 1 through 10 are empty.

New plans (settings, agents view, storage through adapters with a backup mirror, project management, product documents) are written in the plans folder next to this file and ordered in ROADMAP.md. They use their own ids (PL-nn) and do not replace the items above. The owner agreed on 2026-12-02 to re-scope N6 to a GitHub content adapter (PL-17); the N6 entry above stays as written until that work lands.
