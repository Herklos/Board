# FIELD TEST — first real run of HBoard

Owner-run checklist. Nothing here has been run by the agent. Work through the
steps in order on a clean checkout; record results in docs/FIELD_NOTES.md.

- [ ] 1. Builder session in Claude Code on computer A joins, claims, builds and submits.
- [ ] 2. Reviewer session in Codex CLI on computer B, over the tailnet, claims the verification and accepts or rejects.
- [ ] 3. A same-family verifier is refused.
- [ ] 4. The owner approves a spec-change in the web UI from a third device on the tailnet.
- [ ] 5. The daemon is killed mid-lease and restarted; the claim survives.
- [ ] 6. A session is left silent for the inactivity limit; the step goes to needs_check.
- [ ] 7. A generated reviewer settings file really stops the reviewer from editing, in the real harness.
- [ ] 8. A token is revoked and the next call fails.
- [ ] 9. For each harness, run it once with HBOARD_TRACE set; note the first method it sent and the protocol version it asked for.
- [ ] 10. Check the Codex enabled_tools key and the generated Claude Code permission rules against the signed-in, current documentation. The 2026-12-02 check is recorded in DN-51.
- [ ] 11. Run the reverse pairing once. Enroll the builder on Codex and the reviewer on Claude Code, then accept one verification. Run both sessions on the same model family and confirm `verify` is refused with `same_family`.
- [ ] 12. Work loop, once per harness. Run `hboard enroll` for the role and harness. For Codex, review the generated commands with `/hooks` before testing. File three items for the role and start the harness using the printed command ending in `go`. Watch it claim and submit until the queue is empty, then stop on its own. Start another turn and interrupt it by hand. Record the harness version, completed items, stop reason, and what happened at the interrupt.

Setup: run scripts/demo.fish (or scripts/demo.sh) to create the temp project,
start the daemon, mint the two tokens and write the generated harness files.
Run scripts/probe-shim.fish once before attaching a harness.

If a harness fails to connect, check that harness's own documentation for a
way to force the older handshake. Do not assume such a setting exists; no
vendor page has confirmed one.

## Unattended recipes (plan 11, PL-77)

Run `scripts/field-loop.sh` (or its fish twin) to answer these, or fill the cells by
hand. Each answer is yes, no or partial, with one line of evidence. The
questions are not answered yet: the observed cells are empty until the owner
runs the test.

| # | Question | Observed |
| --- | --- | --- |
| U1 | Does the Stop hook and the per-role settings apply in a `claude --bg` session? | |
| U2 | Does the HBoard token variable reach a session started by a Desktop scheduled task? | |
| U3 | What wakes a reviewer that was idle-stopped after an hour, other than a person or `claude respawn`? | |
| U4 | Does usage-limit auto-continue apply to `claude --bg` sessions? | |
| U5 | Does `hboard hook stop` find its session (DN-81) under a background session, a Desktop scheduled task, `/loop` and `/goal`? | |
