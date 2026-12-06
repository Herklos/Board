# PL-112 — Live T3 qualification, phase A (2026-12-06)

**Blocked before launch; 0/6 paid Cursor turns. Do not restart for this run.**

Built only `hboard` and `hboard-runner` from `3f4bf64651213c2877ea71fb6bac3c4572cdb45b`
in a temporary target directory. Both report `0.1.0 (3f4bf646, schema 21)`.
The T3 CLI reports `v0.1.14-nightly.20261205.5748`. The runner pins that
exact string and MCP `2025-06-18`. The planned Cursor model was
`gpt-6.2-sol` (`reasoning=low` in PL-119c); no model was invoked.

On the real loopback T3 endpoint, a read-only preflight issued a five-minute
pairing code, registered an OAuth client (`201`), exchanged the pairing
decision (`200`) and authorization code (`200`), and initialized MCP (`200`).
The response negotiated `2025-06-18` and advertised `serverInfo.version` as
`0.1.14-nightly.20261205.5748` (no leading `v`). At this revision the runner
compares that field literally against the pin and would return `E-RUN-127`
before launching a thread. This is a source-derived diagnostic, not an
observed runner exit. The wire value is not independent binary provenance.
No adapter changes or alternate launch were attempted.

Neither test process was started; no T3 project or thread, HBoard role,
agent token, or live lease was created. Project-local MCP delivery,
join/claim/submit, idle and re-prompt, actual interruption, and all runner
limits remain unverified. No canary was injected or counted. No T3 restart,
post-restart recovery, or final cleanup took place during the run. The thread
exchanged the read-only pairing code and discarded the bearer without
revoking it. The operator later revoked the read-only session using the
session revocation command. No HTTP 401 was verified because the bearer
value was no longer available. Five inert OAuth client registrations remain
on the owner's T3 server; their bearers have been revoked. No global settings
or existing threads were changed during the run.
