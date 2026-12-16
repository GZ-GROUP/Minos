//! Server report: student identity, system info, fresh metric sample, recent
//! events, and remote saving into `<lab_root>/Informes`.

use tauri::State;
use tokio::io::AsyncWriteExt;

use super::models::{HistoryFilter, ReportData};
use super::remote_ops;
use super::{RemoteState, RemoteTransport, log, session};
use crate::apps::error::{AppError, AppResult, ErrorCode};
use crate::apps::ssh;

#[tauri::command]
pub async fn remote_report_build(
    state: State<'_, RemoteState>,
    session_id: String,
) -> AppResult<ReportData> {
    let handle = session(&state, &session_id).await?;
    let server = state.db.get_server(&handle.server_id)?;
    let student = state.db.get_student_profile()?;
    let pending_activity = state.db.pending_count(&handle.server_id)?;
    let ops = remote_ops::for_kind(handle.os);
    let system = ops
        .system_info(&handle.connection)
        .await
        .unwrap_or_default();
    let current = ops.sample(&handle.connection).await.ok();
    if let Some(sample) = &current {
        let _ = state.db.save_snapshot(&handle.server_id, sample);
    }
    let filter = HistoryFilter {
        server_id: Some(handle.server_id.clone()),
        session_id: Some(session_id.clone()),
        ..Default::default()
    };
    let events = state
        .db
        .history(&filter)?
        .first()
        .map(|session| session.events.clone())
        .unwrap_or_default();
    log(
        &state,
        &session_id,
        &handle.server_id,
        "report",
        "report generated",
        "ok",
        None,
    );
    Ok(ReportData {
        server_name: server.name,
        generated_at: super::db::now_ms(),
        student,
        pending_activity,
        system,
        current,
        events,
    })
}

#[tauri::command]
pub async fn remote_report_text(
    state: State<'_, RemoteState>,
    session_id: String,
) -> AppResult<String> {
    let report = remote_report_build(state, session_id).await?;
    let mut lines = vec![
        format!("Minos - Reporte de {}", report.server_name),
        "=".repeat(44),
        String::new(),
        "Estudiante".into(),
        format!(
            "Nombre: {}",
            if report.student.name.is_empty() {
                "No configurado"
            } else {
                &report.student.name
            }
        ),
        format!(
            "Grupo: {}",
            if report.student.group.is_empty() {
                "No configurado"
            } else {
                &report.student.group
            }
        ),
        format!(
            "Identificador: {}",
            if report.student.identifier.is_empty() {
                "No configurado"
            } else {
                &report.student.identifier
            }
        ),
        format!("Registros pendientes de sincronizar: {}", report.pending_activity),
        String::new(),
        "Información general".into(),
        format!(
            "Equipo: {}",
            report.system.hostname.as_deref().unwrap_or("No disponible")
        ),
        format!(
            "Sistema operativo: {}",
            report.system.os_name.as_deref().unwrap_or("No disponible")
        ),
        format!(
            "Versión: {}",
            report
                .system
                .os_version
                .as_deref()
                .unwrap_or("No disponible")
        ),
        format!(
            "Arquitectura: {}",
            report.system.arch.as_deref().unwrap_or("No disponible")
        ),
        format!(
            "Procesador: {}",
            report.system.cpu.as_deref().unwrap_or("No disponible")
        ),
        format!(
            "Memoria instalada: {}",
            report
                .system
                .memory_bytes
                .map(|bytes| format!("{bytes} bytes"))
                .unwrap_or_else(|| "No disponible".into())
        ),
        String::new(),
        "Métricas actuales".into(),
    ];
    match report.current {
        Some(sample) => {
            lines.push(format!("CPU: {:?}%", sample.cpu_percent));
            lines.push(format!("RAM usada: {:?} bytes", sample.ram_used_bytes));
            lines.push(format!(
                "RAM disponible: {:?} bytes",
                sample.ram_available_bytes
            ));
            lines.push(format!(
                "Disco ({}): {:?} / {:?} bytes",
                sample.disk_mount.as_deref().unwrap_or("?"),
                sample.disk_used_bytes,
                sample.disk_total_bytes
            ));
        }
        None => lines.push("No disponible".into()),
    }
    lines.push(String::new());
    lines.push("Últimos eventos de la sesión".into());
    for event in report.events {
        lines.push(format!(
            "[{}] {} | {} | {}{}",
            event.timestamp,
            event.kind,
            event.result,
            event.description,
            event
                .detail
                .as_ref()
                .map(|d| format!(" | {d}"))
                .unwrap_or_default()
        ));
    }
    Ok(lines.join("\n"))
}

#[tauri::command]
pub async fn remote_report_save_remote(
    state: State<'_, RemoteState>,
    session_id: String,
    content: String,
) -> AppResult<String> {
    let handle = session(&state, &session_id).await?;
    let Some(root) = handle.lab_root.as_deref() else {
        return Err(AppError::new(
            ErrorCode::InvalidInput,
            "configure student identifier and prepare lab folders first",
        ));
    };
    let student = state.db.get_student_profile()?;
    let file_name = format!("informe_{}.txt", student.identifier);
    let remote_path = match &handle.connection {
        RemoteTransport::Ssh(conn) => {
            let dir = ssh::remote_join(root, "Informes");
            let path = ssh::remote_join(&dir, &file_name);
            let mut out = conn.sftp.create(path.clone()).await.map_err(ssh::sftp_error)?;
            out.write_all(content.as_bytes()).await?;
            out.shutdown().await?;
            path
        }
        RemoteTransport::WinRm(conn) => {
            let path = format!("{}\\Informes\\{file_name}", root.trim_end_matches('\\'));
            let esc = path.replace('\'', "''");
            let esc_content = content.replace('\'', "''");
            let ps = format!("Set-Content -Path '{esc}' -Value '{esc_content}' -Encoding UTF8");
            let out = conn.exec(&ps).await?;
            if out.code != Some(0) {
                return Err(AppError::new(ErrorCode::Io, out.stdout));
            }
            path
        }
    };
    log(
        &state,
        &session_id,
        &handle.server_id,
        "report",
        &format!("saved report to {remote_path}"),
        "ok",
        None,
    );
    Ok(remote_path)
}
