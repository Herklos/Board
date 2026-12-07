//! H10: NDJSON export. `hboard export --project NAME --out DIR [--since SEQ]`
//! writes one JSON object per line (UTF-8, \n line ends, keys in a fixed
//! order, records by id, events by seq) for events, records, runs, steps,
//! verdicts, approvals, facts and sessions, plus manifest.json with the
//! schema version, `exported_at`, project, row counts and the SHA-256 of each
//! file. Token hashes and secrets are never exported (the agents table is
//! not exported at all). --since limits events only.

use crate::RecordOutput;
use hboard_core::engine::clock::{format_epoch, Clock};
use hboard_core::engine::machine::Engine;
use hboard_core::store::{Event, Record, Store};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};

/// Result of one export: the written files and the manifest object.
#[derive(Debug)]
pub struct Manifest {
    /// Each written file as (name, row count, sha256 hex).
    pub files: Vec<(String, usize, String)>,
    /// The manifest object written to `manifest.json`.
    pub value: Value,
}

fn write_ndjson<T: serde::Serialize>(path: &Path, rows: &[T]) -> Result<(usize, String), String> {
    let mut s = String::new();
    for r in rows {
        s.push_str(&serde_json::to_string(r).map_err(|e| e.to_string())?);
        s.push('\n');
    }
    let bytes = s.as_bytes();
    let mut h = Sha256::new();
    h.update(bytes);
    let digest = hex::encode(h.finalize());
    std::fs::write(path, bytes).map_err(|e| e.to_string())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))
            .map_err(|e| e.to_string())?;
    }
    Ok((rows.len(), digest))
}

fn row<T: serde::Serialize>(v: &T) -> Value {
    serde_json::to_value(v).unwrap_or(Value::Null)
}

/// Field containing an internal fingerprint of unpublished memory text.
pub(crate) fn memory_event_fingerprint(kind: &str) -> Option<&'static str> {
    match kind {
        "submit" => Some("evidence_digest"),
        "freeze" => Some("digest"),
        "refreeze" => Some("frozen_digest"),
        _ => None,
    }
}

/// Keep the event receipt but omit the draft fingerprint.
pub(crate) fn redact_memory_event(event: &mut Event) {
    let Some(field) = memory_event_fingerprint(&event.kind) else {
        return;
    };
    if let Some(raw) = &mut event.result_json {
        if let Ok(Value::Object(mut fields)) = serde_json::from_str::<Value>(raw) {
            if fields.remove(field).is_some() {
                *raw = Value::Object(fields).to_string();
            }
        } else {
            event.result_json = None;
        }
    }
}

