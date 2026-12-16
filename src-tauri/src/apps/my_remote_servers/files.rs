//! Remote directory browsing and server-side file copy (SFTP + WinRM/PSRP).

use std::path::Path;

use serde_json::Value;
use tauri::State;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

use super::models::{RemoteCrumb, RemoteEntry, RemoteListing};
use super::{RemoteState, RemoteTransport, SessionHandle, log, session};
use crate::apps::error::{AppError, AppResult, ErrorCode};
use crate::apps::ssh::{self, SshConnection};

async fn canonical(sftp: &russh_sftp::client::SftpSession, path: &str) -> AppResult<String> {
    sftp.canonicalize(path).await.map_err(ssh::sftp_error)
}

fn within_posix(root: &str, path: &str) -> bool {
    let root = root.trim_end_matches('/');
    path == root || path.starts_with(&format!("{root}/"))
}

fn within_windows(root: &str, path: &str) -> bool {
    let r = root.trim_end_matches('\\').to_ascii_lowercase();
    let p = path.trim_end_matches('\\').to_ascii_lowercase();
    p == r || p.starts_with(&format!("{r}\\"))
}

async fn effective_posix_root(handle: &SessionHandle, sftp: &SshConnection) -> String {
    if let Some(lab) = handle.lab_root.as_deref()
        && let Ok(real) = canonical(&sftp.sftp, lab).await
    {
        return real;
    }
    canonical(&sftp.sftp, &handle.home)
        .await
        .unwrap_or_else(|_| handle.home.clone())
}

fn win_crumbs(host: &str, root: &str, path: &str) -> Vec<RemoteCrumb> {
    let mut crumbs = vec![RemoteCrumb {
        name: host.to_string(),
        path: root.to_string(),
    }];
    let norm_root = root.trim_end_matches('\\');
    let norm_path = path.trim_end_matches('\\');
    if norm_path.len() > norm_root.len()
        && let Some(rel) = norm_path.get(norm_root.len()..)
    {
        let mut walked = norm_root.to_string();
        for part in rel.split('\\').filter(|p| !p.is_empty()) {
            walked = format!("{walked}\\{part}");
            crumbs.push(RemoteCrumb {
                name: part.to_string(),
                path: walked.clone(),
            });
        }
    }
    crumbs
}

