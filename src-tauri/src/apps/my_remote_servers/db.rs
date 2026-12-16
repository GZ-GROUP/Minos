//! SQLite persistence for servers, sessions, events and backups.

use std::collections::HashMap;
use std::fs;
use std::path::Path;
use std::sync::{Mutex, MutexGuard};
use std::time::{SystemTime, UNIX_EPOCH};

use rusqlite::{Connection, OptionalExtension, params};
use uuid::Uuid;

use super::error::RemoteError;
use super::models::{
    BackupMeta, ConnectionState, EventRecord, HistoryFilter, HistorySession, MetricSample,
    ServerInput, ServerRecord, ServerSnapshot, ServerStatus, SessionRecord, StudentProfile,
};
use crate::apps::error::{AppError, AppResult, ErrorCode};

const MIGRATION: &str = include_str!("migrations/001_init.sql");
const MIGRATION_002: &str = include_str!("migrations/002_semestral.sql");

pub fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis()
        .try_into()
        .unwrap_or(i64::MAX)
}

pub struct RemoteDb {
    conn: Mutex<Connection>,
}

impl RemoteDb {
    pub(crate) fn lock(&self) -> AppResult<MutexGuard<'_, Connection>> {
        self.conn
            .lock()
            .map_err(|_| AppError::new(ErrorCode::Io, "database lock poisoned"))
    }

    pub fn open(dir: &Path) -> AppResult<Self> {
        fs::create_dir_all(dir)?;
        let conn = Connection::open(dir.join("remote-servers.sqlite"))?;
        conn.execute_batch(MIGRATION)?;
        conn.execute_batch(MIGRATION_002)?;
        let has_protocol: bool = conn
            .prepare("PRAGMA table_info(servers)")?
            .query_map([], |row| row.get::<_, String>(1))?
            .filter_map(Result::ok)
            .any(|name| name == "protocol");
        if !has_protocol {
            conn.execute(
                "ALTER TABLE servers ADD COLUMN protocol TEXT NOT NULL DEFAULT 'ssh'",
                [],
            )?;
        }
        Ok(Self {
            conn: Mutex::new(conn),
        })
    }

    pub fn list_servers(
        &self,
        statuses: &HashMap<String, ServerStatus>,
    ) -> AppResult<Vec<ServerRecord>> {
        let conn = self.lock()?;
        let mut statement = conn.prepare(
            "SELECT id, name, host, port, username, auth_kind, secret_label, os_hint, created_at, updated_at, protocol
             FROM servers ORDER BY lower(name)",
        )?;
        let rows = statement.query_map([], |row| Ok(self.server_from_row(row, statuses)))?;
        rows.map(|row| row.map_err(AppError::from)).collect()
    }

    pub fn get_server(&self, id: &str) -> AppResult<ServerRecord> {
        let conn = self.lock()?;
        let mut statement = conn.prepare(
            "SELECT id, name, host, port, username, auth_kind, secret_label, os_hint, created_at, updated_at, protocol
             FROM servers WHERE id = ?1",
        )?;
        statement
            .query_row([id], |row| Ok(self.server_from_row(row, &HashMap::new())))
            .map_err(AppError::from)
    }

    fn server_from_row(
        &self,
        row: &rusqlite::Row<'_>,
        statuses: &HashMap<String, ServerStatus>,
    ) -> ServerRecord {
        let id: String = row.get(0).unwrap_or_default();
        let secret_label: Option<String> = row.get(6).unwrap_or(None);
        ServerRecord {
            id: id.clone(),
            name: row.get(1).unwrap_or_default(),
            host: row.get(2).unwrap_or_default(),
            port: row.get::<_, i64>(3).unwrap_or(22) as u16,
            username: row.get(4).unwrap_or_default(),
            protocol: row.get(10).unwrap_or_else(|_| "ssh".into()),
            auth_kind: row.get(5).unwrap_or_else(|_| "password".into()),
            has_secret: secret_label.is_some(),
            os_hint: row.get(7).unwrap_or(None),
            status: statuses.get(&id).copied().unwrap_or(ServerStatus::Offline),
            created_at: row.get(8).unwrap_or_default(),
            updated_at: row.get(9).unwrap_or_default(),
        }
    }

    pub fn save_server(
        &self,
        input: &ServerInput,
        existing_id: Option<&str>,
    ) -> Result<ServerRecord, RemoteError> {
        let name = super::validation::validate_name(&input.name)?;
        let host = super::validation::validate_hostname(&input.host)?;
        let protocol = match input.protocol.trim().to_ascii_lowercase().as_str() {
            "winrm" | "psrp" => "winrm",
            _ => "ssh",
        };
        let default_port = if protocol == "winrm" { 5985 } else { 22 };
        let port = super::validation::validate_port(input.port.unwrap_or(default_port))?;
        let username = input.username.trim().to_string();
        if username.is_empty() {
            return Err(AppError::new(
                crate::apps::error::ErrorCode::InvalidInput,
                "user is required",
            )
            .into());
        }

        let id = match existing_id {
            Some(id) => id.to_string(),
            None => Uuid::new_v4().to_string(),
        };
        let conn = self.lock()?;
        let duplicate: Option<String> = conn
            .query_row(
                "SELECT id FROM servers WHERE lower(trim(name)) = lower(trim(?1)) AND id <> ?2",
                params![name, id],
                |row| row.get(0),
            )
            .optional()?;
        if duplicate.is_some() {
            return Err(RemoteError::DuplicateName);
        }

        let now = now_ms();
        let secret_label: Option<String> = if input.password.as_ref().is_some_and(|p| !p.is_empty())
        {
            Some(format!("remote:{id}"))
        } else {
            None
        };

        let exists = conn
            .query_row("SELECT 1 FROM servers WHERE id=?1", [&id], |_| Ok(()))
            .optional()?
            .is_some();
        if exists {
            conn.execute(
                "UPDATE servers SET name=?2, host=?3, port=?4, username=?5, protocol=?6, secret_label=COALESCE(?7, secret_label), updated_at=?8
                 WHERE id=?1",
                params![id, name, host, port, username, protocol, secret_label, now],
            )?;
        } else {
            conn.execute(
                "INSERT INTO servers (id, name, host, port, username, protocol, auth_kind, secret_label, created_at, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, 'password', ?7, ?8, ?8)",
                params![id, name, host, port, username, protocol, secret_label, now],
            )?;
        }
        drop(conn);
        self.get_server(&id).map_err(RemoteError::App)
    }

    pub fn delete_server(&self, id: &str) -> AppResult<()> {
        self.lock()?
            .execute("DELETE FROM servers WHERE id=?1", [id])?;
        Ok(())
    }

    pub fn set_secret_label(&self, id: &str, present: bool) -> AppResult<()> {
        let label = if present {
            Some(format!("remote:{id}"))
        } else {
            None
        };
        self.lock()?.execute(
            "UPDATE servers SET secret_label=?2, updated_at=?3 WHERE id=?1",
            params![id, label, now_ms()],
        )?;
        Ok(())
    }

    pub fn set_os_hint(&self, id: &str, os: &str) -> AppResult<()> {
        self.lock()?
            .execute("UPDATE servers SET os_hint=?2 WHERE id=?1", params![id, os])?;
        Ok(())
    }

    pub fn create_session(&self, id: &str, server_id: &str) -> AppResult<()> {
        self.lock()?.execute(
            "INSERT INTO sessions (id, server_id, started_at, status) VALUES (?1, ?2, ?3, 'connecting')",
            params![id, server_id, now_ms()],
        )?;
        Ok(())
    }

    pub fn update_session_system(
        &self,
        id: &str,
        hostname: Option<&str>,
        os_name: Option<&str>,
    ) -> AppResult<()> {
        self.lock()?.execute(
            "UPDATE sessions SET hostname=?2, os_name=?3 WHERE id=?1",
            params![id, hostname, os_name],
        )?;
        Ok(())
    }

    pub fn finish_session(&self, id: &str, status: ConnectionState) -> AppResult<()> {
        let state = match status {
            ConnectionState::Connected => "connected",
            ConnectionState::Connecting => "connecting",
            ConnectionState::Error => "error",
            ConnectionState::Disconnected => "disconnected",
        };
        self.lock()?.execute(
            "UPDATE sessions SET ended_at=?2, status=?3 WHERE id=?1",
            params![id, now_ms(), state],
        )?;
        Ok(())
    }

    pub fn log_event(
        &self,
        session_id: &str,
        server_id: &str,
        kind: &str,
        description: &str,
        result: &str,
        detail: Option<&str>,
    ) -> AppResult<()> {
        self.lock()?.execute(
            "INSERT INTO events (session_id, server_id, timestamp, kind, description, result, detail)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![
                session_id,
                server_id,
                now_ms(),
                kind,
                description,
                result,
                detail
            ],
        )?;
        Ok(())
    }

    pub fn history(&self, filter: &HistoryFilter) -> AppResult<Vec<HistorySession>> {
        let mut sessions = Vec::new();
        {
            let conn = self.lock()?;
            let mut statement = conn.prepare(
                "SELECT s.id, s.server_id, sv.name, s.hostname, s.os_name, s.started_at, s.ended_at, s.status
                 FROM sessions s JOIN servers sv ON sv.id = s.server_id
                 ORDER BY s.started_at DESC",
            )?;
            let rows = statement.query_map([], |row| {
                let status: String = row.get(7).unwrap_or_else(|_| "disconnected".into());
                Ok(SessionRecord {
                    id: row.get(0).unwrap_or_default(),
                    server_id: row.get(1).unwrap_or_default(),
                    server_name: row.get(2).unwrap_or_default(),
                    hostname: row.get(3).unwrap_or(None),
                    os_name: row.get(4).unwrap_or(None),
                    started_at: row.get(5).unwrap_or_default(),
                    ended_at: row.get(6).unwrap_or(None),
                    status: match status.as_str() {
                        "connected" => ConnectionState::Connected,
                        "connecting" => ConnectionState::Connecting,
                        "error" => ConnectionState::Error,
                        _ => ConnectionState::Disconnected,
                    },
                })
            })?;
            for row in rows {
                let session = row?;
                if filter
                    .server_id
                    .as_ref()
                    .is_some_and(|id| id != &session.server_id)
                {
                    continue;
                }
                if filter
                    .session_id
                    .as_ref()
                    .is_some_and(|id| id != &session.id)
                {
                    continue;
                }
                if filter.from_ms.is_some_and(|from| session.started_at < from) {
                    continue;
                }
                if filter.to_ms.is_some_and(|to| session.started_at > to) {
                    continue;
                }
                sessions.push(session);
            }
        }

        let mut events: Vec<EventRecord> = Vec::new();
        {
            let conn = self.lock()?;
            let mut statement = conn.prepare(
                "SELECT id, session_id, server_id, timestamp, kind, description, result, detail
                 FROM events ORDER BY timestamp ASC",
            )?;
            let rows = statement.query_map([], |row| {
                Ok(EventRecord {
                    id: row.get(0).unwrap_or_default(),
                    session_id: row.get(1).unwrap_or_default(),
                    server_id: row.get(2).unwrap_or_default(),
                    timestamp: row.get(3).unwrap_or_default(),
                    kind: row.get(4).unwrap_or_default(),
                    description: row.get(5).unwrap_or_default(),
                    result: row.get(6).unwrap_or_default(),
                    detail: row.get(7).unwrap_or(None),
                })
            })?;
            for row in rows {
                let event = row?;
                if filter
                    .server_id
                    .as_ref()
                    .is_some_and(|id| id != &event.server_id)
                {
                    continue;
                }
                if filter
                    .session_id
                    .as_ref()
                    .is_some_and(|id| id != &event.session_id)
                {
                    continue;
                }
                if filter.kind.as_ref().is_some_and(|kind| kind != &event.kind) {
                    continue;
                }
                if filter
                    .result
                    .as_ref()
                    .is_some_and(|result| result != &event.result)
                {
                    continue;
                }
                if filter.from_ms.is_some_and(|from| event.timestamp < from) {
                    continue;
                }
                if filter.to_ms.is_some_and(|to| event.timestamp > to) {
                    continue;
                }
                if let Some(text) = filter.text.as_ref().map(|t| t.to_lowercase()) {
                    let haystack = format!(
                        "{} {}",
                        event.description,
                        event.detail.clone().unwrap_or_default()
                    )
                    .to_lowercase();
                    if !haystack.contains(&text) {
                        continue;
                    }
                }
                events.push(event);
            }
        }

        sessions.sort_by_key(|session| std::cmp::Reverse(session.started_at));
        Ok(sessions
            .into_iter()
            .map(|session| {
                let session_events = events
                    .iter()
                    .filter(|event| event.session_id == session.id)
                    .cloned()
                    .collect();
                HistorySession {
                    session,
                    events: session_events,
                }
            })
            .collect())
    }

    pub fn insert_backup(&self, backup: &BackupMeta) -> AppResult<()> {
        self.lock()?.execute(
            "INSERT INTO backups (id, server_id, session_id, name, source_path, local_dir, size_bytes, sha256, created_at)
             VALUES (?1, ?2, NULL, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![
                backup.id,
                backup.server_id,
                backup.name,
                backup.source_path,
                backup.local_dir,
                backup.size_bytes,
                backup.sha256,
                backup.created_at
            ],
        )?;
        Ok(())
    }

    pub fn list_backups(&self, server_id: &str) -> AppResult<Vec<BackupMeta>> {
        let conn = self.lock()?;
        let mut statement = conn.prepare(
            "SELECT id, server_id, name, source_path, local_dir, size_bytes, sha256, created_at
             FROM backups WHERE server_id=?1 ORDER BY created_at DESC",
        )?;
        let rows = statement.query_map([server_id], |row| {
            Ok(BackupMeta {
                id: row.get(0).unwrap_or_default(),
                server_id: row.get(1).unwrap_or_default(),
                name: row.get(2).unwrap_or_default(),
                source_path: row.get(3).unwrap_or_default(),
                local_dir: row.get(4).unwrap_or_default(),
                size_bytes: row.get(5).unwrap_or(None),
                sha256: row.get(6).unwrap_or(None),
                created_at: row.get(7).unwrap_or_default(),
            })
        })?;
        rows.map(|row| row.map_err(AppError::from)).collect()
    }

    pub fn get_backup(&self, id: &str) -> AppResult<BackupMeta> {
        let conn = self.lock()?;
        let mut statement = conn.prepare(
            "SELECT id, server_id, name, source_path, local_dir, size_bytes, sha256, created_at
             FROM backups WHERE id=?1",
        )?;
        statement
            .query_row([id], |row| {
                Ok(BackupMeta {
                    id: row.get(0).unwrap_or_default(),
                    server_id: row.get(1).unwrap_or_default(),
                    name: row.get(2).unwrap_or_default(),
                    source_path: row.get(3).unwrap_or_default(),
                    local_dir: row.get(4).unwrap_or_default(),
                    size_bytes: row.get(5).unwrap_or(None),
                    sha256: row.get(6).unwrap_or(None),
                    created_at: row.get(7).unwrap_or_default(),
                })
            })
            .map_err(AppError::from)
    }

    pub fn delete_backup(&self, id: &str) -> AppResult<()> {
        self.lock()?
            .execute("DELETE FROM backups WHERE id=?1", [id])?;
        Ok(())
    }

    pub fn setting(&self, key: &str, default: &str) -> AppResult<String> {
        self.lock()?
            .query_row("SELECT value FROM settings WHERE key=?1", [key], |row| {
                row.get(0)
            })
            .optional()
            .map(|value| value.unwrap_or_else(|| default.to_string()))
            .map_err(AppError::from)
    }

    pub fn set_setting(&self, key: &str, value: &str) -> AppResult<()> {
        self.lock()?.execute(
            "INSERT INTO settings (key, value) VALUES (?1, ?2)
             ON CONFLICT(key) DO UPDATE SET value=excluded.value",
            params![key, value],
        )?;
        Ok(())
    }

    pub fn save_snapshot(&self, server_id: &str, sample: &MetricSample) -> AppResult<()> {
        self.lock()?.execute(
            "INSERT INTO server_snapshots
             (server_id, cpu_percent, ram_used_bytes, ram_total_bytes, ram_available_bytes, disk_used_bytes, disk_total_bytes, disk_mount, sampled_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
             ON CONFLICT(server_id) DO UPDATE SET
               cpu_percent=excluded.cpu_percent,
               ram_used_bytes=excluded.ram_used_bytes,
               ram_total_bytes=excluded.ram_total_bytes,
               ram_available_bytes=excluded.ram_available_bytes,
               disk_used_bytes=excluded.disk_used_bytes,
               disk_total_bytes=excluded.disk_total_bytes,
               disk_mount=excluded.disk_mount,
               sampled_at=excluded.sampled_at",
            params![
                server_id,
                sample.cpu_percent,
                sample.ram_used_bytes.map(|v| v as i64),
                sample.ram_total_bytes.map(|v| v as i64),
                sample.ram_available_bytes.map(|v| v as i64),
                sample.disk_used_bytes.map(|v| v as i64),
                sample.disk_total_bytes.map(|v| v as i64),
                sample.disk_mount,
                sample.timestamp_ms,
            ],
        )?;
        Ok(())
    }

    pub fn list_snapshots(
        &self,
        statuses: &HashMap<String, ServerStatus>,
    ) -> AppResult<Vec<ServerSnapshot>> {
        let conn = self.lock()?;
        let mut statement = conn.prepare(
            "SELECT sv.id, sv.name, sv.host, sv.protocol,
                    sn.cpu_percent, sn.ram_used_bytes, sn.ram_total_bytes, sn.ram_available_bytes,
                    sn.disk_used_bytes, sn.disk_total_bytes, sn.disk_mount, sn.sampled_at
             FROM servers sv
             LEFT JOIN server_snapshots sn ON sn.server_id = sv.id
             ORDER BY lower(sv.name)",
        )?;
        let rows = statement.query_map([], |row| {
            let server_id: String = row.get(0).unwrap_or_default();
            Ok(ServerSnapshot {
                status: statuses
                    .get(&server_id)
                    .copied()
                    .unwrap_or(ServerStatus::Offline),
                server_id,
                server_name: row.get(1).unwrap_or_default(),
                host: row.get(2).unwrap_or_default(),
                protocol: row.get(3).unwrap_or_else(|_| "ssh".into()),
                cpu_percent: row.get(4).unwrap_or(None),
                ram_used_bytes: row.get::<_, Option<i64>>(5).unwrap_or(None).map(|v| v as u64),
                ram_total_bytes: row.get::<_, Option<i64>>(6).unwrap_or(None).map(|v| v as u64),
                ram_available_bytes: row.get::<_, Option<i64>>(7).unwrap_or(None).map(|v| v as u64),
                disk_used_bytes: row.get::<_, Option<i64>>(8).unwrap_or(None).map(|v| v as u64),
                disk_total_bytes: row.get::<_, Option<i64>>(9).unwrap_or(None).map(|v| v as u64),
                disk_mount: row.get(10).unwrap_or(None),
                sampled_at: row.get(11).unwrap_or(None),
            })
        })?;
        rows.map(|row| row.map_err(AppError::from)).collect()
    }

    pub fn get_student_profile(&self) -> AppResult<StudentProfile> {
        Ok(StudentProfile {
            name: self.setting("student.name", "")?,
            group: self.setting("student.group", "")?,
            identifier: self.setting("student.identifier", "")?,
        })
    }

    pub fn set_student_profile(&self, profile: &StudentProfile) -> AppResult<StudentProfile> {
        let identifier = super::validation::validate_student_id(&profile.identifier)?;
        let name = profile.name.trim().to_string();
        let group = profile.group.trim().to_string();
        if name.is_empty() || group.is_empty() {
            return Err(AppError::new(
                ErrorCode::InvalidInput,
                "student name and group are required",
            ));
        }
        self.set_setting("student.name", &name)?;
        self.set_setting("student.group", &group)?;
        self.set_setting("student.identifier", &identifier)?;
        Ok(StudentProfile {
            name,
            group,
            identifier,
        })
    }

    #[allow(clippy::too_many_arguments)]
    pub fn queue_pending_activity(
        &self,
        server_id: &str,
        session_id: &str,
        student_id: &str,
        timestamp: i64,
        timezone: &str,
        kind: &str,
        description: &str,
        result: &str,
        detail: Option<&str>,
    ) -> AppResult<i64> {
        let conn = self.lock()?;
        conn.execute(
            "INSERT INTO pending_activity (server_id, session_id, student_id, timestamp, timezone, kind, description, result, detail, synced)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, 0)",
            params![server_id, session_id, student_id, timestamp, timezone, kind, description, result, detail],
        )?;
        Ok(conn.last_insert_rowid())
    }

    pub fn pending_activity_for_server(
        &self,
        server_id: &str,
    ) -> AppResult<Vec<(i64, String, String, i64, String, String, String, String, Option<String>)>> {
        let conn = self.lock()?;
        let mut stmt = conn.prepare(
            "SELECT id, session_id, student_id, timestamp, timezone, kind, description, result, detail
             FROM pending_activity WHERE server_id=?1 AND synced=0 ORDER BY id ASC",
        )?;
        let rows = stmt.query_map([server_id], |row| {
            Ok((
                row.get(0)?,
                row.get(1)?,
                row.get(2)?,
                row.get(3)?,
                row.get(4)?,
                row.get(5)?,
                row.get(6)?,
                row.get(7)?,
                row.get(8)?,
            ))
        })?;
        rows.map(|r| r.map_err(AppError::from)).collect()
    }

    pub fn mark_activity_synced(&self, ids: &[i64]) -> AppResult<()> {
        if ids.is_empty() {
            return Ok(());
        }
        let conn = self.lock()?;
        for id in ids {
            conn.execute("UPDATE pending_activity SET synced=1 WHERE id=?1", [id])?;
        }
        Ok(())
    }

    pub fn pending_count(&self, server_id: &str) -> AppResult<usize> {
        let conn = self.lock()?;
        let count: i64 = conn.query_row(
            "SELECT COUNT(*) FROM pending_activity WHERE server_id=?1 AND synced=0",
            [server_id],
            |row| row.get(0),
        )?;
        Ok(count.max(0) as usize)
    }
}
