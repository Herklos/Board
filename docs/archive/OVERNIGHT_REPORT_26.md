# Work order 24 — Organization product documents and read APIs

PL-53 and PL-54 let a project inherit approved product documents and report source and snapshot health. The daemon also exposes the read fields required by PL-55. The starting main tip was `95c21e1`. The branch was rebased over the N7 follow-up at `d601ce9` and WO-25 at `c93b705`.

DN-100 through DN-103 cover the five allowed kinds, approved overrides, direct lookup through hosted stores, and the 64 MiB snapshot warning. Snapshots use the existing freeze event in schema 12. A daemon configuration that names an absent project is invalid. For a standalone restore, remove the absent source rule from the daemon configuration before starting. Doctor can still read the old configuration to identify that rule, and frozen previews read the stored context.

## Acceptance

| Check | Evidence |
|---|---|
| Reject unknown source, self-inheritance, cycle, engine or unknown kind, empty kinds, duplicate source, and unknown key with individual codes | `inheritance_configuration_reports_each_invalid_rule` |
| A consuming builder is refused when it targets a source document | Two-project daemon check, HTTP owner route and stdio MCP with both project selections |
| Inherit a persona with its source, exclude pending content, and keep the original snapshot when a new revision is approved | `inherited_persona_freezes_and_survives_without_its_source` |
| A pending override leaves the source visible. An approved override affects one consumer | `approved_override_is_local_to_its_consuming_project` |
| Frozen canon remains readable with the source gone | `inherited_persona_freezes_and_survives_without_its_source` and two-project daemon restart |
| Exclude source drift without adapter calls | `inherited_drift_is_excluded_without_observing_the_adapter` |
| Unreadable source leaves frozen canon readable and warns on fresh preview | Two-project daemon restart with an unreadable org database |
| Impact list on approval and shared record, absent on a task | Two-project daemon check |
| Aggregate one identity across projects, deduplicate machines, total sessions, retain health, refuse role credentials, and check credential and hash canaries | `owner_views_project_health_and_redact_credentials` |
| Doctor reports a missing source and warns above the snapshot size limit | `doctor_warns_about_missing_inherited_source`, `doctor_warns_above_canon_snapshot_byte_limit` |
| Doctor still detects a token missing from one of its listed projects | `doctor_reports_missing_identity_membership_without_credentials` |
| Existing approval bytes and default canon | Existing inbox projection and canon tests, with their golden files unchanged |

## For the UI order PL-55

Read [the organization UI contract](../ORG_UI_CONTRACT.md) for project inheritance and roles-library metadata in Settings, the cross-project Agents route, and impact lists on records and approvals. The contract also defines the optional source and warning fields in canon preview.

## Two-project daemon

Started the built daemon in a temporary home with a port allocated by the OS. Hosted `org` and `web`, with web inheriting personas from org. Filed Ada's persona as owner, claimed and accepted the draft as org's critic, and approved the gate as owner. Filed a web task naming Ada and claimed it as web's builder. Owner preview returned the following JSON.

