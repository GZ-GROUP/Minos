//! Shared SSH/SFTP primitives used by `share-scp` and `my-remote-servers`.
//! Host keys follow trust-on-first-use and are stored once per host:port.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex as StdMutex};
use std::time::Duration;

use russh::client;
use russh::keys::{HashAlg, PublicKeyOrCertificate};
use russh_sftp::client::SftpSession;
use russh_sftp::client::error::Error as SftpError;
use russh_sftp::protocol::StatusCode;
use serde::Serialize;
use tauri::Manager;
use zeroize::Zeroizing;

use super::error::{AppError, AppResult, ErrorCode};
use super::my_remote_servers::models::RemoteCrumb;
use super::ping_pong::validate_host;

const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);

pub struct Client {
    expected_fingerprint: Option<String>,
    seen_fingerprint: Arc<StdMutex<Option<String>>>,
}

impl client::Handler for Client {
    type Error = russh::Error;

    async fn check_server_key(
        &mut self,
        key: &PublicKeyOrCertificate,
    ) -> Result<bool, Self::Error> {
        let fingerprint = match key {
            PublicKeyOrCertificate::PublicKey { key, .. } => key.fingerprint(HashAlg::Sha256),
            PublicKeyOrCertificate::Certificate(certificate) => {
                certificate.public_key().fingerprint(HashAlg::Sha256)
            }
        }
        .to_string();
        let trusted = self
            .expected_fingerprint
            .as_ref()
            .is_none_or(|expected| *expected == fingerprint);
        if let Ok(mut seen) = self.seen_fingerprint.lock() {
            *seen = Some(fingerprint);
        }
        Ok(trusted)
    }
}

