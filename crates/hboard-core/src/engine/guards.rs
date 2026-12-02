//! Fixed list of guards. No guard can be added by configuration.
//!
//! D9: guards are evaluated by name, from this table. One function
//! [`evaluate`], one arm per guard. Adding a name to [`ALL_GUARDS`] without an
//! arm here fails the `all_guards_have_an_evaluator` test (the unknown arm
//! returns `unknown_guard`).

use crate::store::{Record, Step, Store, Verdict};

/// The built-in guard names, as constants so renaming is one edit.
pub const SPEC_ROWS_APPROVED: &str = "spec_rows_approved";
/// Guard: the role's check command exited 0.
pub const TESTS_PASS: &str = "tests_pass";
/// Guard: a person approved this step in the web UI.
pub const HUMAN_APPROVE: &str = "human.approve";
/// Guard: the verifier accepted the preceding step.
pub const VERIFIER_ACCEPT: &str = "verifier.accept";
/// Guard: reject verdicts since `loop_base` are still under `max_loops`.
pub const WITHIN_LOOP_LIMIT: &str = "within_loop_limit";
/// Guard: every typed target and bare id on a project-management record exists.
pub const LINKS_RESOLVE: &str = "links_resolve";
/// Guard: `depends_on` links have no cycle.
pub const NO_DEPENDENCY_CYCLE: &str = "no_dependency_cycle";
/// Guard: a dependent date is on or after the dependency's date.
pub const DATES_ORDERED: &str = "dates_ordered";
/// Guard: an epic has a non-empty acceptance field.
pub const EPIC_HAS_ACCEPTANCE: &str = "epic_has_acceptance";
/// Guard: tasks that ship in a release, and epics that target it, are accepted.
pub const RELEASE_CONTENT_DONE: &str = "release_content_done";
/// Guard: product document fields match the kind schema.
pub const SCHEMA_VALID: &str = "schema_valid";
/// Guard: product citations name existing decisions, epics, or personas.
pub const REFERENCES_RESOLVE: &str = "references_resolve";
/// Guard: a design document's tokens match the `HBoard` token schema.
pub const TOKENS_VALID: &str = "tokens_valid";
/// Guard: declared contrast pairs meet their minimum ratio.
pub const CONTRAST_OK: &str = "contrast_ok";
/// Guard: component notes cite only tokens that exist.
pub const NO_ORPHAN_TOKENS: &str = "no_orphan_tokens";

/// All guard names.
pub const ALL_GUARDS: &[&str] = &[
    SPEC_ROWS_APPROVED,
    TESTS_PASS,
    HUMAN_APPROVE,
    VERIFIER_ACCEPT,
    WITHIN_LOOP_LIMIT,
    LINKS_RESOLVE,
    NO_DEPENDENCY_CYCLE,
    DATES_ORDERED,
    EPIC_HAS_ACCEPTANCE,
    RELEASE_CONTENT_DONE,
    SCHEMA_VALID,
    REFERENCES_RESOLVE,
    TOKENS_VALID,
    CONTRAST_OK,
    NO_ORPHAN_TOKENS,
];

/// Check a guard name is valid.
#[must_use]
pub fn is_known(name: &str) -> bool {
    ALL_GUARDS.contains(&name)
}

/// Why a guard failed. `code` is the stable error code the caller maps to an
/// engine error; `rule` and `next` are the human text.
#[derive(Debug, Clone)]
pub struct GuardFailure {
    /// The guard that failed.
    pub guard: String,
    /// Stable error code the caller maps onto an engine error.
    pub code: String,
    /// The rule text the caller shows.
    pub rule: String,
    /// What the caller should do next.
    pub next: String,
}

impl GuardFailure {
    fn new(guard: &str, code: &str, rule: String, next: &str) -> Self {
        GuardFailure {
            guard: guard.to_string(),
            code: code.to_string(),
            rule,
            next: next.to_string(),
        }
    }
}

fn product_failure(guard: &str, error: crate::product::ProductError) -> GuardFailure {
    GuardFailure::new(guard, &error.code, error.rule, &error.next)
}

/// Input to [`evaluate`]. Each caller sets only the fields its guard reads.
pub struct GuardCtx<'a> {
    /// Store the guard reads through.
    pub store: &'a dyn Store,
    /// Project the guard is evaluating.
    pub project: &'a str,
    /// The record under evaluation (`spec_rows_approved` reads its cited list).
    pub record: Option<&'a Record>,
    /// The submitted evidence text (`tests_pass`).
    pub evidence: Option<&'a str>,
    /// The check command of the step's role in roles.yaml, if any (`tests_pass`).
    pub role_check: Option<&'a str>,
    /// The step under evaluation.
    pub step: Option<&'a Step>,
    /// Reject verdicts on the step, and the loop base (`within_loop_limit`).
    pub reject_count: i64,
    /// Rejects already counted before this loop (`within_loop_limit`).
    pub loop_base: i64,
    /// Configured cap for the loop (`within_loop_limit`).
    pub max_loops: i64,
    /// The latest verdict on the previous producing step (verifier.accept).
    pub last_verdict: Option<&'a Verdict>,
    /// The record's current frozen bar digest (verifier.accept).
    pub bar_digest: Option<&'a str>,
    /// Accepted gate steps of the record (human.approve).
    pub accepted_gates: Vec<Step>,
}

