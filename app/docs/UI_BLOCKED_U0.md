# U0 bootstrap blocker, resolved

Amendment 1 authorized the locked Exact downloads. See the [amended spike](UI_SPIKE.md).

Exact's CLI imports a registry dependency before it can check or install
prerequisites. The order limits npm registry access to installing Bun.

The full error for the plain setup, web-only setup and scaffold probe was:

```text
error: Cannot find package 'rolldown' from '…/host/web-js/content-names.mjs'

Bun v1.4.2 (macOS arm64)
```

The pinned Bun binary reproduced the failure. The separate local Exact
checkout lacked the package too. The source and lockfile identify
`bun install --frozen-lockfile` as the missing bootstrap step. The owner
can supply provisioned offline tooling or authorize those build-time
downloads. See [UI_SPIKE.md](UI_SPIKE.md) for the candidate commit and compatibility
questions to test when setup runs.
