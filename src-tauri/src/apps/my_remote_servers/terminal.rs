//! Interactive SSH PTY terminal (or line-buffered PowerShell over PSRP on WinRM).

use std::sync::Arc;

use serde::Serialize;
use tauri::State;
use tauri::ipc::Channel;
use tokio::sync::Mutex as AsyncMutex;
use uuid::Uuid;

use super::{RemoteState, RemoteTransport, TerminalBackend, TerminalHandle, log, session};
use crate::apps::error::AppResult;
use crate::apps::ssh::ssh_error;

#[derive(Debug, Clone, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum TerminalEvent {
    #[serde(rename_all = "camelCase")]
    Data {
        terminal_id: String,
        data: String,
    },
    #[serde(rename_all = "camelCase")]
    Exit {
        terminal_id: String,
        code: Option<u32>,
    },
}

#[tauri::command]
pub async fn remote_terminal_open(
    state: State<'_, RemoteState>,
    session_id: String,
    cols: u32,
    rows: u32,
    on_event: Channel<TerminalEvent>,
) -> AppResult<String> {
    let handle = session(&state, &session_id).await?;
    let id = Uuid::new_v4().to_string();
    match &handle.connection {
        RemoteTransport::Ssh(ssh) => {
            let channel = ssh
                .session
                .channel_open_session()
                .await
                .map_err(ssh_error)?;
            channel
                .request_pty(
                    true,
                    "xterm-256color",
                    cols.max(20),
                    rows.max(5),
                    0,
                    0,
                    &[],
                )
                .await
                .map_err(ssh_error)?;
            channel.request_shell(true).await.map_err(ssh_error)?;
            let (mut reader, writer) = channel.split();
            let shared = Arc::new(AsyncMutex::new(writer));
            let event_id = id.clone();
            let listener = tokio::spawn(async move {
                loop {
                    let message = reader.wait().await;
                    match message {
                        Some(russh::ChannelMsg::Data { data })
                        | Some(russh::ChannelMsg::ExtendedData { data, .. }) => {
                            let _ = on_event.send(TerminalEvent::Data {
                                terminal_id: event_id.clone(),
                                data: String::from_utf8_lossy(&data).into_owned(),
                            });
                        }
                        Some(russh::ChannelMsg::ExitStatus { exit_status }) => {
                            let _ = on_event.send(TerminalEvent::Exit {
                                terminal_id: event_id.clone(),
                                code: Some(exit_status),
                            });
                            break;
                        }
                        Some(russh::ChannelMsg::Eof) | Some(russh::ChannelMsg::Close) | None => {
                            let _ = on_event.send(TerminalEvent::Exit {
                                terminal_id: event_id.clone(),
                                code: None,
                            });
                            break;
                        }
                        _ => {}
                    }
                }
            });
            state.terminals.lock().await.insert(
                id.clone(),
                TerminalHandle {
                    session_id: session_id.clone(),
                    server_id: handle.server_id.clone(),
                    backend: TerminalBackend::Ssh {
                        channel: shared,
                        listener,
                    },
                },
            );
        }
        RemoteTransport::WinRm(conn) => {
            let prompt = format!("PS {}> ", conn.host);
            let _ = on_event.send(TerminalEvent::Data {
                terminal_id: id.clone(),
                data: format!("PowerShell PSRP ({}) — escribe un comando y pulsa Enter.\r\n{prompt}", conn.host),
            });
            state.terminals.lock().await.insert(
                id.clone(),
                TerminalHandle {
                    session_id: session_id.clone(),
                    server_id: handle.server_id.clone(),
                    backend: TerminalBackend::WinRm {
                        connection: conn.clone(),
                        on_event,
                        buffer: Arc::new(AsyncMutex::new(String::new())),
                    },
                },
            );
        }
    }
    log(
        &state,
        &session_id,
        &handle.server_id,
        "terminal",
        "terminal opened",
        "ok",
        None,
    );
    Ok(id)
}

