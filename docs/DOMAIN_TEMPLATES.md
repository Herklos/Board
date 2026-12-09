# Domain templates

A domain is a template a project may activate. None is mandatory. Activation
writes only that project's `.hboard/` directory. One project can activate a
single domain, several, or none. Another project does not see those files.

The catalogue is embedded in the `hboard` binary under `templates/<name>/`.

## Format

`templates/<name>/template.yaml` names the domain, the domain-catalogue entry,
the team entries, the roles (each with `description` and `recommended`), and
the parameters asked at activation.

`templates/<name>/roles/<role>.yaml` is one role body. `{{parameter}}` is
replaced in role, workflow, and skill files at activation. A missing value is
an error. An empty value is an error. Values are written as YAML strings, so
quotes in a command stay in the scalar.

`templates/<name>/skills/<skill>/SKILL.md` and
`templates/<name>/workflows/*.yaml` are copied as they are.

The shipped templates are `code`, `product`, `growth`, `security`, and `ops`.
Their prompts and skill text match `examples/hboard/`.

## Write a template

1. Add `templates/<name>/template.yaml` with `name`, `domain`, `teams`,
   `roles`, and any `parameters`.
2. Add a role file for every role the template names.
3. Add each workflow file the domain lists, and each skill directory.
4. Keep role names, workflow names, and skill names stable: activation never
   overwrites a file that already exists.

`check` is the parameter the code and security templates substitute into
`builder` and `reviewer`. When the project has `Cargo.toml`, the proposed
value is `cargo test`. `package.json` proposes `npm test`, `pyproject.toml`
proposes `pytest`, and `go.mod` proposes `go test ./...`.

## Activation

```sh
hboard init
hboard init --domain code
hboard domain list
hboard domain add code --all-roles --param check="cargo test"
hboard domain add code --roles planner,reviewer
hboard domain add code --no-roles
hboard domain remove code
```

Without `--roles`, `--all-roles`, or `--no-roles`, an interactive terminal
prints each role and waits. A non-interactive run must pass one of those
options.

A role set that makes no workflow playable is refused. A missing step role,
or a role whose `independent_of` target is absent (a builder without a
reviewer, or a reviewer without a builder), makes that workflow unplayable.
A set that plays some workflows is accepted: only those workflows are added,
and the others are reported.

Files are written together. If `hboard validate` would fail, every file and
directory created by that activation is removed.

A role, skill, workflow, team, or domain that already exists is left unchanged
and reported by name and path. When the project has no `default_domain`, the
first activated domain becomes the default. Otherwise the default stays.

The command ends with `restart required: hboard restart`.

## Code domain content

The code-domain skills `plan`, `build`, and `verify` are the longer prompts under `templates/code/skills/`. They are not the short text in `examples/hboard/skills/`. Product, growth, security, and ops still match `examples/hboard/`.

Owner recipes for keeping a role running without a person live in `docs/ROLE_OPERATION.md`. The code skills do not repeat them. The project README was left unchanged; it still points at `.hboard/skills/plan`, `.hboard/skills/build`, and `.hboard/skills/verify`, which activation copies from this template.

## Remove

`hboard domain remove NAME` deletes that domain's catalogue entry.
It does not delete roles, skills, or workflows. It lists the ones no remaining
activated domain uses. It refuses while an open record belongs to the domain,
and prints up to 20 record ids. The open-record read runs after the replacement
is rendered and synced, and immediately before the rename that commits
the domains file. A record that opens in that remaining instant can still be missed.

## Known limits

Only the last path component is hardened: it is opened with `O_NOFOLLOW`, the
bytes are written to a temporary file in the same directory, and that file is
renamed onto the target. A symlink that is already the last component is refused.

A parent directory that is already a symlink is refused. A parent that becomes
a symlink after that check, and a symlink that appears at the target between
the final check and the rename, are not handled. This is not `openat` on the
parents. Rollback is not a defense against those races.

Inside the project, every component from the project directory through the
board is checked for a symlink and refused. A relative board path is resolved
against that project root. A board configured outside the project is trusted
up to its deepest existing ancestor: a link at the board itself, or a link
below that ancestor, is refused. A swap after that check stays in this known
limit. A new file is created with mode `0666` so the kernel applies the
process umask; a replaced file keeps its previous mode, set with `fchmod`
before the file is synced and renamed. A crash during the edit can leave the
files already renamed; catalog files are written after the workflows they
name. There is no on-disk journal. Removing the implicit `default` project,
when no projects are configured, reports how many open records remain and not
their ids. An explicit project reports at most 20 ids. The open-record read
runs under the board lock, after the temporary file is synced and before the
rename. A record that is committed in the few milliseconds between that read
and the rename can still be removed with its domain. That window is accepted
for a local owner. A SQL prepare failure inside the database helper is still
returned as an empty list by that helper; the writer treats a returned error
as a failed removal.
