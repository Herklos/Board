# UI-13 · Organization inheritance

Base daemon and app revision `a7f8a3d` from `origin/main`. The app uses the owner-only routes in `docs/ORG_UI_CONTRACT.md`.

- Projects shows the source and consuming projects with their configured kinds. The links select that project on the Projects screen. The roles library shows its role names and its path when the daemon includes it.
- Agents uses the cross-project roster. The selected project filters identities by membership. Each visible identity shows all its memberships, its daemon-wide machines, and its total live sessions. Role descriptions and quiet timing still come from the selected project. A 404 from the roster route uses the selected project's directory and displays the reason.
- Product document detail and Needs you show the consuming projects and kinds. Pending documents and approvals explain what happens on the next claim and what happens to existing claims. The prior visible summary fingerprint was removed from Needs you to meet the no-hash requirement. The approval request still uses the fingerprint for concurrency control.

The app has no canon-extract screen. The API already exposes `source_project` for a future screen. No API gap was filed.

## Verification

The `org-sharing` fixture runs the real daemon with exactly two hosted projects, `org` and `web`. Web inherits personas from Org. The test filed Ada's persona, had Org's critic accept it, and verified the impact on the pending approval and Product page. It then approved the persona and confirmed the Product page still names Web while the approval copy disappears. The many-projects fixture adds `org`, `web`, and non-inheriting `scratch` to the existing stress projects. Its Agents check enrolled one identity in Org and Web and joined one live session in each. The roster displayed both memberships and the total of two.

Real Settings and Agents passed in many-projects, hostile, and degraded. In degraded, the real Agents response succeeded before the browser test intercepted the new route with a 404 and exercised the fallback. The real Planning, Releases, Product and Theme regression suite passed. The layout script verified Settings, the shared persona and its approval at 160, 320, 768 and 1280 px and six additional sizes. The three screens had no horizontal scroll, clipped text, or contrast findings at those widths.

`bash app/scripts/ui-verify.sh` passed 70 checks, including Exact contract tests, Bun unit tests, storage and bundle checks, and mock browser coverage. The mock verified hostile project names and kinds as text at all four widths, with visible keyboard focus on project links. The real Agents check verified a role token receives 403 on the new endpoint and renders no credential in the DOM.

The independent `bash app/scripts/seed-demo.sh --check-direct` scenario timed out waiting for **Withdraw item** after its record and hold expansion checks passed. The same run against a fresh build of unchanged `a7f8a3d` reproduced the timeout.
