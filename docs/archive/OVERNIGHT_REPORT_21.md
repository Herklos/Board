# Work order 21 — product documents, workflow, and design tokens

PL-30, PL-31, PL-33, and PL-34. Canon selection and injection (WO-D2, PL-32) are not in this order. The preview page is not in this order.

The checkout was fast-forwarded onto origin/main at fb27aa0 (PL-20, DN-59 through DN-66) after faafc7d (work order 22, DN-80 through DN-85, migration 11 `session_loops`). Work order 19 stays underneath that. Both sides are kept. PL-20 kinds, links, guards, the planning team, roadmap and release reads, and `docs/archive/OVERNIGHT_REPORT_19.md` and `docs/archive/OVERNIGHT_REPORT_20.md` stay. DN-52, DN-79, DN-91, DN-92, DN-53 through DN-66, and DN-80 through DN-85 are unchanged. This order records DN-69 through DN-74. DN-75 through DN-78 are unused.

## Schema

No new migration. Schema version stays 11. Migrations 8, 9, 10, and 11 were not rewritten. Migration 10 stays `content_drift`. Migration 11 stays `session_loops`. Decision status is mapped when a row is read: `fields.status` of `proposed`, `accepted`, or `superseded` wins, and otherwise an `approved` or `done` record is `accepted` and every other record status is `proposed`. Planner rows that have none of `context`, `decision`, `consequences`, `status`, and `supersedes` still pass `schema_valid`. `cited` is not `cites`. See DN-69.

## PL-30 kinds

`vision`, `persona`, `design`, and `experience` are product kinds. `decision` gains `supersedes` and the states proposed, accepted, and superseded. An accepted decision is not edited in place. Approving a successor marks the old decision superseded in the same transaction as the new pointer. The failpoint `decision_supersede_mid` sits after that pointer write and before the old-row write. A crash there leaves the old decision approved, the new approval pending, and no current pointer on the new decision. An epic citation resolves and is not marked superseded.

## PL-31 workflow

The example workflow is `examples/hboard/workflows/product-change.yaml`. It applies to `product`, which matches vision, persona, design, experience, and decision only when `start_run` is given that workflow name. Filing a record with no workflow name still uses an exact kind match. Design and experience drafts are rewritten from `strategist.draft` to `designer.draft` at start. The pinned snapshot still says `strategist.draft`.

Roles are strategist, designer, and critic, on the `design` team, which is the only example team that lists `product-change`. The critic's `independent_of` is the single role `strategist`. Verification compares the critic's model family with the session that submitted the step, so a designer draft is covered. The owner path stores submitter `owner`. That name has no session, so the family check is skipped, and a named submitter with no session does not fall back to the lease owner. See DN-70 and DN-71.

Guards on the draft step are `schema_valid`, `references_resolve`, `tokens_valid`, `contrast_ok`, and `no_orphan_tokens`. A failing guard returns `schema_invalid`, `reference_missing`, `tokens_invalid`, `contrast_failed`, or `orphan_token`. Those codes do not use `guard_failed`, so the run is not held. Contrast is WCAG relative luminance in `hboard-core`, with no new dependency. `#767676` on `#ffffff` passes 4.5. `#777777` fails. The default minimum is 4.5. `large` or `ui` uses 3.0. A dark set that misses a light role fails `tokens_valid`. `{token:path}` that does not exist fails `no_orphan_tokens`.

A builder cannot write a product kind. The owner route answers 403 `wrong_credential`. The MCP tool `propose_document` answers `kind_not_writable`. The tool is granted only when the role has tool `write` and a product kind in `writes`.

## PL-33 read API

Owner routes, appended in `app/docs/UI_API_REQUESTS.md`:

- `GET /v1/documents?project=&kind=`
- `GET /v1/documents/{id}`
- `GET /v1/documents/{id}/revisions`
- `POST /v1/documents`

GET returns the engine JSON. POST wraps `{ok:true, result}` and takes `Idempotency-Key`. Status is `superseded`, else `drifted` when the published digest differs from the pointer, else `pending` when there is no pointer or the run is running or held, else `current`. While a later edit is pending, GET still returns the approved body. This `drifted` status is the mirror comparison in DN-74. It is not the `content_drift` row from DN-55. `POST /v1/documents/{id}/drift` from work order 19 is unchanged.

## PL-34 export

`hboard tokens export --project <name> --format json|css|dtcg [--revision <id>]` reads the approved design mirror only. It is not `hboard token`. JSON is the HBoard object, keys sorted, whole numbers without a trailing `.0`. CSS puts light colors and the shared scales on `:root`, and repeats dark colors under `@media (prefers-color-scheme: dark)` on `:root` and under `[data-theme="dark"]`. `dtcg` follows Design Tokens Format Module 2025.10, published at https://www.designtokens.org/TR/2025.10/format/. The title is "Design Tokens Format Module 2025.10". The status is Final Community Group Report, 28 October 2025, from the Design Tokens Community Group. The status section also calls it a Candidate Recommendation that is stable and intended for implementation. It is not a W3C Standard and it is not on the W3C Standards Track. The draft at https://www.designtokens.org/TR/drafts/format/ says not to implement it. The media type is `application/design-tokens+json`. The export does not emit aliases, `$extends`, `$root`, or composite shadows. Several approved designs require a revision id. Unknown format is `bad_format`. The schema is `docs/DESIGN_TOKENS.md`. See DN-72.

