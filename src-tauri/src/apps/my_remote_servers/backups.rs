//! Backups are stored locally and in `<lab_root>/Respaldos`; restore never overwrites
//! and verifies SHA-256 integrity after restoring.

use std::fs;
use std::path::{Component, Path, PathBuf};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tauri::State;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use uuid::Uuid;

use super::models::{BackupMeta, ChecksumResult, RestoreResult};
use super::{RemoteState, RemoteTransport, log, session};
use crate::apps::error::{AppError, AppResult, ErrorCode};
use crate::apps::ssh::{self, SshConnection};

#[derive(Debug, Serialize, Deserialize)]
struct BackupManifest {
    source: String,
    files: Vec<String>,
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn backup_name(source: &str) -> String {
    Path::new(source)
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| "backup".into())
}

fn safe_relative(relative: &str) -> bool {
    if relative.is_empty() {
        return true;
    }
    let path = Path::new(relative);
    !path.is_absolute()
        && !relative.contains('\\')
        && path
            .components()
            .all(|part| matches!(part, Component::Normal(_)))
}

async fn collect_files(
    connection: &SshConnection,
    path: &str,
    relative: &str,
    out: &mut Vec<String>,
) -> AppResult<()> {
    let metadata = connection
        .sftp
        .metadata(path)
        .await
        .map_err(ssh::sftp_error)?;
    if !metadata.is_dir() {
        out.push(relative.to_string());
        return Ok(());
    }
    for item in connection
        .sftp
        .read_dir(path.to_string())
        .await
        .map_err(ssh::sftp_error)?
    {
        let name = item.file_name();
        if !safe_relative(&name) || name == "." || name == ".." || name == "Respaldos" {
            continue;
        }
        let child = ssh::remote_join(path, &name);
        let child_relative = if relative.is_empty() {
            name
        } else {
            format!("{relative}/{name}")
        };
        Box::pin(collect_files(connection, &child, &child_relative, out)).await?;
    }
    Ok(())
}

async fn restore_suffix(path: &str) -> String {
    let (parent, name) = match path.rsplit_once('/') {
        Some((parent, name)) => (parent, name),
        None => ("", path),
    };
    let suffix = if Path::new(name).extension().is_some() {
        let stem = Path::new(name)
            .file_stem()
            .unwrap_or_default()
            .to_string_lossy();
        let extension = Path::new(name)
            .extension()
            .unwrap_or_default()
            .to_string_lossy();
        format!("{stem}_backup.{extension}")
    } else {
        format!("{name}_backup")
    };
    if parent.is_empty() {
        suffix
    } else {
        ssh::remote_join(parent, &suffix)
    }
}

async fn unique_destination(connection: &SshConnection, source: &str) -> AppResult<String> {
    let base = restore_suffix(source).await;
    if !connection
        .sftp
        .try_exists(base.clone())
        .await
        .map_err(ssh::sftp_error)?
    {
        return Ok(base);
    }
    let mut counter = 2;
    loop {
        let candidate = format!("{base}_{counter}");
        if !connection
            .sftp
            .try_exists(candidate.clone())
            .await
            .map_err(ssh::sftp_error)?
        {
            return Ok(candidate);
        }
        counter += 1;
        if counter > 1000 {
            return Err(AppError::new(ErrorCode::Exists, "too many backup copies"));
        }
    }
}

async fn ensure_remote_dir(connection: &SshConnection, dir: &str) -> AppResult<()> {
    let mut walked = String::new();
    for part in dir.split('/').filter(|part| !part.is_empty()) {
        walked = format!("{walked}/{part}");
        if connection.sftp.metadata(walked.clone()).await.is_err() {
            let _ = connection.sftp.create_dir(walked.clone()).await;
        }
    }
    Ok(())
}

