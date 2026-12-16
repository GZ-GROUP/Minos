//! "My Remote Servers": per-server SSH sessions, history, files, backups,
//! monitoring and network tools. All remote I/O goes through Rust.

pub mod backups;
pub mod db;
pub mod error;
pub mod files;
pub mod history;
pub mod models;
pub mod monitoring;
pub mod network;
pub mod optimizer;
pub mod processes;
pub mod remote_ops;
pub mod report;
pub mod secrets;
pub mod temp_rules;
pub mod terminal;
pub mod transfers;
mod validation;
pub mod winrm_smb;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::sync::Mutex as StdMutex;
use std::sync::atomic::Ordering;
use std::time::Duration;

use serde::Serialize;
use tauri::State;
use tokio::sync::Mutex;
use uuid::Uuid;

use self::db::RemoteDb;
use self::error::RemoteError;
use self::models::{
    ConnectionState, LabPrepareResult, OptimizationItem, OsKind, ServerInput, ServerRecord,
    ServerSnapshot, ServerStatus, StudentProfile, SyncResult,
};
use self::winrm_smb::WinRmConnection;
use crate::apps::error::{AppError, AppResult, ErrorCode};
use crate::apps::ping_pong::validate_host;
use crate::apps::ssh::{self, ExecOutput, SshConnection};

pub enum RemoteTransport {
    Ssh(SshConnection),
    WinRm(WinRmConnection),
}

impl RemoteTransport {
    pub async fn exec(&self, command: &str) -> AppResult<ExecOutput> {
        match self {
            RemoteTransport::Ssh(conn) => conn.exec(command).await,
            RemoteTransport::WinRm(conn) => conn.exec(command).await,
        }
    }

    pub fn host(&self) -> &str {
        match self {
            RemoteTransport::Ssh(conn) => &conn.host,
            RemoteTransport::WinRm(conn) => &conn.host,
        }
    }

    pub fn ssh(&self) -> AppResult<&SshConnection> {
        match self {
            RemoteTransport::Ssh(conn) => Ok(conn),
            RemoteTransport::WinRm(_) => Err(AppError::new(
                ErrorCode::UnsupportedPlatform,
                "SSH/SFTP channel is not used on WinRM targets",
            )),
        }
    }
}

pub(crate) struct SessionHandle {
    pub(crate) server_id: String,
    pub(crate) server_name: String,
    pub(crate) connection: RemoteTransport,
    pub(crate) os: OsKind,
    pub(crate) home: String,
    pub(crate) lab_root: Option<String>,
}

pub(crate) enum TerminalBackend {
    Ssh {
        channel: Arc<Mutex<russh::ChannelWriteHalf<russh::client::Msg>>>,
        listener: tokio::task::JoinHandle<()>,
    },
    WinRm {
        connection: WinRmConnection,
        on_event: tauri::ipc::Channel<terminal::TerminalEvent>,
        buffer: Arc<Mutex<String>>,
    },
}

pub(crate) struct TerminalHandle {
    pub(crate) session_id: String,
    pub(crate) server_id: String,
    pub(crate) backend: TerminalBackend,
}

pub struct RemoteState {
    pub(crate) db: Arc<RemoteDb>,
    pub(crate) app_data_dir: PathBuf,
    pub(crate) sessions: Mutex<HashMap<String, Arc<SessionHandle>>>,
    pub(crate) transfers: Mutex<HashMap<String, Arc<std::sync::atomic::AtomicBool>>>,
    pub(crate) transfer_pauses: Mutex<HashMap<String, Arc<std::sync::atomic::AtomicBool>>>,
    pub(crate) monitors: Mutex<HashMap<String, Arc<std::sync::atomic::AtomicBool>>>,
    pub(crate) terminals: Mutex<HashMap<String, TerminalHandle>>,
    pub(crate) plans: Mutex<HashMap<String, Vec<OptimizationItem>>>,
    ping_cache: StdMutex<HashMap<String, ServerStatus>>,
}

impl RemoteState {
    pub fn open(dir: &Path) -> AppResult<Self> {
        let app_data_dir = dir.join("my-remote-servers");
        let _ = std::fs::create_dir_all(app_data_dir.join("backups"));
        Ok(Self {
            db: Arc::new(RemoteDb::open(&app_data_dir)?),
            app_data_dir,
            sessions: Mutex::new(HashMap::new()),
            transfers: Mutex::new(HashMap::new()),
            transfer_pauses: Mutex::new(HashMap::new()),
            monitors: Mutex::new(HashMap::new()),
            terminals: Mutex::new(HashMap::new()),
            plans: Mutex::new(HashMap::new()),
            ping_cache: StdMutex::new(HashMap::new()),
        })
    }

