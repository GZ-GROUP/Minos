//! Conservative temporary-file cleanup: scans `<lab_root>/Temporales` (or
//! known temp folders inside home if student ID is unset) and deletes only
//! confirmed paths after revalidating confinement.

use serde_json::Value;
use tauri::State;
use uuid::Uuid;

use super::models::{OptimizationItem, OptimizationPlan, OptimizationResult};
use super::temp_rules::rules_for;
use super::{RemoteState, RemoteTransport, log, session};
use crate::apps::error::AppResult;
use crate::apps::ssh::{self, SshConnection};

fn within(root: &str, path: &str) -> bool {
    let root = root.trim_end_matches('/');
    path == root || path.starts_with(&format!("{root}/"))
}

fn within_win(root: &str, path: &str) -> bool {
    let r = root.trim_end_matches('\\').to_ascii_lowercase();
    let p = path.trim_end_matches('\\').to_ascii_lowercase();
    p == r || p.starts_with(&format!("{r}\\"))
}

async fn canonical(connection: &SshConnection, path: &str) -> AppResult<String> {
    connection
        .sftp
        .canonicalize(path)
        .await
        .map_err(ssh::sftp_error)
}

async fn collect(
    connection: &SshConnection,
    scope: &str,
    path: &str,
    out: &mut Vec<OptimizationItem>,
) -> AppResult<()> {
    let real = canonical(connection, path).await?;
    if !within(scope, &real) {
        return Ok(());
    }
    let metadata = connection
        .sftp
        .metadata(real.clone())
        .await
        .map_err(ssh::sftp_error)?;
    if metadata.is_dir() {
        for item in connection
            .sftp
            .read_dir(real.clone())
            .await
            .map_err(ssh::sftp_error)?
        {
            let name = item.file_name();
            if name == "." || name == ".." {
                continue;
            }
            Box::pin(collect(
                connection,
                scope,
                &ssh::remote_join(&real, &name),
                out,
            ))
            .await?;
        }
    } else if metadata.is_symlink() {
        let target = canonical(connection, &real).await?;
        if within(scope, &target) {
            out.push(OptimizationItem {
                path: real,
                size_bytes: metadata.size.unwrap_or(0),
            });
        }
    } else {
        out.push(OptimizationItem {
            path: real,
            size_bytes: metadata.size.unwrap_or(0),
        });
    }
    Ok(())
}

#[tauri::command]
pub async fn remote_optimize_scan(
    state: State<'_, RemoteState>,
    session_id: String,
) -> AppResult<OptimizationPlan> {
    let handle = session(&state, &session_id).await?;
    let (scope, mut items) = match &handle.connection {
        RemoteTransport::Ssh(ssh) => {
            if let Some(lab_root) = handle.lab_root.as_deref() {
                let temp_dir = ssh::remote_join(lab_root, "Temporales");
                let mut items = Vec::new();
                if ssh
                    .sftp
                    .try_exists(temp_dir.clone())
                    .await
                    .map_err(ssh::sftp_error)?
                {
                    let real_temp = canonical(ssh, &temp_dir).await?;
                    collect(ssh, &real_temp, &real_temp, &mut items).await?;
                    (real_temp, items)
                } else {
                    (temp_dir, items)
                }
            } else {
                let home = canonical(ssh, &handle.home).await?;
                let mut items = Vec::new();
                for rule in rules_for(handle.os) {
                    let path = ssh::remote_join(&home, &rule.relative);
                    if ssh
                        .sftp
                        .try_exists(path.clone())
                        .await
                        .map_err(ssh::sftp_error)?
                    {
                        collect(ssh, &home, &path, &mut items).await?;
                    }
                }
                (home, items)
            }
        }
        RemoteTransport::WinRm(conn) => {
            let root = handle.lab_root.as_deref().unwrap_or(&handle.home);
            let temp_dir = format!("{}\\Temporales", root.trim_end_matches('\\'));
            let esc = temp_dir.replace('\'', "''");
            let ps = format!(
                "if(Test-Path '{esc}'){{ @(Get-ChildItem -LiteralPath '{esc}' -File -Recurse -ErrorAction SilentlyContinue | ForEach-Object {{ [pscustomobject]@{{ path=$_.FullName; size=[int64]$_.Length }} }}) | ConvertTo-Json -Compress }}else{{ '[]' }}"
            );
            let out = conn.exec(&ps).await?;
            let json: Value = serde_json::from_str(out.stdout.trim()).unwrap_or(Value::Null);
            let arr = match json {
                Value::Array(a) => a,
                Value::Object(_) => vec![json],
                _ => Vec::new(),
            };
            let items = arr
                .into_iter()
                .filter_map(|v| {
                    Some(OptimizationItem {
                        path: v.get("path")?.as_str()?.to_string(),
                        size_bytes: v.get("size")?.as_u64().unwrap_or(0),
                    })
                })
                .collect();
            (temp_dir, items)
        }
    };
    items.sort_by(|a, b| a.path.cmp(&b.path));
    items.dedup_by(|a, b| a.path == b.path);
    let total_bytes = items.iter().map(|item| item.size_bytes).sum();
    let id = Uuid::new_v4().to_string();
    state.plans.lock().await.insert(id.clone(), items.clone());
    Ok(OptimizationPlan {
        id,
        home: scope,
        items,
        total_bytes,
    })
}

