# Owner domain API

These GET routes use the usual owner credential and peer rules. An agent bearer
receives HTTP 403 `wrong_credential`. A missing owner credential receives HTTP
401 `no_ui_cookie`. Project-scoped routes accept `project=<name>` and use the
daemon's default project if it is omitted or does not select a hosted project.

## Domain catalog

`GET /v1/domains?project=<name>` returns `default_domain` and `domains`, in the
order the definitions appear in the project’s domains.yaml file. The repository ships [an example catalog](../examples/hboard/domains.yaml). Without that file the
catalog has one built-in `default` entry with live counts. A configured domain
with no members has zero for each count.

Each entry has `name`, `title`, `summary`, `icon`, `workflows`, `ready`,
`done`, `skills`, `grants`, `mcp`, `credentials` and five count fields.
Render `title`, `summary`, `ready` and `done` as text. The catalog validator
caps each at 400 characters and rejects control characters. `icon` names a glyph
from the validator's closed list. `skills` maps each configured role to a skill
directory. `grants` has the arrays `tools`, `reads` and `writes`. The catalog
always returns the three arrays. In project configuration, an omitted
`grants` leaves the role cap unfiltered, and omitted lists inside a declared
`grants` block are empty. The `reads` array is documentation only. `workflows`,
`mcp` and `credentials` are arrays of names. Credentials come from the validated
catalog name list, with no lookup into the environment or harness.

| Count | Definition |
| --- | --- |
| `items_total` | All member records of any kind |
| `items_open` | Members whose record status is outside `done`, `failed`, `withdrawn`, `approved`, `rejected`, `released`, `landed` and `superseded` |
| `waiting_approvals` | Pending approval rows attached through their steps, plus record-targeted hold rows. An item with both contributes twice. |
| `sessions_live` | Distinct sessions of current, unrevoked identities with a call newer than the inactivity cutoff and an unexpired step lease on a member record. An idle session without a lease contributes zero. One session can count in several domains. |
| `papercuts_open` | Open member records of kind `papercut`, using the same status rule as `items_open` |

SQLite groups these counts by membership in one statement. Counts across
domains can overlap.

## Filtered reads

Add one optional `domain=<name>` to any of these routes. The name is
case-sensitive. A record matches if any membership equals that name. A known
domain with no applicable records returns the usual empty arrays. Choosing
a domain does not change board permissions or workflow transitions.

Session reads remain role-based. An explicit claim returns `domain_not_held`
when the session does not hold every item domain. Automatic claims and peek
skip those steps.
An explicit claim also returns `domain_grant_denied` if the applicable
submit or verify grant check fails. Automatic claims and peek skip such steps
without counting them as held back. Submit and verify recheck the same grants.
Workflow `file` entries inherit the full source domain set and test the child
kind against the union of those grants. Evidence item `domains`, if present,
must match the inherited set; `invalid_domains` leaves the step and children
unchanged.

| GET route | Other parameters | Response |
| --- | --- | --- |
| `/v1/board` | `project`, `limit`, `after` | `records` array with the existing card fields and `domains` |
| `/v1/needs-you` | `project` | `approvals`, `needs_check`, `holds`, `waiting_spec_rows`, `drift`, `questions`, `stuck_sessions` |
| `/v1/needs-you/all` | None | `projects` and `totals`, as in the [aggregate inbox contract](NEEDS_YOU_ALL_UI_CONTRACT.md) |
| `/v1/roadmap` | `project`, `limit`, `after` | `now`, `next` and `later` phase arrays with nested `epics` |
| `/v1/documents` | `project`, `kind` | `documents` array of `digest`, `id`, `kind`, `revision_id`, `status`, `title` and `domains`. Includes product decisions. |
| `/v1/releases` | `project`, `limit`, `after` | `releases` array with the existing release fields and matching task and epic references in `content` |
| `/v1/owner/questions` | `project` | `ok` and `questions` with the same passed-question entries as Needs you |

