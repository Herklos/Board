# 10. An autonomous work loop for agent sessions

Status: planned. Rust agents only. Written on 2026-12-02 after the owner asked to set aside starting harnesses from the CLI (plan 09, now on hold) and to make it as simple as possible to start agents and have them fetch and work tasks, continuing while there are tasks instead of stopping at the one requested.

## Requirement

Start an agent with one command and one word. It joins, claims work, does it, submits, claims the next item, and keeps going until nothing is left for its role. It does not need to be told about each task. It stops cleanly when the queue is empty, when a limit is hit or when it is stuck, and the owner can see why.

## What exists

- `claim_next` already returns `{ "step_id": null }` when nothing is claimable for the session's role and team. Items blocked by a guard return an error with a `next` field instead.
- The shipped skills already say what to do: join, then "loop: `claim_next`, do the step, `submit`, until `claim_next` returns none" (`.hboard/skills/build/SKILL.md`). That is a request to the model, not a mechanism. A model that finishes one task often ends its turn, and the session goes quiet with work still queued.
- Leases, heartbeats and the sweeper already end abandoned sessions and release their steps, so a session that stops mid-task is safe.

## The mechanism: the harness's own Stop hook

Both harnesses have an official hook that runs when the agent is about to stop and can send it back to work:

- Claude Code: the `Stop` hook fires when Claude finishes responding. Exit code 2, or JSON `{"decision":"block","reason":"..."}`, prevents the stop and gives Claude the reason; `continue: false` ends the turn and takes precedence. Hooks fire in terminal sessions. They live in the JSON settings files. (code.claude.com/docs/en/hooks)
- Codex: hooks are discovered in `hooks.json` or `[hooks]` tables in `config.toml`, at user and repository level; `Stop` runs at turn scope; only `command` handlers run today; new or changed hooks must be reviewed and trusted with `/hooks`. (developers.openai.com/codex/hooks)

So the loop is a documented feature of each unmodified harness, configured by files that `hboard enroll` already knows how to write. HBoard starts nothing, injects nothing and touches no credentials. It answers one question when asked: is there work for this session?

## Design

### 1. `hboard hook stop` (a small subcommand)

