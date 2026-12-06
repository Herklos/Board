# PL-104 — Project list domain filter

The project catalog supplies the selector. The selected ID is the URL's
`domain` query parameter; All domains removes it. Board and Roadmap tabs and
the primary Needs you/Board links carry it within the same project. Needs
you detail and next-item links carry it to preserve the inbox context.
Changing projects, opening an unrelated screen, or switching to the
all-project inbox does not carry the filter. Domain selection itself never
writes. Existing decision actions are unchanged.

The API selects membership, including records that belong to multiple
domains. The Board follows filtered pagination through the last page to
count the entire result, while its existing controls limit cards shown.
The unfiltered Board retains its existing paging behavior. Roadmap progress
comes directly from the filtered roadmap response; milestones,
dependencies and release choices use filtered reads as well. Needs you uses
the existing All, Approvals and Holds counters on the filtered response.

An unlisted selection stays in the picker until the owner clears it; the
API decides whether it is valid. An unavailable catalog does not reset a
selection, and catalog and list reads can be retried independently. Empty
successful results use the existing empty states. Catalog titles are text
and never used as URL identifiers.

## Replay

```sh
export PATH="$HOME/.bun-1.4.2/bin:$PATH"
bash app/scripts/build.sh
cargo build -p hboard
bash app/scripts/e2e-ui.sh domains
bash app/scripts/e2e-ui.sh validator-usage
bash app/scripts/e2e-ui.sh agent-runner
bun test app/scripts/api.test.ts app/scripts/inbox.test.ts
cargo test -p hboard --test pl96_domains owner_reads_domain_catalog_and_filters_each_list -- --exact
```

The Domains browser check uses two populated domains in a disposable world.
It compares Board IDs and column totals, Roadmap phases and epic progress,
and Needs you counters against the same API query, including the omitted
filter and empty filtered results. It also checks reload, navigation, a
hostile title, keyboard selection, unknown domains, 503s with retry, and
horizontal overflow at 320, 768 and 1280 pixels. It logs the browser methods
and read URLs; fixture writes are outside the measured browser flow.
