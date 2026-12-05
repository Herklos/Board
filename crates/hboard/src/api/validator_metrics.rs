use std::collections::{BTreeMap, HashMap, HashSet};

use hboard_core::engine::clock::format_epoch;
use hboard_core::engine::Engine;
use hboard_core::store::{Event, RecordFilter, StoreError};
use serde::Serialize;
use serde_json::{json, Value};

const DAY: i64 = 86_400;

#[derive(Default, Serialize)]
struct Counts {
    verdicts: u32,
    accepted: u32,
    rejected: u32,
    blocked: u32,
    first_pass_acceptances: u32,
    productive_catches: u32,
    reversals: u32,
    accepted_then_owner_rejected: u32,
}

impl Counts {
    fn report(&self) -> Value {
        let rate = if self.rejected == 0 {
            0.0
        } else {
            f64::from(self.reversals) / f64::from(self.rejected)
        };
        json!({"counts": self, "reversal_rate": rate})
    }
}

#[derive(Default)]
struct StepHistory {
    commit: Option<String>,
    digest: Option<String>,
    rejected: bool,
    pending: Vec<Rejection>,
}

struct Rejection {
    date: String,
    changed: bool,
    unknown: bool,
}

impl StepHistory {
    fn submitted(&mut self, commit: Option<&str>, digest: Option<&str>) {
        let changed = matches!((self.commit.as_deref(), commit), (Some(a), Some(b)) if a != b)
            || matches!((self.digest.as_deref(), digest), (Some(a), Some(b)) if a != b);
        let unknown =
            self.commit.is_none() || commit.is_none() || self.digest.is_none() || digest.is_none();
        for rejection in &mut self.pending {
            rejection.changed |= changed;
            rejection.unknown |= unknown;
        }
        self.commit = commit.map(str::to_owned);
        self.digest = digest.map(str::to_owned);
    }
}

fn belongs_to_domain(domains: &[String], domain: &str, default_domain: &str) -> bool {
    if domains.is_empty() {
        domain == default_domain
    } else {
        domains.iter().any(|name| name == domain)
    }
}

fn increment(counter: &mut u32) {
    *counter = counter.saturating_add(1);
}

struct Report {
    days: BTreeMap<String, Counts>,
    totals: Counts,
}

impl Report {
    fn count(&mut self, date: &str, update: impl Fn(&mut Counts)) {
        if let Some(day) = self.days.get_mut(date) {
            update(day);
            update(&mut self.totals);
        }
    }

    fn history(&mut self, events: Vec<Event>, records: &HashSet<String>) {
        let mut steps = HashMap::<_, StepHistory>::new();
        let mut accepted_items = HashSet::new();
        for event in events {
            let (Some(record), Some(step), Some(date)) =
                (event.record_id, event.step_id, event.at.get(..10))
            else {
                continue;
            };
            if !records.contains(&record) {
                continue;
            }
            let result = event
                .result_json
                .as_deref()
                .and_then(|raw| serde_json::from_str::<Value>(raw).ok());
            match event.kind.as_str() {
                "submit" => {
                    let history = steps.entry(step).or_default();
                    let commit = result
                        .as_ref()
                        .and_then(|value| value.get("commit"))
                        .and_then(Value::as_str);
                    let digest = result
                        .as_ref()
                        .and_then(|value| value.get("evidence_digest"))
                        .and_then(Value::as_str);
                    history.submitted(commit, digest);
                }
                // Group by verification activity. Future role-class grouping
                // belongs here, after selecting verification verdict events.
                "verify" => {
                    let decision = result
                        .as_ref()
                        .and_then(|value| value.get("decision"))
                        .and_then(Value::as_str);
                    let history = steps.entry(step).or_default();
                    match decision {
                        Some("accept") => {
                            accepted_items.insert(record);
                            self.count(date, |counts| {
                                increment(&mut counts.verdicts);
                                increment(&mut counts.accepted);
                                if !history.rejected {
                                    increment(&mut counts.first_pass_acceptances);
                                }
                            });
                            for rejection in history.pending.drain(..) {
                                self.count(&rejection.date, |counts| {
                                    if rejection.changed {
                                        increment(&mut counts.productive_catches);
                                    } else if !rejection.unknown {
                                        increment(&mut counts.reversals);
                                    }
                                });
                            }
                        }
                        Some("reject") => {
                            self.count(date, |counts| {
                                increment(&mut counts.verdicts);
                                increment(&mut counts.rejected);
                            });
                            history.rejected = true;
                            if self.days.contains_key(date) {
                                history.pending.push(Rejection {
                                    date: date.to_owned(),
                                    changed: false,
                                    unknown: history.commit.is_none() || history.digest.is_none(),
                                });
                            }
                        }
                        Some("blocked") => self.count(date, |counts| {
                            increment(&mut counts.verdicts);
                            increment(&mut counts.blocked);
                        }),
                        _ => {}
                    }
                }
                "approval_decided" | "gate_decision"
                    if accepted_items.contains(&record)
                        && result
                            .as_ref()
                            .and_then(|value| value.get("state"))
                            .and_then(Value::as_str)
                            == Some("declined") =>
                {
                    self.count(date, |counts| {
                        increment(&mut counts.accepted_then_owner_rejected);
                    });
                }
                _ => {}
            }
        }
    }
}