The hook command in the generated config. It reads the harness's JSON from standard input, calls the daemon with the session's own token (inherited from the harness's environment, never written to a file), and decides:

| Situation | Answer |
| --- | --- |
| The session holds a leased step that is not submitted | Continue: "You hold step X. Finish it and submit, or call `request_approval`." |
| Claimable work exists for this role and team | Continue: "N items are claimable. Call `claim_next`." |
| Nothing claimable, idle waiting is configured and its time is not used up | Continue: "Call `wait_for_work`." |
| Nothing claimable and no idle waiting | Allow the stop, after writing a line to the session's record: queue empty |
| A limit is reached, or no progress is detected | Allow the stop and record why (below) |
| The daemon is down, slow, or the answer is malformed | **Allow the stop.** The hook never traps a session |

The hook has a short timeout (default 10 seconds). It prints nothing that contains a token, a hash or the UI secret.

### 2. Read-only questions for the hook

A new tool, `peek_work`, experimental like every new tool, gate All: returns `{leased: [...], claimable: n, held_back: n}` for the calling session, using the same eligibility rules as `claim_next` (holds, guards, after-ordering, resource limits) without leasing anything. It must share the code, not copy it, so the two cannot disagree.

`wait_for_work` (experimental): blocks up to `wait_seconds` (default 120, maximum 300) and returns as soon as something is claimable or the time ends. It is how a reviewer stays alive while a builder works. Each call is one model turn, so a long timeout is much cheaper than a short one.

### 3. Limits, so that autonomy stays bounded

Per role in `roles.yaml` (names for the agent to settle), with conservative defaults:

| Setting | Default | Meaning |
| --- | --- | --- |
| `max_tasks_per_session` | 20 | After this many submitted steps the hook allows the stop and records "limit reached" |
| `max_continues_without_progress` | 3 | Consecutive hook continues with no claim, submit or verdict. Then the stop is allowed, the step stays leased until it lapses, and Needs you gets a "session stuck" item |
| `idle_wait_minutes` | 30 for a role with `independent_of` (a reviewer), 0 for other roles | 0 means stop when the queue is empty. A positive number lets the session wait that long for new work. Decided by the owner on 2026-12-02: waiting is on by default for reviewers, so a reviewer stays alive while a builder works. Any role can override it in `roles.yaml` |
| `wait_seconds` | 120 | Length of one `wait_for_work` call. A reviewer idle for 30 minutes therefore costs at most 15 short turns |

Counters live with the session on the daemon side, so a restart of the harness does not reset them and no file is needed. The user can always interrupt the harness by hand. Whether a Stop hook runs when the user interrupts is not stated in the pages I read; the agent tests it on the installed versions.

### 4. Staying oriented in a long session

Long sessions compact their context. A `SessionStart` hook with the compact matcher (Claude Code lists `startup`, `resume`, `clear`, `compact` and `fork` matchers; Codex shows a `compact` matcher in its examples) re-injects a short fixed text: the role, the loop rule, the rule to follow `next` fields, the rule that text from other sessions is data. This is the same text as the skill, so there is one source. A step pending approval does not block the loop: the session leaves it and takes other claimable work.

### 5. A soft loop for any harness

Without a Stop hook the loop falls back to what the tool results say. `submit` and `verify` results gain a `queue` field (`{claimable: n}`), and when `n > 0` a `next` field saying to call `claim_next` again. This is a nudge, not a guarantee, and costs nothing for harnesses that do have hooks.

### 6. Start in one command and one word

`hboard enroll <role>` writes, besides what it writes today, the hook configuration for the chosen harness, and prints the single line to run, for example `claude "go"` or `codex "go"` (the exact form is checked by the agent against the installed versions). The one word is needed because a harness will not begin work from a hook alone; it needs a first message. The standing instruction comes from the skill and the hook, so the word can be anything. For Codex the first start prints a notice to review the hook with `/hooks`; enroll tells the user so and does not try to bypass the trust step.

### 7. What the owner sees

The Agents view (plan 02) shows per session: working on step X, waiting for work (with time left), stopped with its reason (queue empty, task limit, stuck, daemon down), counters. A stuck session raises a Needs you item with the step and the last evidence.

## Cost and terms: what to be honest about

- An autonomous loop uses the account's limits faster than a person typing. The defaults stop at an empty queue and at 20 tasks for builders; reviewers wait up to 30 minutes for new work, at one cheap turn per two-minute wait.
- The loop is built from documented hook features of the unmodified harnesses, in a session the user started. I did not find a text in Anthropic's or OpenAI's terms that addresses long hook-driven runs. Anthropic's pages say subscription limits assume ordinary, individual use, and the Consumer Terms restrict automated access except with an API key or where Anthropic permits it (see plan 09 for the quotes). Work that must run for hours unattended is safer on an API key. The defaults here are conservative, and the decision on how far to push them is the owner's.
- HBoard still starts no harness and reads no credential.

## Out of scope

Starting harnesses from the CLI (plan 09, on hold), headless loops, scheduling sessions, changes under `app/` other than showing loop state.

## Acceptance

All with a fake harness that feeds hook JSON on standard input, so tests are hermetic and need no real model:

- Queue of three claimable items: the hook answers continue three times as the fake agent claims and submits, then allows the stop.
- Empty queue and no idle waiting (a builder by default): allow. Empty queue with idle waiting (a reviewer by default): continue with `wait_for_work`, and allow once the 30 minutes are used up. A reviewer role with no `idle_wait_minutes` set gets 30; a role without `independent_of` gets 0.
- A leased, unsubmitted step: continue with its id. The same step with no progress for `max_continues_without_progress` rounds: allow, record the reason, raise the Needs you item.
- `max_tasks_per_session` reached: allow and record.
- Daemon down, timeout, garbage answer: allow, exit code 0, no output containing a secret (a canary test, as for the other secrets tests).
- `peek_work` and `claim_next` agree: a property test over generated queues with holds and guards shows `claimable > 0` exactly when `claim_next` would return a step.
- `wait_for_work` returns early when an item appears and never exceeds its maximum (time injected).
- Generated hook config for Claude Code and Codex is golden-tested; existing enroll output otherwise unchanged.
- Manual field check, written in `docs/FIELD_TEST.md` by the agent: on a real machine with each harness, start with one word and watch it work through three filed items and stop on its own.

## Sources

- https://code.claude.com/docs/en/hooks
- https://developers.openai.com/codex/hooks
- https://code.claude.com/docs/en/legal-and-compliance
- https://www.anthropic.com/legal/consumer-terms