#[tauri::command]
pub async fn remote_terminal_write(
    state: State<'_, RemoteState>,
    terminal_id: String,
    data: String,
) -> AppResult<()> {
    enum WriteTarget {
        Ssh(Arc<AsyncMutex<russh::ChannelWriteHalf<russh::client::Msg>>>),
        WinRm(
            super::winrm_smb::WinRmConnection,
            Channel<TerminalEvent>,
            Arc<AsyncMutex<String>>,
        ),
    }

    let target = {
        let terminals = state.terminals.lock().await;
        terminals.get(&terminal_id).map(|terminal| match &terminal.backend {
            TerminalBackend::Ssh { channel, .. } => WriteTarget::Ssh(Arc::clone(channel)),
            TerminalBackend::WinRm {
                connection,
                on_event,
                buffer,
            } => WriteTarget::WinRm(connection.clone(), on_event.clone(), Arc::clone(buffer)),
        })
    };

    match target {
        Some(WriteTarget::Ssh(channel)) => {
            channel
                .lock()
                .await
                .data_bytes(data.as_bytes().to_vec())
                .await
                .map_err(ssh_error)?;
        }
        Some(WriteTarget::WinRm(conn, on_event, buffer)) => {
            let mut command_to_run: Option<String> = None;
            {
                let mut buf = buffer.lock().await;
                for ch in data.chars() {
                    if ch == '\r' || ch == '\n' {
                        let cmd = std::mem::take(&mut *buf);
                        let _ = on_event.send(TerminalEvent::Data {
                            terminal_id: terminal_id.clone(),
                            data: "\r\n".into(),
                        });
                        command_to_run = Some(cmd);
                    } else if ch == '\u{7f}' || ch == '\u{8}' {
                        if buf.pop().is_some() {
                            let _ = on_event.send(TerminalEvent::Data {
                                terminal_id: terminal_id.clone(),
                                data: "\u{8} \u{8}".into(),
                            });
                        }
                    } else if !ch.is_control() {
                        buf.push(ch);
                        let _ = on_event.send(TerminalEvent::Data {
                            terminal_id: terminal_id.clone(),
                            data: ch.to_string(),
                        });
                    }
                }
            }
            if let Some(cmd) = command_to_run {
                let trimmed = cmd.trim();
                if !trimmed.is_empty() {
                    match conn.exec(trimmed).await {
                        Ok(out) => {
                            let text = out.stdout.replace('\n', "\r\n");
                            if !text.is_empty() {
                                let _ = on_event.send(TerminalEvent::Data {
                                    terminal_id: terminal_id.clone(),
                                    data: format!("{text}\r\n"),
                                });
                            }
                        }
                        Err(err) => {
                            let _ = on_event.send(TerminalEvent::Data {
                                terminal_id: terminal_id.clone(),
                                data: format!("Error: {err}\r\n"),
                            });
                        }
                    }
                }
                let _ = on_event.send(TerminalEvent::Data {
                    terminal_id: terminal_id.clone(),
                    data: format!("PS {}> ", conn.host),
                });
            }
        }
        None => {}
    }
    Ok(())
}

#[tauri::command]
pub async fn remote_terminal_resize(
    state: State<'_, RemoteState>,
    terminal_id: String,
    cols: u32,
    rows: u32,
) -> AppResult<()> {
    let channel = {
        let terminals = state.terminals.lock().await;
        terminals.get(&terminal_id).and_then(|terminal| match &terminal.backend {
            TerminalBackend::Ssh { channel, .. } => Some(Arc::clone(channel)),
            TerminalBackend::WinRm { .. } => None,
        })
    };
    if let Some(channel) = channel {
        let _ = channel
            .lock()
            .await
            .window_change(cols.max(20), rows.max(5), 0, 0)
            .await;
    }
    Ok(())
}

#[tauri::command]
pub async fn remote_terminal_close(
    state: State<'_, RemoteState>,
    terminal_id: String,
) -> AppResult<()> {
    if let Some(terminal) = state.terminals.lock().await.remove(&terminal_id) {
        if let TerminalBackend::Ssh { channel, listener } = terminal.backend {
            listener.abort();
            let _ = channel.lock().await.close().await;
        }
        log(
            &state,
            &terminal.session_id,
            &terminal.server_id,
            "terminal",
            "terminal closed",
            "ok",
            None,
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::TerminalEvent;

    #[test]
    fn serializes_terminal_events_in_camel_case() {
        let data = serde_json::to_value(TerminalEvent::Data {
            terminal_id: "t-1".into(),
            data: "hi\r\n".into(),
        })
        .expect("serialize data");
        assert_eq!(data["kind"], "data");
        assert_eq!(data["terminalId"], "t-1");
        assert_eq!(data["data"], "hi\r\n");

        let exit = serde_json::to_value(TerminalEvent::Exit {
            terminal_id: "t-1".into(),
            code: Some(0),
        })
        .expect("serialize exit");
        assert_eq!(exit["kind"], "exit");
        assert_eq!(exit["terminalId"], "t-1");
        assert_eq!(exit["code"], 0);
    }
}
