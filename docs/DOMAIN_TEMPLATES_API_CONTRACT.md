# Domain template API

These routes expose the embedded domain-template catalogue. The template module is the only writer of a project's config directory. Preview does not write. Activate answers `restart_required: true` and `restart_command: "hboard restart"`. Deactivate answers `restart_required: true` and does not include `restart_command`. A running daemon keeps the configuration it loaded.

Reading the catalogue accepts any owner session. Preview, activate, and deactivate accept only the local owner file secret from loopback, with the same refusals as `PATCH /v1/settings/address`: `403 local_owner_required`, `403 source_not_allowed`, and `403 foreign_origin`. A role token receives `403 wrong_credential`.

`project` must name a hosted project. An unknown project is `404 unknown_project`. Paths in responses are relative to that project's repository. Errors carry a stable `error.code` and do not include file contents, secrets, or paths outside the project.

## List

`GET /v1/domain-templates?project=<id>` returns `200`:

```json
{"templates":[{"id":"code","title":"Code","summary":"Build and maintain the product.","icon":"code","activated":false,"roles":[{"id":"builder","description":"...","recommended":true,"installed":false}],"parameters":[{"name":"check","description":"...","required":true,"suggested":"cargo test"}],"workflows":[{"id":"coding-task","playable_with":["builder","reviewer"]}]}]}
```

`suggested` comes from files directly inside the project's `repo_path`: `Cargo.toml` yields `cargo test`, `package.json` yields `npm test`, `pyproject.toml` yields `pytest`, and `go.mod` yields `go test ./...`.

## Preview

`POST /v1/domain-templates/{id}/preview?project=<id>` with `{ "roles": ["builder"] | "all" | "none", "params": {} }` returns `200`:

```json
{"ok":true,"plan":{"writes":[{"path":".hboard/domains.yaml","action":"create","reason":"create"}],"roles_added":[],"roles_kept":[],"workflows_playable":[],"workflows_not_playable":[{"id":"coding-task","missing":["builder"]}],"conflicts":[{"kind":"role","name":"builder","path":".hboard/roles.yaml"}],"default_domain_becomes":null}}
```

`action` is `create`, `merge`, or `keep`. The project tree is unchanged.

A new domain lists a playable workflow in `workflows_playable` when its file is already on the board and that file's `name` is the workflow id. The file is kept. It is not listed in `workflows_not_playable` with an empty `missing` array. A file that defines another name is not adopted, and an existing domain workflow list is left unchanged when the file is already present. `GET /v1/domain-templates` does not return `workflows_not_playable`. Each not-playable entry is `{ "id", "missing" }`. `missing` names roles that are absent. An optional `reason` of `independence_same_family` or `independence_unassigned` names a family-independence cause and does not replace `id` or `missing`. This API does not emit `reason`: family independence is judged when a session claims a step, not when a template is previewed.

## Activate

`POST /v1/domain-templates/{id}/activate?project=<id>` uses the same body and requires `Idempotency-Key` of 1 to 128 bytes. Preview does not store a key. A stored activate or deactivate result is replayed only for the same key, the same route, the same template, the same project, and the same body. Any other reuse is `409 idempotency_conflict` and writes nothing. That includes activate then deactivate, two templates, two projects, and two `roles` values. A `422` does not store the key, so the same key can still carry a corrected body. A missing, blank, or longer-than-128-byte key returns `400 bad_idempotency_key`. A key of 128 bytes is accepted.

Success is `200`:

```json
{"ok":true,"restart_required":true,"restart_command":"hboard restart","result":{"writes":[],"roles_added":[],"roles_kept":[],"workflows_playable":[],"workflows_not_playable":[],"conflicts":[],"default_domain_becomes":null,"written":[]}}
```

`result` has the preview plan plus `written`. A failed activation leaves the config directory unchanged, including when `.hboard/roles.yaml` is a symlink and when `config_dir` is relative to the repository.

## Deactivate

`POST /v1/domain-templates/{id}/deactivate?project=<id>` uses the same local-owner gate and idempotency key. `project` is required on every route. The body may be empty. Success is `200` and does not include `restart_command`:

```json
{"ok":true,"restart_required":true,"removed":[],"kept":[{"path":".hboard/roles.yaml","reason":"unused, left on disk"}]}
```

Open records in that domain return `409 domain_in_use` with `open_records` (at most 20 ids) and `count`. Files still needed by another domain are not deleted.

## Stable errors

| Code | Status | When |
| --- | --- | --- |
| `unknown_project` | 404 | `project` is not hosted |
| `unknown_template` | 422 | template id is not in the catalogue |
| `unknown_role` | 422 | a named role is not in the template |
| `missing_parameter` | 422 | a required parameter was not sent |
| `no_playable_workflow` | 422 | the role set cannot play any workflow |
| `not_activated` | 404 | deactivate finds no such domain entry |
| `domain_in_use` | 409 | open records still belong to the domain |
| `bad_idempotency_key` | 400 | the key is missing, empty, or longer than 128 bytes |
| `idempotency_conflict` | 409 | the key was already used with a different body |
| `local_owner_required` | 403 | the caller is not the loopback file secret |
| `source_not_allowed` | 403 | the peer is not loopback or tailnet |
| `foreign_origin` | 403 | Origin or Host does not match the daemon |
| `wrong_credential` | 403 | a role token was sent |
