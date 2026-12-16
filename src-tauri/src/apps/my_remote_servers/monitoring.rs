//! Live CPU/RAM/disk sampling. The frontend keeps a 60-point rolling history.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use serde::Serialize;
use tauri::State;
use tauri::ipc::Channel;

use super::models::{MetricSample, SystemInfo};
use super::remote_ops;
use super::{RemoteState, duration_ms, session};
use crate::apps::error::AppResult;

#[derive(Debug, Clone, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum MetricEvent {
    #[serde(rename_all = "camelCase")]
    Sample { sample: MetricSample },
}

async fn stop_monitor(state: &RemoteState, session_id: &str) {
    if let Some(cancel) = state.monitors.lock().await.remove(session_id) {
        cancel.store(true, Ordering::Relaxed);
    }
}

#[tauri::command]
pub async fn remote_monitor_info(
    state: State<'_, RemoteState>,
    session_id: String,
) -> AppResult<SystemInfo> {
    let handle = session(&state, &session_id).await?;
    let ops = remote_ops::for_kind(handle.os);
    Ok(ops
        .system_info(&handle.connection)
        .await
        .unwrap_or_default())
}

#[tauri::command]
pub async fn remote_monitor_start(
    state: State<'_, RemoteState>,
    session_id: String,
    interval_ms: u64,
    on_event: Channel<MetricEvent>,
) -> AppResult<()> {
    stop_monitor(&state, &session_id).await;
    let handle = session(&state, &session_id).await?;
    let cancel = Arc::new(AtomicBool::new(false));
    state
        .monitors
        .lock()
        .await
        .insert(session_id.clone(), Arc::clone(&cancel));
    let interval = duration_ms(interval_ms.max(250));
    let ops = remote_ops::for_kind(handle.os);
    let db = Arc::clone(&state.db);
    let server_id = handle.server_id.clone();
    tokio::spawn(async move {
        while !cancel.load(Ordering::Relaxed) {
            let sample = ops.sample(&handle.connection).await.unwrap_or_default();
            let _ = db.save_snapshot(&server_id, &sample);
            let _ = on_event.send(MetricEvent::Sample { sample });
            tokio::time::sleep(interval).await;
        }
    });
    Ok(())
}

#[tauri::command]
pub async fn remote_monitor_stop(
    state: State<'_, RemoteState>,
    session_id: String,
) -> AppResult<()> {
    stop_monitor(&state, &session_id).await;
    Ok(())
}