async fn list_ssh(
    connection: &SshConnection,
    path: String,
    root: String,
) -> AppResult<RemoteListing> {
    let dir = canonical(&connection.sftp, &path).await?;
    if !within_posix(&root, &dir) {
        return Err(AppError::new(
            ErrorCode::PermissionDenied,
            "path escapes student workspace",
        ));
    }
    let mut entries = Vec::new();
    for item in connection
        .sftp
        .read_dir(dir.clone())
        .await
        .map_err(ssh::sftp_error)?
    {
        let name = item.file_name();
        if name == "." || name == ".." {
            continue;
        }
        let entry_path = ssh::remote_join(&dir, &name);
        let mut metadata = item.metadata();
        if metadata.is_symlink()
            && let Ok(target) = connection.sftp.metadata(entry_path.clone()).await
        {
            metadata = target;
        }
        entries.push(RemoteEntry {
            kind: if metadata.is_dir() { "dir" } else { "file" }.to_string(),
            size: if metadata.is_dir() {
                0
            } else {
                metadata.size.unwrap_or(0)
            },
            hidden: name.starts_with('.'),
            name,
            path: entry_path,
        });
    }
    entries.sort_by(|a, b| {
        (a.kind != "dir")
            .cmp(&(b.kind != "dir"))
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
    Ok(RemoteListing {
        crumbs: ssh::remote_crumbs(&connection.host, &dir),
        path: dir,
        home: root,
        entries,
    })
}

async fn list_winrm(
    conn: &super::winrm_smb::WinRmConnection,
    path: &str,
    root: &str,
) -> AppResult<RemoteListing> {
    let escaped = path.replace('\'', "''");
    let escaped_root = root.replace('\'', "''");
    let ps = format!(
        "$t='{escaped}'; if(-not (Test-Path $t)){{ $t='{escaped_root}' }}; $real=(Resolve-Path $t).Path; $items=@(Get-ChildItem -LiteralPath $real -Force -ErrorAction SilentlyContinue | ForEach-Object {{ [pscustomobject]@{{ name=$_.Name; path=$_.FullName; kind=if($_.PSIsContainer){{'dir'}}else{{'file'}}; size=if($_.PSIsContainer){{0}}else{{[int64]$_.Length}}; hidden=[bool]($_.Attributes -band [IO.FileAttributes]::Hidden) }} }}); [pscustomobject]@{{ path=$real; entries=$items }} | ConvertTo-Json -Compress -Depth 4"
    );
    let out = conn.exec(&ps).await?;
    let json: Value = serde_json::from_str(out.stdout.trim()).unwrap_or(Value::Null);
    let resolved = json
        .get("path")
        .and_then(Value::as_str)
        .unwrap_or(root)
        .to_string();
    if !within_windows(root, &resolved) {
        return Err(AppError::new(
            ErrorCode::PermissionDenied,
            "path escapes student workspace",
        ));
    }
    let raw_entries = match json.get("entries") {
        Some(Value::Array(arr)) => arr.clone(),
        Some(Value::Object(_)) => vec![json["entries"].clone()],
        _ => Vec::new(),
    };
    let mut entries: Vec<RemoteEntry> = raw_entries
        .into_iter()
        .filter_map(|item| {
            Some(RemoteEntry {
                name: item.get("name")?.as_str()?.to_string(),
                path: item.get("path")?.as_str()?.to_string(),
                kind: item.get("kind")?.as_str()?.to_string(),
                size: item.get("size").and_then(Value::as_u64).unwrap_or(0),
                hidden: item
                    .get("hidden")
                    .and_then(Value::as_bool)
                    .unwrap_or(false),
            })
        })
        .collect();
    entries.sort_by(|a, b| {
        (a.kind != "dir")
            .cmp(&(b.kind != "dir"))
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
    Ok(RemoteListing {
        crumbs: win_crumbs(&conn.host, root, &resolved),
        path: resolved,
        home: root.to_string(),
        entries,
    })
}

fn copy_name_with_suffix(name: &str, counter: usize) -> String {
    let path = Path::new(name);
    let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or(name);
    let ext = path.extension().and_then(|e| e.to_str());
    let suffix = if counter == 1 {
        "copia".to_string()
    } else {
        format!("copia_{counter}")
    };
    match ext {
        Some(ext) if !ext.is_empty() => format!("{stem}_{suffix}.{ext}"),
        _ => format!("{stem}_{suffix}"),
    }
}

#[tauri::command]
pub async fn remote_files_home(
    state: State<'_, RemoteState>,
    session_id: String,
) -> AppResult<RemoteListing> {
    let handle = session(&state, &session_id).await?;
    match &handle.connection {
        RemoteTransport::Ssh(ssh) => {
            let root = effective_posix_root(&handle, ssh).await;
            list_ssh(ssh, root.clone(), root).await
        }
        RemoteTransport::WinRm(conn) => {
            let root = handle.lab_root.as_deref().unwrap_or(&handle.home);
            list_winrm(conn, root, root).await
        }
    }
}

#[tauri::command]
pub async fn remote_files_list(
    state: State<'_, RemoteState>,
    session_id: String,
    path: String,
) -> AppResult<RemoteListing> {
    let handle = session(&state, &session_id).await?;
    match &handle.connection {
        RemoteTransport::Ssh(ssh) => {
            let root = effective_posix_root(&handle, ssh).await;
            let target = if path.is_empty() { root.clone() } else { path };
            list_ssh(ssh, target, root).await
        }
        RemoteTransport::WinRm(conn) => {
            let root = handle.lab_root.as_deref().unwrap_or(&handle.home);
            let target = if path.is_empty() { root } else { &path };
            list_winrm(conn, target, root).await
        }
    }
}

#[tauri::command]
pub async fn remote_files_mkdir(
    state: State<'_, RemoteState>,
    session_id: String,
    parent: String,
    name: String,
) -> AppResult<String> {
    let name = name.trim();
    if name.is_empty() || name.contains('/') || name.contains('\\') || name == ".." {
        return Err(AppError::new(ErrorCode::InvalidName, "invalid folder name"));
    }
    let handle = session(&state, &session_id).await?;
    let created = match &handle.connection {
        RemoteTransport::Ssh(ssh) => {
            let root = effective_posix_root(&handle, ssh).await;
            let parent_real = canonical(&ssh.sftp, &parent).await?;
            if !within_posix(&root, &parent_real) {
                return Err(AppError::new(
                    ErrorCode::PermissionDenied,
                    "path escapes student workspace",
                ));
            }
            let path = ssh::remote_join(&parent_real, name);
            if ssh
                .sftp
                .try_exists(path.clone())
                .await
                .map_err(ssh::sftp_error)?
            {
                return Err(AppError::new(ErrorCode::Exists, "folder already exists"));
            }
            ssh.sftp
                .create_dir(path.clone())
                .await
                .map_err(ssh::sftp_error)?;
            path
        }
        RemoteTransport::WinRm(conn) => {
            let root = handle.lab_root.as_deref().unwrap_or(&handle.home);
            if !within_windows(root, &parent) {
                return Err(AppError::new(
                    ErrorCode::PermissionDenied,
                    "path escapes student workspace",
                ));
            }
            let target = format!("{}\\{name}", parent.trim_end_matches('\\'));
            let escaped = target.replace('\'', "''");
            let ps = format!(
                "if(Test-Path '{escaped}'){{ Write-Error 'EXISTS'; exit 2 }}; New-Item -ItemType Directory -Path '{escaped}' | Out-Null; Write-Output '{escaped}'"
            );
            let out = conn.exec(&ps).await?;
            if out.code != Some(0) {
                return Err(AppError::new(ErrorCode::Exists, out.stdout));
            }
            target
        }
    };
    log(
        &state,
        &session_id,
        &handle.server_id,
        "file",
        &format!("created folder {created}"),
        "ok",
        None,
    );
    Ok(created)
}

#[tauri::command]
pub async fn remote_files_copy(
    state: State<'_, RemoteState>,
    session_id: String,
    source: String,
    target_dir: String,
    overwrite: bool,
) -> AppResult<String> {
    let handle = session(&state, &session_id).await?;
    let target = match &handle.connection {
        RemoteTransport::Ssh(ssh) => {
            let root = effective_posix_root(&handle, ssh).await;
            let source = canonical(&ssh.sftp, &source).await?;
            let target_dir = canonical(&ssh.sftp, &target_dir).await?;
            if !within_posix(&root, &source) || !within_posix(&root, &target_dir) {
                return Err(AppError::new(
                    ErrorCode::PermissionDenied,
                    "path escapes student workspace",
                ));
            }
            let name = source.rsplit('/').next().unwrap_or("copy");
            let mut target = ssh::remote_join(&target_dir, name);
            if !overwrite
                && ssh
                    .sftp
                    .try_exists(target.clone())
                    .await
                    .map_err(ssh::sftp_error)?
            {
                let mut counter = 1;
                loop {
                    let candidate =
                        ssh::remote_join(&target_dir, &copy_name_with_suffix(name, counter));
                    if !ssh
                        .sftp
                        .try_exists(candidate.clone())
                        .await
                        .map_err(ssh::sftp_error)?
                    {
                        target = candidate;
                        break;
                    }
                    counter += 1;
                    if counter > 100 {
                        return Err(AppError::new(ErrorCode::Exists, "too many copies"));
                    }
                }
            }
            let mut input = ssh.sftp.open(source.clone()).await.map_err(ssh::sftp_error)?;
            let mut output = ssh
                .sftp
                .create(target.clone())
                .await
                .map_err(ssh::sftp_error)?;
            let mut buffer = vec![0u8; 64 * 1024];
            loop {
                let read = input.read(&mut buffer).await?;
                if read == 0 {
                    break;
                }
                output.write_all(&buffer[..read]).await?;
            }
            output.shutdown().await?;
            target
        }
        RemoteTransport::WinRm(conn) => {
            let root = handle.lab_root.as_deref().unwrap_or(&handle.home);
            if !within_windows(root, &source) || !within_windows(root, &target_dir) {
                return Err(AppError::new(
                    ErrorCode::PermissionDenied,
                    "path escapes student workspace",
                ));
            }
            let name = source.rsplit(['\\', '/']).next().unwrap_or("copy");
            let mut dest = format!("{}\\{name}", target_dir.trim_end_matches('\\'));
            if !overwrite {
                let candidate_base = copy_name_with_suffix(name, 1);
                dest = format!("{}\\{candidate_base}", target_dir.trim_end_matches('\\'));
            }
            let esc_src = source.replace('\'', "''");
            let esc_dst = dest.replace('\'', "''");
            let ps = format!(
                "Copy-Item -LiteralPath '{esc_src}' -Destination '{esc_dst}' -Force; Write-Output '{esc_dst}'"
            );
            let out = conn.exec(&ps).await?;
            if out.code != Some(0) {
                return Err(AppError::new(ErrorCode::Io, out.stdout));
            }
            dest
        }
    };
    log(
        &state,
        &session_id,
        &handle.server_id,
        "file",
        &format!("copied {source} to {target}"),
        "ok",
        None,
    );
    Ok(target)
}
