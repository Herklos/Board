CREATE TABLE IF NOT EXISTS records (
  id TEXT PRIMARY KEY, project TEXT NOT NULL, kind TEXT NOT NULL,
  status TEXT NOT NULL, fields_json TEXT NOT NULL, links_json TEXT NOT NULL DEFAULT '[]',
  team TEXT, workflow TEXT, run_id TEXT, frozen_digest TEXT, hold_json TEXT,
  version INTEGER NOT NULL DEFAULT 1, created_at TEXT NOT NULL, updated_at TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS runs (
  id TEXT PRIMARY KEY, record_id TEXT NOT NULL, workflow TEXT NOT NULL,
  yaml_snapshot TEXT NOT NULL, yaml_hash TEXT NOT NULL, state TEXT NOT NULL,
  created_at TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS steps (
  id TEXT PRIMARY KEY, run_id TEXT NOT NULL, record_id TEXT NOT NULL, flow_index INTEGER NOT NULL,
  role TEXT NOT NULL, team TEXT NOT NULL, state TEXT NOT NULL,
  attempt INTEGER NOT NULL DEFAULT 0, max_attempts INTEGER NOT NULL,
  lease_owner TEXT, lease_expires_at TEXT, last_activity_at TEXT,
  next_run_at TEXT, commit_sha TEXT, payload_json TEXT
);
CREATE TABLE IF NOT EXISTS verdicts (
  id TEXT PRIMARY KEY, step_id TEXT NOT NULL, record_id TEXT NOT NULL,
  decision TEXT NOT NULL, reason_code TEXT, failing_clause TEXT, note TEXT,
  commit_sha TEXT NOT NULL, digest TEXT NOT NULL, verifier_session TEXT NOT NULL, created_at TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS events (
  seq INTEGER PRIMARY KEY AUTOINCREMENT, at TEXT NOT NULL, project TEXT NOT NULL,
  record_id TEXT, step_id TEXT, session_id TEXT, kind TEXT NOT NULL,
  idempotency_key TEXT, result_json TEXT
);
CREATE UNIQUE INDEX IF NOT EXISTS events_idem ON events(idempotency_key) WHERE idempotency_key IS NOT NULL;
CREATE TABLE IF NOT EXISTS approvals (id TEXT PRIMARY KEY, step_id TEXT NOT NULL, summary TEXT NOT NULL,
  summary_hash TEXT NOT NULL, state TEXT NOT NULL, decided_by TEXT, decided_at TEXT, note TEXT);
CREATE TABLE IF NOT EXISTS agents (id TEXT PRIMARY KEY, role TEXT NOT NULL, machine TEXT NOT NULL,
  token_hash TEXT NOT NULL UNIQUE, last_seen_at TEXT);
CREATE TABLE IF NOT EXISTS sessions (id TEXT PRIMARY KEY, agent_id TEXT NOT NULL, role TEXT NOT NULL, team TEXT NOT NULL,
  harness TEXT NOT NULL, model TEXT NOT NULL, model_family TEXT NOT NULL, machine TEXT NOT NULL,
  joined_at TEXT NOT NULL, last_call_at TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS schedules (id TEXT PRIMARY KEY, workflow TEXT NOT NULL, cron TEXT NOT NULL,
  next_fire_at TEXT NOT NULL, catch_up TEXT NOT NULL DEFAULT 'skip');
CREATE TABLE IF NOT EXISTS holds (target TEXT PRIMARY KEY, reason TEXT NOT NULL, who TEXT NOT NULL, since TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS facts (id TEXT PRIMARY KEY, record_id TEXT NOT NULL, kind TEXT NOT NULL, author_session TEXT NOT NULL,
  text TEXT NOT NULL, supersedes TEXT, created_at TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS landing_leases (project TEXT NOT NULL, trunk TEXT NOT NULL, holder_session TEXT,
  lease_expires_at TEXT, PRIMARY KEY (project, trunk));
INSERT INTO records (id, project, kind, status, fields_json, links_json, team, workflow, run_id, frozen_digest, hold_json, version, created_at, updated_at)
VALUES ('default#1', 'default', 'task', 'open', '{"title":"legacy row"}', '[]', 'implementation', 'coding-task', NULL, NULL, NULL, 1, '2026-11-30T00:00:00Z', '2026-11-30T00:00:00Z');
INSERT INTO agents (id, role, machine, token_hash, last_seen_at)
VALUES ('builder-laptop', 'builder', 'laptop', 'deadbeef', NULL);