`domains` lists all memberships for a returned record, in lexical order.
The new field is last in documents, roadmap phases and epics, and embedded
inbox records. The synthetic orphan-epic group has no memberships of its own.
Board cards and full waiting spec rows already carried the field.

Inbox sections match the associated record. Team holds and other entries
without an associated member record are excluded. The all-project route
validates a domain across hosted projects. Healthy projects without that
definition keep an empty slot. Unavailable projects keep a `store_error`
slot. Totals sum the returned arrays in healthy slots. In the roadmap and
releases, progress and content lists use the matching records. Unpaged
roadmaps group epics without a matching parent phase under the synthetic
Later group. Roadmap completion and release checklist state retain their
existing business rules.

`limit` is a positive integer. Supplying `limit` or `after` includes
`next_after` in the response. A null cursor means there is no next page.
Reuse a cursor with the same route, project and domain. Domain membership
is selected in SQL before paging.

HTTP 400 `invalid_domain_filter` means the request repeated `domain` or sent
a comma list. HTTP 404 `unknown_domain` means no definition was found and its
`error.rule` reads “Unknown domain. Edit .hboard/domains.yaml to define it.”
Both errors have `ok: false` and an `error` object with `code` and `rule`.
Pagination continues to use `bad_limit`, `bad_cursor` and
`wrong_project_cursor`.

## Examples from the daemon test

Catalog response excerpt with the first domain retained.

```json
{
  "default_domain": "code",
  "domains": [
    {
      "credentials": [
        "BUILD_CREDENTIAL_NAME"
      ],
      "done": "Tests pass and the validator can reproduce the evidence.",
      "grants": {
        "reads": [
          "spec_row",
          "task",
          "decision"
        ],
        "tools": [
          "read",
          "write",
          "shell",
          "test"
        ],
        "writes": [
          "task",
          "spec_row"
        ]
      },
      "icon": "code",
      "items_open": 6,
      "items_total": 6,
      "mcp": [
        "hboard"
      ],
      "name": "code",
      "papercuts_open": 0,
      "ready": "The spec and acceptance criteria are approved.",
      "sessions_live": 0,
      "skills": {
        "executor": "build",
        "manager": "plan",
        "validator": "verify"
      },
      "summary": "Build and maintain the product.",
      "title": "<script>alert(1)</script>",
      "waiting_approvals": 2,
      "workflows": [
        "coding-task",
        "spec-change"
      ]
    }
  ]
}
```

Complete response for `GET /v1/needs-you?project=catalog&domain=growth` in
the same run.

```json
{
  "approvals": [],
  "needs_check": [],
  "holds": [],
  "waiting_spec_rows": [],
  "drift": [],
  "questions": [],
  "stuck_sessions": []
}
```

`GET /v1/board` with `domain=code` (excerpt).

```json
{"records":[{"created_at":"2026-12-05T15:54:13Z","fields_json":"{\"cited\":[],\"criterion\":\"[test] domain smoke\",\"title\":\"Both\"}","frozen_digest":null,"hold_json":null,"id":"catalog#rec-dbb1e708f89c14a6","kind":"task","links_json":"[\"catalog#fixtures\"]","project":"catalog","run_id":"run-f01e9a1787d93d80","status":"open","team":"implementation","updated_at":"2026-12-05T15:54:13Z","version":1,"workflow":"coding-task","domains":["code","product"]}]}
```

`GET /v1/needs-you/all` with `domain=code` (excerpt). The full response
includes an empty `plain` project slot and two holds in `catalog`:
`Code only` and `Both`. The excerpt shows only the `Both` hold; `totals`
still describes the full filtered response.

