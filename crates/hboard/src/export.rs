//! H10: NDJSON export. `hboard export --project NAME --out DIR [--since SEQ]`
//! writes one JSON object per line (UTF-8, \n line ends, keys in a fixed
//! order, records by id, events by seq) for events, records, runs, steps,
//! verdicts, approvals, facts and sessions, plus manifest.json with the
//! schema version, `exported_at`, project, row counts and the SHA-256 of each
//! file. Token hashes and secrets are never exported (the agents table is
//! not exported at all). --since limits events only.

use hboard_core::engine::clock::{format_epoch, Clock};
use hboard_core::store::{Record, Store};
use serde::ser::SerializeMap as _;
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

struct ExportRecord<'a>(&'a Record);

impl serde::Serialize for ExportRecord<'_> {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let value = serde_json::to_value(self.0).map_err(serde::ser::Error::custom)?;
        let fields = value
            .as_object()
            .ok_or_else(|| serde::ser::Error::custom("expected a record object"))?;
        let mut map = serializer.serialize_map(Some(fields.len()))?;
        for (key, value) in fields {
            if key != "domains" {
                map.serialize_entry(key, value)?;
            }
        }
        map.serialize_entry("domains", &self.0.domains)?;
        map.end()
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
    std::fs::create_dir_all(out_dir).map_err(|e| e.to_string())?;
    let records: Vec<Record> = store
        .list_records(&hboard_core::store::RecordFilter::default())
        .map_err(|e| e.to_string())?
        .into_iter()
        .filter(|r| r.project == project)
        .collect();
    let mut records = records;
    records.sort_by(|a, b| a.id.cmp(&b.id));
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
        for s in store
            .list_steps_by_state(project, st)
            .map_err(|e| e.to_string())?
        {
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
        .map(|v| row(&v))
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
        for e in batch {
            events.push(row(&e));
        }
        from += 1;
    }

    let record_rows: Vec<_> = records.iter().map(ExportRecord).collect();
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
