# Exact web spike

**U0 verdict · No-go under the current setup constraints**

On 2026-12-01, a clean GitHub checkout of Exact resolved to
`ee29a95e6de578726b076038159089f1957ff538`. This was a candidate only.
The pin requires a successful hello build.

## Reproduction

The machine is macOS arm64 with 53 GiB free at the start and Bun 1.4.4
on PATH. Bun 1.4.2, the version in Exact's `package.json`, was already
available at `~/.bun-1.4.2/bin/bun`. The shallow checkout used 607 MiB.

From that checkout, all four commands returned exit 1:

```sh
~/.bun-1.4.2/bin/bun scripts/exact.mjs setup --check
~/.bun-1.4.2/bin/bun scripts/exact.mjs setup
~/.bun-1.4.2/bin/bun scripts/exact.mjs setup --platform web
~/.bun-1.4.2/bin/bun scripts/exact.mjs new --help
```

```text
error: Cannot find package 'rolldown' from '…/host/web-js/content-names.mjs'

Bun v1.4.2 (macOS arm64)
```

The import happens before argument handling, so requesting web-only
setup does not get past it. Exact locks Rolldown 1.2.9 and documents
`bun install --frozen-lockfile` as the bootstrap command. It needs npm
registry packages, while the order permits that registry for Bun itself.
A second local Exact checkout at `956ae33a` had a compiled Contract
binary and lacked both Rolldown and Playwright's package. The pinned
setup also runs Rustup for a pinned nightly and components. While checking
the installed toolchains from the Exact checkout, `rustup toolchain list`
auto-installed Exact's pinned stable 1.99.1 toolchain. It remains installed.

## Questions

These source observations are from the candidate checkout. Browser and
daemon behavior could not be measured.

| # | Result | Source or probe |
| --- | --- | --- |
| Q1 | Build recipe exists. Static files and sizes unverified. | `docs/recipes/website-hosting.md` names `bun exact.mjs web-build --out dist`. The CLI failed before a build could run. |
| Q2 | Exact supports a web mount and path routing in source. Deep-link boot under HBoard's policy is unverified. | `host/web-js/build.mjs` reads `host.web.base`, emits a base element, and boots from `location.pathname + location.search`. The element conflicts with HBoard's `base-uri 'none'`, so a compatible build must prove its deep-path asset resolution independently. |
| Q3 | CSP behavior unverified. | `host/web-js/build.mjs` normally emits an external entry module and uses an inline module with `--inline`. No browser was started and no violation count was collected. |
| Q4 | Exact's JS fetch path has the needed request options in source. Cookie round trips, form submission, errors and timeout behavior are unverified. | `host/web-js/ts-fetch.js` lists `headers`, `body`, `credentials` and `exactTimeout`. `docs/recipes/fetch-loading-error.md` documents `export const grants = 'net.fetch self'` in `app.ts` with a trusted page URL. Relative-input mount behavior needs a probe because the API is outside `/app/`. |
| Q5 | Timer, visibility, UUID and clipboard code exists. App-level behavior is unverified. | `host/web-js/timer-waits.js` listens for `visibilitychange`, `ts-fetch.js` wraps `crypto.randomUUID()`, and `commands.js` uses `navigator.clipboard.writeText`. |
| Q6 | Input examples exist. Literal-text behavior and autocomplete controls are unverified. | `apps/realworld/app.contract` uses `type="password"` and `textarea`. No hostile-text fixture ran. |
| Q7 | Exact documents responsive split layouts. Required widths are unverified. | `docs/start-here.md` describes `navigationSplit="split"`. |
| Q8 | Accessibility controls are documented. Resulting tree and focus behavior are unverified. | `docs/start-here.md` documents route focus and accessibility checks. `docs/recipes/rolling-stat.md` uses `aria-pressed`. `docs/recipes/motion.md` documents reduced-motion preferences. |
| Q9 | Chrome is installed. Exact's web tests were blocked during CLI import. | `/Applications/Google Chrome.app` exists. `scripts/exact.mjs` uses Playwright Chromium by default and supports `CHROME` for an existing browser. No test duration or mock coverage measured. |
| Q10 | Checkout size measured. Build time, memory and bundle size unavailable. | `du -sh .` returned `607M` before a successful setup or build. |
| Q11 | Determinism unverified. | No web build completed. |
| Q12 | Self-hosted WOFF2 loading unverified. | `host/web-js/build.mjs` reads generated `preloads.html`. No font was fetched or loaded. |

Read for the spike: Exact's README, `AGENTS.md`, `CLAUDE.md`, the relevant
sections of `rules/RULES.md` and `rules/DEFERRED.md`, the Contract, TypeScript
and manifest in `apps/realworld/`, the start guide, the hosting and fetch
recipes, and the CLI and web-host source referenced above.

## Resume condition

Supply a clean checkout with the pinned tooling provisioned offline, or
authorize Exact's locked build-time registry packages and the required
Rust toolchain downloads. Then run the hello build and prove Q1–Q4 with
HBoard's fixed CSP before choosing a pin.
