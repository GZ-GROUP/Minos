CREATE TABLE IF NOT EXISTS settings (
  key TEXT PRIMARY KEY,
  value TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS servers (
  id TEXT PRIMARY KEY,
  name TEXT NOT NULL,
  host TEXT NOT NULL,
  port INTEGER NOT NULL DEFAULT 22,
  username TEXT NOT NULL,
  auth_kind TEXT NOT NULL DEFAULT 'password',
  secret_label TEXT,
  os_hint TEXT,
  created_at INTEGER NOT NULL,
  updated_at INTEGER NOT NULL
);

CREATE UNIQUE INDEX IF NOT EXISTS servers_name_ci ON servers(lower(trim(name)));

CREATE TABLE IF NOT EXISTS sessions (
  id TEXT PRIMARY KEY,
  server_id TEXT NOT NULL REFERENCES servers(id) ON DELETE CASCADE,
  hostname TEXT,
  os_name TEXT,
  started_at INTEGER NOT NULL,
  ended_at INTEGER,
  status TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS events (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  session_id TEXT NOT NULL REFERENCES sessions(id) ON DELETE CASCADE,
  server_id TEXT NOT NULL REFERENCES servers(id) ON DELETE CASCADE,
  timestamp INTEGER NOT NULL,
  kind TEXT NOT NULL,
  description TEXT NOT NULL,
  result TEXT NOT NULL CHECK (result IN ('ok','error')),
  detail TEXT
);

CREATE TABLE IF NOT EXISTS backups (
  id TEXT PRIMARY KEY,
  server_id TEXT NOT NULL REFERENCES servers(id) ON DELETE CASCADE,
  session_id TEXT REFERENCES sessions(id) ON DELETE SET NULL,
  name TEXT NOT NULL,
  source_path TEXT NOT NULL,
  local_dir TEXT NOT NULL,
  size_bytes INTEGER,
  sha256 TEXT,
  created_at INTEGER NOT NULL
);

CREATE INDEX IF NOT EXISTS events_session_idx ON events(session_id);
CREATE INDEX IF NOT EXISTS events_server_idx ON events(server_id);
CREATE INDEX IF NOT EXISTS sessions_server_idx ON sessions(server_id);
CREATE INDEX IF NOT EXISTS backups_server_idx ON backups(server_id);
