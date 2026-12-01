-- Legacy devices database (schema version 1 tables, no schema_migrations
-- rows), with one device and one used pair code. Regenerate by applying
-- DEVICES_V1 from crates/hboard-sqlite/src/devices.rs plus these rows.
CREATE TABLE meta (key TEXT PRIMARY KEY, value TEXT NOT NULL);
CREATE TABLE devices (id TEXT PRIMARY KEY, label TEXT NOT NULL, token_hash TEXT NOT NULL UNIQUE,
  created_at TEXT NOT NULL, last_seen TEXT, revoked_at TEXT);
CREATE TABLE pair_codes (code_hash TEXT PRIMARY KEY, label TEXT NOT NULL,
  created_at TEXT NOT NULL, expires_at TEXT NOT NULL, used_at TEXT);
INSERT INTO devices (id, label, token_hash, created_at, last_seen, revoked_at)
  VALUES ('dev-legacy', 'legacy phone', 'cafe1234', '1700000000', '1700000100', NULL);
INSERT INTO pair_codes (code_hash, label, created_at, expires_at, used_at)
  VALUES ('beef5678', 'legacy code', '1700000000', '1700000300', '1700000050');
