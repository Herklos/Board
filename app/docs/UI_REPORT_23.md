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
