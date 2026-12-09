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

## Remove

`hboard domain remove NAME` deletes that domain's catalogue entry.
It does not delete roles, skills, or workflows. It lists the ones no remaining
activated domain uses. It refuses while an open record belongs to the domain,
and prints up to 20 record ids. The open-record read happens inside that edit,
after the catalogue is updated in memory and before `domains.yaml` is written.

## Known limits

Config writes (`domains.yaml`, `roles.yaml`, `teams.yaml`, workflows, skills,
and a rollback that restores a regular file) create a temporary file in the
same directory, sync it, and rename it onto the target. The last path
component is opened with `O_NOFOLLOW`. An existing symlink at the target is
refused and is not followed.

Replacing the target is not `openat` over every parent directory. A symlink
swap of a parent directory, after the directory has been opened by name, is
still a race. That limit is accepted for 0.3.0.