```json
{"projects":[{"approvals":[],"drift":[],"holds":[{"project":"catalog","reason":"Owner review","record":{"id":"catalog#rec-dbb1e708f89c14a6","kind":"task","status":"open","title":"Both","workflow":"coding-task","domains":["code","product"]},"since":"2026-12-05T15:54:13Z","target":"catalog#rec-dbb1e708f89c14a6","who":"person"}],"needs_check":[],"project":"catalog","questions":[{"asked_by_session":"fixture-session","created_at":"2026-12-05T15:54:13Z","id":"question-both","kind":"question","project":"catalog","question":"Can this ship?","record":{"id":"catalog#rec-dbb1e708f89c14a6","kind":"task","status":"open","title":"Both","workflow":"coding-task","domains":["code","product"]},"record_id":"catalog#rec-dbb1e708f89c14a6","state":"passed","step_id":"fixture-step"}],"stuck_sessions":[],"waiting_spec_rows":[]}],"totals":{"approvals":0,"drift":0,"holds":2,"needs_check":0,"questions":1,"stuck_sessions":0,"waiting_spec_rows":0}}
```

`GET /v1/roadmap` with `domain=code`.

```json
{"later":[{"epics":[{"blockers":[],"done":false,"goal":"epic","id":"catalog#epic","progress":{"done":0,"total":0},"status":"open","domains":["code","product"]}],"goal":"","horizon":"later","id":null,"order":0}],"next":[],"now":[{"epics":[],"goal":"roadmap_phase","horizon":"now","id":"catalog#roadmap_phase","order":0,"domains":["code","product"]}]}
```

`GET /v1/documents` with `domain=code`.

```json
{"documents":[{"digest":null,"id":"catalog#decision","kind":"decision","revision_id":null,"status":"pending","title":"decision","domains":["code","product"]}]}
```

`GET /v1/releases` with `domain=code`.

```json
{"releases":[{"checklist":{"done":0,"total":0},"content":{"epics":[],"tasks":[]},"id":"catalog#release","notes_ref":"","state":"","target_date":"","version":""}]}
```

`GET /v1/owner/questions` with `domain=code`.

```json
{"ok":true,"questions":[{"asked_by_session":"fixture-session","created_at":"2026-12-05T15:54:13Z","id":"question-both","kind":"question","project":"catalog","question":"Can this ship?","record":{"id":"catalog#rec-dbb1e708f89c14a6","kind":"task","status":"open","title":"Both","workflow":"coding-task","domains":["code","product"]},"record_id":"catalog#rec-dbb1e708f89c14a6","state":"passed","step_id":"fixture-step"}]}
```

`GET /v1/domains/usage?project=<project>&domain=<name>` returns the selected
`domain` and `days`, keyed by UTC date for today and the previous 29 days.
Omitting `domain` selects the project's default. Each day has `runs` and a
`roles` map containing `calls`, `tokens_input`, and `tokens_output` for roles
with session telemetry. This is a read-only endpoint.

Calls count on the UTC day when made. Token counters are differences between
cumulative harness reports, counted on the UTC report day; a downward
correction can yield a negative daily change. Migration 20 places older
session totals on their UTC join date because their daily split is unknown.
Runs are grouped by their creation date and follow their item's stored domains. Each member
of a multi-domain set gets full credit, so summing across domains can
double-count. An empty stored session domain set counts under the project
default. No session or record identifiers are returned.

The local CLI exposes the same projection as
`hboard usage [--domain <name>] [--project <name>] [--url <url>]`.

## Validator metrics (PL-109)

`GET /v1/domains/validator-metrics?project=<project>&domain=<name>` and
`hboard validator-metrics [--domain <name>] [--project <name>] [--url <url>]`
return `domain`, `totals`, and 30 daily entries (`date`, `metrics`) for today
and the previous 29 UTC dates, oldest first. Both use the owner UI cookie.
Omit `domain` for the project default; an unknown domain returns 404
`unknown_domain`, and repeated or comma-separated domains return 400
`invalid_domain_filter`. An item contributes fully to each of its stored
domains; an item with no stored domains contributes to the project default.

Each metrics object contains `counts` and `reversal_rate`. The counts are
`verdicts`, `accepted`, `rejected`, `blocked`, `first_pass_acceptances`,
`productive_catches`, `reversals`, and `accepted_then_owner_rejected`.
Only recorded `verify` decisions are verdicts. First-pass acceptance means
the step had no prior rejection. An owner decline in a recorded approval or
gate decision counts once if a verification acceptance preceded it on the
same item; the decline date is used. There is no agent ranking or identity
in the response.

