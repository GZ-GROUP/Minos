//! Chunked upload/download with live progress, pause/cancel and SHA-256 verification.

use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use serde::Serialize;
use sha2::{Digest, Sha256};
use tauri::State;
use tauri::ipc::Channel;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use uuid::Uuid;

use super::db::now_ms;
use super::error::{RemoteError, RemoteResult};
use super::models::{ChecksumResult, RecoveryResult, RemoteEntry, TransferResult};
use super::{RemoteState, RemoteTransport, log, session};
use crate::apps::error::{AppError, AppResult, ErrorCode};
use crate::apps::file_io::file_name;
use crate::apps::ssh::{self, SshConnection};

const CHUNK_SIZE: usize = 64 * 1024;
const PROGRESS_INTERVAL: Duration = Duration::from_millis(80);

#[derive(Debug, Clone, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum TransferEvent {
    #[serde(rename_all = "camelCase")]
    Started {
        transfer_id: String,
        direction: &'static str,
        file_name: String,
        destination: String,
        total_bytes: u64,
        started_at_ms: i64,
    },
    #[serde(rename_all = "camelCase")]
    Progress {
        transfer_id: String,
        bytes_transferred: u64,
        total_bytes: u64,
        percent: u8,
        speed_bps: u64,
        average_speed_bps: u64,
        elapsed_ms: u64,
        eta_ms: Option<u64>,
        status: &'static str,
    },
    #[serde(rename_all = "camelCase")]
    Checksum {
        transfer_id: String,
        checksum: ChecksumResult,
    },
    #[serde(rename_all = "camelCase")]
    Finished {
        transfer_id: String,
        status: &'static str,
        detail: Option<String>,
        elapsed_ms: u64,
        completed_at_ms: i64,
    },
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

async fn transfer_flags(state: &RemoteState, id: &str) -> (Arc<AtomicBool>, Arc<AtomicBool>) {
    let cancel = Arc::new(AtomicBool::new(false));
    let pause = Arc::new(AtomicBool::new(false));
    state
        .transfers
        .lock()
        .await
        .insert(id.to_string(), Arc::clone(&cancel));
    state
        .transfer_pauses
        .lock()
        .await
        .insert(id.to_string(), Arc::clone(&pause));
    (cancel, pause)
}