    pub(crate) fn set_status(&self, id: &str, status: ServerStatus) {
        if let Ok(mut cache) = self.ping_cache.lock() {
            cache.insert(id.to_string(), status);
        }
    }
}

pub(crate) async fn session(
    state: &RemoteState,
    session_id: &str,
) -> AppResult<Arc<SessionHandle>> {
    let sessions = state.sessions.lock().await;
    sessions
        .get(session_id)
        .cloned()
        .ok_or_else(|| AppError::new(ErrorCode::NotConnected, "session is closed"))
}

pub(crate) fn log(
    state: &RemoteState,
    session_id: &str,
    server_id: &str,
    kind: &str,
    description: &str,
    result: &str,
    detail: Option<&str>,
) {
    let ts = db::now_ms();
    let _ = state
        .db
        .log_event(session_id, server_id, kind, description, result, detail);
    if !server_id.is_empty() && !session_id.is_empty() {
        let student_id = state
            .db
            .get_student_profile()
            .map(|p| p.identifier)
            .unwrap_or_default();
        let tz = "America/Panama";
        let _ = state.db.queue_pending_activity(
            server_id,
            session_id,
            &student_id,
            ts,
            tz,
            kind,
            description,
            result,
            detail,
        );
    }
}

fn ping_once(host: &str) -> ServerStatus {
    let mut command = Command::new("ping");
    command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(target_os = "macos")]
    command.args(["-c", "1", "-t", "1", host]);
    #[cfg(all(unix, not(target_os = "macos")))]
    command.args(["-c", "1", "-W", "1", host]);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000);
        command.args(["-n", "1", "-w", "1000", host]);
    }
    match command.status() {
        Ok(status) if status.success() => ServerStatus::Online,
        _ => ServerStatus::Offline,
    }
}

#[tauri::command]
pub async fn remote_servers_list(state: State<'_, RemoteState>) -> AppResult<Vec<ServerRecord>> {
    let statuses = state
        .ping_cache
        .lock()
        .ok()
        .map(|cache| cache.clone())
        .unwrap_or_default();
    state.db.list_servers(&statuses)
}

#[tauri::command]
pub async fn remote_servers_save(
    state: State<'_, RemoteState>,
    input: ServerInput,
    id: Option<String>,
) -> AppResult<ServerRecord> {
    let is_new = id.is_none();
    let id = id.unwrap_or_else(|| Uuid::new_v4().to_string());
    if let Some(password) = input.password.as_ref().filter(|value| !value.is_empty()) {
        secrets::store(&format!("remote:{id}"), password)?;
    }
    let record = state.db.save_server(&input, Some(&id))?;
    log(
        &state,
        "",
        &record.id,
        "server",
        if is_new {
            "server created"
        } else {
            "server updated"
        },
        "ok",
        None,
    );
    Ok(record)
}

#[tauri::command]
pub async fn remote_servers_delete(state: State<'_, RemoteState>, id: String) -> AppResult<()> {
    let _ = secrets::remove(&format!("remote:{id}"));
    state.db.delete_server(&id)
}

#[tauri::command]
pub async fn remote_servers_set_secret(
    state: State<'_, RemoteState>,
    id: String,
    password: String,
) -> AppResult<bool> {
    let label = format!("remote:{id}");
    match secrets::store(&label, &password) {
        Ok(()) => {
            state.db.set_secret_label(&id, true)?;
            Ok(true)
        }
        Err(RemoteError::Keychain(_)) => {
            state.db.set_secret_label(&id, false)?;
            Ok(false)
        }
        Err(error) => Err(error.into()),
    }
}

#[tauri::command]
pub async fn remote_servers_has_secret(
    state: State<'_, RemoteState>,
    id: String,
) -> AppResult<bool> {
    let server = state.db.get_server(&id)?;
    let label = format!("remote:{id}");
    if server.has_secret {
        Ok(secrets::load(&label)?.is_some())
    } else {
        Ok(false)
    }
}