impl std::fmt::Debug for GuardCtx<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GuardCtx")
            .field("project", &self.project)
            .field("record", &self.record)
            .field("evidence", &self.evidence)
            .field("role_check", &self.role_check)
            .field("step", &self.step)
            .field("reject_count", &self.reject_count)
            .field("loop_base", &self.loop_base)
            .field("max_loops", &self.max_loops)
            .field("last_verdict", &self.last_verdict)
            .field("bar_digest", &self.bar_digest)
            .field("accepted_gates", &self.accepted_gates)
            .finish_non_exhaustive()
    }
}

impl<'a> GuardCtx<'a> {
    /// A context with only the store and project set. Other fields are empty.
    pub fn empty(store: &'a dyn Store, project: &'a str) -> Self {
        GuardCtx {
            store,
            project,
            record: None,
            evidence: None,
            role_check: None,
            step: None,
            reject_count: 0,
            loop_base: 0,
            max_loops: 1,
            last_verdict: None,
            bar_digest: None,
            accepted_gates: Vec::new(),
        }
    }
}

/// Evaluate one guard by name. The only place a guard is interpreted.
///
/// # Errors
///
/// Returns [`GuardFailure`] when the guard's condition is not met, or when
/// `guard` is not in [`ALL_GUARDS`].
#[expect(
    clippy::too_many_lines,
    reason = "one match arm per guard; splitting the table hides a missing arm"
)]
pub fn evaluate(guard: &str, ctx: &GuardCtx) -> Result<(), GuardFailure> {
    match guard {
        SPEC_ROWS_APPROVED => {
            if let Some(rec) = ctx.record {
                let fields: serde_json::Value =
                    serde_json::from_str(&rec.fields_json).unwrap_or(serde_json::Value::Null);
                if let Some(cited) = fields.get("cited").and_then(|c| c.as_array()) {
                    for c in cited {
                        if let Some(cid) = c.as_str() {
                            if let Ok(row) = ctx.store.get_record(cid) {
                                if row.status != "approved" {
                                    return Err(GuardFailure::new(
                                        guard,
                                        "unapproved_spec_row",
                                        format!(
                                            "Cited spec row '{}' has status '{}'; the person must approve it in the web UI.",
                                            cid, row.status
                                        ),
                                        "Approve the spec row in the web UI, then claim again.",
                                    ));
                                }
                            }
                        }
                    }
                }
            }
            Ok(())
        }
        TESTS_PASS => {
            // The evidence must be a JSON object with exit_code == 0 and,
            // when the role has a check in roles.yaml, check equal to it.
            // Self-reported by the builder; the independent verifier re-runs
            // the check (see docs/ARCHITECTURE.md).
            let ev = ctx.evidence.unwrap_or("");
            let ok = match serde_json::from_str::<serde_json::Value>(ev) {
                Ok(v) if v.is_object() => {
                    let exit_ok = v.get("exit_code").and_then(serde_json::Value::as_i64) == Some(0);
                    let check_ok = match ctx.role_check {
                        Some(cmd) => v.get("check").and_then(|c| c.as_str()) == Some(cmd),
                        None => true,
                    };
                    exit_ok && check_ok
                }
                _ => false,
            };
            if ok {
                Ok(())
            } else {
                let want = match ctx.role_check {
                    Some(cmd) => format!(
                        "Evidence must be a JSON object with \"check\" equal to \"{cmd}\" and \"exit_code\": 0."
                    ),
                    None => "Evidence must be a JSON object with \"exit_code\": 0.".to_string(),
                };
                Err(GuardFailure::new(
                    guard,
                    "tests_not_passing",
                    want,
                    "Run the check command yourself and submit its real result as {\"check\": \"<command>\", \"exit_code\": <n>}.",
                ))
            }
        }
        HUMAN_APPROVE => {
            // Satisfied when an earlier human.approve gate in the same flow
            // has a step in state accepted.
            if ctx
                .accepted_gates
                .iter()
                .any(|s| s.name == "gate:human.approve")
            {
                Ok(())
            } else {
                Err(GuardFailure::new(
                    guard,
                    "guard_failed:human.approve",
                    "An earlier human.approve gate in this flow must be accepted first."
                        .to_string(),
                    "Approve the gate in the web UI.",
                ))
            }
        }
        VERIFIER_ACCEPT => {
            // Satisfied when the previous producing step's latest verdict is
            // accept at its current commit and the record's current bar digest.
            let ok = match (ctx.last_verdict, ctx.step) {
                (Some(v), Some(step)) => {
                    v.decision == "accept"
                        && v.commit_sha == step.commit_sha.clone().unwrap_or_default()
                        && ctx.bar_digest.is_none_or(|d| v.digest == d)
                }
                _ => false,
            };
            if ok {
                Ok(())
            } else {
                Err(GuardFailure::new(
                    guard,
                    "guard_failed:verifier.accept",
                    "The previous producing step's latest verdict must be accept at its current commit and bar digest.".to_string(),
                    "Have an independent verifier accept the step first.",
                ))
            }
        }
        WITHIN_LOOP_LIMIT => {
            if ctx.reject_count - ctx.loop_base < ctx.max_loops {
                Ok(())
            } else {
                Err(GuardFailure::new(
                    guard,
                    "loop_limit_reached",
                    format!(
                        "Loop count {} reached max_loops {}.",
                        ctx.reject_count - ctx.loop_base,
                        ctx.max_loops
                    ),
                    "on_exhausted applies.",
                ))
            }
        }
        LINKS_RESOLVE => match ctx.record {
            None => Ok(()),
            Some(rec) => match super::pm::links_resolve(ctx.store, rec) {
                Ok(Ok(())) => Ok(()),
                Ok(Err(failure)) => Err(GuardFailure::new(
                    guard,
                    &failure.code,
                    failure.rule,
                    &failure.next,
                )),
                Err(store_err) => Err(GuardFailure::new(
                    guard,
                    "link_target_missing",
                    store_err.to_string(),
                    "Retry the check.",
                )),
            },
        },
        NO_DEPENDENCY_CYCLE => {
            if ctx.record.is_none() {
                Ok(())
            } else {
                match super::pm::dependency_cycle(ctx.store) {
                    Ok(false) => Ok(()),
                    Ok(true) => Err(GuardFailure::new(
                        guard,
                        "dependency_cycle",
                        "depends_on links contain a cycle.".to_string(),
                        "Remove a depends_on link so the graph is a DAG.",
                    )),
                    Err(store_err) => Err(GuardFailure::new(
                        guard,
                        "dependency_cycle",
                        store_err.to_string(),
                        "Retry the check.",
                    )),
                }
            }
        }
        DATES_ORDERED => match ctx.record {
            None => Ok(()),
            Some(rec) => match super::pm::dates_ordered(ctx.store, rec) {
                Ok(Ok(())) => Ok(()),
                Ok(Err(failure)) => Err(GuardFailure::new(
                    guard,
                    &failure.code,
                    failure.rule,
                    &failure.next,
                )),
                Err(store_err) => Err(GuardFailure::new(
                    guard,
                    "dates_unordered",
                    store_err.to_string(),
                    "Retry the check.",
                )),
            },
        },
        EPIC_HAS_ACCEPTANCE => match super::pm::epic_has_acceptance(ctx.record) {
            Ok(()) => Ok(()),
            Err(failure) => Err(GuardFailure::new(
                guard,
                &failure.code,
                failure.rule,
                &failure.next,
            )),
        },
        RELEASE_CONTENT_DONE => match super::pm::release_content_done(ctx.store, ctx.record) {
            Ok(Ok(())) => Ok(()),
            Ok(Err(failure)) => Err(GuardFailure::new(
                guard,
                &failure.code,
                failure.rule,
                &failure.next,
            )),
            Err(store_err) => Err(GuardFailure::new(
                guard,
                "release_content_not_done",
                store_err.to_string(),
                "Retry the check.",
            )),
        },
        SCHEMA_VALID => crate::product::check_schema(ctx.record, ctx.evidence)
            .map_err(|error| product_failure(guard, error)),
        REFERENCES_RESOLVE => crate::product::check_references(ctx.record, ctx.evidence, ctx.store)
            .map_err(|error| product_failure(guard, error)),
        TOKENS_VALID => crate::product::check_tokens(ctx.record, ctx.evidence)
            .map_err(|error| product_failure(guard, error)),
        CONTRAST_OK => crate::product::check_contrast(ctx.record, ctx.evidence)
            .map_err(|error| product_failure(guard, error)),
        NO_ORPHAN_TOKENS => crate::product::check_orphans(ctx.record, ctx.evidence)
            .map_err(|error| product_failure(guard, error)),
        _ => Err(GuardFailure::new(
            guard,
            "unknown_guard",
            format!("No evaluator for guard '{guard}'."),
            "This is a bug: every name in ALL_GUARDS must have an arm in evaluate().",
        )),
    }
}