async fn wait_if_paused(pause: &AtomicBool, cancel: &AtomicBool) -> RemoteResult<()> {
    while pause.load(Ordering::Relaxed) {
        if cancel.load(Ordering::Relaxed) {
            return Err(RemoteError::TransferCancelled);
        }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
    if cancel.load(Ordering::Relaxed) {
        return Err(RemoteError::TransferCancelled);
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn progress(
    event: &Channel<TransferEvent>,
    id: &str,
    transferred: u64,
    total: u64,
    started: Instant,
    last_tick: Instant,
    last_bytes: u64,
    status: &'static str,
) {
    let elapsed = started.elapsed().as_millis() as u64;
    let tick_ms = last_tick.elapsed().as_millis().max(1) as u64;
    let speed = ((transferred - last_bytes) * 1000) / tick_ms;
    let average = transferred
        .checked_mul(1000)
        .and_then(|value| value.checked_div(elapsed))
        .unwrap_or(0);
    let remaining = total.saturating_sub(transferred);
    let eta = remaining
        .checked_mul(1000)
        .and_then(|value| value.checked_div(average));
    let percent = transferred
        .checked_mul(100)
        .and_then(|value| value.checked_div(total))
        .map(|value| value.min(100) as u8)
        .unwrap_or(100);
    let _ = event.send(TransferEvent::Progress {
        transfer_id: id.to_string(),
        bytes_transferred: transferred,
        total_bytes: total,
        percent,
        speed_bps: speed,
        average_speed_bps: average,
        elapsed_ms: elapsed,
        eta_ms: eta,
        status,
    });
}

async fn hash_remote(connection: &SshConnection, path: &str) -> RemoteResult<String> {
    let mut file = connection.sftp.open(path).await.map_err(ssh::sftp_error)?;
    let mut digest = Sha256::new();
    let mut buffer = vec![0u8; CHUNK_SIZE];
    loop {
        let read = file.read(&mut buffer).await?;
        if read == 0 {
            break;
        }
        digest.update(&buffer[..read]);
    }
    Ok(hex(&digest.finalize()))
}

async fn hash_local(path: &Path) -> RemoteResult<String> {
    let mut file = tokio::fs::File::open(path).await?;
    let mut digest = Sha256::new();
    let mut buffer = vec![0u8; CHUNK_SIZE];
    loop {
        let read = file.read(&mut buffer).await?;
        if read == 0 {
            break;
        }
        digest.update(&buffer[..read]);
    }
    Ok(hex(&digest.finalize()))
}

#[tauri::command]
pub async fn remote_upload(
    state: State<'_, RemoteState>,
    session_id: String,
    local_path: String,
    remote_dir: String,
    overwrite: bool,
    on_event: Channel<TransferEvent>,
) -> AppResult<TransferResult> {
    let handle = session(&state, &session_id).await?;
    let name = file_name(Path::new(&local_path));
    let metadata = tokio::fs::metadata(&local_path).await?;
    let total = metadata.len();
    let id = Uuid::new_v4().to_string();
    let started = Instant::now();

    let (remote_path, result) = match &handle.connection {
        RemoteTransport::Ssh(ssh) => {
            let remote_dir = canonical_remote(ssh, &remote_dir).await?;
            let remote_path = ssh::remote_join(&remote_dir, &name);
            if !overwrite
                && ssh
                    .sftp
                    .try_exists(remote_path.clone())
                    .await
                    .map_err(ssh::sftp_error)?
            {
                return Err(AppError::new(
                    ErrorCode::Exists,
                    "destination already exists",
                ));
            }
            let (cancel, pause) = transfer_flags(&state, &id).await;
            let _ = on_event.send(TransferEvent::Started {
                transfer_id: id.clone(),
                direction: "upload",
                file_name: name,
                destination: remote_path.clone(),
                total_bytes: total,
                started_at_ms: now_ms(),
            });
            let res = copy_upload(
                ssh,
                &local_path,
                &remote_path,
                total,
                &id,
                &cancel,
                &pause,
                &on_event,
            )
            .await;
            state.transfers.lock().await.remove(&id);
            state.transfer_pauses.lock().await.remove(&id);
            (remote_path, res)
        }
        RemoteTransport::WinRm(conn) => {
            let clean_dir = remote_dir.trim_end_matches('\\');
            let remote_path = format!("{clean_dir}\\{name}");
            let esc_remote = remote_path.replace('\'', "''");
            if !overwrite {
                let exists = conn
                    .exec(&format!("if(Test-Path '{esc_remote}'){{'YES'}}else{{'NO'}}"))
                    .await?;
                if exists.stdout.trim() == "YES" {
                    return Err(AppError::new(
                        ErrorCode::Exists,
                        "destination already exists",
                    ));
                }
            }
            let _ = on_event.send(TransferEvent::Started {
                transfer_id: id.clone(),
                direction: "upload",
                file_name: name.clone(),
                destination: remote_path.clone(),
                total_bytes: total,
                started_at_ms: now_ms(),
            });
            let rel_in_lab = remote_path
                .strip_prefix("C:\\Laboratorio\\")
                .or_else(|| remote_path.strip_prefix("c:\\laboratorio\\"))
                .ok_or_else(|| {
                    RemoteError::App(AppError::new(
                        ErrorCode::PermissionDenied,
                        "SMB upload only targets C:\\Laboratorio\\<id>",
                    ))
                })?;
            let res: RemoteResult<ChecksumResult> = async {
                let source = hash_local(Path::new(&local_path)).await?;
                conn.smb_upload("Laboratorio", Path::new(&local_path), rel_in_lab)
                    .await
                    .map_err(RemoteError::App)?;
                let hash_out = conn
                    .exec(&format!(
                        "(Get-FileHash -LiteralPath '{esc_remote}' -Algorithm SHA256).Hash.ToLower()"
                    ))
                    .await
                    .map_err(RemoteError::App)?;
                let destination = hash_out.stdout.trim().to_string();
                let elapsed = started.elapsed().as_millis().max(1) as u64;
                let avg = total.saturating_mul(1000) / elapsed;
                let _ = on_event.send(TransferEvent::Progress {
                    transfer_id: id.clone(),
                    bytes_transferred: total,
                    total_bytes: total,
                    percent: 100,
                    speed_bps: avg,
                    average_speed_bps: avg,
                    elapsed_ms: elapsed,
                    eta_ms: Some(0),
                    status: "running",
                });
                Ok(ChecksumResult {
                    source_sha256: source.clone(),
                    destination_sha256: destination.clone(),
                    matches: source == destination,
                })
            }
            .await;
            (remote_path, res)
        }
    };
    let elapsed_ms = started.elapsed().as_millis() as u64;
    let completed_at_ms = now_ms();

    match result {
        Ok(checksum) => {
            let _ = on_event.send(TransferEvent::Checksum {
                transfer_id: id.clone(),
                checksum: checksum.clone(),
            });
            let status = if checksum.matches {
                "completed"
            } else {
                "error"
            };
            let _ = on_event.send(TransferEvent::Finished {
                transfer_id: id.clone(),
                status,
                detail: if checksum.matches {
                    None
                } else {
                    Some("checksum mismatch".into())
                },
                elapsed_ms,
                completed_at_ms,
            });
            let summary = format!(
                "{total} B · {elapsed_ms} ms · SHA-256 {}",
                if checksum.matches { "ok" } else { "mismatch" }
            );
            log(
                &state,
                &session_id,
                &handle.server_id,
                "transfer",
                &format!("uploaded {remote_path}"),
                if checksum.matches { "ok" } else { "error" },
                Some(&summary),
            );
            Ok(TransferResult {
                transfer_id: id,
                checksum: Some(checksum),
            })
        }
        Err(error) => {
            let status = if matches!(error, RemoteError::TransferCancelled) {
                "cancelled"
            } else {
                "error"
            };
            let detail = error.to_string();
            let _ = on_event.send(TransferEvent::Finished {
                transfer_id: id.clone(),
                status,
                detail: Some(detail.clone()),
                elapsed_ms,
                completed_at_ms,
            });
            log(
                &state,
                &session_id,
                &handle.server_id,
                "transfer",
                &format!("upload {remote_path}"),
                "error",
                Some(&detail),
            );
            Err(error.into())
        }
    }
}

async fn canonical_remote(connection: &SshConnection, path: &str) -> AppResult<String> {
    connection
        .sftp
        .canonicalize(path)
        .await
        .map_err(ssh::sftp_error)
}

#[allow(clippy::too_many_arguments)]
async fn copy_upload(
    connection: &SshConnection,
    local: &str,
    remote: &str,
    total: u64,
    id: &str,
    cancel: &AtomicBool,
    pause: &AtomicBool,
    events: &Channel<TransferEvent>,
) -> RemoteResult<ChecksumResult> {
    let mut input = tokio::fs::File::open(local).await?;
    let mut output = connection
        .sftp
        .create(remote)
        .await
        .map_err(ssh::sftp_error)?;
    let mut digest = Sha256::new();
    let mut buffer = vec![0u8; CHUNK_SIZE];
    let started = Instant::now();
    let mut last_tick = started;
    let mut last_bytes = 0u64;
    let mut transferred = 0u64;
    loop {
        wait_if_paused(pause, cancel).await?;
        let read = input.read(&mut buffer).await?;
        if read == 0 {
            break;
        }
        digest.update(&buffer[..read]);
        output.write_all(&buffer[..read]).await?;
        transferred += read as u64;
        if last_bytes == 0 || last_tick.elapsed() >= PROGRESS_INTERVAL || transferred >= total {
            progress(
                events,
                id,
                transferred,
                total,
                started,
                last_tick,
                last_bytes,
                "running",
            );
            last_tick = Instant::now();
            last_bytes = transferred;
        }
    }
    output.shutdown().await?;
    progress(
        events,
        id,
        transferred,
        total,
        started,
        last_tick,
        last_bytes,
        "running",
    );
    let source = hex(&digest.finalize());
    let destination = hash_remote(connection, remote).await?;
    Ok(ChecksumResult {
        source_sha256: source.clone(),
        destination_sha256: destination.clone(),
        matches: source == destination,
    })
}

#[tauri::command]
pub async fn remote_download(
    state: State<'_, RemoteState>,
    session_id: String,
    remote_path: String,
    local_path: String,
    on_event: Channel<TransferEvent>,
) -> AppResult<TransferResult> {
    let handle = session(&state, &session_id).await?;
    let id = Uuid::new_v4().to_string();
    let started = Instant::now();
    let name = remote_path
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or("download")
        .to_string();

    let (total, result) = match &handle.connection {
        RemoteTransport::Ssh(ssh) => {
            let metadata = ssh
                .sftp
                .metadata(remote_path.clone())
                .await
                .map_err(ssh::sftp_error)?;
            let total = metadata.size.unwrap_or(0);
            let (cancel, pause) = transfer_flags(&state, &id).await;
            let _ = on_event.send(TransferEvent::Started {
                transfer_id: id.clone(),
                direction: "download",
                file_name: name.clone(),
                destination: local_path.clone(),
                total_bytes: total,
                started_at_ms: now_ms(),
            });
            let res = copy_download(
                ssh,
                &remote_path,
                &local_path,
                total,
                &id,
                &cancel,
                &pause,
                &on_event,
            )
            .await;
            state.transfers.lock().await.remove(&id);
            state.transfer_pauses.lock().await.remove(&id);
            (total, res)
        }
        RemoteTransport::WinRm(conn) => {
            let esc_remote = remote_path.replace('\'', "''");
            let size_out = conn
                .exec(&format!("(Get-Item -LiteralPath '{esc_remote}').Length"))
                .await?;
            let total = size_out.stdout.trim().parse::<u64>().unwrap_or(0);
            let _ = on_event.send(TransferEvent::Started {
                transfer_id: id.clone(),
                direction: "download",
                file_name: name.clone(),
                destination: local_path.clone(),
                total_bytes: total,
                started_at_ms: now_ms(),
            });
            let rel_in_lab = remote_path
                .strip_prefix("C:\\Laboratorio\\")
                .or_else(|| remote_path.strip_prefix("c:\\laboratorio\\"))
                .ok_or_else(|| {
                    AppError::new(
                        ErrorCode::PermissionDenied,
                        "SMB download only targets C:\\Laboratorio\\<id>",
                    )
                })?;
            let res: RemoteResult<ChecksumResult> = async {
                let hash_out = conn
                    .exec(&format!(
                        "(Get-FileHash -LiteralPath '{esc_remote}' -Algorithm SHA256).Hash.ToLower()"
                    ))
                    .await
                    .map_err(RemoteError::App)?;
                let source = hash_out.stdout.trim().to_string();
                conn.smb_download("Laboratorio", rel_in_lab, Path::new(&local_path))
                    .await
                    .map_err(RemoteError::App)?;
                let destination = hash_local(Path::new(&local_path)).await?;
                let elapsed = started.elapsed().as_millis().max(1) as u64;
                let avg = total.saturating_mul(1000) / elapsed;
                let _ = on_event.send(TransferEvent::Progress {
                    transfer_id: id.clone(),
                    bytes_transferred: total,
                    total_bytes: total,
                    percent: 100,
                    speed_bps: avg,
                    average_speed_bps: avg,
                    elapsed_ms: elapsed,
                    eta_ms: Some(0),
                    status: "running",
                });
                Ok(ChecksumResult {
                    source_sha256: source.clone(),
                    destination_sha256: destination.clone(),
                    matches: source == destination,
                })
            }
            .await;
            (total, res)
        }
    };
    let elapsed_ms = started.elapsed().as_millis() as u64;
    let completed_at_ms = now_ms();

    match result {
        Ok(checksum) => {
            let _ = on_event.send(TransferEvent::Checksum {
                transfer_id: id.clone(),
                checksum: checksum.clone(),
            });
            let status = if checksum.matches {
                "completed"
            } else {
                "error"
            };
            let _ = on_event.send(TransferEvent::Finished {
                transfer_id: id.clone(),
                status,
                detail: if checksum.matches {
                    None
                } else {
                    Some("checksum mismatch".into())
                },
                elapsed_ms,
                completed_at_ms,
            });
            let summary = format!(
                "{total} B · {elapsed_ms} ms · SHA-256 {}",
                if checksum.matches { "ok" } else { "mismatch" }
            );
            log(
                &state,
                &session_id,
                &handle.server_id,
                "transfer",
                &format!("downloaded {name}"),
                if checksum.matches { "ok" } else { "error" },
                Some(&summary),
            );
            Ok(TransferResult {
                transfer_id: id,
                checksum: Some(checksum),
            })
        }
        Err(error) => {
            let status = if matches!(error, RemoteError::TransferCancelled) {
                "cancelled"
            } else {
                "error"
            };
            let detail = error.to_string();
            let _ = on_event.send(TransferEvent::Finished {
                transfer_id: id.clone(),
                status,
                detail: Some(detail.clone()),
                elapsed_ms,
                completed_at_ms,
            });
            log(
                &state,
                &session_id,
                &handle.server_id,
                "transfer",
                &format!("download {name}"),
                "error",
                Some(&detail),
            );
            Err(error.into())
        }
    }
}

#[allow(clippy::too_many_arguments)]
async fn copy_download(
    connection: &SshConnection,
    remote: &str,
    local: &str,
    total: u64,
    id: &str,
    cancel: &AtomicBool,
    pause: &AtomicBool,
    events: &Channel<TransferEvent>,
) -> RemoteResult<ChecksumResult> {
    let mut input = connection
        .sftp
        .open(remote)
        .await
        .map_err(ssh::sftp_error)?;
    let mut output = tokio::fs::File::create(local).await?;
    let mut digest = Sha256::new();
    let mut buffer = vec![0u8; CHUNK_SIZE];
    let started = Instant::now();
    let mut last_tick = started;
    let mut last_bytes = 0u64;
    let mut transferred = 0u64;
    loop {
        wait_if_paused(pause, cancel).await?;
        let read = input.read(&mut buffer).await?;
        if read == 0 {
            break;
        }
        digest.update(&buffer[..read]);
        output.write_all(&buffer[..read]).await?;
        transferred += read as u64;
        if last_bytes == 0 || last_tick.elapsed() >= PROGRESS_INTERVAL || transferred >= total {
            progress(
                events,
                id,
                transferred,
                total,
                started,
                last_tick,
                last_bytes,
                "running",
            );
            last_tick = Instant::now();
            last_bytes = transferred;
        }
    }
    output.flush().await?;
    progress(
        events,
        id,
        transferred,
        total,
        started,
        last_tick,
        last_bytes,
        "running",
    );
    let source = hex(&digest.finalize());
    let destination = hash_local(Path::new(local)).await?;
    Ok(ChecksumResult {
        source_sha256: source.clone(),
        destination_sha256: destination.clone(),
        matches: source == destination,
    })
}

/// Action 31: list files inside a teacher-revealed folder on `EvaluacionSemestral` (or explicit SMB/SSH path).
#[tauri::command]
pub async fn remote_recovery_list(
    state: State<'_, RemoteState>,
    session_id: String,
    revealed_path: String,
) -> AppResult<Vec<RemoteEntry>> {
    let handle = session(&state, &session_id).await?;
    let trimmed = revealed_path.trim();
    if trimmed.is_empty() {
        return Err(AppError::new(
            ErrorCode::InvalidInput,
            "revealed path is required",
        ));
    }
    match &handle.connection {
        RemoteTransport::WinRm(conn) => {
            let escaped = trimmed.replace('\'', "''");
            let ps = format!(
                "@(Get-ChildItem -LiteralPath '{escaped}' -File -ErrorAction Stop | ForEach-Object {{ [pscustomobject]@{{ name=$_.Name; path=$_.FullName; kind='file'; size=[int64]$_.Length; hidden=$false }} }}) | ConvertTo-Json -Compress"
            );
            let out = conn.exec(&ps).await?;
            if out.code != Some(0) {
                return Err(AppError::new(ErrorCode::NotFound, out.stdout));
            }
            let json: serde_json::Value =
                serde_json::from_str(out.stdout.trim()).unwrap_or(serde_json::Value::Null);
            let items = match json {
                serde_json::Value::Array(arr) => arr,
                serde_json::Value::Object(_) => vec![json],
                _ => Vec::new(),
            };
            Ok(items
                .into_iter()
                .filter_map(|item| {
                    Some(RemoteEntry {
                        name: item.get("name")?.as_str()?.to_string(),
                        path: item.get("path")?.as_str()?.to_string(),
                        kind: "file".into(),
                        size: item.get("size").and_then(|v| v.as_u64()).unwrap_or(0),
                        hidden: false,
                    })
                })
                .collect())
        }
        RemoteTransport::Ssh(ssh) => {
            let dir = canonical_remote(ssh, trimmed).await?;
            let mut entries = Vec::new();
            for item in ssh.sftp.read_dir(dir.clone()).await.map_err(ssh::sftp_error)? {
                let name = item.file_name();
                if name == "." || name == ".." {
                    continue;
                }
                let meta = item.metadata();
                if !meta.is_dir() {
                    entries.push(RemoteEntry {
                        path: ssh::remote_join(&dir, &name),
                        name,
                        kind: "file".into(),
                        size: meta.size.unwrap_or(0),
                        hidden: false,
                    });
                }
            }
            Ok(entries)
        }
    }
}

/// Action 31: download a revealed file into local `Recuperados` and compare SHA-256.
#[tauri::command]
pub async fn remote_recovery_download(
    state: State<'_, RemoteState>,
    session_id: String,
    remote_path: String,
    local_path: String,
) -> AppResult<RecoveryResult> {
    let handle = session(&state, &session_id).await?;
    let checksum = match &handle.connection {
        RemoteTransport::WinRm(conn) => {
            let esc = remote_path.replace('\'', "''");
            let hash_out = conn
                .exec(&format!(
                    "(Get-FileHash -LiteralPath '{esc}' -Algorithm SHA256).Hash.ToLower()"
                ))
                .await?;
            let source = hash_out.stdout.trim().to_string();
            let (share, rel) = if let Some(rest) = remote_path
                .strip_prefix("\\\\")
                .and_then(|s| s.split_once('\\'))
                .map(|(_, r)| r)
                .and_then(|r| r.split_once('\\'))
            {
                (rest.0, rest.1)
            } else if let Some(rest) = remote_path
                .strip_prefix("C:\\EvaluacionSemestral\\")
                .or_else(|| remote_path.strip_prefix("c:\\evaluacionsemestral\\"))
            {
                ("EvaluacionSemestral", rest)
            } else {
                ("EvaluacionSemestral", remote_path.as_str())
            };
            conn.smb_download(share, rel, Path::new(&local_path)).await?;
            let dest = hash_local(Path::new(&local_path)).await.map_err(AppError::from)?;
            ChecksumResult {
                source_sha256: source.clone(),
                destination_sha256: dest.clone(),
                matches: source == dest,
            }
        }
        RemoteTransport::Ssh(ssh) => {
            let source = hash_remote(ssh, &remote_path).await.map_err(AppError::from)?;
            let mut input = ssh.sftp.open(remote_path.clone()).await.map_err(ssh::sftp_error)?;
            let mut output = tokio::fs::File::create(&local_path).await?;
            let mut buffer = vec![0u8; CHUNK_SIZE];
            loop {
                let read = input.read(&mut buffer).await?;
                if read == 0 {
                    break;
                }
                output.write_all(&buffer[..read]).await?;
            }
            output.flush().await?;
            let dest = hash_local(Path::new(&local_path)).await.map_err(AppError::from)?;
            ChecksumResult {
                source_sha256: source.clone(),
                destination_sha256: dest.clone(),
                matches: source == dest,
            }
        }
    };
    log(
        &state,
        &session_id,
        &handle.server_id,
        "recovery",
        &format!("recovered {remote_path} to {local_path}"),
        if checksum.matches { "ok" } else { "error" },
        Some(&format!(
            "sha256={} matches={}",
            checksum.destination_sha256, checksum.matches
        )),
    );
    Ok(RecoveryResult {
        remote_path,
        local_path,
        checksum,
    })
}

#[tauri::command]
pub async fn remote_transfer_pause(
    state: State<'_, RemoteState>,
    transfer_id: String,
    paused: bool,
) -> AppResult<()> {
    if let Some(flag) = state.transfer_pauses.lock().await.get(&transfer_id) {
        flag.store(paused, Ordering::Relaxed);
    }
    Ok(())
}

#[tauri::command]
pub async fn remote_transfer_cancel(
    state: State<'_, RemoteState>,
    transfer_id: String,
) -> AppResult<()> {
    if let Some(flag) = state.transfers.lock().await.get(&transfer_id) {
        flag.store(true, Ordering::Relaxed);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::TransferEvent;
    use crate::apps::my_remote_servers::models::ChecksumResult;

    #[test]
    fn serializes_transfer_events_in_camel_case() {
        let started = serde_json::to_value(TransferEvent::Started {
            transfer_id: "tx-1".into(),
            direction: "upload",
            file_name: "archive.tar.gz".into(),
            destination: "/home/pi/archive.tar.gz".into(),
            total_bytes: 4096,
            started_at_ms: 1700000000000,
        })
        .expect("serialize started");
        assert_eq!(started["kind"], "started");
        assert_eq!(started["transferId"], "tx-1");
        assert_eq!(started["direction"], "upload");
        assert_eq!(started["fileName"], "archive.tar.gz");
        assert_eq!(started["totalBytes"], 4096);
        assert_eq!(started["startedAtMs"], 1700000000000i64);

        let progress = serde_json::to_value(TransferEvent::Progress {
            transfer_id: "tx-1".into(),
            bytes_transferred: 2048,
            total_bytes: 4096,
            percent: 50,
            speed_bps: 1024,
            average_speed_bps: 1024,
            elapsed_ms: 2000,
            eta_ms: Some(2000),
            status: "running",
        })
        .expect("serialize progress");
        assert_eq!(progress["kind"], "progress");
        assert_eq!(progress["transferId"], "tx-1");
        assert_eq!(progress["bytesTransferred"], 2048);
        assert_eq!(progress["totalBytes"], 4096);
        assert_eq!(progress["speedBps"], 1024);
        assert_eq!(progress["averageSpeedBps"], 1024);
        assert_eq!(progress["elapsedMs"], 2000);
        assert_eq!(progress["etaMs"], 2000);

        let checksum = serde_json::to_value(TransferEvent::Checksum {
            transfer_id: "tx-1".into(),
            checksum: ChecksumResult {
                source_sha256: "abc".into(),
                destination_sha256: "abc".into(),
                matches: true,
            },
        })
        .expect("serialize checksum");
        assert_eq!(checksum["kind"], "checksum");
        assert_eq!(checksum["transferId"], "tx-1");
        assert_eq!(checksum["checksum"]["sourceSha256"], "abc");

        let finished = serde_json::to_value(TransferEvent::Finished {
            transfer_id: "tx-1".into(),
            status: "completed",
            detail: None,
            elapsed_ms: 2450,
            completed_at_ms: 1700000002450,
        })
        .expect("serialize finished");
        assert_eq!(finished["kind"], "finished");
        assert_eq!(finished["transferId"], "tx-1");
        assert_eq!(finished["status"], "completed");
        assert_eq!(finished["elapsedMs"], 2450);
        assert_eq!(finished["completedAtMs"], 1700000002450i64);
    }
}
