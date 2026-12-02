# 09. Starting Claude Code, Codex and other harnesses from the CLI

Status: on hold (the owner set it aside on 2026-12-02 in favour of plan 10). Exploration with a proposed design. Rust agents only for the first version. Written on 2026-12-02 after the owner asked whether `hboard` could start `claude`, `codex` or others in interactive mode to improve the developer experience, with no risk of an account ban.

## The question and the honest framing

"As naturally as possible" is the right goal only if it means: do what a person would do at a terminal, with the official program, their own sign-in and a person present. It must not mean making automated traffic look human. HBoard does not imitate keystrokes, does not touch the harness's credentials, does not alter or wrap its network traffic, and does not hide that a script started it. Staying inside the providers' terms is what removes the ban risk; disguise would only add one.

## What the providers say (read on 2026-12-02)

Anthropic:

- Claude Code usage limits for Pro, Max and Ultra assume "ordinary, individual usage of Claude Code and the Agent SDK". (code.claude.com/docs/en/legal-and-compliance)
- OAuth sign-in is meant for ordinary use of Claude Code and other native Anthropic applications. Developers building products or services on Claude, including with the Agent SDK, should use API key authentication; third parties may not route requests through subscription credentials on behalf of users or collect, store or intermediate Claude.ai credentials or session tokens. The same page says this does not prevent an end user from signing in to the unmodified Claude Code binary with their own subscription. Anthropic may enforce without notice. (same page)
- The Consumer Terms (section 3, item 7) prohibit accessing the services "through automated or non-human means, whether through a bot, script, or otherwise", except via an Anthropic API key or where Anthropic explicitly permits it. (anthropic.com/legal/consumer-terms)
- Anthropic tightened the wording in February 2026 against third-party harnesses using subscription OAuth tokens, and reportedly banned accounts for pricing arbitrage. (The Register, 2026-02-20, a news report, not a primary source.)
- Not answered by anything I read: whether repeated unattended `claude -p` runs on a subscription count as "automated access" or "ordinary, individual usage". It is a grey zone. I treat it as not safe.

OpenAI:

- `codex exec` runs Codex non-interactively and reuses the saved CLI sign-in by default. API keys are recommended for automation; running as a ChatGPT-signed-in account in CI is documented as an advanced path for those who need it. (developers.openai.com/codex/noninteractive)
- The Register reports an OpenAI engineer publicly endorsing Codex subscriptions in third-party harnesses. That is not a policy text; check OpenAI's terms before relying on it.

## Three patterns and the verdict for each

| Pattern | What HBoard does | Verdict |
| --- | --- | --- |
| **Interactive launch** | `hboard run <role>` starts the unmodified `claude` or `codex` in the user's own terminal, on their machine, with the terminal handed over, using whatever sign-in the user already has. The user sees it and can type | Equivalent to the user typing the command or using a shell alias. Lowest risk. This is the default and the first version |
| **Several interactive sessions** | `hboard run --all` lays out one interactive session per role in a terminal multiplexer, each in its own pane, all visible | Same as above, several times. Plan limits still apply and are the user's to watch |
| **Headless or unattended** | A loop of `claude -p` or `codex exec` started without a person present | Grey zone on a Claude subscription. HBoard refuses it for Claude unless an API key is configured, and says why. For Codex it requires an explicit choice of key or sign-in. Later and optional |

Things HBoard will never do, in code and in the docs: read, copy, store or forward `~/.claude`, `~/.codex` or any token of the harness; set or pass a subscription OAuth token; modify or repackage the harness; proxy or rewrite its requests; send keystrokes into a terminal to simulate a person; or run a harness from the daemon.

## Design

**Command (proposed):**

    hboard run builder
    hboard run reviewer --project octobot
    hboard run planner --harness codex
    hboard run --all

**What `hboard run <role>` does**

