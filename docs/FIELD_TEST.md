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
- [ ] 12. Work loop, once per harness (Claude Code 2.1.334 and Codex CLI 0.172.0 were present on the implementation machine; this step was not run there). Start the harness with one word. File three items for that role. Watch it claim and submit until the queue is empty, then stop on its own. Interrupt a turn by hand. Claude Code's Stop hook does not run on a user interrupt. Codex's Interrupt hook runs when the person interrupts an active turn and cannot prevent that interrupt. PL-72 is still open: `hboard enroll` does not write the hook configuration, so install the Stop and SessionStart commands by hand before this check.

Setup: run scripts/demo.fish (or scripts/demo.sh) to create the temp project,
start the daemon, mint the two tokens and write the generated harness files.
Run scripts/probe-shim.fish once before attaching a harness.

If a harness fails to connect, check that harness's own documentation for a
way to force the older handshake. Do not assume such a setting exists; no
vendor page has confirmed one.
