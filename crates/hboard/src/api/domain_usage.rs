use std::collections::{BTreeMap, HashSet};

use hboard_core::engine::clock::format_epoch;
use hboard_core::engine::machine::Engine;
use hboard_core::store::StoreError;
use serde::Serialize;

#[derive(Default, Serialize)]
struct Counters {
    calls: i64,
    tokens_input: i64,
    tokens_output: i64,
}

#[derive(Default, Serialize)]
struct Day {
    runs: u64,
    roles: BTreeMap<String, Counters>,
}

#[derive(Serialize)]
pub(super) struct Usage<'a> {
    domain: &'a str,
    days: BTreeMap<String, Day>,
}

pub(super) fn read<'a>(engine: &Engine, domain: &'a str) -> Result<Usage<'a>, StoreError> {
    let store = &engine.store;
    let default_domain = &engine.config.board.domains.default_domain;
    let now = engine.clock.now_epoch();
    let mut days: BTreeMap<_, _> = (0..30)
        .map(|offset| {
            let date = format_epoch(now.saturating_sub(offset * 86_400));
            (date.chars().take(10).collect::<String>(), Day::default())
        })
        .collect();
    let since = format_epoch(now.saturating_sub(29 * 86_400));
    let since_day: String = since.chars().take(10).collect();
    for row in
        store.list_domain_usage_days(&engine.config.project, domain, default_domain, &since_day)?
    {
        if let Some(day) = days.get_mut(&row.day) {
            day.roles.insert(
                row.role,
                Counters {
                    calls: row.calls,
                    tokens_input: row.tokens_input,
                    tokens_output: row.tokens_output,
                },
            );
        }
    }
    let records: HashSet<_> = store
        .list_domain_records(&engine.config.project, domain, None, None)?
        .into_iter()
        .map(|record| record.id)
        .collect();
    for run in store.list_runs()? {
        if !records.contains(&run.record_id) {
            continue;
        }
        if let Some(day) = run.created_at.get(..10).and_then(|date| days.get_mut(date)) {
            day.runs += 1;
        }
    }
    Ok(Usage { domain, days })
}