#[tauri::command]
pub async fn remote_servers_ping(host: String) -> AppResult<ServerStatus> {
    let host = validate_host(&host)?.to_string();
    Ok(tokio::task::spawn_blocking(move || ping_once(&host))
        .await
        .unwrap_or(ServerStatus::Offline))
}

#[tauri::command]
pub async fn remote_servers_ping_all(
    state: State<'_, RemoteState>,
) -> AppResult<HashMap<String, ServerStatus>> {
    let servers = state.db.list_servers(&HashMap::new())?;
    let mut results = HashMap::new();
    for server in servers {
        let host = server.host.clone();
        let status = tokio::task::spawn_blocking(move || ping_once(&host))
            .await
            .unwrap_or(ServerStatus::Offline);
        state.set_status(&server.id, status);
        results.insert(server.id, status);
    }
    Ok(results)
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionInfo {
    pub session_id: String,
    pub server: ServerRecord,
    pub state: ConnectionState,
    pub connect_info: Option<ssh::ConnectInfo>,
}

pub(crate) fn lab_root_for(os: OsKind, student_id: &str) -> Option<String> {
    let id = student_id.trim();
    if id.is_empty() {
        return None;
    }
    Some(match os {
        OsKind::Windows => format!("C:\\Laboratorio\\{id}"),
        OsKind::Linux | OsKind::Macos => format!("/srv/laboratorio/{id}"),
    })
}

async fn establish_transport(
    app: &tauri::AppHandle,
    server: &ServerRecord,
    password: String,
) -> AppResult<(RemoteTransport, ssh::ConnectInfo, OsKind)> {
    if server.protocol.eq_ignore_ascii_case("winrm") {
        let conn = WinRmConnection::new(
            server.host.clone(),
            server.port,
            server.username.clone(),
            password,
        );
        let (remote_host, _user) = conn.test_connection().await?;
        let info = ssh::ConnectInfo {
            home: format!("C:\\Users\\{}", server.username),
            fingerprint: format!("PSRP/NTLM ({remote_host})"),
            new_host: false,
        };
        Ok((RemoteTransport::WinRm(conn), info, OsKind::Windows))
    } else {
        let (connection, info) =
            ssh::connect(app, &server.host, server.port, &server.username, password).await?;
        let transport = RemoteTransport::Ssh(connection);
        let ops = remote_ops::for_kind(OsKind::Linux);
        let os_kind = ops.detect(&transport).await.unwrap_or(OsKind::Linux);
        Ok((transport, info, os_kind))
    }
}

async fn disconnect_transport(transport: &RemoteTransport) {
    if let RemoteTransport::Ssh(conn) = transport {
        let _ = ssh::disconnect(conn).await;
    }
}

#[tauri::command]
pub async fn remote_session_open(
    app: tauri::AppHandle,
    state: State<'_, RemoteState>,
    server_id: String,
) -> AppResult<SessionInfo> {
    let server = state.db.get_server(&server_id)?;
    let session_id = Uuid::new_v4().to_string();
    state.set_status(&server_id, ServerStatus::Checking);

    let password = secrets::load(&format!("remote:{server_id}"))?
        .ok_or_else(|| AppError::new(ErrorCode::KeychainUnavailable, "no password stored"))?;
    let (transport, info, os_kind) = establish_transport(&app, &server, password).await?;
    state.db.create_session(&session_id, &server_id)?;

    let ops = remote_ops::for_kind(os_kind);
    let system = ops.system_info(&transport).await.unwrap_or_default();
    if let Ok(sample) = ops.sample(&transport).await {
        let _ = state.db.save_snapshot(&server_id, &sample);
    }
    state.db.update_session_system(
        &session_id,
        system.hostname.as_deref(),
        system.os_name.as_deref(),
    )?;
    state.db.set_os_hint(&server_id, os_hint(os_kind))?;
    state.set_status(&server_id, ServerStatus::Online);
    log(
        &state,
        &session_id,
        &server_id,
        "connection",
        &format!("connected ({})", server.protocol),
        "ok",
        None,
    );

    let student_id = state
        .db
        .get_student_profile()
        .map(|p| p.identifier)
        .unwrap_or_default();
    let lab_root = lab_root_for(os_kind, &student_id);

    let handle = Arc::new(SessionHandle {
        server_id: server_id.clone(),
        server_name: server.name.clone(),
        connection: transport,
        os: os_kind,
        home: info.home.clone(),
        lab_root,
    });
    state
        .sessions
        .lock()
        .await
        .insert(session_id.clone(), handle);
    let mut server = server;
    server.os_hint = Some(os_hint(os_kind).to_string());
    server.status = ServerStatus::Online;

    Ok(SessionInfo {
        session_id,
        server,
        state: ConnectionState::Connected,
        connect_info: Some(info),
    })
}

#[tauri::command]
pub async fn remote_session_close(
    state: State<'_, RemoteState>,
    session_id: String,
) -> AppResult<()> {
    let handle = {
        let mut sessions = state.sessions.lock().await;
        sessions.remove(&session_id)
    };
    if let Some(handle) = handle {
        close_session_tools(&state, &session_id).await;
        disconnect_transport(&handle.connection).await;
        state
            .db
            .finish_session(&session_id, ConnectionState::Disconnected)?;
        log(
            &state,
            &session_id,
            &handle.server_id,
            "connection",
            "disconnected",
            "ok",
            None,
        );
    }
    Ok(())
}

#[tauri::command]
pub async fn remote_session_status(
    state: State<'_, RemoteState>,
    session_id: String,
) -> AppResult<ConnectionState> {
    let sessions = state.sessions.lock().await;
    Ok(if sessions.contains_key(&session_id) {
        ConnectionState::Connected
    } else {
        ConnectionState::Disconnected
    })
}

#[tauri::command]
pub async fn remote_connect(
    app: tauri::AppHandle,
    state: State<'_, RemoteState>,
    session_id: String,
) -> AppResult<ssh::ConnectInfo> {
    let current = session(&state, &session_id).await?;
    close_session_tools(&state, &session_id).await;
    disconnect_transport(&current.connection).await;
    let server = state.db.get_server(&current.server_id)?;
    let password = secrets::load(&format!("remote:{}", current.server_id))?
        .ok_or_else(|| AppError::new(ErrorCode::KeychainUnavailable, "no password stored"))?;
    let (transport, info, os_kind) = establish_transport(&app, &server, password).await?;
    let ops = remote_ops::for_kind(os_kind);
    let system = ops.system_info(&transport).await.unwrap_or_default();
    let _ = state.db.update_session_system(
        &session_id,
        system.hostname.as_deref(),
        system.os_name.as_deref(),
    );
    let student_id = state
        .db
        .get_student_profile()
        .map(|p| p.identifier)
        .unwrap_or_default();
    let handle = Arc::new(SessionHandle {
        server_id: current.server_id.clone(),
        server_name: server.name.clone(),
        connection: transport,
        os: os_kind,
        home: info.home.clone(),
        lab_root: lab_root_for(os_kind, &student_id),
    });
    state
        .sessions
        .lock()
        .await
        .insert(session_id.clone(), handle);
    log(
        &state,
        &session_id,
        &server.id,
        "connection",
        "reconnected",
        "ok",
        None,
    );
    Ok(info)
}

#[tauri::command]
pub async fn remote_disconnect(state: State<'_, RemoteState>, session_id: String) -> AppResult<()> {
    let handle = {
        let mut sessions = state.sessions.lock().await;
        sessions.remove(&session_id)
    };
    if let Some(handle) = handle {
        close_session_tools(&state, &session_id).await;
        disconnect_transport(&handle.connection).await;
        log(
            &state,
            &session_id,
            &handle.server_id,
            "connection",
            "disconnected",
            "ok",
            None,
        );
    }
    Ok(())
}

#[tauri::command]
pub async fn remote_student_get(state: State<'_, RemoteState>) -> AppResult<StudentProfile> {
    state.db.get_student_profile()
}

#[tauri::command]
pub async fn remote_student_set(
    state: State<'_, RemoteState>,
    profile: StudentProfile,
) -> AppResult<StudentProfile> {
    state.db.set_student_profile(&profile)
}

#[tauri::command]
pub async fn remote_servers_summary(
    state: State<'_, RemoteState>,
) -> AppResult<Vec<ServerSnapshot>> {
    let statuses = state
        .ping_cache
        .lock()
        .ok()
        .map(|cache| cache.clone())
        .unwrap_or_default();
    state.db.list_snapshots(&statuses)
}

async fn prepare_on_transport(
    transport: &RemoteTransport,
    os: OsKind,
    profile: &StudentProfile,
) -> AppResult<String> {
    let root = lab_root_for(os, &profile.identifier).ok_or_else(|| {
        AppError::new(
            ErrorCode::InvalidInput,
            "student identifier must be configured first",
        )
    })?;
    let id_text = format!(
        "Nombre: {}\nGrupo: {}\nIdentificador: {}\n",
        profile.name, profile.group, profile.identifier
    );
    match os {
        OsKind::Windows => {
            let escaped_id = id_text.replace('\'', "''");
            let ps = format!(
                "$root = '{root}'; @('Archivos','Respaldos','Restaurados','Evidencias','Informes','Temporales') | ForEach-Object {{ New-Item -ItemType Directory -Force -Path (Join-Path $root $_) | Out-Null }}; $idFile = Join-Path $root 'identificacion.txt'; if (-not (Test-Path $idFile)) {{ Set-Content -Path $idFile -Value '{escaped_id}' -Encoding UTF8 }}; $csv = Join-Path $root 'actividad.csv'; if (-not (Test-Path $csv)) {{ Set-Content -Path $csv -Value 'timestamp,timezone,session_id,student_id,kind,description,result,detail' -Encoding UTF8 }}; Write-Output $root"
            );
            let out = transport.exec(&ps).await?;
            if out.code != Some(0) {
                return Err(AppError::new(ErrorCode::Io, out.stdout));
            }
            Ok(root)
        }
        OsKind::Linux | OsKind::Macos => {
            let b64_id = id_text.replace('\'', "'\\''");
            let cmd = format!(
                "mkdir -p '{root}/Archivos' '{root}/Respaldos' '{root}/Restaurados' '{root}/Evidencias' '{root}/Informes' '{root}/Temporales' && [ -f '{root}/identificacion.txt' ] || printf '%s' '{b64_id}' > '{root}/identificacion.txt' && [ -f '{root}/actividad.csv' ] || printf 'timestamp,timezone,session_id,student_id,kind,description,result,detail\\n' > '{root}/actividad.csv'"
            );
            let out = transport.exec(&cmd).await?;
            if out.code != Some(0) {
                return Err(AppError::new(ErrorCode::Io, out.stdout));
            }
            Ok(root)
        }
    }
}

#[tauri::command]
pub async fn remote_lab_prepare(
    state: State<'_, RemoteState>,
    session_id: String,
) -> AppResult<LabPrepareResult> {
    let profile = state.db.get_student_profile()?;
    if profile.identifier.trim().is_empty() {
        return Err(AppError::new(
            ErrorCode::InvalidInput,
            "configure student name, group and identifier first",
        ));
    }
    let handle = session(&state, &session_id).await?;
    match prepare_on_transport(&handle.connection, handle.os, &profile).await {
        Ok(root) => {
            log(
                &state,
                &session_id,
                &handle.server_id,
                "lab",
                &format!("prepared lab folder {root}"),
                "ok",
                None,
            );
            Ok(LabPrepareResult {
                server_id: handle.server_id.clone(),
                server_name: handle.server_name.clone(),
                ok: true,
                lab_root: Some(root),
                detail: "ok".into(),
            })
        }
        Err(error) => Ok(LabPrepareResult {
            server_id: handle.server_id.clone(),
            server_name: handle.server_name.clone(),
            ok: false,
            lab_root: None,
            detail: error.to_string(),
        }),
    }
}

#[tauri::command]
pub async fn remote_lab_prepare_all(
    app: tauri::AppHandle,
    state: State<'_, RemoteState>,
) -> AppResult<Vec<LabPrepareResult>> {
    let profile = state.db.get_student_profile()?;
    if profile.identifier.trim().is_empty() {
        return Err(AppError::new(
            ErrorCode::InvalidInput,
            "configure student name, group and identifier first",
        ));
    }
    let servers = state.db.list_servers(&HashMap::new())?;
    let mut results = Vec::new();
    for server in servers {
        let Ok(Some(password)) = secrets::load(&format!("remote:{}", server.id)) else {
            results.push(LabPrepareResult {
                server_id: server.id,
                server_name: server.name,
                ok: false,
                lab_root: None,
                detail: "no stored password".into(),
            });
            continue;
        };
        match establish_transport(&app, &server, password).await {
            Ok((transport, _info, os)) => {
                let res = match prepare_on_transport(&transport, os, &profile).await {
                    Ok(root) => LabPrepareResult {
                        server_id: server.id,
                        server_name: server.name,
                        ok: true,
                        lab_root: Some(root),
                        detail: "ok".into(),
                    },
                    Err(err) => LabPrepareResult {
                        server_id: server.id,
                        server_name: server.name,
                        ok: false,
                        lab_root: None,
                        detail: err.to_string(),
                    },
                };
                disconnect_transport(&transport).await;
                results.push(res);
            }
            Err(err) => {
                results.push(LabPrepareResult {
                    server_id: server.id,
                    server_name: server.name,
                    ok: false,
                    lab_root: None,
                    detail: err.to_string(),
                });
            }
        }
    }
    Ok(results)
}

#[tauri::command]
pub async fn remote_activity_pending(
    state: State<'_, RemoteState>,
    server_id: String,
) -> AppResult<usize> {
    state.db.pending_count(&server_id)
}

#[tauri::command]
pub async fn remote_activity_sync(
    state: State<'_, RemoteState>,
    session_id: String,
) -> AppResult<SyncResult> {
    let handle = session(&state, &session_id).await?;
    let Some(root) = handle.lab_root.as_deref() else {
        return Ok(SyncResult {
            synced: 0,
            pending: state.db.pending_count(&handle.server_id)?,
            detail: Some("student identifier not configured".into()),
        });
    };
    let rows = state.db.pending_activity_for_server(&handle.server_id)?;
    if rows.is_empty() {
        return Ok(SyncResult {
            synced: 0,
            pending: 0,
            detail: None,
        });
    }
    let mut csv_lines = Vec::new();
    let mut ids = Vec::new();
    for (id, sid, student_id, ts, tz, kind, desc, result, detail) in &rows {
        let clean = |s: &str| s.replace('"', "'").replace(['\n', '\r'], " ");
        csv_lines.push(format!(
            "{ts},{tz},{sid},{student_id},{kind},\"{}\",{result},\"{}\"",
            clean(desc),
            clean(detail.as_deref().unwrap_or(""))
        ));
        ids.push(*id);
    }
    let payload = csv_lines.join("\n");
    let ok = match handle.os {
        OsKind::Windows => {
            let escaped = payload.replace('\'', "''");
            let ps = format!("Add-Content -Path '{root}\\actividad.csv' -Value '{escaped}' -Encoding UTF8");
            handle.connection.exec(&ps).await.is_ok_and(|o| o.code == Some(0))
        }
        OsKind::Linux | OsKind::Macos => {
            let escaped = payload.replace('\'', "'\\''");
            let cmd = format!("printf '%s\\n' '{escaped}' >> '{root}/actividad.csv'");
            handle.connection.exec(&cmd).await.is_ok_and(|o| o.code == Some(0))
        }
    };
    if ok {
        state.db.mark_activity_synced(&ids)?;
        Ok(SyncResult {
            synced: ids.len(),
            pending: 0,
            detail: None,
        })
    } else {
        Ok(SyncResult {
            synced: 0,
            pending: ids.len(),
            detail: Some("could not append actividad.csv on remote host".into()),
        })
    }
}

#[tauri::command]
pub async fn remote_settings_get(state: State<'_, RemoteState>, key: String) -> AppResult<String> {
    state.db.setting(&key, "")
}

#[tauri::command]
pub async fn remote_settings_set(
    state: State<'_, RemoteState>,
    key: String,
    value: String,
) -> AppResult<()> {
    state.db.set_setting(&key, &value)
}

pub(crate) fn duration_ms(value: u64) -> Duration {
    Duration::from_millis(value.min(60_000))
}

fn os_hint(kind: OsKind) -> &'static str {
    match kind {
        OsKind::Linux => "linux",
        OsKind::Macos => "macos",
        OsKind::Windows => "windows",
    }
}

pub(crate) async fn close_session_tools(state: &RemoteState, session_id: &str) {
    if let Some(cancel) = state.monitors.lock().await.remove(session_id) {
        cancel.store(true, Ordering::Relaxed);
    }
    state.plans.lock().await.remove(session_id);
    let terminal_ids: Vec<String> = {
        let terminals = state.terminals.lock().await;
        terminals
            .iter()
            .filter(|(_, terminal)| terminal.session_id == session_id)
            .map(|(id, _)| id.clone())
            .collect()
    };
    for terminal_id in terminal_ids {
        if let Some(terminal) = state.terminals.lock().await.remove(&terminal_id) {
            if let TerminalBackend::Ssh { channel, listener } = terminal.backend {
                listener.abort();
                let _ = channel.lock().await.close().await;
            }
        }
    }
}