1. Resolves the project and the role from `roles.yaml` and the daemon. Fails with a clear message if the daemon is not up, pointing to `hboard up`.
2. Finds the identity for that role (plan 08) or creates it through the same code as `hboard enroll`, without printing the token.
3. Writes the harness configuration to a per-role directory under `~/.hboard/`, with **absolute** paths, so it no longer matters which directory the user is in. (This removes a failure the owner hit: a settings file passed by relative name from the wrong directory.)
4. Creates or reuses the role's worktree when the role has a worktree glob, and sets the working directory to it.
5. Sets only the variables the HBoard shim needs (`HBOARD_URL`, `HBOARD_PROJECT`, the token variable) in the child's environment.
6. On Unix, replaces the `hboard` process by the harness with `exec`, with an initial prompt that tells the agent its role and to join and work the queue. No wrapper stays between the user and the harness, so terminal signals, resizing and exit behave exactly as if the user had typed the command. On Windows it starts the child and waits.
7. Session cleanup needs no hook: leases and the sweeper already end abandoned sessions.

**Harness definitions.** Claude Code and Codex are built in, with the flags verified against the installed version by `hboard doctor` (the agent reads `--help` of the binary on the machine instead of trusting a table). A generic harness entry (binary, argument template, environment) lets other tools be added in configuration without code. The flags I expect, to be verified and not assumed: for Claude Code a settings file, an MCP config and an initial prompt argument; for Codex a configuration directory or profile and an initial prompt argument.

**Where it must never run.** The daemon and the web app do not start harnesses. A web request that spawns a process on the host would be a remote-execution surface that a stolen session could use, and it would run unattended. The Agents view may show the exact command to copy for a role, nothing more.

**Doctor.** Reports whether each harness binary is found, its version, whether the flags HBoard uses exist in that version, and (when the harness offers a way to ask without reading credentials) whether a sign-in exists. It never opens the credential files.

**Multiplexer layout.** `--all` uses tmux when present: one session, one pane per role, each pane running the same command as above. The multiplexer only provides terminals; HBoard sends no keys. Without tmux, the command prints the commands to run, one per terminal.

**Headless runner (optional, later).** `hboard run <role> --headless` for unattended work. For Claude it requires an API key in the environment and refuses otherwise with the reason and the page to read; for Codex it requires `CODEX_API_KEY` or an explicit flag that says a ChatGPT sign-in will be used. It runs one bounded task and exits; the queue is worked by repeated invocations that the user schedules, not by a daemon loop.

## Limits to be honest about

- An interactive session works while a person is there. It does not wake itself for new work. HBoard cannot change that without either the headless path or a push mechanism the harness supports; whether Claude Code or Codex can take pushed work into a running interactive session is not something I verified.
- The initial prompt is a convention, not a guarantee: the agent can ignore it. Enforcement stays where it is, in tool grants, bars, independent review and the owner's gate.
- Terms change. The text above is as read on 2026-12-02. The headless guard is a default, not legal advice; the owner decides.

## Tasks

See wave G in `06-tasks.md`: PL-60 to PL-64. Work order 13 (enroll and start experience) must land first, because both touch enrollment and start.

## Acceptance

- `hboard run builder` from any directory starts the harness in the right worktree with a working HBoard connection, the agent has joined with the right role, and the token appears in no file, argument list, log line or process listing (checked by a test that scans them).
- The process tree after start has no `hboard` wrapper on Unix (the harness took its place).
- Absolute paths: running from an unrelated directory works; a missing harness gives a message naming the binary and the install page.
- `--headless` for Claude without an API key exits with a non-zero code and the explanation; with a key it runs one bounded task and exits.
- No code path reads a harness credential file (a test greps the sources for the credential paths and fails on a hit).
- The daemon has no code path that spawns a harness (test over the daemon crate's use of process APIs, as the existing dependency-rule checks do for crates).

## Sources

- https://code.claude.com/docs/en/legal-and-compliance
- https://www.anthropic.com/legal/consumer-terms
- https://www.theregister.com/2026/02/20/anthropic_clarifies_ban_third_party_claude_access
- https://developers.openai.com/codex/noninteractive
- https://developers.openai.com/codex/auth
