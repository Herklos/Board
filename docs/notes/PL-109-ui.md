# PL-109-UI — validator metrics in Usage

DN-346: Usage uses the [PL-109 contract](../DOMAINS_API_CONTRACT.md#validator-metrics-pl-109)
for the metric labels and definitions. The domain path and `period` query
parameter identify the selection. Missing or unsupported periods use the API's
30-day totals; a supported UTC date uses that daily entry directly. Usage does
not aggregate metrics or use the draft domain fixtures. Other domain screens
remain in PL-103 scope.

## Reproduce from the repository root

```sh
bash app/scripts/build.sh
cargo build --locked -p hboard
bun test app/scripts/check-validator-usage.test.ts
bash app/scripts/e2e-ui.sh validator-usage
```

Use Bun 1.4.2 and a local Chrome installation. The browser check seeds two
domains via the daemon's existing commands and routes before opening Chrome.
It uses an ephemeral loopback port, disposable home, project and Chrome
profile. The script prints the daemon and Chrome identifiers and observed
browser HTTP methods; fixture setup writes are outside that observation.

| Criterion | Evidence |
|---|---|
| Usage tab, labels and help | Exact build passed with zero warnings; Chrome opened Usage from the domain overview. Labels and help follow the contract above. |
| API-only values, two populated domains | Chrome compared selected metrics with API totals and daily rows; CLI JSON matched the full API response for both domains. One domain had a nonzero owner decline and D9 reversal. |
| URL and keyboard | Chrome activated a date and a domain with Enter, checked their URL, and checked a date selection after reload. |
| Empty, unknown, unavailable | Chrome checked a real zero-verdict day and unknown domain, and simulated a 503 for metrics. Bun also checked these states. |
| Hostile names | Chrome used a controlled catalog response to check literal tags, quotes, a newline and a long name, with no image element and a round-tripping encoded link. |
| GET only | Browser request log contained only GET; the check fails on any other method. |

The browser check initially failed during fixture setup: duplicate retry
settings prevented startup, the generic fixture's escalation hit a domain
grant, and a same-family review was rejected. The final fixture uses the
existing retry workflow, seeds only the records under test, and uses distinct
model families. The browser check and both focused Bun tests passed.
Full operator gates were not run.