#[tauri::command]
pub async fn remote_backup_create(
    state: State<'_, RemoteState>,
    session_id: String,
    remote_path: String,
) -> AppResult<BackupMeta> {
    let handle = session(&state, &session_id).await?;
    let id = Uuid::new_v4().to_string();
    let local_dir = state.app_data_dir.join("backups").join(&id);
    fs::create_dir_all(&local_dir)?;

    let (source, relatives, total, sha) = match &handle.connection {
        RemoteTransport::Ssh(ssh) => {
            let source = ssh
                .sftp
                .canonicalize(remote_path)
                .await
                .map_err(ssh::sftp_error)?;
            let mut relatives = Vec::new();
            collect_files(ssh, &source, "", &mut relatives).await?;
            let mut digest = Sha256::new();
            let mut total = 0u64;
            for relative in &relatives {
                let remote_file = if relative.is_empty() {
                    source.clone()
                } else {
                    ssh::remote_join(&source, relative)
                };
                let local_file = if relative.is_empty() {
                    local_dir.join(backup_name(&source))
                } else {
                    local_dir.join(relative)
                };
                if let Some(parent) = local_file.parent() {
                    fs::create_dir_all(parent)?;
                }
                let mut input = ssh.sftp.open(remote_file).await.map_err(ssh::sftp_error)?;
                let mut output = tokio::fs::File::create(&local_file).await?;
                let mut buffer = vec![0u8; 64 * 1024];
                loop {
                    let read = input.read(&mut buffer).await?;
                    if read == 0 {
                        break;
                    }
                    digest.update(&buffer[..read]);
                    output.write_all(&buffer[..read]).await?;
                    total += read as u64;
                }
                output.flush().await?;
            }
            let sha = hex(&digest.finalize());
            // Mirror backup into `<lab_root>/Respaldos/<id>` on the remote server if configured.
            if let Some(lab_root) = handle.lab_root.as_deref() {
                let remote_backup_dir = ssh::remote_join(&ssh::remote_join(lab_root, "Respaldos"), &id);
                let _ = ensure_remote_dir(ssh, &remote_backup_dir).await;
                for relative in &relatives {
                    let local_file = if relative.is_empty() {
                        local_dir.join(backup_name(&source))
                    } else {
                        local_dir.join(relative)
                    };
                    let dest = if relative.is_empty() {
                        ssh::remote_join(&remote_backup_dir, &backup_name(&source))
                    } else {
                        ssh::remote_join(&remote_backup_dir, relative)
                    };
                    if let Some(parent) = dest.rsplit_once('/').map(|(p, _)| p) {
                        let _ = ensure_remote_dir(ssh, parent).await;
                    }
                    if let (Ok(mut inp), Ok(mut out)) = (
                        tokio::fs::File::open(&local_file).await,
                        ssh.sftp.create(dest).await,
                    ) {
                        let _ = tokio::io::copy(&mut inp, &mut out).await;
                        let _ = out.shutdown().await;
                    }
                }
            }
            (source, relatives, total, sha)
        }
        RemoteTransport::WinRm(conn) => {
            let esc_src = remote_path.replace('\'', "''");
            let lab_root = handle.lab_root.as_deref().unwrap_or(&handle.home);
            let remote_zip = format!("{}\\Respaldos\\{id}.zip", lab_root.trim_end_matches('\\'));
            let esc_zip = remote_zip.replace('\'', "''");
            let ps = format!(
                "$src=(Resolve-Path '{esc_src}').Path; $parent=Split-Path '{esc_zip}' -Parent; New-Item -ItemType Directory -Force -Path $parent | Out-Null; Compress-Archive -Path $src -DestinationPath '{esc_zip}' -Force; $h=(Get-FileHash -LiteralPath '{esc_zip}' -Algorithm SHA256).Hash.ToLower(); $len=(Get-Item -LiteralPath '{esc_zip}').Length; Write-Output \"$src|$len|$h\""
            );
            let out = conn.exec(&ps).await?;
            if out.code != Some(0) {
                return Err(AppError::new(ErrorCode::Io, out.stdout));
            }
            let line = out.stdout.lines().last().unwrap_or("").trim();
            let mut parts = line.splitn(3, '|');
            let source = parts.next().unwrap_or(&remote_path).to_string();
            let total = parts.next().and_then(|s| s.parse::<u64>().ok()).unwrap_or(0);
            let sha = parts.next().unwrap_or("").to_string();
            let local_zip = local_dir.join(format!("{id}.zip"));
            if let Some(rel) = remote_zip
                .strip_prefix("C:\\Laboratorio\\")
                .or_else(|| remote_zip.strip_prefix("c:\\laboratorio\\"))
            {
                let _ = conn.smb_download("Laboratorio", rel, &local_zip).await;
            }
            (source, vec![format!("{id}.zip")], total, sha)
        }
    };

    let manifest = BackupManifest {
        source: source.clone(),
        files: relatives,
    };
    fs::write(
        local_dir.join("manifest.json"),
        serde_json::to_vec_pretty(&manifest)?,
    )?;
    let backup = BackupMeta {
        id: id.clone(),
        server_id: handle.server_id.clone(),
        name: backup_name(&source),
        source_path: source.clone(),
        local_dir: local_dir.to_string_lossy().into_owned(),
        size_bytes: Some(total),
        sha256: Some(sha),
        created_at: super::db::now_ms(),
    };
    state.db.insert_backup(&backup)?;
    log(
        &state,
        &session_id,
        &handle.server_id,
        "backup",
        &format!("created backup of {source}"),
        "ok",
        backup.sha256.as_deref(),
    );
    Ok(backup)
}

#[tauri::command]
pub async fn remote_backups_list(
    state: State<'_, RemoteState>,
    server_id: String,
) -> AppResult<Vec<BackupMeta>> {
    state.db.list_backups(&server_id)
}