## Real daemon

A throwaway home and project, port 0, examples copied to the project `.hboard`. The binary is the one built for the gate below. The process was killed by its own pid when the transcript finished. No other daemon was signaled.

```text
$ hboard daemon --check
project default: directory /tmp/hboard-wo21-proj-S6WShm; roles builder, challenger, critic, designer, planner, releaser, reviewer, roadmapper, strategist
ok
```

`token create --direct` printed one designer token and one critic token, each with `project: default`. The daemon listened on 127.0.0.1:57904.

Designer `claude-sonnet-4` joined the `design` team. `propose_document` kind `design` returned `default#rec-aa9a02c289b3c644`, workflow `product-change`, run `run-7ccd264ce8e60811`, step `step-2eee038e15028a1a`. Claim and submit moved that step to `verifying`. Critic `gpt-5` claimed the same step and `verify` accepted it (`verd-1166bd2669417c98`). `GET /v1/needs-you` listed approval `appr-949cfdeb9a5ac414`. `POST /v1/approvals/appr-949cfdeb9a5ac414/decide` with the shown `summary_hash` returned `ok: true`, state `approved`, step state `accepted`. `GET /v1/documents?kind=design` and `GET /v1/documents/default%23rec-aa9a02c289b3c644` returned status `current`, revision `rev-70133586ccfb506f`, digest `40d6b9f5fb461aeaf0be1cc8362dd2ff1c727c3283bf9413148a70949270e9b6`, and the body `Light and dark colors for the board.`

```text
$ hboard tokens export --project default --format json
{"color":{"dark":{"accent":"#93c5fd","background":"#111111","danger":"#fca5a5","surface":"#1c1c1f","text":"#f5f5f5"},"light":{"accent":"#1d4ed8","background":"#ffffff","danger":"#b91c1c","surface":"#f4f4f5","text":"#111111"}},"contrast":[{"background":"background","foreground":"text","minimum":4.5},{"background":"surface","foreground":"accent","minimum":3,"ui":true}],"elevation":{"flat":0,"raised":2},"motion":{"fast":120},"radius":{"sm":4},"space":{"md":8,"sm":4},"type":{"family":"Source Sans 3","scale":{"body":16,"title":24}}}
$ hboard tokens export --project default --format css
:root {
  --color-accent: #1d4ed8;
  --color-background: #ffffff;
  --color-danger: #b91c1c;
  --color-surface: #f4f4f5;
  --color-text: #111111;
  --type-body: 16px;
  --type-title: 24px;
  --font-family: "Source Sans 3";
  --space-md: 8px;
  --space-sm: 4px;
  --radius-sm: 4px;
  --elevation-flat: 0;
  --elevation-raised: 2;
  --motion-fast: 120ms;
}
@media (prefers-color-scheme: dark) {
  :root {
    --color-accent: #93c5fd;
    --color-background: #111111;
    --color-danger: #fca5a5;
    --color-surface: #1c1c1f;
    --color-text: #f5f5f5;
  }
}
[data-theme="dark"] {
  --color-accent: #93c5fd;
  --color-background: #111111;
  --color-danger: #fca5a5;
  --color-surface: #1c1c1f;
  --color-text: #f5f5f5;
}
$ hboard tokens export --project default --format dtcg --revision rev-70133586ccfb506f
```

The dtcg command exited 0 and wrote one JSON document. Color tokens use `$type` `color`, `colorSpace` `srgb`, components divided by 255, and lowercase hex. Type scale, space, and radius use dimension in px. `type.family` is `fontFamily`. Elevation is `number`. Motion is duration in ms.

## Left for WO-D2

Canon selection is still deterministic code that has not been written: linked documents, always-on vision extracts, named personas, accepted decisions that cite the same epic or tag, a budget with a recorded truncation, extracts frozen with the bar, `GET /v1/canon/preview`, builder and reviewer read-only access, and inherited documents copied as snapshots. A drifted or unapproved revision must stay out of that selection. The preview page that renders swatches from a pending revision is a UI order.

## Verification

`bash scripts/verify.sh` on this tree, unmodified:

```text
== build + cargo test --workspace
   tests: 476 passed, 0 failed
== H1 failpoint pass: cargo test -p hboard --features failpoints
   failpoint pass: 409 passed, 0 failed
== cargo fmt --check
== cargo clippy --workspace --all-targets -- -D warnings
== cargo clippy -p hboard --all-targets --features failpoints -- -D warnings
== dependency rules
== daemon --check on the shipped example configuration
== probe-shim.sh against a throwaway daemon (temp HOME, port 0)
== no leftover hboard daemon from this run
== no leftover s2_up binary copies
VERIFY OK 885 tests (default 476 + failpoint 409)
```
