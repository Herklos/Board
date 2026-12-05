# PL-99 overnight report

Base `03b34690055ae2212fce34a9681ec642b25f4c1c` from `origin/main`.

Migration 19 adds per-token authority and per-session domain memberships.
Legacy tokens receive the validated project's default once, in the same
startup transaction as DN-117. PL-98 will enforce the recorded session
scope on claims and apply effective item permissions.

## Gate

| Check | Result |
| --- | --- |
| `cargo fmt --all -- --check` | Passed |
| `cargo clippy --workspace --all-targets -- -D warnings` | Passed |
| `cargo clippy -p hboard --all-targets --features failpoints -- -D warnings` | Passed |
| `cargo test --workspace` | 675 passed, 0 failed |
| `cargo test -p hboard --features failpoints` | 580 passed, 0 failed |
| `bash scripts/verify.sh` | `VERIFY OK 1255 tests`. Dependency rules, daemon configuration, six shim checks and cleanup all passed. |
| `cargo test -p hboard --test w13_first_run` | 20 successful runs, 16 passed each, 320 total and 0 failed |
| `cargo test -p hboard --test b1_readme` | 4 passed, 0 failed. Ran last. |

The diagnostic workspace sweep located test fixtures that inserted role
tokens directly while using the example catalog. Those fixtures now seed
authority in that catalog, and the atomicity sweep exercises both join
entry points. The final gate used a temporary HOME. Earlier diagnostics
invoked the packaging suite's read-only snapshot of its inherited HOME.

## Enrollment goldens

All 25 pre-existing golden files are byte-identical to the base. The new
two-domain Claude MCP JSON appends `HBOARD_DOMAINS` to the shim's `env`.
The corresponding Codex TOML appends the shim's `env` entry. Claude
settings and hook files compare byte-for-byte across one and two domains.
Re-enrollment refreshes the scope in generated files and preserves custom
content. Conflicting custom configuration is reported before enrollment.

## Real daemon

The probe used a temporary home, an ephemeral loopback port and the
unmodified `examples/hboard` catalog. It enrolled the builder token for
`code,product`. The real MCP shim joined as `code`, received
`domain_not_allowed` when it requested `ops`, then joined with no filter.
The refusal named `ops` and the allowed names `code, product`.

Trimmed `GET /v1/agents` response

```json
{
  "identities": [
    {
      "id": "builder-probe",
      "projects": [
        {
          "project": "default",
          "sessions": [
            {
              "id": "sess-60e981d354647eb8",
              "domains": [
                "code"
              ]
            },
            {
              "id": "sess-b9f06ae9863bb052",
              "domains": [
                "code",
                "product"
              ]
            }
          ],
          "allowed_domains": [
            "code",
            "product"
          ]
        }
      ]
    }
  ],
  "project": "default"
}
```

The token value was absent from both agents views, doctor output and the
daemon log. A separate probe reopened the populated database as schema 18.
The first startup assigned `product`, a second startup preserved it, and
changing the configured default to `code` preserved `product` again.
