//! Remote file transfer over SSH. SCP can't list folders, so browsing, upload and
//! download use SFTP (same SSH connection and credentials). Pure Rust (`russh`),
//! so it works the same on every OS. Connection code is shared with
//! `my-remote-servers` through `apps::ssh`.

use std::path::Path;

use russh_sftp::client::SftpSession;
use serde::Serialize;
use tauri::State;
use tokio::io::AsyncWriteExt;
use tokio::sync::Mutex;

use super::error::{AppError, AppResult, ErrorCode};
use super::file_io::file_name;
use super::ssh::{self, SshConnection};

#[derive(Default)]
pub struct ScpState(Mutex<Option<SshConnection>>);

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteEntry {
    name: String,
    path: String,
    /// "dir" | "file"
    kind: &'static str,
    size: u64,
    modified_ms: Option<u64>,
    hidden: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteListing {
    path: String,
    crumbs: Vec<super::my_remote_servers::models::RemoteCrumb>,
    entries: Vec<RemoteEntry>,
}

async fn connection(
    state: &ScpState,
) -> AppResult<tokio::sync::MutexGuard<'_, Option<SshConnection>>> {
    let guard = state.0.lock().await;
    if guard.is_none() {
        return Err(AppError::new(ErrorCode::NotConnected, "not connected"));
    }
    Ok(guard)
}

#[tauri::command]
pub async fn scp_connect(
    app: tauri::AppHandle,
    state: State<'_, ScpState>,
    host: String,
    port: u16,
    username: String,
    password: String,
) -> AppResult<ssh::ConnectInfo> {
    let (connection, info) = ssh::connect(&app, &host, port, &username, password).await?;
    if let Some(previous) = state.0.lock().await.replace(connection) {
        let _ = ssh::disconnect(&previous).await;
    }
    Ok(info)
}

#[tauri::command]
pub async fn scp_list(
    state: State<'_, ScpState>,
    path: String,
    show_hidden: bool,
) -> AppResult<RemoteListing> {
    let guard = connection(&state).await?;
    let connection = guard.as_ref().expect("checked by connection()");
    let sftp: &SftpSession = &connection.sftp;
    let dir = sftp.canonicalize(path).await.map_err(ssh::sftp_error)?;

    let mut entries = Vec::new();
    for item in sftp.read_dir(dir.clone()).await.map_err(ssh::sftp_error)? {
        let name = item.file_name();
        if name == "." || name == ".." {
            continue;
        }
        let hidden = name.starts_with('.');
        if hidden && !show_hidden {
            continue;
        }
        let path = ssh::remote_join(&dir, &name);
        let mut metadata = item.metadata();
        if metadata.is_symlink()
            && let Ok(target) = sftp.metadata(path.clone()).await
        {
            metadata = target;
        }
        let is_dir = metadata.is_dir();
        entries.push(RemoteEntry {
            kind: if is_dir { "dir" } else { "file" },
            size: if is_dir {
                0
            } else {
                metadata.size.unwrap_or(0)
            },
            modified_ms: metadata.mtime.map(|seconds| u64::from(seconds) * 1000),
            name,
            path,
            hidden,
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
        entries,
    })
}

#[tauri::command]
pub async fn scp_upload(
    state: State<'_, ScpState>,
    local_path: String,
    remote_dir: String,
    overwrite: bool,
) -> AppResult<String> {
    let guard = connection(&state).await?;
    let sftp = &guard.as_ref().expect("checked by connection()").sftp;
    let remote_path = ssh::remote_join(&remote_dir, &file_name(Path::new(&local_path)));
    if !overwrite
        && sftp
            .try_exists(remote_path.clone())
            .await
            .map_err(ssh::sftp_error)?
    {
        return Err(AppError::new(
            ErrorCode::Exists,
            "a file with that name already exists",
        ));
    }
    let mut local = tokio::fs::File::open(&local_path).await?;
    let mut remote = sftp
        .create(remote_path.clone())
        .await
        .map_err(ssh::sftp_error)?;
    tokio::io::copy(&mut local, &mut remote).await?;
    remote.shutdown().await?;
    Ok(remote_path)
}

#[tauri::command]
pub async fn scp_download(
    state: State<'_, ScpState>,
    remote_path: String,
    local_path: String,
) -> AppResult<()> {
    let guard = connection(&state).await?;
    let sftp = &guard.as_ref().expect("checked by connection()").sftp;
    let mut remote = sftp.open(remote_path).await.map_err(ssh::sftp_error)?;
    let mut local = tokio::fs::File::create(&local_path).await?;
    tokio::io::copy(&mut remote, &mut local).await?;
    local.flush().await?;
    Ok(())
}

#[tauri::command]
pub async fn scp_disconnect(state: State<'_, ScpState>) -> AppResult<()> {
    if let Some(previous) = state.0.lock().await.take() {
        let _ = ssh::disconnect(&previous).await;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_posix_paths_and_crumbs() {
        assert_eq!(ssh::remote_join("/", "etc"), "/etc");
        assert_eq!(ssh::remote_join("/home/ian", "a.txt"), "/home/ian/a.txt");
        let crumbs = ssh::remote_crumbs("server", "/home/ian");
        let names: Vec<_> = crumbs.iter().map(|c| c.name.as_str()).collect();
        let paths: Vec<_> = crumbs.iter().map(|c| c.path.as_str()).collect();
        assert_eq!(names, ["server", "home", "ian"]);
        assert_eq!(paths, ["/", "/home", "/home/ian"]);
    }
}