/// Export one project. `since` filters events only (seq > since).
///
/// # Errors
///
/// Returns a string when the output directory or a file cannot be written,
/// permissions cannot be set, or a store read fails.
#[expect(
    clippy::too_many_lines,
    reason = "the export writes one file per table in a fixed order"
)]
pub fn export_project(
    store: &dyn Store,
    project: &str,
    out_dir: &Path,
    since: Option<i64>,
    exported_at: &str,
    schema_version: i64,
) -> Result<Manifest, String> {
    let records: Vec<Record> = store
        .list_records(&hboard_core::store::RecordFilter::default())
        .map_err(|e| e.to_string())?
        .into_iter()
        .filter(|r| r.project == project)
        .collect();
    let mut records = records;
    for record in records.iter_mut().filter(|record| record.kind == "memory") {
        Engine::project_memory(store, record).map_err(|error| error.to_string())?;
    }
    records.sort_by(|a, b| a.id.cmp(&b.id));
    let memory_ids: std::collections::HashSet<&str> = records
        .iter()
        .filter(|record| record.kind == "memory")
        .map(|record| record.id.as_str())
        .collect();
    let record_ids: std::collections::HashSet<&str> =
        records.iter().map(|r| r.id.as_str()).collect();

    let runs: Vec<Value> = store
        .list_runs()
        .map_err(|e| e.to_string())?
        .into_iter()
        .filter(|r| record_ids.contains(r.record_id.as_str()))
        .map(|r| row(&r))
        .collect();
    let run_ids: std::collections::HashSet<String> = store
        .list_runs()
        .map_err(|e| e.to_string())?
        .into_iter()
        .map(|r| r.id)
        .collect();

    let mut steps: Vec<Value> = Vec::new();
    for st in [
        "queued",
        "leased",
        "awaiting_approval",
        "accepted",
        "rejected",
        "needs_check",
        "held",
        "done",
        "blocked",
        "failed",
    ] {
        for mut s in store
            .list_steps_by_state(project, st)
            .map_err(|e| e.to_string())?
        {
            if memory_ids.contains(s.record_id.as_str()) {
                s.payload_json = None;
            }
            steps.push(row(&s));
        }
    }
    steps.sort_by(|a, b| {
        a["id"]
            .as_str()
            .unwrap_or("")
            .cmp(b["id"].as_str().unwrap_or(""))
    });
    let step_ids: std::collections::HashSet<String> = store
        .list_all_verdicts()
        .map_err(|e| e.to_string())?
        .iter()
        .map(|v| v.step_id.clone())
        .collect();
    let _ = &step_ids;

    let verdicts: Vec<Value> = store
        .list_all_verdicts()
        .map_err(|e| e.to_string())?
        .into_iter()
        .filter(|v| record_ids.contains(v.record_id.as_str()))
        .map(|mut verdict| {
            if memory_ids.contains(verdict.record_id.as_str()) {
                verdict.digest.clear();
            }
            row(&verdict)
        })
        .collect();
    let approvals: Vec<Value> = store
        .list_all_approvals()
        .map_err(|e| e.to_string())?
        .into_iter()
        .filter(|a| {
            store
                .get_step(&a.step_id)
                .is_ok_and(|s| record_ids.contains(s.record_id.as_str()))
        })
        .map(|a| row(&a))
        .collect();
    let mut facts: Vec<Value> = Vec::new();
    for r in &records {
        for f in store
            .list_facts_for_record(&r.id)
            .map_err(|e| e.to_string())?
        {
            facts.push(row(&f));
        }
    }
    facts.sort_by(|a, b| {
        a["id"]
            .as_str()
            .unwrap_or("")
            .cmp(b["id"].as_str().unwrap_or(""))
    });
    let sessions: Vec<Value> = store
        .list_sessions()
        .map_err(|e| e.to_string())?
        .into_iter()
        .map(|s| row(&s))
        .collect();

    // Events by seq, optionally filtered by --since (events only).
    let mut events: Vec<Value> = Vec::new();
    let mut from = since.unwrap_or(0);
    loop {
        let batch = store
            .list_events_since(project, from)
            .map_err(|e| e.to_string())?;
        if batch.is_empty() {
            break;
        }
        from = match batch.last() {
            Some(e) => e.seq,
            None => break,
        };
        for mut e in batch {
            if e.record_id
                .as_deref()
                .is_some_and(|id| memory_ids.contains(id))
            {
                redact_memory_event(&mut e);
            }
            events.push(row(&e));
        }
        from += 1;
    }

    let record_rows: Vec<_> = records.iter().map(RecordOutput).collect();
    if out_dir.extension().is_some_and(|ext| ext == "json") {
        if let Some(parent) = out_dir.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
            }
        }
        let body = json!({
            "schema_version": schema_version,
            "exported_at": exported_at,
            "project": project,
            "records": record_rows,
            "runs": runs,
            "steps": steps,
            "verdicts": verdicts,
            "approvals": approvals,
            "facts": facts,
            "sessions": sessions,
            "events": events,
        });
        let text = serde_json::to_string_pretty(&body).map_err(|e| e.to_string())?;
        std::fs::write(out_dir, text.as_bytes()).map_err(|e| {
            format!(
                "{}: E-CLI-004: {e} -> choose a file path for --out",
                out_dir.display()
            )
        })?;
        return Ok(Manifest {
            files: vec![(
                out_dir.file_name().map_or_else(
                    || "export.json".to_string(),
                    |name| name.to_string_lossy().into_owned(),
                ),
                records.len(),
                String::new(),
            )],
            value: body,
        });
    }
    std::fs::create_dir_all(out_dir).map_err(|e| e.to_string())?;
    let (count, digest) = write_ndjson(&out_dir.join("records.ndjson"), &record_rows)?;
    let mut files = vec![("records.ndjson".into(), count, digest)];
    let mut write = |name: &str, rows: &[Value]| -> Result<(), String> {
        let p = out_dir.join(name);
        let (n, d) = write_ndjson(&p, rows)?;
        files.push((name.to_string(), n, d));
        Ok(())
    };
    write("runs.ndjson", &runs)?;
    let _ = run_ids;
    write("steps.ndjson", &steps)?;
    write("verdicts.ndjson", &verdicts)?;
    write("approvals.ndjson", &approvals)?;
    write("facts.ndjson", &facts)?;
    write("sessions.ndjson", &sessions)?;
    write("events.ndjson", &events)?;

    let manifest = json!({
        "schema_version": schema_version,
        "exported_at": exported_at,
        "project": project,
        "row_counts": {
            "records": records.len(),
            "runs": runs.len(),
            "steps": steps.len(),
            "verdicts": verdicts.len(),
            "approvals": approvals.len(),
            "facts": facts.len(),
            "sessions": sessions.len(),
            "events": events.len(),
        },
        "files": files.iter().map(|(n, _, d)| json!({"name": n, "sha256": d})).collect::<Vec<_>>(),
    });
    let mpath = out_dir.join("manifest.json");
    let mut mtext = serde_json::to_string_pretty(&manifest).map_err(|e| e.to_string())?;
    mtext.push('\n');
    std::fs::write(&mpath, mtext.as_bytes()).map_err(|e| e.to_string())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&mpath, std::fs::Permissions::from_mode(0o600))
            .map_err(|e| e.to_string())?;
    }
    Ok(Manifest {
        files,
        value: manifest,
    })
}