pub struct SshConnection {
    pub session: client::Handle<Client>,
    pub sftp: SftpSession,
    pub host: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ConnectInfo {
    pub home: String,
    pub fingerprint: String,
    pub new_host: bool,
}

#[derive(Debug, Default)]
pub struct ExecOutput {
    pub stdout: String,
    pub code: Option<u32>,
}

impl SshConnection {
    /// Runs a command on the remote shell without a local shell. The caller is
    /// responsible for quoting untrusted arguments with `quote_argument`.
    pub async fn exec(&self, command: &str) -> AppResult<ExecOutput> {
        let mut channel = self
            .session
            .channel_open_session()
            .await
            .map_err(ssh_error)?;
        channel.exec(true, command).await.map_err(ssh_error)?;

        let mut stdout = Vec::new();
        let mut code = None;
        while let Some(message) = channel.wait().await {
            match message {
                russh::ChannelMsg::Data { data } => stdout.extend_from_slice(&data),
                russh::ChannelMsg::ExitStatus { exit_status } => code = Some(exit_status),
                russh::ChannelMsg::Eof | russh::ChannelMsg::Close => break,
                _ => {}
            }
        }
        let _ = channel.close().await;
        Ok(ExecOutput {
            stdout: String::from_utf8_lossy(&stdout).into_owned(),
            code,
        })
    }
}

pub fn ssh_error(error: russh::Error) -> AppError {
    AppError::new(ErrorCode::Unreachable, error.to_string())
}

pub fn sftp_error(error: SftpError) -> AppError {
    let code = match &error {
        SftpError::Status(status) => match status.status_code {
            StatusCode::NoSuchFile => ErrorCode::NotFound,
            StatusCode::PermissionDenied => ErrorCode::PermissionDenied,
            _ => ErrorCode::Io,
        },
        SftpError::Timeout => ErrorCode::Timeout,
        _ => ErrorCode::Io,
    };
    AppError::new(code, error.to_string())
}

/// Remote paths are always POSIX, whatever the local OS.
pub fn remote_join(dir: &str, name: &str) -> String {
    if dir.ends_with('/') {
        format!("{dir}{name}")
    } else {
        format!("{dir}/{name}")
    }
}

pub fn remote_crumbs(host: &str, path: &str) -> Vec<RemoteCrumb> {
    let mut crumbs = vec![RemoteCrumb {
        name: host.to_string(),
        path: "/".into(),
    }];
    let mut walked = String::new();
    for part in path.split('/').filter(|part| !part.is_empty()) {
        walked = format!("{walked}/{part}");
        crumbs.push(RemoteCrumb {
            name: part.to_string(),
            path: walked.clone(),
        });
    }
    crumbs
}

pub fn known_hosts_path(app: &tauri::AppHandle) -> AppResult<PathBuf> {
    let dir = app
        .path()
        .app_data_dir()
        .map_err(|error| AppError::new(ErrorCode::Io, error.to_string()))?;
    fs::create_dir_all(&dir)?;
    Ok(dir.join("known_hosts.json"))
}

pub fn load_known_hosts(path: &Path) -> HashMap<String, String> {
    fs::read_to_string(path)
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}

#[tauri::command]
pub fn remote_host_key_accept(
    app: tauri::AppHandle,
    host: String,
    port: u16,
    fingerprint: String,
) -> AppResult<()> {
    let host = validate_host(&host)?.to_string();
    if port == 0 {
        return Err(AppError::new(
            ErrorCode::InvalidInput,
            "port must be between 1 and 65535",
        ));
    }
    let fingerprint = fingerprint.trim();
    let valid_fingerprint = fingerprint.len() <= 256
        && fingerprint.starts_with("SHA256:")
        && !fingerprint.chars().any(char::is_control);
    if !valid_fingerprint {
        return Err(AppError::new(
            ErrorCode::InvalidInput,
            "invalid host key fingerprint",
        ));
    }

    let path = known_hosts_path(&app)?;
    let mut hosts = load_known_hosts(&path);
    hosts.insert(format!("{host}:{port}"), fingerprint.to_string());
    fs::write(path, serde_json::to_string_pretty(&hosts)?)?;
    Ok(())
}

async fn establish(
    host: &str,
    port: u16,
    username: &str,
    password: String,
    expected: Option<String>,
) -> AppResult<(SshConnection, String, String)> {
    let seen = Arc::new(StdMutex::new(None));
    let handler = Client {
        expected_fingerprint: expected.clone(),
        seen_fingerprint: Arc::clone(&seen),
    };
    let config = Arc::new(client::Config {
        inactivity_timeout: Some(Duration::from_secs(600)),
        keepalive_interval: Some(Duration::from_secs(30)),
        ..Default::default()
    });

    let connected = tokio::time::timeout(
        CONNECT_TIMEOUT,
        client::connect(config, (host, port), handler),
    )
    .await
    .map_err(|_| AppError::new(ErrorCode::Timeout, "the server didn't answer in time"))?;
    let fingerprint = seen
        .lock()
        .ok()
        .and_then(|seen| seen.clone())
        .unwrap_or_default();
    let mut session = match connected {
        Ok(session) => session,
        Err(_)
            if expected
                .as_ref()
                .is_some_and(|expected| *expected != fingerprint) =>
        {
            return Err(AppError::with_fingerprint(
                ErrorCode::HostKeyChanged,
                "the server key changed",
                fingerprint,
            ));
        }
        Err(error) => return Err(ssh_error(error)),
    };

    let password = Zeroizing::new(password);
    let authenticated = session
        .authenticate_password(username, password.as_str())
        .await
        .map_err(ssh_error)?;
    if !authenticated.success() {
        return Err(AppError::new(
            ErrorCode::AuthFailed,
            "wrong user or password",
        ));
    }

    let channel = session.channel_open_session().await.map_err(ssh_error)?;
    channel
        .request_subsystem(true, "sftp")
        .await
        .map_err(ssh_error)?;
    let sftp = SftpSession::new(channel.into_stream())
        .await
        .map_err(sftp_error)?;
    let home = sftp.canonicalize(".").await.map_err(sftp_error)?;
    Ok((
        SshConnection {
            session,
            sftp,
            host: host.to_string(),
        },
        home,
        fingerprint,
    ))
}

/// Opens a connection and records a newly seen host key.
pub async fn connect(
    app: &tauri::AppHandle,
    host: &str,
    port: u16,
    username: &str,
    password: String,
) -> AppResult<(SshConnection, ConnectInfo)> {
    let host = host.trim().to_string();
    if host.is_empty() || username.trim().is_empty() || port == 0 {
        return Err(AppError::new(
            ErrorCode::InvalidInput,
            "host, port and user are required",
        ));
    }
    let hosts_path = known_hosts_path(app)?;
    let mut known_hosts = load_known_hosts(&hosts_path);
    let host_key = format!("{host}:{port}");
    let expected = known_hosts.get(&host_key).cloned();
    let (connection, home, fingerprint) =
        establish(&host, port, username.trim(), password, expected.clone()).await?;
    let new_host = expected.is_none();
    if new_host {
        known_hosts.insert(host_key, fingerprint.clone());
        let text = serde_json::to_string_pretty(&known_hosts)?;
        fs::write(&hosts_path, text)?;
    }
    Ok((
        connection,
        ConnectInfo {
            home,
            fingerprint,
            new_host,
        },
    ))
}

pub async fn disconnect(connection: &SshConnection) -> AppResult<()> {
    let _ = connection.sftp.close().await;
    let _ = connection
        .session
        .disconnect(russh::Disconnect::ByApplication, "", "en")
        .await;
    Ok(())
}
