# UI-15: Needs you across projects (PL-56)

The Needs you home screen offers All projects when the daemon hosts multiple
projects. It renders project groups, section counts, daemon totals and slot
errors. The All projects selector shows the sum of the daemon totals. The
per-project approval and hold counts are unchanged.

The aggregate reads `/v1/needs-you/all` once per visible polling tick. A 404
switches to the selected project's inbox and shows a fallback notice. A
failed stuck-session read is shown as unavailable in the affected group's
counts. Approval and hold links use the slot's project and open the existing
per-project detail, which retains its existing bindings and decision calls.
Question links open the owning project's inbox.

The browser check covers the aggregate at 160, 320, 768 and 1280 px, keyboard
focus, project-qualified links, partial failure and legacy fallback. The Bun
test covers totals, malformed cross-project rows and nullable counts.
`check-inbox-all.ts --real` also loads the aggregate in Chromium against the
real `many-projects` daemon fixture.

The UI gate reported 92 tests. `check-accessibility.ts` covers the
aggregate at 160, 320, 768 and 1280 px. `check-layout.ts` includes an
`inbox-all` screen for the `many-projects` world. `check-inbox-all.ts
--real` loads the aggregate on `many-projects` and confirms single-project
`hostile` and `degraded` worlds omit the All projects control.