/// Convenience for the CLI: `exported_at` from a clock.
///
/// # Errors
///
/// Returns a string when `export_project` cannot write the files or read the store.
pub fn export_with_clock(
    store: &dyn Store,
    project: &str,
    out_dir: &Path,
    since: Option<i64>,
    clock: &dyn Clock,
    schema_version: i64,
) -> Result<Manifest, String> {
    let _ = format_epoch(0);
    export_project(
        store,
        project,
        out_dir,
        since,
        &clock.now_string(),
        schema_version,
    )
}

/// Default output dir name.
#[must_use]
pub fn default_out(project: &str) -> PathBuf {
    PathBuf::from(format!("hboard-export-{project}"))
}

/// Validate an inclusive UTC date and return its midnight timestamp.
///
/// # Errors
///
/// Returns an error when the input is not a calendar date in YYYY-MM-DD format.
pub fn evals_since(date: &str) -> Result<String, String> {
    use hboard_core::engine::clock::parse_epoch;

    let midnight = format!("{date}T00:00:00Z");
    if date.len() == 10 && format_epoch(parse_epoch(&midnight)) == midnight {
        Ok(midnight)
    } else {
        Err("--since must be a valid UTC date (YYYY-MM-DD)".into())
    }
}

/// Remove credential-shaped text from an exported field. Generated `HBoard`
/// credentials use hex, with role tokens and session IDs carrying prefixes.
fn eval_text(text: &str) -> &str {
    let lowercase = text.to_ascii_lowercase();
    let credential = lowercase.contains("bearer ")
        || lowercase.contains("-----begin ")
        || lowercase
            .split(|c: char| !c.is_ascii_alphanumeric() && c != '-' && c != '_')
            .any(|word| {
                word.starts_with("hb-")
                    || word.starts_with("sess-")
                    || (word.len() >= 16
                        && [
                            "akia",
                            "asia",
                            "aiza",
                            "xox",
                            "ghp_",
                            "gho_",
                            "ghu_",
                            "ghs_",
                            "ghr_",
                            "github_pat_",
                            "sk_",
                            "sk-",
                            "eyj",
                        ]
                        .iter()
                        .any(|prefix| word.starts_with(prefix)))
            })
        || lowercase
            .split(|c: char| !c.is_ascii_hexdigit())
            .any(|word| word.len() >= 32);
    if credential {
        "[redacted]"
    } else {
        text
    }
}

fn eval_field(fields: &Value, key: &str) -> Option<String> {
    fields.get(key)?.as_str().map(eval_text).map(str::to_owned)
}

#[derive(serde::Serialize)]
struct EvalRecord<'a> {
    record_id: &'a str,
    domain: &'a str,
    title: Option<String>,
    criterion: Option<String>,
    created_at: &'a str,
}

impl<'a> EvalRecord<'a> {
    fn new(record: &'a Record, domain: &'a str, fields: &Value) -> Self {
        Self {
            record_id: eval_text(&record.id),
            domain: eval_text(domain),
            title: eval_field(fields, "title"),
            criterion: eval_field(fields, "criterion"),
            created_at: &record.created_at,
        }
    }

    fn rejection(&self, role: &str, step: &str, at: &str, reason: Option<&str>) -> Value {
        json!({
            "kind": "rejection",
            "record": self,
            "role": eval_text(role),
            "step": eval_text(step),
            "rejected_at": at,
            "reason": reason.map(eval_text),
        })
    }
}

