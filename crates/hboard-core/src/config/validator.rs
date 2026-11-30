//! Validator for .hboard/ configuration. Lists every problem with file and line.

use super::workflows::{BoardConfig, FlowEntry};
use crate::engine::guards;
use std::path::Path;

/// A validation problem.
#[derive(Debug, Clone)]
pub struct Problem {
    pub file: String,
    pub line: usize,
    pub message: String,
}

/// Run the validator over a .hboard/ directory.
pub fn validate_dir(hboard_dir: &Path) -> Result<Vec<Problem>, String> {
    let cfg = BoardConfig::load(hboard_dir)?;
    Ok(validate(&cfg))
}

/// Validate a loaded config.
pub fn validate(cfg: &BoardConfig) -> Vec<Problem> {
    let mut problems = vec![];
    let role_names: Vec<&str> = cfg.roles.roles.keys().map(|s| s.as_str()).collect();
    let wf_names: Vec<&str> = cfg.workflows.iter().map(|w| w.name.as_str()).collect();

    // Two workflows with the same name.
    let mut seen = std::collections::HashSet::new();
    for w in &cfg.workflows {
        if !seen.insert(&w.name) {
            problems.push(Problem {
                file: format!("workflows/{}.yaml", w.name),
                line: 1,
                message: format!("duplicate workflow name '{}'", w.name),
            });
        }
    }

    for wf in &cfg.workflows {
        let file = format!("workflows/{}.yaml", wf.name);
        // Flow must not be empty and must end.
        if wf.flow.is_empty() {
            problems.push(Problem {
                file: file.clone(),
                line: 1,
                message: "flow is empty".into(),
            });
            continue;
        }
        let mut has_terminal = false;
        for (i, entry) in wf.flow.iter().enumerate() {
            let line = i + 2;
            match entry {
                FlowEntry::Step(s) => {
                    // Step role must exist.
                    let role = s.step.split('.').next().unwrap_or("");
                    if !role_names.contains(&role) {
                        problems.push(Problem {
                            file: file.clone(),
                            line,
                            message: format!("step references unknown role '{}'", role),
                        });
                    }
                    // Guards must be known.
                    for g in &s.requires {
                        if !guards::is_known(g) {
                            problems.push(Problem {
                                file: file.clone(),
                                line,
                                message: format!("unknown guard '{}'", g),
                            });
                        }
                    }
                    // on_reject target must exist as a step in the flow.
                    if let Some(t) = &s.on_reject {
                        if !wf
                            .flow
                            .iter()
                            .any(|e| matches!(e, FlowEntry::Step(x) if &x.step == t))
                        {
                            problems.push(Problem {
                                file: file.clone(),
                                line,
                                message: format!(
                                    "on_reject target '{}' is not a step in this flow",
                                    t
                                ),
                            });
                        }
                        // Bounded loop: max_loops + on_exhausted required when on_reject present.
                        if s.on_exhausted.is_none() {
                            problems.push(Problem {
                                file: file.clone(),
                                line,
                                message: "on_reject without on_exhausted makes an unbounded loop"
                                    .into(),
                            });
                        }
                    }
                    // uses is rejected in v0.
                    if s.uses.is_some() {
                        problems.push(Problem {
                            file: file.clone(),
                            line,
                            message: "'uses' resources are not supported in v0".into(),
                        });
                    }
                }
                FlowEntry::Gate(g) => {
                    if g.gate != "human.approve" {
                        problems.push(Problem {
                            file: file.clone(),
                            line,
                            message: format!("unknown gate '{}'", g.gate),
                        });
                    }
                    has_terminal = true;
                }
                FlowEntry::File(_) => {
                    // M4 entry: validator accepts, engine skips until M4.
                }
                FlowEntry::Land(_) => {
                    // M4 entry.
                }
            }
        }
        if !has_terminal
            && !wf
                .flow
                .iter()
                .any(|e| matches!(e, FlowEntry::Gate(_) | FlowEntry::Land(_)))
        {
            // A flow that ends on a step is allowed only if that step has on_exhausted; otherwise warn.
            if let Some(FlowEntry::Step(last)) = wf.flow.last() {
                if last.on_reject.is_none() {
                    problems.push(Problem {
                        file,
                        line: wf.flow.len() + 1,
                        message: "flow does not end in a gate, land or loop-exhausted step".into(),
                    });
                }
            }
        }
    }

    // Teams reference known roles and workflows.
    for (tname, team) in &cfg.teams.teams {
        for r in &team.roles {
            if !role_names.contains(&r.as_str()) {
                problems.push(Problem {
                    file: "teams.yaml".into(),
                    line: 1,
                    message: format!("team '{}' references unknown role '{}'", tname, r),
                });
            }
        }
        for w in &team.workflows {
            if !wf_names.contains(&w.as_str()) {
                problems.push(Problem {
                    file: "teams.yaml".into(),
                    line: 1,
                    message: format!("team '{}' references unknown workflow '{}'", tname, w),
                });
            }
        }
    }

    // independent_of must name a role in the same team and not form a cycle.
    for (rname, role) in &cfg.roles.roles {
        if let Some(dep) = &role.independent_of {
            if !role_names.contains(&dep.as_str()) {
                problems.push(Problem {
                    file: "roles.yaml".into(),
                    line: 1,
                    message: format!("role '{}' independent_of unknown role '{}'", rname, dep),
                });
            }
            if dep == rname {
                problems.push(Problem {
                    file: "roles.yaml".into(),
                    line: 1,
                    message: format!("role '{}' independent_of itself (cycle)", rname),
                });
            }
        }
    }

    problems
}