On a later acceptance of the same step, each pending rejection is a
reversal only if the submitted commit and evidence digest are known and
never changed in between. Any observed change makes it a productive catch,
even if a subsequent submission restores the original values. Both
classifications are credited on the UTC rejection date. The reversal rate
is reversals divided by all rejections in that domain and period, or zero
when there are no rejections.

New submissions persist a SHA-256 fingerprint of the stored, sanitized
evidence in the existing event history. Older submission events contain
the commit but not the evidence fingerprint: changed commits can establish
a catch, but equal commits cannot establish a reversal. Missing fingerprints
are not reconstructed from mutable step payloads. There is no schema
migration. No raw evidence, fingerprints, commit IDs, or credentials are
returned by this endpoint. Metrics do not drive workflow or permissions.

## Goals and memory (PL-102)

Use `POST /v1/documents` or the existing `propose_document` tool with
`kind: goal` or `kind: memory`, a body, a string `fields.title`, and
optional `domains` on new documents. The project default applies when
domains are omitted. Revisions retain their memberships. Agent proposals
and submissions require the role and domain write grants. Sessions missing
a record domain receive `domain_not_held` on explicit reads and are
filtered out of list results. Existing kinds retain their read behavior.

Memory document and MCP reads serve approved revisions only. An initial
draft is absent from board, document and MCP lists. The approval inbox
shows workflow metadata. Pending updates leave the last approved content
visible. Approval summaries omit memory content.

Task claims and subsequent validation receive the same frozen memory
extracts through canon. Eligible memory belongs to the project and has
all its domains on the task or epic. Sections use the existing deterministic
canon budget. Owner previews use the same selector. Builder-token previews
omit memory because they have no session domain scope.

## File runner

`hboard enroll runner --machine <name> --project <project> --domain <name>`
crée un jeton de lecture pour un projet, sans configurer de harness. Révoquer
avec `hboard token revoke --role runner --machine <name>`.

`GET /v1/runner/queue` requiert `project`, `role` et `team`. `domains`
est une liste séparée par des virgules : la session hypothétique ne tient
que ces domaines, et le jeton doit tous les autoriser. `harness` et
`model_family` suivent les valeurs omises de join ; la famille doit être
fournie si join ne peut pas la déduire. Sans bail détenu, le nom du harness
ne change pas le plafond, qui est évalué sur les baux de la session.

La réponse de succès contient uniquement `count` et `version`. Repasser la
version comme `since` avec `wait` en secondes (maximum 60) permet d'attendre
un changement ou le délai. Une demande concurrente au-delà de 32 attentes
reçoit `runner_wait_limit`. Un jeton révoqué reçoit `bad_token`.

## Où une note memory peut apparaître

Une ligne par méthode HTTP explicite et par outil MCP, y compris les outils expérimentaux. HEAD implicite reprend la politique de GET, sans corps. Le test `pl102b_inventory` compare les inscriptions du routeur et le registre MCP à ce tableau. « Inventaire » signale une décision fondée sur le type de réponse, sans fixture de non-divulgation dédiée.

La seule lecture propriétaire d’un brouillon de mémoire est la prévisualisation explicite par identifiant d’approbation. Elle ne sert que la révision capturée pour cette approbation encore en attente, sans historique ni autres brouillons. L’inbox contient les références et le résumé expurgé. Retirer un record ne révoque pas une révision déjà publiée.

Il n’y a pas de route HTTP de recherche ou d’export, ni d’outil MCP
`canon`/`get_canon`. Le canon passe par la prévisualisation HTTP et par les
réponses d’outils sur les records de travail. `doctor` vérifie les instantanés
et l’état du daemon, mais ne restitue pas de corps de note.

