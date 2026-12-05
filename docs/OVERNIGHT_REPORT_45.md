# PL-98 effective permissions — owner decision required

Inspected origin/main at `7bde2246bb717adc92ae64958664808050475500`. The branch contains this report. Implementation is pending resolution of the conflicting requirements below.

## Decisions required

1. **Should the property test enforce the union or require unanimity?** Plan 13's owner decision 3, its Effective permission section, and PL-98 Semantics 2 say that a grant allowed by either domain contributes to the item allowance. The property test in the brief and the PL-98 acceptance criteria in plans 06 and 13 require every restricted domain to allow each effective grant. With a role that can write `release`, and an item tagged `code` and `ops` in the shipped catalog, the union allows `release` because `ops` lists it. The unanimity assertion rejects it because `code` omits it. Recommend keeping the owner's union decision and asserting that each effective grant is in the role cap and has at least one granting domain or an unrestricted domain. Separately assert that the session must hold every item domain to claim it.
2. **Do grants filter reads in item detail?** Semantics 3 intersects the readable kinds for item detail with the domain allowance. Semantics 6 preserves role-only visibility for the same detail reads. For a role that can read `release` and an item whose sole restricted domain omits that kind, the former would deny the read and the latter would allow it. Recommend preserving current detail and list visibility in PL-98 and deciding on domain-aware visibility explicitly in a later task. The current record detail HTTP route is owner-gated.
3. **Should the validator recognize `land` in domain grants?** The existing role tool gate recognizes it, and Semantics 3 includes it explicitly. The existing E-CFG-072 tool catalog rejects it, while the validator instructions preserve existing checks. Recommend adding the existing `land` category to the allowlist while retaining rejection of unknown names.

The current validator also uses E-CFG-077 to reject an explicitly configured domain whose three grant lists are empty. To support the requested absent and present-empty forms, that check needs to be retired. E-CFG-072 continues to validate referenced names. The next decision number is DN-123.

The example catalog declares grants for each of `code`, `product`, `growth`, `security` and `ops`. Each would be restricted under the requested configuration model. Its validation and runtime behavior have yet to be verified.

## Permission paths inspected

| Path | Existing control | Changed |
| --- | --- | --- |
| Engine `claim_next_inner` and queued eligibility | Role and team queue, optional explicit record ID, readiness and resource filters, family independence | No. Pending authorization semantics |
| Engine `submit_inner` and `can_write_product` | Lease ownership and role write cap for product kinds | No. Pending authorization semantics |
| Engine `verify_inner` | Step state, submitter independence and verification role | No. Pending authorization semantics |
| Engine `request_approval_inner` and `decide_approval_inner` | Lease-holder request, approval state and owner decision path | No. Pending authorization semantics |
| Engine `add_fact_inner` | Fact kind validation and a judgement-specific holder or coordinator restriction | No. Pending authorization semantics |
| Engine document proposal and record-change entry points, HTTP record creation | Product proposal consults `can_write_product`. Record changes and linked creation need their own item checks | No. Pending authorization semantics |
| `board_tools_for`, MCP `ToolGate`, and HTTP agent dispatch | Role tool mapping for write, test, land, coordinate and product gates. The shim uses the table for `tools/list` | No. Listing has no item. Runtime enforcement is pending |
| HTTP record detail, role metadata, and catalog output | Owner gate on record detail, role cap fields in owner metadata, and three grant arrays in catalog output | No. Detail semantics need resolution. Catalog output currently has an array for each grant dimension |
| Harness grant rendering and doctor | Role-based configuration and preflight checks | No. These paths lack an item |
| SQLite session and token memberships | Read stored sets independently. A legacy session can have no membership rows | No. Default-only fallback belongs in claim enforcement |

## Verification

The verification gate was not run. Counts are 0 for formatting, both Clippy invocations, workspace tests, failpoint sweeps, first-run repeats and README tests. The property-test universe has 0 executed combinations. The counterexample above is a direct contradiction for that proposed test. No daemon was started, so there is no daemon JSON. PL-98 remains open.
