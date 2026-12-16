//! WinRM/PSRP (TCP 5985) and SMB (TCP 445) transport for Windows targets
//! such as `BOSGAME-SRV`. Credentials are passed via stdin/temp 0600 auth files
//! and never appear in command-line arguments or logs.

use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};

use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

use crate::apps::error::{AppError, AppResult, ErrorCode};
use crate::apps::ssh::ExecOutput;

#[derive(Clone)]
pub struct WinRmConnection {
    pub host: String,
    pub port: u16,
    pub username: String,
    password: Zeroizing<String>,
}

#[derive(Serialize)]
struct PsrpPayload<'a> {
    host: &'a str,
    port: u16,
    username: &'a str,
    password: &'a str,
    command: &'a str,
}

#[derive(Deserialize)]
struct PsrpResult {
    stdout: String,
    stderr: String,
    code: i32,
}

impl WinRmConnection {
    pub fn new(host: String, port: u16, username: String, password: String) -> Self {
        Self {
            host,
            port,
            username,
            password: Zeroizing::new(password),
        }
    }

    pub async fn test_connection(&self) -> AppResult<(String, String)> {
        let output = self
            .exec("Write-Output \"$env:COMPUTERNAME|$env:USERDOMAIN\\$env:USERNAME\"")
            .await?;
        if output.code != Some(0) {
            return Err(AppError::new(
                ErrorCode::AuthFailed,
                if output.stdout.trim().is_empty() {
                    "WinRM/PSRP authentication or connection failed"
                } else {
                    output.stdout.trim()
                },
            ));
        }
        let line = output.stdout.lines().next().unwrap_or("").trim();
        let mut parts = line.splitn(2, '|');
        let host = parts.next().unwrap_or("").to_string();
        let user = parts.next().unwrap_or("").to_string();
        Ok((host, user))
    }

    pub async fn exec(&self, ps_script: &str) -> AppResult<ExecOutput> {
        #[cfg(target_os = "windows")]
        {
            self.exec_windows(ps_script).await
        }
        #[cfg(not(target_os = "windows"))]
        {
            self.exec_python_psrp(ps_script).await
        }
    }

    #[cfg(not(target_os = "windows"))]
    async fn exec_python_psrp(&self, ps_script: &str) -> AppResult<ExecOutput> {
        let python = find_python_with_psrp().await;
        let script = r#"
import json, sys
try:
    from pypsrp.client import Client
except ImportError as exc:
    sys.stderr.write("PYPSRP_MISSING: " + str(exc))
    sys.exit(127)

payload = json.load(sys.stdin)
try:
    with Client(
        payload["host"],
        port=int(payload["port"]),
        username=payload["username"],
        password=payload["password"],
        ssl=False,
        auth="ntlm",
        encryption="always",
        connection_timeout=12,
    ) as client:
        stdout, streams, had_errors = client.execute_ps(payload["command"])
        stderr = "\n".join(str(e) for e in (streams.error or []))
        code = 1 if had_errors else 0
        sys.stdout.write(json.dumps({"stdout": stdout or "", "stderr": stderr, "code": code}))
except Exception as exc:
    sys.stderr.write(str(exc))
    sys.exit(2)
"#;
        let payload = serde_json::to_vec(&PsrpPayload {
            host: &self.host,
            port: self.port,
            username: &self.username,
            password: self.password.as_str(),
            command: ps_script,
        })?;

        let out = tokio::task::spawn_blocking(move || {
            let mut child = Command::new(&python)
                .args(["-c", script])
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()
                .map_err(|e| AppError::new(ErrorCode::Io, format!("python3 unavailable: {e}")))?;

            if let Some(mut stdin) = child.stdin.take() {
                let _ = stdin.write_all(&payload);
            }
            child.wait_with_output().map_err(AppError::from)
        })
        .await
        .map_err(|e| AppError::new(ErrorCode::Io, e.to_string()))??;
        let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
        if out.status.code() == Some(127) || stderr.contains("PYPSRP_MISSING") {
            return Err(AppError::new(
                ErrorCode::UnsupportedPlatform,
                "pypsrp is not installed for Python 3; install it in ~/lab-linux or system Python to connect to Windows over PSRP (port 5985)",
            ));
        }
        if !out.status.success() {
            let lower = stderr.to_ascii_lowercase();
            let code = if lower.contains("401")
                || lower.contains("unauthorized")
                || lower.contains("authentication")
                || lower.contains("credentials")
            {
                ErrorCode::AuthFailed
            } else if lower.contains("timed out") || lower.contains("timeout") {
                ErrorCode::Timeout
            } else {
                ErrorCode::Unreachable
            };
            return Err(AppError::new(
                code,
                if stderr.is_empty() {
                    "PSRP connection failed".into()
                } else {
                    stderr
                },
            ));
        }
        let parsed: PsrpResult = serde_json::from_slice(&out.stdout)
            .map_err(|e| AppError::new(ErrorCode::Io, format!("invalid PSRP response: {e}")))?;
        let combined = if parsed.stdout.is_empty() && !parsed.stderr.is_empty() {
            parsed.stderr
        } else {
            parsed.stdout
        };
        Ok(ExecOutput {
            stdout: combined,
            code: Some(parsed.code.max(0) as u32),
        })
    }

