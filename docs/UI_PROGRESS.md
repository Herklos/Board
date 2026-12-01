# UI progress

- Started 2026-12-01T08:53:04Z
- Target end 2026-12-01T18:53:04Z
- Baseline 3919e9563ae5be8e0f16d493f1bb2091c30b89c9
- DN-U1. Use a separate Board checkout so the Rust agent can continue working on main.

## U0

- Probe the pinned Exact checkout before choosing the app structure.
- Touch the scaffold, app scripts, pin, and spike notes if the build path is viable.
- Check static output, deep paths, CSP, and same-origin requests.
- Verify setup and build repeatability and run the initial UI gate.
- The main risk is the web runtime requiring a CSP capability the daemon disallows.

- DN-U2. Keep the candidate SHA in the spike report until a hello build
  earns a pin.
- DN-U3. Use the already-installed Bun 1.4.2 binary for the selected
  checkout's probes.

| UTC | ID | Branch | Tests | Result |
| --- | --- | --- | --- | --- |
| 2026-12-01T08:55Z | U0 | wip/ui-U0 | 0 | Setup stops at the Rolldown import. See UI_BLOCKED_U0.md. |
| 2026-12-01T08:55Z | U1–U8 | — | 0 | Skipped under T1. |
