CREATE TABLE IF NOT EXISTS server_snapshots (
  server_id TEXT PRIMARY KEY REFERENCES servers(id) ON DELETE CASCADE,
  cpu_percent REAL,
  ram_used_bytes INTEGER,
  ram_total_bytes INTEGER,
  ram_available_bytes INTEGER,
  disk_used_bytes INTEGER,
  disk_total_bytes INTEGER,
  disk_mount TEXT,
  sampled_at INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS pending_activity (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  server_id TEXT NOT NULL REFERENCES servers(id) ON DELETE CASCADE,
  session_id TEXT NOT NULL,
  student_id TEXT NOT NULL,
  timestamp INTEGER NOT NULL,
  timezone TEXT NOT NULL,
  kind TEXT NOT NULL,
  description TEXT NOT NULL,
  result TEXT NOT NULL,
  detail TEXT,
  synced INTEGER NOT NULL DEFAULT 0
);

CREATE INDEX IF NOT EXISTS pending_activity_server_idx ON pending_activity(server_id, synced);
