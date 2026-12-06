# PL-103: Domains on daemon data

The Domains index reads the selected project's catalog. The domain and
section are in the path; links preserve the project query. The overview
uses the five catalog counts as reported, including overlapping memberships.
It also shows 30 UTC days of usage totals from the existing usage endpoint.
The existing validator metrics Usage tab is unchanged.

Tasks, roadmap (including milestones and releases), decisions, goals,
memory and items waiting for the owner use the existing domain-filtered GET
routes. Unapproved memory remains absent. Config shows catalog declarations
only, including credential names, and does not edit anything. The Board,
Roadmap and Needs you screens outside Domains are unchanged (PL-104).

## Replay

```sh
cargo build -p hboard --bin hboard
bash app/scripts/build.sh
bash app/scripts/e2e-ui.sh domains
bash app/scripts/e2e-ui.sh validator-usage
```

The `domains` check creates two domains and real records in an isolated
daemon. It compares all five overview catalog counters with the catalog
API. It separately compares calls, tokens and runs across the UI, the usage
API and `hboard usage`; the CLI has no catalog-counter command. The fixture
includes a live session, a pending approval and both approved and draft
memory. It checks filtered lists, keyboard activation, current section
labels, direct URLs and reload, a failed read and retry, and literal hostile
text at 320, 768 and 1280 px. It logs daemon and Chrome process IDs, ports
and browser requests; only GET is allowed during the browser check.

The initial browser check caught milestone titles falling back to record
IDs. Domains now uses the same planning title projection as Roadmap, and
the browser check passes at all three widths.
