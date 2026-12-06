use std::collections::BTreeMap;
use std::io;
use std::path::Path;

use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest as _, Sha256};

use super::super::{durable, Failure};
use super::{id_of, string, PROTOCOL};

const STORAGE: Failure = Failure::OpenCode("E-RUN-100");
pub(in crate::runner) const LIMIT: Failure = Failure::OpenCode("E-RUN-140");

#[derive(Default, Deserialize, Serialize)]
pub(super) struct Usage {
    day: u64,
    total: u64,
    session: String,
    messages: BTreeMap<String, Sample>,
}

#[derive(Default, Deserialize, Serialize)]
struct Sample {
    tokens: u64,
    cost: f64,
}

impl Usage {
    pub(super) fn load(path: &Path) -> Result<Self, Failure> {
        match durable::read_private(path) {
            Ok(body) => serde_json::from_slice(&body).map_err(|_redacted| STORAGE),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Self::default()),
            Err(_) => Err(STORAGE),
        }
    }

    pub(super) fn check(&self, now: u64, limit: Option<u64>) -> Result<(), Failure> {
        if now / 86_400 <= self.day && limit.is_some_and(|cap| self.total >= cap) {
            Err(LIMIT)
        } else {
            Ok(())
        }
    }

    pub(super) fn record(
        &mut self,
        path: &Path,
        now: u64,
        session: &str,
        messages: &Value,
    ) -> Result<f64, Failure> {
        let day = now / 86_400;
        if day > self.day {
            self.day = day;
            self.total = 0;
        }
        let session = digest(session);
        if session != self.session {
            self.messages.clear();
            self.session = session;
        }
        let mut tokens = 0_u64;
        let mut cost = 0.0_f64;
        for message in messages.as_array().ok_or(PROTOCOL)? {
            let Some(info) = message
                .get("info")
                .filter(|info| string(info, "role") == Some("assistant"))
            else {
                continue;
            };
            let steps = message
                .get("parts")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter(|part| string(part, "type") == Some("step-finish"));
            let from_steps = steps.fold(Sample::default(), |mut sum, step| {
                sum.tokens = sum.tokens.saturating_add(count(step));
                sum.cost = (sum.cost + reported_cost(step)).min(f64::MAX);
                sum
            });
            let count = count(info).max(from_steps.tokens);
            let reported_cost = reported_cost(info).max(from_steps.cost);
            if count == 0 && reported_cost == 0.0 {
                continue;
            }
            let sample = self.messages.entry(digest(&id_of(info)?)).or_default();
            tokens = tokens.saturating_add(count.saturating_sub(sample.tokens));
            cost = (cost + (reported_cost - sample.cost).max(0.0)).min(f64::MAX);
            sample.tokens = sample.tokens.max(count);
            sample.cost = sample.cost.max(reported_cost);
        }
        if tokens != 0 || cost != 0.0 {
            self.total = self.total.saturating_add(tokens);
            let body = serde_json::to_vec(self).map_err(|_redacted| STORAGE)?;
            durable::atomic(path, &body).map_err(|_redacted| STORAGE)?;
        }
        Ok(cost)
    }
}

fn count(value: &Value) -> u64 {
    let Some(tokens) = value.get("tokens") else {
        return 0;
    };
    ["input", "output", "reasoning"]
        .into_iter()
        .filter_map(|field| tokens.get(field).and_then(Value::as_u64))
        .chain(
            ["read", "write"]
                .into_iter()
                .filter_map(|field| tokens.get("cache")?.get(field).and_then(Value::as_u64)),
        )
        .fold(0_u64, u64::saturating_add)
}

fn reported_cost(value: &Value) -> f64 {
    value
        .get("cost")
        .and_then(Value::as_f64)
        .filter(|n| *n >= 0.0)
        .unwrap_or_default()
}

fn digest(id: &str) -> String {
    hex::encode(Sha256::digest(id.as_bytes()))
}