| Chemin | Sert du contenu de record ? | Test |
| --- | --- | --- |
| `CLI hboard doctor` | Non — diagnostic | Inventaire |
| `CLI hboard export` | Oui — corpus et preuves exportés | PL-102b (`pl96_domains`, processus CLI et fichiers) |
| `CLI hboard export evals` | Oui — exemples d’évaluation | PL-102 (fonction, pas CLI) |
| `HTTP GET /` | Non — configuration, authentification ou statique | Inventaire |
| `HTTP GET /app` | Non — configuration, authentification ou statique | Inventaire |
| `HTTP GET /app/` | Non — configuration, authentification ou statique | Inventaire |
| `HTTP GET /app/{*path}` | Non — configuration, authentification ou statique | Inventaire |
| `HTTP GET /login` | Non — configuration, authentification ou statique | Inventaire |
| `HTTP GET /pair` | Non — configuration, authentification ou statique | Inventaire |
| `HTTP GET /v1/about` | Non — configuration, authentification ou statique | Inventaire |
| `HTTP GET /v1/agents` | Non — métadonnées ou agrégats | Inventaire |
| `HTTP GET /v1/agents/all` | Non — métadonnées ou agrégats | Inventaire |
| `HTTP GET /v1/approvals/{id}/memory` | Oui — brouillon de l’approbation ouverte uniquement | PL-102b (`pl96_domains`) |
| `HTTP GET /v1/board` | Oui — projection, canon ou événements | PL-102 (partiel) |
| `HTTP GET /v1/canon/preview` | Oui — projection, canon ou événements | PL-102 (partiel) |
| `HTTP GET /v1/documents` | Oui — projection, canon ou événements | PL-102 (partiel) |
| `HTTP GET /v1/documents/{id}` | Oui — projection, canon ou événements | PL-102 (partiel) |
| `HTTP GET /v1/documents/{id}/revisions` | Oui — projection, canon ou événements | PL-102 (partiel) |
| `HTTP GET /v1/domains` | Non — configuration, authentification ou statique | Inventaire |
| `HTTP GET /v1/domains/usage` | Non — métadonnées ou agrégats | Inventaire |
| `HTTP GET /v1/domains/validator-metrics` | Non — métadonnées ou agrégats | Inventaire |
| `HTTP GET /v1/events` | Oui — événements sans empreintes de soumission ou de gel mémoire | PL-102b (`pl96_domains`) |
| `HTTP GET /v1/needs-you` | Oui — projection, canon ou événements | PL-102 (partiel) |
| `HTTP GET /v1/needs-you/all` | Oui — inbox agrégée, résumés expurgés | PL-102b (`pl96_domains`) |
| `HTTP GET /v1/owner/devices` | Non — configuration, authentification ou statique | Inventaire |
| `HTTP GET /v1/owner/questions` | Oui — questions remontées au propriétaire | PL-102b (`pl96_domains`, réponse de collection) |
| `HTTP GET /v1/owner/tokens` | Non — configuration, authentification ou statique | Inventaire |
| `HTTP GET /v1/records/{id}` | Oui — projection, canon ou événements | PL-102 (partiel) |
| `HTTP GET /v1/releases` | Oui — releases uniquement | PL-102b (`pl96_domains`) |
| `HTTP GET /v1/releases/{id}` | Oui — exige un record de type release | PL-102b : 404 pour un identifiant mémoire |
| `HTTP GET /v1/roadmap` | Oui — contenu de planification | PL-102b (`pl96_domains`) |
| `HTTP GET /v1/roles/{name}` | Non — configuration, authentification ou statique | Inventaire |
| `HTTP GET /v1/settings` | Non — configuration, authentification ou statique | Inventaire |
| `HTTP GET /v1/status` | Non — métadonnées ou agrégats | Inventaire |
| `HTTP PATCH /v1/roles/{name}` | Non — configuration, authentification ou statique | Inventaire |
| `HTTP PATCH /v1/settings` | Non — configuration, authentification ou statique | Inventaire |
| `HTTP POST /login` | Non — configuration, authentification ou statique | Inventaire |
| `HTTP POST /logout` | Non — configuration, authentification ou statique | Inventaire |
| `HTTP POST /pair` | Non — configuration, authentification ou statique | Inventaire |
| `HTTP POST /v1/approvals/{id}/decide` | Non — identifiant et états de décision | PL-102b (`pl96_domains`) |
| `HTTP POST /v1/call/{tool}` | Selon l’outil (voir lignes MCP) | Selon l’outil |
| `HTTP POST /v1/documents` | Oui — projection, canon ou événements | PL-102 (partiel) |
| `HTTP POST /v1/documents/{id}/drift` | Non — identifiant et choix de résolution | Inventaire |
| `HTTP POST /v1/holds/{target}/release` | Non — transition de workflow | Inventaire |
| `HTTP POST /v1/holds/{target}/reopen` | Non — transition de workflow | Inventaire |
| `HTTP POST /v1/holds/{target}/withdraw` | Non — transition de workflow | PL-102b (`pl96_domains`) |
| `HTTP POST /v1/loop/commit` | Non — accusé de réception | Inventaire |
| `HTTP POST /v1/loop/policy` | Non — paramètres de la boucle | Inventaire |
| `HTTP GET /v1/runner/queue` | Non — décompte et version opaques, sans contenu | Jeton runner |
| `HTTP POST /v1/loop/snapshot` | Oui — baux et titres | PL-102b : titre mémoire masqué |
| `HTTP POST /v1/owner/devices/{id}/revoke` | Non — configuration, authentification ou statique | Inventaire |
| `HTTP POST /v1/owner/pair-codes` | Non — configuration, authentification ou statique | Inventaire |
| `HTTP POST /v1/owner/questions/answer` | Non pour le record — réponse saisie par le propriétaire | `n3_questions` (flux questions) |
| `HTTP POST /v1/owner/tokens` | Non — configuration, authentification ou statique | Inventaire |
| `HTTP POST /v1/owner/tokens/revoke` | Non — configuration, authentification ou statique | Inventaire |
| `HTTP POST /v1/owner/tokens/rotate` | Non — configuration, authentification ou statique | Inventaire |
| `HTTP POST /v1/records` | Non — accusé de création | Inventaire |
| `HTTP POST /v1/records/{id}/proposals` | Non — accusé de proposition | Inventaire |
| `MCP add_fact` | Non — session, bail ou accusé de réception | Inventaire |
| `MCP answer_question` | Non pour le record — réponse saisie par le coordinateur | `n3_questions` (flux questions) |
| `MCP ask` | Non — identifiants et état de la question | Inventaire |
| `MCP claim_next` | Oui — étape et canon figé | PL-102b : validation mémoire et canon de tâche |
| `MCP heartbeat` | Non — session, bail ou accusé de réception | Inventaire |
| `MCP join` | Non — session, bail ou accusé de réception | Inventaire |
| `MCP landing_acquire` | Non — bail de landing, référence de branche | Inventaire |
| `MCP landing_record` | Non — accusé de landing, identifiants et commit | Inventaire |
| `MCP list_items` | Oui — enregistrements | PL-102b : états et rôles |
| `MCP pass_up` | Non — identifiants et état de la question | Inventaire |
| `MCP peek_work` | Oui — baux et titres | PL-102b : titre mémoire masqué |
| `MCP propose_document` | Non — accusé de proposition | Inventaire |
| `MCP read_item` | Oui — enregistrements | PL-102b : états et rôles |
| `MCP record_learning` | Non — session, bail ou accusé de réception | Inventaire |
| `MCP report_papercut` | Non — session, bail ou accusé de réception | Inventaire |
| `MCP request_approval` | Non — identifiants et état de l’approbation | Inventaire |
| `MCP submit` | Non — accusé de soumission ; empreinte interne expurgée des lectures d’événements | PL-102b : événement et export |
| `MCP verify` | Non — accusé de validation | PL-102b (`pl96_domains`) |
| `MCP wait_for_work` | Non — compteurs et délai | Inventaire |
