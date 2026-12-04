# UI-20: shell, navigation, and Needs you

Base: `6182150`. Changes are on `ui/design-shell`, under `app/`. No daemon route, decision payload, or palette changed.

The desktop shell now has an active navigation state, brand mark, and live footer. The phone shell uses a bottom tab bar and a More disclosure. Needs you has scope controls, filters, selected decision styling, and grouped aggregate results. Approval and hold actions use the accent treatment. The old solo-day fixture requested manual approval without running a verifier and supplied no marked test evidence. The new fixture submits evidence, runs an independent verifier, and opens an actual human gate.

## Differences from the artboards

- The project control remains a styled native select; navigation uses glyphs in place of the artboard stroke icons. More is a disclosure button, not a link.
- Questions and stuck sessions are filterable but are not yet selectable in the shared detail pane. The existing inline question answer flow and stuck-session record links remain.
- The badge is shown when the inbox is loaded on a Needs you route. Other routes do not make an additional inbox request. The aggregate count and failed-project states follow the daemon projection.
- This is a partial visual handoff. The complete before/after comparison and accent-pixel assertion are outstanding.

Real-daemon layout screenshots are written under `app/.work/z2/` by `check-layout.ts`. In `solo-day/`, compare `inbox`, `approval`, `hold`, and `questions` at `390x844` and `1280x900`. In `many-projects/`, compare `inbox-all` at the same sizes. These local runs are not a substitute for the requested complete before/after set.
