//! Remote process listing and termination.

use tauri::State;

use super::models::{ProcessInfo, ServiceActionResult, ServiceInfo};
use super::remote_ops;
use super::{RemoteState, log, session};
use crate::apps::error::AppResult;

#[tauri::command]
pub async fn remote_processes_list(
    state: State<'_, RemoteState>,
    session_id: String,
) -> AppResult<Vec<ProcessInfo>> {
    let handle = session(&state, &session_id).await?;
    let ops = remote_ops::for_kind(handle.os);
    let mut processes = ops.processes(&handle.connection).await.unwrap_or_default();
    processes.sort_by(|a, b| {
        b.cpu_percent
            .unwrap_or(0.0)
            .partial_cmp(&a.cpu_percent.unwrap_or(0.0))
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    Ok(processes)
}

#[tauri::command]
pub async fn remote_process_stop(
    state: State<'_, RemoteState>,
    session_id: String,
    pid: u32,
    force: bool,
) -> AppResult<()> {
    let handle = session(&state, &session_id).await?;
    let ops = remote_ops::for_kind(handle.os);
    ops.stop_process(&handle.connection, pid, force).await?;
    log(
        &state,
        &session_id,
        &handle.server_id,
        "process",
        &format!("stopped process {pid}"),
        "ok",
        if force { Some("force=true") } else { None },
    );
    Ok(())
}

#[tauri::command]
pub async fn remote_services_list(
    state: State<'_, RemoteState>,
    session_id: String,
) -> AppResult<Vec<ServiceInfo>> {
    let handle = session(&state, &session_id).await?;
    let ops = remote_ops::for_kind(handle.os);
    let mut services = ops.services(&handle.connection).await.unwrap_or_default();
    services.sort_by_key(|service| service.name.to_lowercase());
    Ok(services)
}

#[tauri::command]
pub async fn remote_service_action(
    state: State<'_, RemoteState>,
    session_id: String,
    name: String,
    action: String,
) -> AppResult<ServiceActionResult> {
    let handle = session(&state, &session_id).await?;
    let ops = remote_ops::for_kind(handle.os);
    match ops.service_action(&handle.connection, &name, &action).await {
        Ok(verified_state) => {
            log(
                &state,
                &session_id,
                &handle.server_id,
                "service",
                &format!("{action} service {name}"),
                "ok",
                verified_state.as_deref(),
            );
            Ok(ServiceActionResult {
                name,
                action,
                state: verified_state,
            })
        }
        Err(error) => {
            let detail = error.to_string();
            log(
                &state,
                &session_id,
                &handle.server_id,
                "service",
                &format!("{action} service {name}"),
                "error",
                Some(&detail),
            );
            Err(error.into())
        }
    }
}
