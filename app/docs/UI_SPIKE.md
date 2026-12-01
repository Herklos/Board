# Exact web spike

**U0 verdict · Go after Amendment 1**

Exact is pinned at `ee29a95e6de578726b076038159089f1957ff538` on
2026-12-01. The frozen Bun install unblocked the original spike. The
packaged app runs on the JavaScript web target with HBoard's current CSP.

## Q2 · Mount under the existing CSP

Reproduced with Chrome 158.0.8127.88 on macOS arm64. The raw Exact build
with `host.web.base` set to `"/app/"` registers path-based routes and emits
`<base href="/app/">`, relative module URLs and an optional inline
color-scheme script. With the daemon's CSP, Chrome reported `base-uri`
and `script-src-elem` violations. The nested route tried to load its
module from `/app/board/` and got a 404.

Set `host.web.base` to `"/app/"` and build with
`exact.mjs web-build --render none --out …`. Package the shell with
`app/scripts/package-web.ts`. It removes the base element and optional
scheme script, converts the shell's local asset references to
`/app/…` and copies Exact's emitted modules unchanged. It omits generated
install assets and the manifest link. Exact's compiled route table keeps
the mount. This is a build step in HBoard and uses upstream Exact as pinned.

`check-web.ts` checked both the mock and the proxy backed by the local
HBoard binary. Chrome rendered:

```text
/app/               HBoard       signed out
/app/board/r12      Record r12  signed out
/app/board/r12      Record r12  signed in  (JSON login)
/app/board/r12      Record r12  signed in  (form login)
```

The packaged root and nested route each recorded zero violations. The proxy
returned the following values exactly:

```text
Content-Security-Policy: default-src 'none'; script-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data:; font-src 'self'; connect-src 'self'; manifest-src 'self'; worker-src 'self'; form-action 'self'; base-uri 'none'; frame-ancestors 'none'
X-Content-Type-Options: nosniff
Referrer-Policy: no-referrer
```

## Q1, Q3–Q12

| # | Result | Source or probe |
| --- | --- | --- |
| Q1 | Yes. Nine static files in app/dist. | `check-bundle.ts` printed the file and aggregate sizes below. |
| Q3 | Yes. Zero CSP violations on the tested paths. | `check-web.ts` loaded the packaged output on Chrome. It contained no WASM or inline script. |
| Q4 | Yes. The Exact TypeScript seam used same-origin cookies, JSON and form POSTs, an idempotency header, error status and JSON, and a timeout. | `probe-exact-network.sh` used `export const grants = 'net.fetch self'` in `app.ts` and `credentials: 'same-origin'`, with no network setting in the app manifest. Chrome reported `Q4 passed`. The real-daemon sign-in checks separately exercised the normal app's session probe with the HttpOnly cookie. |
| Q5 | Timer, visibility, UUID and clipboard code exists. App-level behavior is unverified. | `host/web-js/timer-waits.js` listens for `visibilitychange`, `ts-fetch.js` wraps `crypto.randomUUID()`, and `commands.js` uses `navigator.clipboard.writeText`. |
| Q6 | Input examples exist. Literal-text behavior and autocomplete controls are unverified. | `apps/realworld/app.contract` uses `type="password"` and `textarea`. No hostile-text fixture ran at U0. |
| Q7 | Exact documents route split layouts. Required widths are unverified. | `docs/start-here.md` describes `navigationSplit="split"`. |
| Q8 | Accessibility controls are documented. Screen-level focus and tab order are unverified. | `docs/start-here.md` documents route focus and accessibility checks. `docs/recipes/rolling-stat.md` uses `aria-pressed`. `docs/recipes/motion.md` documents reduced-motion preferences. Chrome found the shell's heading by role. |
| Q9 | Exact tests use installed Chrome via `CHROME`. | `exact.mjs test web` passed one Contract test in 26.92 s including compiler work. The packaged-browser probe uses the Bun fixture or real daemon on a port assigned by the OS. |
| Q10 | The first cold compiler run took 68.10 s and found a scaffold syntax error. Its first successful web build took 7.99 s. | `/usr/bin/time -p` and `du -sh`. Shallow source checkout was 607 MiB, and the checkout with setup and compiler caches was approximately 7.5 GiB during the run. Peak memory was not measured. |
| Q11 | Two packaged builds produced the same names and file bytes. | `diff -qr app/.work/first-dist app/dist` returned 0. |
| Q12 | Yes. Chrome loaded a same-origin WOFF2 under `font-src self`. | A temporary fixture served the 65,080-byte IBM Plex regular font from the IBM GitHub repository under `/app/`. `FontFace.load()` returned status `loaded` at the nested route. The U0 bundle uses system fonts. |

| Published file | Bytes | Gzip bytes |
| --- | ---: | ---: |
| `app-DdlD1OTr.js` | 182543 | 66634 |
| `canvas-capture-QJbYtARE.js` | 1413 | 804 |
| `fragment-DJXSlmXC.js` | 5113 | 2167 |
| `index.html` | 115370 | 15055 |
| `input-glue-BXiQKv6U.js` | 15250 | 5864 |
| `storage-environment-B4EaMxRs.js` | 4212 | 1979 |
| `style-op-1pO0p.css` | 114872 | 14707 |
| `symbol-roles-t-avUqIW.js` | 19663 | 4738 |
| `ts-body-from-FHxlGa__.js` | 4556 | 1928 |
| Total | 462992 | 113876 |

## Setup

Read Exact's README, `AGENTS.md`, `CLAUDE.md`, the relevant sections of
`rules/RULES.md` and `rules/DEFERRED.md`, the Contract, TypeScript and
manifest in `apps/realworld/`, the start guide, the hosting and fetch
recipes, and the CLI and web-host source referenced above.

The host presented Bun 1.4.4 on PATH. The already-installed pinned Bun
1.4.2 ran the spike. The web-only Exact setup command reached Rustup after
the Bun install. HBoard's setup script uses the pinned Rustup steps with
`--no-self-update`, keeping its Rust stores in the ignored Exact checkout.
It uses the installed Chrome, and omits the optional WASM packaging tools
for this JavaScript-only app. The original CLI error is preserved in
[UI_BLOCKED_U0.md](UI_BLOCKED_U0.md).

## Amendment 1 · frozen dependency install

`bun install --frozen-lockfile` succeeded at the candidate SHA with Bun
1.4.2. It installed 81 packages in 2.58 s. A Git diff against the candidate
confirmed `bun.lock` stayed byte-for-byte identical.

`bun pm untrusted` output

```text
bun pm untrusted v1.4.2 (744846f84)

Found 0 untrusted dependencies with scripts.

This means all packages with scripts are in "trustedDependencies" or none of your dependencies have scripts.

For more information, visit https://bun.com/docs/install/lifecycle#trusteddependencies
```

A clean clone at the U0 checkpoint ran `app/scripts/setup.sh` followed
by `app/scripts/build.sh`, produced the same bundle sizes and passed the
installed-Chrome checks. The checkout had a clean Git status afterward.
