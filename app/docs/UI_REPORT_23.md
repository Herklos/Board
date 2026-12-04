# UI-21 visual verification

## Step 0: UI-20b follow-up

Baseline: `6cc0a22`. The layout runner captures 1280 × 900 and 390 × 844 views. Set `UI_LAYOUT_OUTPUT` to an absolute directory to keep before and after runs separate.

| Screen | Fixture and capture basename |
|---|---|
| Needs you | `solo-day/inbox` |
| All projects | `many-projects/inbox-all` |
| Approval | `solo-day/approval` |
| Hold | `solo-day/hold` |
| Question | `solo-day/questions` |
| Stuck session | `overnight/stuck`, with `--mock-loop` |

Baseline captures: [`app/.work/ui21-before`](../.work/ui21-before/).
Updated captures: [`app/.work/ui21-after`](../.work/ui21-after/).
These output directories are local artifacts, not tracked inputs.

The artboards use fixed demonstration names, timestamps and counts; these captures show fixture data and the live app's wrapping. The stuck-session panel still uses the existing amber wash rather than the artboard's red wash. The stuck detail uses a seeded response because the real fixture does not produce a stopped session deterministically.

### Real-daemon fixture results

```text
{"world":"solo-day","records":20,"approvals":6,"holds":2,"needsCheck":0,"projects":["default"]}
Verified real world: solo-day
{"world":"hostile","records":16,"approvals":8,"holds":2,"needsCheck":0,"projects":["default"]}
Verified real world: hostile
{"world":"degraded","records":3,"approvals":1,"holds":0,"needsCheck":0,"projects":["default"]}
Verified real world: degraded
{"world":"many-projects","records":8,"approvals":2,"holds":1,"needsCheck":0,"projects":["default","org","web","scratch","team-2","Team3","équipe","東京","2026","North","Broken"]}
Verified real world: many-projects
```

## Remaining screens

The [before captures](../.work/ui21-before/solo-day/) use `6cc0a22`. The [after captures](../.work/ui21-screens-after/solo-day/) use the same fixture and filenames. The 1280 × 900 and 390 × 844 captures include Board, Agents, Sign in, New item, and Settings Account, Devices, Projects, Network and About. Roadmap, Releases and Product include their fixture empty states; `release-missing`, `document-missing` and `theme-missing` show the missing-record states, not populated details.

The real-daemon planning flow also captured populated Roadmap, Releases, Release, Product, Document, Theme and Planning approval at both sizes: [before](../.work/ui21-before/planning/) and [after](../.work/ui21-screens-after/planning/).

| Screen or artboard | What still differs |
|---|---|
| `Board.dc.html` | Columns follow the daemon's exact statuses, so extra lifecycle states can produce additional wrapped columns. The owner-waiting pill reflects record hold data. Done expands the loaded rows; existing Board pagination still controls loading additional records. |
| `Agents.dc.html`, `AgentsMobile.dc.html` | Identity cards retain machine and project details rather than flattening every field into the artboard's single line. The amber notice links to Needs you when an identity reports a stuck session. |
| `SettingsTiming.dc.html` | The underline navigation is shared. Timing still shows its original unavailable state, as requested. |
| Planning, Product and Theme | Shared header and retry treatment use existing routes and actions. The fixture deliberately uses long names to exercise wrapping; its content differs from the artboards. |
| `PlanningApproval.dc.html` | The approval header and action bar use the existing decision shell. The revision badges and diff rows are absent pending UI-16 data. |
| Narrow navigation | The five mobile tabs keep their 64 px height. At 160 px their widths are less than 44 px to fit five tabs without horizontal scrolling. |
