//! Session/event history queries and TXT export.

use std::fs;

use tauri::State;

use super::RemoteState;
use super::models::{HistoryFilter, HistorySession};
use crate::apps::error::AppResult;

#[tauri::command]
pub async fn remote_history_list(
    state: State<'_, RemoteState>,
    filter: HistoryFilter,
) -> AppResult<Vec<HistorySession>> {
    state.db.history(&filter)
}

#[tauri::command]
pub async fn remote_history_export(
    state: State<'_, RemoteState>,
    filter: HistoryFilter,
    path: String,
) -> AppResult<()> {
    let history = state.db.history(&filter)?;
    let mut lines = vec![
        "Minos - Historial de servidores remotos".to_string(),
        "=".repeat(42),
        String::new(),
    ];
    for item in &history {
        lines.push(format!("Sesión: {}", item.session.id));
        lines.push(format!("Servidor: {}", item.session.server_name));
        lines.push(format!("Inicio: {}", item.session.started_at));
        lines.push(format!(
            "Fin: {}",
            item.session
                .ended_at
                .map(|value| value.to_string())
                .unwrap_or_else(|| "No disponible".into())
        ));
        lines.push(format!("Estado: {:?}", item.session.status));
        for event in &item.events {
            lines.push(format!(
                "  [{}] {} | {} | {}{}",
                event.timestamp,
                event.kind,
                event.result,
                event.description,
                event
                    .detail
                    .as_ref()
                    .map(|detail| format!(" | {detail}"))
                    .unwrap_or_default()
            ));
        }
        lines.push(String::new());
    }
    if history.is_empty() {
        lines.push("No hay eventos que coincidan con los filtros.".to_string());
    }
    fs::write(path, lines.join("\n"))?;
    Ok(())
}
