# PL-96 Domain configuration and record storage

[DN-117](../DECISIONS.md#dn-117--store-record-domains-as-memberships) records
the migration and default rule. The [example domain catalog](../../examples/hboard/domains.yaml)
defines Code, Product, Growth, Security and Ops. The existing example
packager walks the entire example tree and includes the new file.

The domain loader reports E-CFG-068 through E-CFG-077 for an absent or
unknown default, invalid domain name, unknown workflow, unknown skill,
unknown grant, invalid glyph, invalid display text, invalid credential
name, duplicate mapping entry or empty explicit grants. Unknown YAML
fields report E-CFG-002. Domain selection on creation rejects an unknown
name with `unknown_domain`. An explicit empty list or a storage request
to remove the last membership is refused with `last_domain`.

## Real daemon

```sh
cargo test -p hboard --test pl96_domains -- --nocapture
```

The test hosted one project with the example catalog and one without a
catalog, created records through the existing owner endpoint, killed the
daemon and started it again against the same databases. The membership
rows read after restart were:

```text
plain: default
catalog: code
catalog: ops
catalog: code, ops
```

The same run verified that refused writes created no records, duplicate
names collapse, and a page used one SQLite statement. The SQLite mirror
round trip preserved both memberships and the NDJSON export appended the
new field after the original keys.

## Rust gate

The full gate ran on macOS as a normal user with Fish installed.
`cargo fmt --all -- --check` passed.

```text
== build + cargo test --workspace
   tests: 658 passed, 0 failed
== H1 failpoint pass: cargo test -p hboard --features failpoints
   failpoint pass: 566 passed, 0 failed
== cargo fmt --check
== cargo clippy --workspace --all-targets -- -D warnings
== cargo clippy -p hboard --all-targets --features failpoints -- -D warnings
== dependency rules
== daemon --check on the shipped example configuration
== probe-shim.sh against a throwaway daemon (temp HOME, port 0)
== no leftover hboard daemon from this run
== no leftover s2_up binary copies
VERIFY OK 1224 tests (default 658 + failpoint 566)
```