```json
{
  "canon": {
    "budget_tokens": 4000,
    "drifted": [],
    "dropped": [],
    "extracts": [
      {
        "digest": "f5fa5a534d57ef46d6ca7bdfe4e993db919f5f87ccdc3169eb5d4dd233cd33ba",
        "doc_id": "org#rec-c6ee97a5ab283558",
        "kind": "persona",
        "priority": "persona",
        "revision_digest": "64df99d012da9a30e51d4ea59dbce50df2d13344207e6eb324d887d0ba20703a",
        "revision_id": "rev-c342ccc251f73967",
        "section": "body/1",
        "source_project": "org",
        "text": "Ada works offline.",
        "tokens": 5
      },
      {
        "digest": "09918727725cf77e84df99b4d4c5d120a96064f3974d5834c5eea0a1811f48b8",
        "doc_id": "org#rec-c6ee97a5ab283558",
        "kind": "persona",
        "priority": "persona",
        "revision_digest": "64df99d012da9a30e51d4ea59dbce50df2d13344207e6eb324d887d0ba20703a",
        "revision_id": "rev-c342ccc251f73967",
        "section": "context",
        "source_project": "org",
        "text": "Works offline",
        "tokens": 4
      },
      {
        "digest": "e58f667a39f58eee8e87306ce712c2f7969dec1c7c602eefe5444ad3e556daf7",
        "doc_id": "org#rec-c6ee97a5ab283558",
        "kind": "persona",
        "priority": "persona",
        "revision_digest": "64df99d012da9a30e51d4ea59dbce50df2d13344207e6eb324d887d0ba20703a",
        "revision_id": "rev-c342ccc251f73967",
        "section": "frustrations",
        "source_project": "org",
        "text": "[\"Lost drafts\"]",
        "tokens": 4
      },
      {
        "digest": "dc56aba7270e10bce1d99e5db366c4f147aff323bb4f7dd1f96792cf5a19754b",
        "doc_id": "org#rec-c6ee97a5ab283558",
        "kind": "persona",
        "priority": "persona",
        "revision_digest": "64df99d012da9a30e51d4ea59dbce50df2d13344207e6eb324d887d0ba20703a",
        "revision_id": "rev-c342ccc251f73967",
        "section": "goals",
        "source_project": "org",
        "text": "[\"Keep drafts available\"]",
        "tokens": 7
      },
      {
        "digest": "99a563ab2f6e21e96998f9fddd2a2bab82b70ac019579502b8d7fc0032ff62bb",
        "doc_id": "org#rec-c6ee97a5ab283558",
        "kind": "persona",
        "priority": "persona",
        "revision_digest": "64df99d012da9a30e51d4ea59dbce50df2d13344207e6eb324d887d0ba20703a",
        "revision_id": "rev-c342ccc251f73967",
        "section": "name",
        "source_project": "org",
        "text": "Ada",
        "tokens": 1
      },
      {
        "digest": "6b86b273ff34fce19d6b804eff5a3f5747ada4eaa22f1d49c01e52ddb7875b4b",
        "doc_id": "org#rec-c6ee97a5ab283558",
        "kind": "persona",
        "priority": "persona",
        "revision_digest": "64df99d012da9a30e51d4ea59dbce50df2d13344207e6eb324d887d0ba20703a",
        "revision_id": "rev-c342ccc251f73967",
        "section": "priority",
        "source_project": "org",
        "text": "1",
        "tokens": 1
      }
    ],
    "used_tokens": 22
  },
  "frozen": true,
  "record_id": "web#rec-907011d11957d9b0"
}
```

The pending approval and shared record showed web in `inherited_by`. The web task omitted the field. The HTTP owner route refused the web builder with `wrong_credential`. The MCP shim also refused the write when routed to either project. After a controlled restart with a deliberately unreadable org database, the same web task returned the same frozen JSON. An unclaimed web task returned an empty selection and an org source warning, and doctor reported the unavailable source.

In a separate check, the still-hosted org store failed to read its approved mirror. The live preview reported `source_unreadable` and the builder claimed the task successfully. A standalone web configuration could still read the original frozen preview. Settings listed both inheritance directions and returned a null roles library for this fixture.

## Rust gate

Ran on the rebased implementation at `192d657` in a temporary checkout with a built bundle from the same app revision for the macOS packaging test.

```text
$ cargo fmt --all -- --check
$ bash scripts/verify.sh
== build + cargo test --workspace
   tests: 525 passed, 0 failed
== H1 failpoint pass: cargo test -p hboard --features failpoints
   failpoint pass: 457 passed, 0 failed
== cargo fmt --check
== cargo clippy --workspace --all-targets -- -D warnings
== cargo clippy -p hboard --all-targets --features failpoints -- -D warnings
== dependency rules
== daemon --check on the shipped example configuration
== probe-shim.sh against a throwaway daemon (temp HOME, port 0)
== no leftover hboard daemon from this run
== no leftover s2_up binary copies
VERIFY OK 982 tests (default 525 + failpoint 457)
```
