# DOGFOOD — running HBoard's own work through HBoard

The repo carries a `.hboard/` at its root (roles, one workflow, the three
skills) so a session can claim work on this repository itself. The check
command for builder and reviewer roles is `cargo test --workspace`.

How a session would use it:

1. Start the daemon from the repo root (`hboard daemon`).
2. A builder session joins with a builder token, claims the next queued
   step of a filed task, works in `.hboard/worktrees/builder/**`, and
   submits the exact commit hash with the evidence of what it ran.
3. A reviewer session on another machine verifies over the tailnet.

No task is filed and no session is started by default.
