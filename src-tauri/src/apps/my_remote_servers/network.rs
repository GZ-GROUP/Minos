//! Remote TCP checks, ping and interface inventory.

use tauri::State;

use super::models::{InterfaceInfo, OsKind, PingResult, PortStatus, ServerStatus};
use super::remote_ops;
use super::{RemoteState, log, session};
use crate::apps::error::{AppError, AppResult, ErrorCode};
use crate::apps::ping_pong::validate_host;

fn parse_rtt_ms(stdout: &str) -> Option<f64> {
    for token in stdout.split_whitespace() {
        let lower = token.to_ascii_lowercase();
        if let Some(rest) = lower.strip_prefix("time=").or_else(|| lower.strip_prefix("tiempo=")) {
            let num = rest.trim_end_matches("ms");
            if let Ok(value) = num.parse::<f64>() {
                return Some(value);
            }
        }
    }
    None
}

#[tauri::command]
pub async fn remote_net_tcp_check(
    state: State<'_, RemoteState>,
    session_id: String,
    host: String,
    port: u16,
    timeout_ms: u64,
) -> AppResult<PortStatus> {
    if port == 0 {
        return Err(AppError::new(
            ErrorCode::InvalidInput,
            "port must be 1-65535",
        ));
    }
    let host = validate_host(&host)?.to_string();
    let handle = session(&state, &session_id).await?;
    let ops = remote_ops::for_kind(handle.os);
    let status = ops
        .tcp_check(&handle.connection, &host, port, (timeout_ms / 1000).max(1))
        .await?;
    log(
        &state,
        &session_id,
        &handle.server_id,
        "network",
        &format!("tcp check {host}:{port}"),
        "ok",
        Some(match status {
            PortStatus::Accepted => "accepted",
            PortStatus::Rejected => "rejected",
            PortStatus::Indeterminate => "indeterminate",
        }),
    );
    Ok(status)
}

#[tauri::command]
pub async fn remote_net_ping(
    state: State<'_, RemoteState>,
    session_id: String,
    host: String,
) -> AppResult<PingResult> {
    let host = validate_host(&host)?.to_string();
    let handle = session(&state, &session_id).await?;
    let ops = remote_ops::for_kind(handle.os);
    let command = match handle.os {
        OsKind::Linux => format!("ping -c 1 -W 1 {}", ops.quote(&host)),
        OsKind::Macos => format!("ping -c 1 -t 1 {}", ops.quote(&host)),
        OsKind::Windows => format!("ping -n 1 -w 1000 {}", ops.quote(&host)),
    };
    let output = handle.connection.exec(&command).await?;
    let ok = output.code == Some(0);
    let rtt_ms = if ok { parse_rtt_ms(&output.stdout) } else { None };
    let status = if ok {
        ServerStatus::Online
    } else {
        ServerStatus::Offline
    };
    let detail = if ok {
        rtt_ms
            .map(|ms| format!("{ms:.2} ms"))
            .unwrap_or_else(|| "reachable".into())
    } else {
        "no response (does not prove host is off)".into()
    };
    log(
        &state,
        &session_id,
        &handle.server_id,
        "network",
        &format!("ping {host}"),
        "ok",
        Some(&detail),
    );
    Ok(PingResult {
        status,
        rtt_ms,
        method: "ICMP".into(),
        detail,
    })
}

#[tauri::command]
pub async fn remote_net_interfaces(
    state: State<'_, RemoteState>,
    session_id: String,
) -> AppResult<Vec<InterfaceInfo>> {
    let handle = session(&state, &session_id).await?;
    let ops = remote_ops::for_kind(handle.os);
    Ok(ops.interfaces(&handle.connection).await.unwrap_or_default())
}