    #[cfg(target_os = "windows")]
    async fn exec_windows(&self, ps_script: &str) -> AppResult<ExecOutput> {
        let wrapper = r#"
$ErrorActionPreference = 'Stop'
$inputJson = [Console]::In.ReadToEnd() | ConvertFrom-Json
$sec = ConvertTo-SecureString $inputJson.password -AsPlainText -Force
$cred = New-Object System.Management.Automation.PSCredential($inputJson.username, $sec)
$so = New-PSSessionOption -SkipCACheck -SkipCNCheck -SkipRevocationCheck
$sess = New-PSSession -ComputerName $inputJson.host -Port ([int]$inputJson.port) -Credential $cred -Authentication Negotiate -SessionOption $so
try {
  $sb = [scriptblock]::Create($inputJson.command)
  $res = Invoke-Command -Session $sess -ScriptBlock $sb 2>&1 | Out-String
  [pscustomobject]@{ stdout = $res; stderr = ""; code = 0 } | ConvertTo-Json -Compress
} finally {
  Remove-PSSession -Session $sess -ErrorAction SilentlyContinue
}
"#;
        let payload = serde_json::to_vec(&PsrpPayload {
            host: &self.host,
            port: self.port,
            username: &self.username,
            password: self.password.as_str(),
            command: ps_script,
        })?;
        let out = tokio::task::spawn_blocking(move || {
            let mut child = Command::new("powershell")
                .args(["-NoProfile", "-NonInteractive", "-Command", wrapper])
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()
                .map_err(|e| AppError::new(ErrorCode::Io, format!("powershell unavailable: {e}")))?;
            if let Some(mut stdin) = child.stdin.take() {
                let _ = stdin.write_all(&payload);
            }
            child.wait_with_output().map_err(AppError::from)
        })
        .await
        .map_err(|e| AppError::new(ErrorCode::Io, e.to_string()))??;
        if !out.status.success() {
            let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
            return Err(AppError::new(ErrorCode::Unreachable, stderr));
        }
        let parsed: PsrpResult = serde_json::from_slice(&out.stdout)
            .map_err(|e| AppError::new(ErrorCode::Io, format!("invalid WinRM response: {e}")))?;
        Ok(ExecOutput {
            stdout: parsed.stdout,
            code: Some(parsed.code.max(0) as u32),
        })
    }