/// Collect evaluation examples in record ID and decision time order.
///
/// # Errors
///
/// Returns an error if a store read fails or a matching record has invalid fields.
pub fn eval_rows(
    store: &dyn Store,
    project: &str,
    domain: &str,
    since: Option<&str>,
    include_papercuts: bool,
) -> Result<Vec<Value>, String> {
    let mut records = store
        .list_records(&hboard_core::store::RecordFilter::default())
        .map_err(|e| e.to_string())?;
    records.retain(|record| {
        record.project == project
            && record.kind != "memory"
            && record.domains.iter().any(|d| d == domain)
            && (include_papercuts || record.kind != "papercut")
    });
    records.sort_by(|a, b| a.id.cmp(&b.id));
    if records.is_empty() {
        return Ok(Vec::new());
    }

    let in_range = |at: &str| since.is_none_or(|cutoff| at >= cutoff);
    let mut declines = std::collections::BTreeMap::<String, Vec<(String, String)>>::new();
    for event in store
        .list_events_since(project, 0)
        .map_err(|e| e.to_string())?
    {
        if !matches!(event.kind.as_str(), "approval_decided" | "gate_decision")
            || !in_range(&event.at)
        {
            continue;
        }
        let (Some(record_id), Some(result)) = (event.record_id, event.result_json) else {
            continue;
        };
        let result: Value = serde_json::from_str(&result).map_err(|e| e.to_string())?;
        if result.get("state").and_then(Value::as_str) == Some("declined") {
            if let Some(id) = result.get("approval_id").and_then(Value::as_str) {
                declines
                    .entry(record_id)
                    .or_default()
                    .push((event.at, id.into()));
            }
        }
    }

    let mut rows = Vec::new();
    for record in records {
        let fields: Value = serde_json::from_str(&record.fields_json).map_err(|e| e.to_string())?;
        let item = EvalRecord::new(&record, domain, &fields);
        let mut rejections = Vec::new();
        for verdict in store
            .list_verdicts_for_record(&record.id)
            .map_err(|e| e.to_string())?
        {
            if verdict.decision != "reject" || !in_range(&verdict.created_at) {
                continue;
            }
            let step = store
                .get_step(&verdict.step_id)
                .map_err(|e| e.to_string())?;
            let role = match store.get_session(&verdict.verifier_session) {
                Ok(session) => session.role,
                Err(hboard_core::store::StoreError::NotFound(_)) => "verifier".into(),
                Err(error) => return Err(error.to_string()),
            };
            let row = item.rejection(
                &role,
                &step.name,
                &verdict.created_at,
                verdict.note.as_deref().or(verdict.reason_code.as_deref()),
            );
            rejections.push((verdict.created_at, verdict.id, row));
        }
        for (at, id) in declines.remove(&record.id).unwrap_or_default() {
            let approval = store.get_approval(&id).map_err(|e| e.to_string())?;
            let step = store
                .get_step(&approval.step_id)
                .map_err(|e| e.to_string())?;
            let row = item.rejection("owner", &step.name, &at, approval.note.as_deref());
            rejections.push((at, id, row));
        }
        rejections.sort_by(|a, b| (&a.0, &a.1).cmp(&(&b.0, &b.1)));
        rows.extend(rejections.into_iter().map(|(_, _, row)| row));

        if record.kind == "papercut" && in_range(&record.created_at) {
            rows.push(json!({
                "kind": "papercut",
                "record": item,
                "step": eval_field(&fields, "skill_or_step"),
                "reason": eval_field(&fields, "what_happened"),
            }));
        }
    }
    Ok(rows)
}

#[cfg(test)]
mod tests {
    use super::export_with_clock;
    use hboard_core::engine::clock::real_clock;

    #[test]
    fn json_out_path_writes_a_file() {
        let dir = std::env::temp_dir().join(format!("hboard-export-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let db = dir.join("p.db");
        let store = hboard_sqlite::SqliteStore::open(db.to_str().unwrap()).unwrap();
        let out = dir.join("x.json");
        let schema = store.schema_version().unwrap();
        export_with_clock(&store, "p", &out, None, real_clock().as_ref(), schema).unwrap();
        assert!(out.is_file());
        let text = std::fs::read_to_string(&out).unwrap();
        assert!(text.contains("\"project\": \"p\""));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