#[tauri::command]
pub async fn remote_optimize_apply(
    state: State<'_, RemoteState>,
    session_id: String,
    plan_id: String,
    accepted_paths: Vec<String>,
) -> AppResult<OptimizationResult> {
    let handle = session(&state, &session_id).await?;
    let items = {
        let mut plans = state.plans.lock().await;
        plans.remove(&plan_id).unwrap_or_default()
    };
    let accepted: Vec<OptimizationItem> = items
        .into_iter()
        .filter(|item| accepted_paths.contains(&item.path))
        .collect();
    let mut removed = 0usize;
    let mut freed = 0u64;
    let mut failures = Vec::new();

    match &handle.connection {
        RemoteTransport::Ssh(ssh) => {
            let scope = if let Some(lab_root) = handle.lab_root.as_deref() {
                let temp = ssh::remote_join(lab_root, "Temporales");
                canonical(ssh, &temp).await.unwrap_or(temp)
            } else {
                canonical(ssh, &handle.home).await?
            };
            for item in &accepted {
                let real = match canonical(ssh, &item.path).await {
                    Ok(path) => path,
                    Err(error) => {
                        failures.push(format!("{}: {error}", item.path));
                        continue;
                    }
                };
                if !within(&scope, &real) || real == scope {
                    failures.push(format!("{}: outside allowed temp folder", item.path));
                    continue;
                }
                match ssh.sftp.remove_file(real).await {
                    Ok(()) => {
                        removed += 1;
                        freed += item.size_bytes;
                    }
                    Err(error) => failures.push(format!("{}: {error}", item.path)),
                }
            }
        }
        RemoteTransport::WinRm(conn) => {
            let root = handle.lab_root.as_deref().unwrap_or(&handle.home);
            let scope = format!("{}\\Temporales", root.trim_end_matches('\\'));
            for item in &accepted {
                if !within_win(&scope, &item.path) {
                    failures.push(format!("{}: outside allowed temp folder", item.path));
                    continue;
                }
                let esc = item.path.replace('\'', "''");
                let ps = format!("Remove-Item -LiteralPath '{esc}' -Force -ErrorAction Stop");
                match conn.exec(&ps).await {
                    Ok(out) if out.code == Some(0) => {
                        removed += 1;
                        freed += item.size_bytes;
                    }
                    Ok(out) => failures.push(format!("{}: {}", item.path, out.stdout.trim())),
                    Err(error) => failures.push(format!("{}: {error}", item.path)),
                }
            }
        }
    }

    log(
        &state,
        &session_id,
        &handle.server_id,
        "optimization",
        &format!("removed {removed} temporary files"),
        if failures.is_empty() { "ok" } else { "error" },
        Some(&format!("bytes_freed={freed}")),
    );
    Ok(OptimizationResult {
        files_removed: removed,
        bytes_freed: freed,
        failures,
    })
}