    /// Runs an `smbclient` command against `\\host\share` using an ephemeral 0600 auth file.
    #[cfg(not(target_os = "windows"))]
    pub async fn smb_command(&self, share: &str, smb_cmd: &str) -> AppResult<String> {
        let auth_path = std::env::temp_dir().join(format!("minos-smb-{}.auth", uuid::Uuid::new_v4()));
        let auth_content = format!(
            "username = {}\npassword = {}\n",
            self.username,
            self.password.as_str()
        );
        std::fs::write(&auth_path, auth_content)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&auth_path, std::fs::Permissions::from_mode(0o600));
        }
        struct AuthGuard(std::path::PathBuf);
        impl Drop for AuthGuard {
            fn drop(&mut self) {
                let _ = std::fs::remove_file(&self.0);
            }
        }
        let _guard = AuthGuard(auth_path.clone());

        let target = format!("//{}/{share}", self.host);
        let smb_owned = smb_cmd.to_string();
        let auth_clone = auth_path.clone();
        let out = tokio::task::spawn_blocking(move || {
            Command::new("smbclient")
                .arg(&target)
                .arg("-A")
                .arg(&auth_clone)
                .args(["-p", "445", "-c", &smb_owned])
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .output()
                .map_err(|e| AppError::new(ErrorCode::Io, format!("smbclient unavailable: {e}")))
        })
        .await
        .map_err(|e| AppError::new(ErrorCode::Io, e.to_string()))??;

        let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
        let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
        if !out.status.success() {
            let msg = if stderr.trim().is_empty() {
                stdout.trim().to_string()
            } else {
                stderr.trim().to_string()
            };
            let lower = msg.to_ascii_lowercase();
            let code = if lower.contains("logon_failure") || lower.contains("access_denied") {
                ErrorCode::AuthFailed
            } else if lower.contains("object_name_not_found") || lower.contains("no such file") {
                ErrorCode::NotFound
            } else {
                ErrorCode::Io
            };
            return Err(AppError::new(code, msg));
        }
        Ok(stdout)
    }

    pub async fn smb_download(
        &self,
        share: &str,
        remote_rel: &str,
        local_path: &Path,
    ) -> AppResult<()> {
        #[cfg(not(target_os = "windows"))]
        {
            let clean_remote = remote_rel.replace('/', "\\");
            let local_str = local_path.to_string_lossy();
            let cmd = format!(
                "get \"{}\" \"{}\"",
                clean_remote.replace('"', ""),
                local_str.replace('"', "")
            );
            self.smb_command(share, &cmd).await?;
            Ok(())
        }
        #[cfg(target_os = "windows")]
        {
            let unc = format!(
                "\\\\{}\\{}\\{}",
                self.host,
                share,
                remote_rel.replace('/', "\\").trim_start_matches('\\')
            );
            let cmd = format!(
                "Copy-Item -LiteralPath '{}' -Destination '{}' -Force",
                unc.replace('\'', "''"),
                local_path.to_string_lossy().replace('\'', "''")
            );
            let out = self.exec(&cmd).await?;
            if out.code != Some(0) {
                return Err(AppError::new(ErrorCode::Io, out.stdout));
            }
            Ok(())
        }
    }

    pub async fn smb_upload(
        &self,
        share: &str,
        local_path: &Path,
        remote_rel: &str,
    ) -> AppResult<()> {
        #[cfg(not(target_os = "windows"))]
        {
            let clean_remote = remote_rel.replace('/', "\\");
            let local_str = local_path.to_string_lossy();
            let cmd = format!(
                "put \"{}\" \"{}\"",
                local_str.replace('"', ""),
                clean_remote.replace('"', "")
            );
            self.smb_command(share, &cmd).await?;
            Ok(())
        }
        #[cfg(target_os = "windows")]
        {
            let unc = format!(
                "\\\\{}\\{}\\{}",
                self.host,
                share,
                remote_rel.replace('/', "\\").trim_start_matches('\\')
            );
            let cmd = format!(
                "Copy-Item -LiteralPath '{}' -Destination '{}' -Force",
                local_path.to_string_lossy().replace('\'', "''"),
                unc.replace('\'', "''")
            );
            let out = self.exec(&cmd).await?;
            if out.code != Some(0) {
                return Err(AppError::new(ErrorCode::Io, out.stdout));
            }
            Ok(())
        }
    }
}

#[cfg(not(target_os = "windows"))]
async fn find_python_with_psrp() -> String {
    if let Ok(home) = std::env::var("HOME") {
        let candidate = Path::new(&home).join("lab-linux/bin/python3");
        if candidate.exists() {
            return candidate.to_string_lossy().into_owned();
        }
        let candidate2 = Path::new(&home).join("lab-linux/bin/python");
        if candidate2.exists() {
            return candidate2.to_string_lossy().into_owned();
        }
    }
    "python3".to_string()
}