pub(super) fn read(engine: &Engine, domain: &str) -> Result<Value, StoreError> {
    let project = &engine.config.project;
    let default_domain = &engine.config.board.domains.default_domain;
    let today = engine.clock.now_epoch().div_euclid(DAY);
    engine.store.transact(&mut |store| {
        let records = store
            .list_records(&RecordFilter::default())
            .map_err(|error| json!(error.to_string()))?
            .into_iter()
            .filter(|record| {
                &record.project == project
                    && belongs_to_domain(&record.domains, domain, default_domain)
            })
            .map(|record| record.id)
            .collect();
        let mut report = Report {
            days: (today - 29..=today)
                .map(|day| {
                    let date = format_epoch(day * DAY).chars().take(10).collect();
                    (date, Counts::default())
                })
                .collect(),
            totals: Counts::default(),
        };
        report.history(
            store
                .list_events_since(project, 0)
                .map_err(|error| json!(error.to_string()))?,
            &records,
        );
        let days: Vec<_> = report
            .days
            .into_iter()
            .map(|(date, counts)| json!({"date": date, "metrics": counts.report()}))
            .collect();
        Ok(json!({"domain": domain, "totals": report.totals.report(), "days": days}))
    })
}

#[cfg(test)]
mod tests {
    use super::{belongs_to_domain, Rejection, StepHistory};

    #[test]
    fn legacy_membership_matches_only_the_project_default() {
        assert!(belongs_to_domain(&[], "code", "code"));
        assert!(!belongs_to_domain(&[], "product", "code"));
    }

    #[test]
    fn changing_away_and_back_is_still_a_change() {
        let mut history = StepHistory {
            commit: Some("a".into()),
            digest: Some("original".into()),
            pending: vec![Rejection {
                date: String::new(),
                changed: false,
                unknown: false,
            }],
            ..StepHistory::default()
        };
        history.submitted(Some("a"), Some("alternate"));
        history.submitted(Some("a"), Some("original"));
        assert!(history.pending.first().unwrap().changed);
        assert!(!history.pending.first().unwrap().unknown);
    }

    #[test]
    fn historical_equal_commits_do_not_prove_equal_evidence() {
        let mut history = StepHistory {
            commit: Some("a".into()),
            pending: vec![Rejection {
                date: String::new(),
                changed: false,
                unknown: true,
            }],
            ..StepHistory::default()
        };
        history.submitted(Some("a"), Some("newly captured"));
        assert!(!history.pending.first().unwrap().changed);
        assert!(history.pending.first().unwrap().unknown);
        history.submitted(Some("b"), None);
        assert!(history.pending.first().unwrap().changed);
    }
}