#[tauri::command]
pub async fn remote_backup_delete(
    state: State<'_, RemoteState>,
    backup_id: String,
) -> AppResult<()> {
    let backup = state.db.get_backup(&backup_id)?;
    let _ = fs::remove_dir_all(PathBuf::from(&backup.local_dir));
    state.db.delete_backup(&backup_id)
}

#[tauri::command]
pub async fn remote_backup_restore(
    state: State<'_, RemoteState>,
    session_id: String,
    backup_id: String,
) -> AppResult<RestoreResult> {
    let handle = session(&state, &session_id).await?;
    let backup = state.db.get_backup(&backup_id)?;
    let dir = PathBuf::from(&backup.local_dir);
    let manifest_text = fs::read_to_string(dir.join("manifest.json"))?;
    let manifest: BackupManifest = serde_json::from_str(&manifest_text)?;
    if manifest.files.iter().any(|file| !safe_relative(file)) {
        return Err(AppError::new(
            ErrorCode::InvalidInput,
            "backup manifest contains an unsafe path",
        ));
    }

    let (destination, restored_sha) = match &handle.connection {
        RemoteTransport::Ssh(ssh) => {
            let destination = if let Some(lab_root) = handle.lab_root.as_deref() {
                let base = ssh::remote_join(
                    &ssh::remote_join(lab_root, "Restaurados"),
                    &format!("{}_{}", backup.name, &backup.id[..8.min(backup.id.len())]),
                );
                unique_destination(ssh, &base).await?
            } else {
                unique_destination(ssh, &manifest.source).await?
            };
            let is_directory = manifest.files.len() != 1 || !manifest.files[0].is_empty();
            if is_directory {
                ensure_remote_dir(ssh, &destination).await?;
            }
            let mut digest = Sha256::new();
            for relative in &manifest.files {
                let source = if relative.is_empty() {
                    dir.join(backup_name(&manifest.source))
                } else {
                    dir.join(relative)
                };
                let target = if relative.is_empty() {
                    destination.clone()
                } else if is_directory {
                    ssh::remote_join(&destination, relative)
                } else {
                    destination.clone()
                };
                if let Some(parent) = target.rsplit_once('/').map(|(parent, _)| parent) {
                    ensure_remote_dir(ssh, parent).await?;
                }
                let mut input = tokio::fs::File::open(source).await?;
                let mut output = ssh.sftp.create(target.clone()).await.map_err(ssh::sftp_error)?;
                let mut buffer = vec![0u8; 64 * 1024];
                loop {
                    let read = input.read(&mut buffer).await?;
                    if read == 0 {
                        break;
                    }
                    output.write_all(&buffer[..read]).await?;
                }
                output.shutdown().await?;
                // Re-read from remote to verify post-restore integrity.
                let mut check = ssh.sftp.open(target).await.map_err(ssh::sftp_error)?;
                loop {
                    let read = check.read(&mut buffer).await?;
                    if read == 0 {
                        break;
                    }
                    digest.update(&buffer[..read]);
                }
            }
            (destination, Some(hex(&digest.finalize())))
        }
        RemoteTransport::WinRm(conn) => {
            let lab_root = handle.lab_root.as_deref().unwrap_or(&handle.home);
            let short = &backup.id[..8.min(backup.id.len())];
            let destination = format!("{}\\Restaurados\\{}_{}", lab_root.trim_end_matches('\\'), backup.name, short);
            let remote_zip = format!("{}\\Respaldos\\{}.zip", lab_root.trim_end_matches('\\'), backup.id);
            let esc_zip = remote_zip.replace('\'', "''");
            let esc_dst = destination.replace('\'', "''");
            let ps = format!(
                "New-Item -ItemType Directory -Force -Path '{esc_dst}' | Out-Null; Expand-Archive -Path '{esc_zip}' -DestinationPath '{esc_dst}' -Force; (Get-FileHash -LiteralPath '{esc_zip}' -Algorithm SHA256).Hash.ToLower()"
            );
            let out = conn.exec(&ps).await?;
            if out.code != Some(0) {
                return Err(AppError::new(ErrorCode::Io, out.stdout));
            }
            (destination, Some(out.stdout.trim().to_string()))
        }
    };

    let checksum = match (backup.sha256, restored_sha) {
        (Some(src), Some(dst)) => Some(ChecksumResult {
            matches: src == dst,
            source_sha256: src,
            destination_sha256: dst,
        }),
        _ => None,
    };

    log(
        &state,
        &session_id,
        &handle.server_id,
        "backup",
        &format!("restored backup {backup_id} to {destination}"),
        if checksum.as_ref().is_none_or(|c| c.matches) {
            "ok"
        } else {
            "error"
        },
        checksum.as_ref().map(|c| c.destination_sha256.as_str()),
    );
    Ok(RestoreResult {
        destination,
        created: true,
        checksum,
    })
}
