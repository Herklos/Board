# Work order 18 — shared roles and project token identities

PL-52 resolves project roles from the daemon's optional roles library and
checks that local overrides narrow permissions. Projects inherit role titles
and descriptions unless they supply their own. Local role files work without
a shared library.

PL-50 adds named tokens across project stores. Creation validates each role,
prints the credential once after all inserts succeed, and revokes earlier
inserts by hash if a later insert fails. Token show lists project roles.
Revocation visits every project. Doctor reports incomplete identities by name
and missing project.

## Schema cost

After WO-17 landed, the token migration became v9. It adds one nullable TEXT
column, `agents.memberships`, with no new table or index. Each assigned project
stores one agent row with the same SHA-256 hash and a copy of the complete
project-to-role map. The existing machine column carries the identity name.
Legacy rows have NULL membership metadata. An identity
with P projects therefore adds P rows and P copies of its P-entry map. See
DN-79 for the consistency and crash recovery tradeoffs.

## Verification

The default placeholder build exposed an existing S1 test that expected the
removed root redirect to `/login` and instead received
`/app/?project=default`. The unmodified gate was rerun with the generated UI
bundle copied into this checkout's ignored app/dist directory. Its checkout
had the same tracked app source. A direct CLI smoke test also passed for a
relative library path, create, show, duplicate-name rejection, and revocation.

The unmodified `bash scripts/verify.sh` gate passed.

```text
== build + cargo test --workspace
   tests: 372 passed, 0 failed
== H1 failpoint pass: cargo test -p hboard --features failpoints
   failpoint pass: 333 passed, 0 failed
== cargo fmt --check
== cargo clippy --workspace --all-targets -- -D warnings
== cargo clippy -p hboard --all-targets --features failpoints -- -D warnings
== dependency rules
== daemon --check on the shipped example configuration
== probe-shim.sh against a throwaway daemon (temp HOME, port 0)
== no leftover hboard daemon from this run
== no leftover s2_up binary copies
VERIFY OK 705 tests (default 372 + failpoint 333)
```

## Part 2

PL-51 is deferred. Fetched main at `7a38bdd` has no WO-13 enroll/start implementation.
