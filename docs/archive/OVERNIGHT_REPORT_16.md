# Work order 16 · Owner settings and agents API

- PL-01 adds optional role titles and descriptions, strict string validation, and descriptions for every role in the shipped example.
- PL-03 adds owner-only settings and about views. Canonical project paths are visible only inside the daemon data directory.
- PL-02 adds the selected project's configured roles and enrolled identities. An identity has one project membership today. Session health uses the existing configurable inactivity interval. Doctor warns on missing descriptions.

## Gate

The standalone `cargo fmt --all -- --check` and the full `bash scripts/verify.sh` gate passed on the implementation tree. The gate output was:

```text
== build + cargo test --workspace
   tests: 363 passed, 0 failed
== H1 failpoint pass: cargo test -p hboard --features failpoints
   failpoint pass: 328 passed, 0 failed
== cargo fmt --check
== cargo clippy --workspace --all-targets -- -D warnings
== cargo clippy -p hboard --all-targets --features failpoints -- -D warnings
== dependency rules
== daemon --check on the shipped example configuration
== probe-shim.sh against a throwaway daemon (temp HOME, port 0)
== no leftover hboard daemon from this run
== no leftover s2_up binary copies
VERIFY OK 691 tests (default 363 + failpoint 328)
```

## Cookie-authenticated daemon probe

The probe started its own daemon in a temporary home on port 0 and joined a
builder using a disposable role token. It sent the three GETs with
`curl --cookie` using a paired test device. Each full response body was
checked for the test UI secret, disposable role and device tokens, pairing
code, their SHA-256 hashes, and the private device label. The probe repeated
each GET with the role bearer and received `wrong_credential`. It stopped
its own daemon and removed the temporary home.

```text
GET /v1/settings
{"daemon_config":"/private/var/folders/fh/gdlxlc450tv5gmfshth92tn00000gn/T/hboard-wo16-probe-_7a_34it/.hboard/daemon.yaml","data_dir":"/private/var/folders/fh/gdlxlc450tv5gmfshth92tn00000gn/T/hboard-wo16-probe-_7a_34it/.hboard","editable":false,"listen":"127.0.0.1:60697","listen_all_interfaces":false,"projects":[{"config_dir":"/private/var/folders/fh/gdlxlc450tv5gmfshth92tn00000gn/T/hboard-wo16-probe-_7a_34it/.hboard/project/.hboard","content_adapters":["sqlite"],"db_path":"/private/var/folders/fh/gdlxlc450tv5gmfshth92tn00000gn/T/hboard-wo16-probe-_7a_34it/.hboard/board.db","engine_adapter":"sqlite","name":"default"}],"public_url":null,"versions":{"binary_version":"0.1.0","commit":"8cc26a0","schema_version":7}}
HTTP 200
Role bearer
{"error":{"code":"wrong_credential","next":"Use the right credential type for the endpoint.","rule":"That credential is not valid on this endpoint."},"ok":false}
HTTP 403

GET /v1/about
{"app_source":"dist","started_at":1796232508,"versions":{"binary_version":"0.1.0","commit":"8cc26a0","schema_version":7}}
HTTP 200
Role bearer
{"error":{"code":"wrong_credential","next":"Use the right credential type for the endpoint.","rule":"That credential is not valid on this endpoint."},"ok":false}
HTTP 403

GET /v1/agents?project=default
{"identities":[{"id":"builder-wo16-fixture","live_session_count":1,"machines":[{"created_at":"2026-12-02T17:28:28Z","last_seen_at":"2026-12-02T17:28:28Z","name":"wo16-fixture","revoked_at":null}],"projects":[{"project":"default","role":"builder","sessions":[{"harness":"codex","health":"active","id":"sess-8262ccd600c26cdc","last_seen_at":"2026-12-02T17:28:28Z","machine":"wo16-fixture","model":"gpt-5","model_family":"openai","started_at":"2026-12-02T17:28:28Z"}],"unknown_role":false}]}],"project":"default","quiet_after_secs":1200,"roles":[{"description":"Implements approved work and reports test evidence.","health":{"missing_description":false,"no_live_session":false},"independent_of":null,"live_session_count":1,"name":"builder","reads":["spec_row","task"],"teams":["implementation"],"title":"builder","tools":["read","write","shell"],"writes":["task"]},{"description":"Drafts specifications and plans for implementation.","health":{"missing_description":false,"no_live_session":true},"independent_of":null,"live_session_count":0,"name":"planner","reads":["spec_row","roadmap_phase","task","decision"],"teams":["product"],"title":"planner","tools":["read","spec"],"writes":["spec_row","roadmap_phase","decision"]},{"description":"Independently checks the implementation and reproduces its evidence.","health":{"missing_description":false,"no_live_session":true},"independent_of":"builder","live_session_count":0,"name":"reviewer","reads":["spec_row","task"],"teams":["implementation","product"],"title":"reviewer","tools":["read","test"],"writes":[]}]}
HTTP 200
Role bearer
{"error":{"code":"wrong_credential","next":"Use the right credential type for the endpoint.","rule":"That credential is not valid on this endpoint."},"ok":false}
HTTP 403

```


## Blockers and concurrent work

An early contract fixture used an epoch string for the device's last activity.
The daemon reads an RFC 3339 timestamp there. The fixture now uses the same
format as the pairing path.

With only the embedded placeholder, the existing S1 root test expected a
redirect to `/login` while the daemon returned `/app/?project=default`.
The gate rerun used the existing generated UI bundle copied into this
checkout's ignored `app/dist`. The app sources match the bundle's checkout.
The parent checkout, test expectations, and gate script were left untouched.

WO-F received the shared `Role` field names, types, and validation code
before the agents endpoint was implemented.

The plan 09 and plan 10 updates reached main during implementation. Both rebases applied cleanly and the final one changed only planning documents relative to the verified Rust tree.
