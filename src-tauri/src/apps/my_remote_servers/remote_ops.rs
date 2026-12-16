//! Per-OS remote command abstraction. Every command is parsed defensively and
//! missing values stay `None`, which the UI renders as "No disponible".

use std::collections::BTreeMap;
use std::sync::Arc;

use async_trait::async_trait;
use serde_json::Value;

use super::RemoteTransport;
use super::error::RemoteResult;
use super::models::{
    InterfaceInfo, MetricSample, OsKind, PortStatus, ProcessInfo, ServiceInfo, SystemInfo,
};

#[async_trait]
pub trait RemoteOps: Send + Sync {
    fn quote(&self, value: &str) -> String;
    async fn detect(&self, connection: &RemoteTransport) -> RemoteResult<OsKind>;
    async fn system_info(&self, connection: &RemoteTransport) -> RemoteResult<SystemInfo>;
    async fn sample(&self, connection: &RemoteTransport) -> RemoteResult<MetricSample>;
    async fn processes(&self, connection: &RemoteTransport) -> RemoteResult<Vec<ProcessInfo>>;
    async fn stop_process(
        &self,
        connection: &RemoteTransport,
        pid: u32,
        force: bool,
    ) -> RemoteResult<()>;
    async fn services(&self, connection: &RemoteTransport) -> RemoteResult<Vec<ServiceInfo>>;
    async fn service_action(
        &self,
        connection: &RemoteTransport,
        name: &str,
        action: &str,
    ) -> RemoteResult<Option<String>>;
    async fn interfaces(&self, connection: &RemoteTransport) -> RemoteResult<Vec<InterfaceInfo>>;
    async fn tcp_check(
        &self,
        connection: &RemoteTransport,
        host: &str,
        port: u16,
        timeout_s: u64,
    ) -> RemoteResult<PortStatus>;
}

pub fn for_kind(kind: OsKind) -> Arc<dyn RemoteOps> {
    match kind {
        OsKind::Linux => Arc::new(LinuxOps),
        OsKind::Macos => Arc::new(MacosOps),
        OsKind::Windows => Arc::new(WindowsOps),
    }
}

fn unix_quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', "'\\''"))
}

fn windows_quote(value: &str) -> String {
    format!("\"{}\"", value.replace('"', "\\\"").replace('%', "%%"))
}

fn safe_service_name(name: &str) -> RemoteResult<&str> {
    let name = name.trim();
    let valid = !name.is_empty()
        && name.len() <= 128
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-' | '@'));
    if valid {
        Ok(name)
    } else {
        Err(super::error::RemoteError::Command(
            "invalid service name".into(),
        ))
    }
}

fn is_protected_service(name: &str) -> bool {
    let lower = name.trim().to_ascii_lowercase();
    matches!(
        lower.as_str(),
        "ssh"
            | "ssh.service"
            | "sshd"
            | "sshd.service"
            | "winrm"
            | "lanmanserver"
            | "lanmanworkstation"
            | "systemd-journald"
            | "systemd-journald.service"
            | "dbus"
            | "dbus.service"
    )
}

async fn exec_ok(connection: &RemoteTransport, command: &str) -> RemoteResult<String> {
    let output = connection.exec(command).await?;
    Ok(output.stdout.trim().to_string())
}

async fn exec_checked(connection: &RemoteTransport, command: &str) -> RemoteResult<String> {
    let output = connection.exec(command).await?;
    if output.code == Some(0) {
        Ok(output.stdout.trim().to_string())
    } else {
        let msg = output.stdout.trim();
        Err(super::error::RemoteError::Command(if msg.is_empty() {
            format!("remote command exited with {:?}", output.code)
        } else {
            msg.to_string()
        }))
    }
}

fn parse_free_b(text: &str) -> Option<(u64, u64, u64)> {
    let line = text.lines().find(|line| line.starts_with("Mem:"))?;
    let parts: Vec<&str> = line.split_whitespace().collect();
    let total: u64 = parts.get(1)?.parse().ok()?;
    let available: u64 = parts.get(6)?.parse().ok()?;
    Some((total.saturating_sub(available), total, available))
}

fn parse_df_last(text: &str) -> Option<(u64, u64)> {
    let line = text.lines().skip(1).find(|line| !line.trim().is_empty())?;
    let parts: Vec<&str> = line.split_whitespace().collect();
    if parts.len() < 3 {
        return None;
    }
    let used = parts[2].parse().ok()?;
    let total = parts[1].parse().ok()?;
    Some((used, total))
}

fn parse_proc_stat(text: &str) -> Option<(u64, u64)> {
    let line = text.lines().find(|line| line.starts_with("cpu "))?;
    let values: Vec<u64> = line
        .split_whitespace()
        .skip(1)
        .filter_map(|v| v.parse().ok())
        .collect();
    if values.len() < 4 {
        return None;
    }
    let idle = values[3] + values.get(4).copied().unwrap_or(0);
    let total: u64 = values.iter().sum();
    Some((total, idle))
}

fn parse_linux_processes(text: &str) -> Vec<ProcessInfo> {
    text.lines()
        .filter_map(|line| {
            let mut parts = line.split_whitespace();
            let pid = parts.next()?.parse().ok()?;
            let name = parts.next()?.to_string();
            let cpu_percent = parts.next().and_then(|v| v.parse().ok());
            let memory_bytes = parts
                .next()
                .and_then(|v| v.parse::<u64>().ok())
                .map(|kb| kb * 1024);
            Some(ProcessInfo {
                pid,
                name,
                cpu_percent,
                memory_bytes,
            })
        })
        .collect()
}

fn parse_systemctl(text: &str) -> Vec<ServiceInfo> {
    text.lines()
        .filter_map(|line| {
            let mut parts = line.split_whitespace();
            let name = parts.next()?;
            let state = parts.nth(1).map(str::to_string);
            Some(ServiceInfo {
                name: name.to_string(),
                state,
            })
        })
        .collect()
}

fn parse_tasklist(text: &str) -> Vec<ProcessInfo> {
    text.lines()
        .filter_map(|line| {
            let fields: Vec<&str> = line.trim().trim_matches('"').split("\",\"").collect();
            if fields.len() < 5 {
                return None;
            }
            let pid = fields[1].parse().ok()?;
            let memory = fields[4]
                .replace(',', "")
                .replace(" K", "")
                .trim()
                .parse::<u64>()
                .ok()
                .map(|kb| kb * 1024);
            Some(ProcessInfo {
                pid,
                name: fields[0].trim_matches('"').to_string(),
                cpu_percent: None,
                memory_bytes: memory,
            })
        })
        .collect()
}

fn parse_json_string(value: Option<&Value>) -> Option<String> {
    value
        .and_then(Value::as_str)
        .map(str::to_string)
        .filter(|s| !s.is_empty())
}

fn detect_from_uname(text: &str) -> OsKind {
    let upper = text.to_ascii_uppercase();
    if upper.contains("DARWIN") {
        OsKind::Macos
    } else if upper.contains("LINUX") {
        OsKind::Linux
    } else {
        OsKind::Windows
    }
}

struct LinuxOps;

#[async_trait]
impl RemoteOps for LinuxOps {
    fn quote(&self, value: &str) -> String {
        unix_quote(value)
    }

    async fn detect(&self, connection: &RemoteTransport) -> RemoteResult<OsKind> {
        Ok(detect_from_uname(
            &exec_ok(connection, "uname -s 2>/dev/null || echo Windows").await?,
        ))
    }

    async fn system_info(&self, connection: &RemoteTransport) -> RemoteResult<SystemInfo> {
        let hostname = exec_ok(connection, "hostname").await.ok();
        let version = exec_ok(
            connection,
            ". /etc/os-release 2>/dev/null && printf '%s' \"$PRETTY_NAME\"",
        )
        .await
        .ok();
        let arch = exec_ok(connection, "uname -m").await.ok();
        let cpu = exec_ok(
            connection,
            "grep -m1 'model name' /proc/cpuinfo 2>/dev/null | cut -d: -f2",
        )
        .await
        .ok();
        let memory = exec_ok(connection, "free -b 2>/dev/null")
            .await
            .ok()
            .and_then(|text| parse_free_b(&text))
            .map(|(_, total, _)| total);
        Ok(SystemInfo {
            hostname,
            os_name: Some("Linux".into()),
            os_version: version,
            arch,
            cpu,
            memory_bytes: memory,
        })
    }

    async fn sample(&self, connection: &RemoteTransport) -> RemoteResult<MetricSample> {
        let first = exec_ok(connection, "cat /proc/stat 2>/dev/null")
            .await
            .ok()
            .and_then(|text| parse_proc_stat(&text));
        tokio::time::sleep(std::time::Duration::from_millis(150)).await;
        let second = exec_ok(connection, "cat /proc/stat 2>/dev/null")
            .await
            .ok()
            .and_then(|text| parse_proc_stat(&text));
        let cpu_percent = match (first, second) {
            (Some((t1, i1)), Some((t2, i2))) if t2 > t1 => {
                Some(100.0 * (1.0 - ((i2 - i1) as f64 / (t2 - t1) as f64)))
            }
            _ => None,
        };
        let ram = exec_ok(connection, "free -b 2>/dev/null")
            .await
            .ok()
            .and_then(|text| parse_free_b(&text));
        let disk = exec_ok(connection, "df -PB1 / 2>/dev/null")
            .await
            .ok()
            .and_then(|text| parse_df_last(&text));
        Ok(MetricSample {
            timestamp_ms: super::db::now_ms(),
            cpu_percent,
            ram_used_bytes: ram.map(|(used, _, _)| used),
            ram_total_bytes: ram.map(|(_, total, _)| total),
            ram_available_bytes: ram.map(|(_, _, available)| available),
            disk_used_bytes: disk.map(|(used, _)| used),
            disk_total_bytes: disk.map(|(_, total)| total),
            disk_mount: Some("/".into()),
        })
    }

    async fn processes(&self, connection: &RemoteTransport) -> RemoteResult<Vec<ProcessInfo>> {
        Ok(parse_linux_processes(
            &exec_ok(connection, "ps -eo pid=,comm=,pcpu=,rss= --sort=-pcpu").await?,
        ))
    }

    async fn stop_process(
        &self,
        connection: &RemoteTransport,
        pid: u32,
        force: bool,
    ) -> RemoteResult<()> {
        let signal = if force { "KILL" } else { "TERM" };
        exec_checked(connection, &format!("kill -{signal} {pid}")).await?;
        Ok(())
    }

    async fn services(&self, connection: &RemoteTransport) -> RemoteResult<Vec<ServiceInfo>> {
        Ok(parse_systemctl(
            &exec_ok(
                connection,
                "systemctl --no-pager --plain --type=service --all --no-legend 2>/dev/null",
            )
            .await?,
        ))
    }

    async fn service_action(
        &self,
        connection: &RemoteTransport,
        name: &str,
        action: &str,
    ) -> RemoteResult<Option<String>> {
        let name = safe_service_name(name)?;
        if action == "stop" && is_protected_service(name) {
            return Err(super::error::RemoteError::Command(format!(
                "cannot stop protected service {name}"
            )));
        }
        let verb = match action {
            "start" => "start",
            "restart" => "restart",
            "stop" => "stop",
            _ => {
                return Err(super::error::RemoteError::Command(
                    "invalid service action".into(),
                ));
            }
        };
        exec_checked(connection, &format!("sudo -n systemctl {verb} {name}")).await?;
        let state = exec_ok(connection, &format!("systemctl is-active {name} 2>/dev/null || true"))
            .await
            .ok()
            .filter(|s| !s.is_empty());
        Ok(state)
    }

    async fn interfaces(&self, connection: &RemoteTransport) -> RemoteResult<Vec<InterfaceInfo>> {
        let text = exec_ok(connection, "ip -o addr 2>/dev/null").await?;
        let gw_text = exec_ok(connection, "ip route show default 2>/dev/null")
            .await
            .unwrap_or_default();
        let default_gw = gw_text
            .split_whitespace()
            .skip_while(|&p| p != "via")
            .nth(1)
            .map(str::to_string);
        let gw_dev = gw_text
            .split_whitespace()
            .skip_while(|&p| p != "dev")
            .nth(1)
            .map(str::to_string);
        let dns = exec_ok(
            connection,
            "awk '/^nameserver/ {print $2}' /etc/resolv.conf 2>/dev/null",
        )
        .await
        .unwrap_or_default();
        let dns: Vec<String> = dns.lines().map(str::to_string).collect();

        let mut map: BTreeMap<String, InterfaceInfo> = BTreeMap::new();
        for line in text.lines() {
            let mut parts = line.split_whitespace();
            let Some(_) = parts.next() else { continue };
            let Some(raw_name) = parts.next() else { continue };
            let name = raw_name.trim_end_matches(':').to_string();
            let Some(family) = parts.next() else { continue };
            let Some(addr_raw) = parts.next() else { continue };
            let entry = map.entry(name.clone()).or_insert_with(|| InterfaceInfo {
                name: name.clone(),
                ip: None,
                mac: None,
                mask_or_prefix: None,
                gateway: if gw_dev.as_deref() == Some(name.as_str()) {
                    default_gw.clone()
                } else {
                    None
                },
                dns: dns.clone(),
            });
            if family == "link/ether" || family == "link" {
                entry.mac = Some(addr_raw.to_string());
            } else if family == "inet" {
                let mut split = addr_raw.split('/');
                entry.ip = split.next().map(str::to_string);
                if let Some(prefix) = split.next() {
                    entry.mask_or_prefix = Some(format!("/{prefix}"));
                }
            } else if family == "inet6" && entry.ip.is_none() {
                let mut split = addr_raw.split('/');
                entry.ip = split.next().map(str::to_string);
                if let Some(prefix) = split.next() {
                    entry.mask_or_prefix = Some(format!("/{prefix}"));
                }
            }
        }
        Ok(map.into_values().collect())
    }

    async fn tcp_check(
        &self,
        connection: &RemoteTransport,
        host: &str,
        port: u16,
        timeout_s: u64,
    ) -> RemoteResult<PortStatus> {
        let host = crate::apps::ping_pong::validate_host(host)?;
        let command = format!(
            "timeout {timeout_s} bash -c 'echo > /dev/tcp/$1/$2' _ {} {port} 2>/dev/null",
            unix_quote(host)
        );
        let output = connection.exec(&command).await?;
        Ok(match output.code {
            Some(0) => PortStatus::Accepted,
            Some(1) | Some(124) | Some(125) => PortStatus::Rejected,
            _ => PortStatus::Indeterminate,
        })
    }
}

struct MacosOps;

#[async_trait]
impl RemoteOps for MacosOps {
    fn quote(&self, value: &str) -> String {
        unix_quote(value)
    }

    async fn detect(&self, connection: &RemoteTransport) -> RemoteResult<OsKind> {
        Ok(detect_from_uname(&exec_ok(connection, "uname -s").await?))
    }

    async fn system_info(&self, connection: &RemoteTransport) -> RemoteResult<SystemInfo> {
        let hostname = exec_ok(connection, "hostname").await.ok();
        let version = exec_ok(connection, "sw_vers -productVersion 2>/dev/null")
            .await
            .ok();
        let arch = exec_ok(connection, "uname -m").await.ok();
        let cpu = exec_ok(connection, "sysctl -n machdep.cpu.brand_string 2>/dev/null")
            .await
            .ok();
        let memory = exec_ok(connection, "sysctl -n hw.memsize 2>/dev/null")
            .await
            .ok()
            .and_then(|text| text.parse().ok());
        Ok(SystemInfo {
            hostname,
            os_name: Some("macOS".into()),
            os_version: version,
            arch,
            cpu,
            memory_bytes: memory,
        })
    }

    async fn sample(&self, connection: &RemoteTransport) -> RemoteResult<MetricSample> {
        let ram_used: Option<u64> = exec_ok(
            connection,
            "vm_stat 2>/dev/null | awk '/Pages active/{{gsub(\"\\.\",\"\",$3); print $3*4096}}'",
        )
        .await
        .ok()
        .and_then(|v| v.parse().ok());
        let ram_total: Option<u64> = exec_ok(connection, "sysctl -n hw.memsize 2>/dev/null")
            .await
            .ok()
            .and_then(|v| v.parse().ok());
        let ram_available = match (ram_total, ram_used) {
            (Some(t), Some(u)) => Some(t.saturating_sub(u)),
            _ => None,
        };
        let disk = exec_ok(connection, "df -k / 2>/dev/null")
            .await
            .ok()
            .and_then(|text| parse_df_last(&text))
            .map(|(u, t)| (u * 1024, t * 1024));
        let cpu = exec_ok(
            connection,
            "top -l 2 -n 0 2>/dev/null | awk '/CPU usage/{{gsub(\"%\",\"\",$3); print $3; exit}}'",
        )
        .await
        .ok()
        .and_then(|v| v.parse().ok());
        Ok(MetricSample {
            timestamp_ms: super::db::now_ms(),
            cpu_percent: cpu,
            ram_used_bytes: ram_used,
            ram_total_bytes: ram_total,
            ram_available_bytes: ram_available,
            disk_used_bytes: disk.map(|(u, _)| u),
            disk_total_bytes: disk.map(|(_, t)| t),
            disk_mount: Some("/".into()),
        })
    }

    async fn processes(&self, connection: &RemoteTransport) -> RemoteResult<Vec<ProcessInfo>> {
        Ok(parse_linux_processes(
            &exec_ok(connection, "ps -axo pid=,comm=,%cpu=,rss=").await?,
        ))
    }

    async fn stop_process(
        &self,
        connection: &RemoteTransport,
        pid: u32,
        force: bool,
    ) -> RemoteResult<()> {
        let signal = if force { "KILL" } else { "TERM" };
        exec_checked(connection, &format!("kill -{signal} {pid}")).await?;
        Ok(())
    }

    async fn services(&self, connection: &RemoteTransport) -> RemoteResult<Vec<ServiceInfo>> {
        let text = exec_ok(connection, "launchctl list 2>/dev/null").await?;
        Ok(text
            .lines()
            .skip(1)
            .filter_map(|line| {
                let name = line.split_whitespace().nth(2)?;
                Some(ServiceInfo {
                    name: name.to_string(),
                    state: None,
                })
            })
            .collect())
    }

    async fn service_action(
        &self,
        connection: &RemoteTransport,
        name: &str,
        action: &str,
    ) -> RemoteResult<Option<String>> {
        let name = safe_service_name(name)?;
        let commands = match action {
            "start" => vec![format!("launchctl start {name}")],
            "restart" => vec![
                format!("launchctl stop {name}"),
                format!("launchctl start {name}"),
            ],
            "stop" => vec![format!("launchctl stop {name}")],
            _ => {
                return Err(super::error::RemoteError::Command(
                    "invalid service action".into(),
                ));
            }
        };
        for command in commands {
            exec_checked(connection, &command).await?;
        }
        Ok(None)
    }

    async fn interfaces(&self, connection: &RemoteTransport) -> RemoteResult<Vec<InterfaceInfo>> {
        let text = exec_ok(connection, "ifconfig -a 2>/dev/null").await?;
        let mut result = Vec::new();
        let mut current: Option<InterfaceInfo> = None;
        for line in text.lines() {
            if !line.starts_with(' ') && line.ends_with(':') {
                if let Some(item) = current.take() {
                    result.push(item);
                }
                current = Some(InterfaceInfo {
                    name: line.trim_end_matches(':').to_string(),
                    ip: None,
                    mac: None,
                    mask_or_prefix: None,
                    gateway: None,
                    dns: Vec::new(),
                });
                continue;
            }
            let Some(item) = current.as_mut() else {
                continue;
            };
            let trimmed = line.trim();
            if let Some(mac) = trimmed.strip_prefix("ether ") {
                item.mac = Some(mac.to_string());
            }
            if let Some(ip) = trimmed.strip_prefix("inet ") {
                let mut parts = ip.split_whitespace();
                item.ip = parts.next().map(str::to_string);
                item.mask_or_prefix = parts.find(|p| p.starts_with("0x")).map(str::to_string);
            }
        }
        if let Some(item) = current {
            result.push(item);
        }
        Ok(result)
    }

    async fn tcp_check(
        &self,
        connection: &RemoteTransport,
        host: &str,
        port: u16,
        timeout_s: u64,
    ) -> RemoteResult<PortStatus> {
        let host = crate::apps::ping_pong::validate_host(host)?;
        let command = format!("nc -z -G {timeout_s} {} {}", unix_quote(host), port);
        let output = connection.exec(&command).await?;
        Ok(match output.code {
            Some(0) => PortStatus::Accepted,
            Some(1) => PortStatus::Rejected,
            _ => PortStatus::Indeterminate,
        })
    }
}

struct WindowsOps;

#[async_trait]
impl RemoteOps for WindowsOps {
    fn quote(&self, value: &str) -> String {
        windows_quote(value)
    }

    async fn detect(&self, connection: &RemoteTransport) -> RemoteResult<OsKind> {
        if matches!(connection, RemoteTransport::WinRm(_)) {
            return Ok(OsKind::Windows);
        }
        Ok(
            if exec_ok(connection, "ver 2>NUL")
                .await?
                .to_ascii_lowercase()
                .contains("windows")
            {
                OsKind::Windows
            } else {
                OsKind::Linux
            },
        )
    }

    async fn system_info(&self, connection: &RemoteTransport) -> RemoteResult<SystemInfo> {
        let script = "$o=Get-CimInstance Win32_OperatingSystem;$c=Get-CimInstance Win32_Processor; [pscustomobject]@{name=$env:COMPUTERNAME;os=$o.Caption;version=$o.Version;arch=$o.OSArchitecture;cpu=$c.Name;mem=$o.TotalVisibleMemorySize} | ConvertTo-Json -Compress";
        let cmd = match connection {
            RemoteTransport::WinRm(_) => script.to_string(),
            RemoteTransport::Ssh(_) => format!("powershell -NoProfile -Command \"{script}\""),
        };
        let output = exec_ok(connection, &cmd).await.unwrap_or_default();
        let json: Value = serde_json::from_str(&output).unwrap_or(Value::Null);
        let memory_kb = json.get("mem").and_then(Value::as_u64);
        Ok(SystemInfo {
            hostname: parse_json_string(json.get("name")),
            os_name: parse_json_string(json.get("os")),
            os_version: parse_json_string(json.get("version")),
            arch: parse_json_string(json.get("arch")),
            cpu: parse_json_string(json.get("cpu")),
            memory_bytes: memory_kb.map(|kb| kb * 1024),
        })
    }

    async fn sample(&self, connection: &RemoteTransport) -> RemoteResult<MetricSample> {
        let script = "$c=(Get-Counter '\\Processor(_Total)\\% Processor Time').CounterSamples[0].CookedValue;$o=Get-CimInstance Win32_OperatingSystem;$d=Get-CimInstance Win32_LogicalDisk -Filter \"DeviceID='C:'\"; [pscustomobject]@{cpu=$c;used=($o.TotalVisibleMemorySize-$o.FreePhysicalMemory)*1024;avail=$o.FreePhysicalMemory*1024;total=$o.TotalVisibleMemorySize*1024;diskUsed=($d.Size-$d.FreeSpace);diskTotal=$d.Size;mount=$d.DeviceID} | ConvertTo-Json -Compress";
        let cmd = match connection {
            RemoteTransport::WinRm(_) => script.to_string(),
            RemoteTransport::Ssh(_) => format!(
                "powershell -NoProfile -Command \"{}\"",
                script.replace('"', "\\\"")
            ),
        };
        let output = exec_ok(connection, &cmd).await.unwrap_or_default();
        let json: Value = serde_json::from_str(&output).unwrap_or(Value::Null);
        Ok(MetricSample {
            timestamp_ms: super::db::now_ms(),
            cpu_percent: json.get("cpu").and_then(Value::as_f64),
            ram_used_bytes: json.get("used").and_then(Value::as_u64),
            ram_total_bytes: json.get("total").and_then(Value::as_u64),
            ram_available_bytes: json.get("avail").and_then(Value::as_u64),
            disk_used_bytes: json.get("diskUsed").and_then(Value::as_u64),
            disk_total_bytes: json.get("diskTotal").and_then(Value::as_u64),
            disk_mount: parse_json_string(json.get("mount")).or_else(|| Some("C:".into())),
        })
    }

    async fn processes(&self, connection: &RemoteTransport) -> RemoteResult<Vec<ProcessInfo>> {
        if matches!(connection, RemoteTransport::WinRm(_)) {
            let script = "Get-Process | Sort-Object CPU -Descending | Select-Object -First 120 @{n='pid';e={$_.Id}},@{n='name';e={$_.ProcessName}},@{n='cpu';e={$_.CPU}},@{n='mem';e={$_.WorkingSet64}} | ConvertTo-Json -Compress";
            let output = exec_ok(connection, script).await.unwrap_or_default();
            let json: Value = serde_json::from_str(&output).unwrap_or(Value::Null);
            let items = match json {
                Value::Array(items) => items,
                Value::Object(_) => vec![json],
                _ => Vec::new(),
            };
            return Ok(items
                .into_iter()
                .filter_map(|item| {
                    Some(ProcessInfo {
                        pid: item.get("pid").and_then(Value::as_u64)? as u32,
                        name: parse_json_string(item.get("name"))?,
                        cpu_percent: item.get("cpu").and_then(Value::as_f64),
                        memory_bytes: item.get("mem").and_then(Value::as_u64),
                    })
                })
                .collect());
        }
        Ok(parse_tasklist(
            &exec_ok(connection, "tasklist /FO CSV /NH").await?,
        ))
    }

    async fn stop_process(
        &self,
        connection: &RemoteTransport,
        pid: u32,
        force: bool,
    ) -> RemoteResult<()> {
        let cmd = match connection {
            RemoteTransport::WinRm(_) => {
                if force {
                    format!("Stop-Process -Id {pid} -Force")
                } else {
                    format!("Stop-Process -Id {pid}")
                }
            }
            RemoteTransport::Ssh(_) => {
                let flag = if force { "/F " } else { "" };
                format!("taskkill {flag}/PID {pid} /T")
            }
        };
        exec_checked(connection, &cmd).await?;
        Ok(())
    }

    async fn services(&self, connection: &RemoteTransport) -> RemoteResult<Vec<ServiceInfo>> {
        if matches!(connection, RemoteTransport::WinRm(_)) {
            let script = "Get-Service | Select-Object @{n='name';e={$_.Name}},@{n='state';e={$_.Status.ToString()}} | ConvertTo-Json -Compress";
            let output = exec_ok(connection, script).await.unwrap_or_default();
            let json: Value = serde_json::from_str(&output).unwrap_or(Value::Null);
            let items = match json {
                Value::Array(items) => items,
                Value::Object(_) => vec![json],
                _ => Vec::new(),
            };
            return Ok(items
                .into_iter()
                .filter_map(|item| {
                    Some(ServiceInfo {
                        name: parse_json_string(item.get("name"))?,
                        state: parse_json_string(item.get("state")),
                    })
                })
                .collect());
        }
        let text = exec_ok(connection, "sc query type= service state= all").await?;
        let mut name = None;
        let mut result = Vec::new();
        for line in text.lines() {
            let line = line.trim();
            if let Some(value) = line.strip_prefix("SERVICE_NAME:") {
                name = Some(value.trim().to_string());
            } else if let (Some(service), Some(state)) = (name.take(), line.strip_prefix("STATE")) {
                let state = state.split(':').nth(1).map(|s| s.trim().to_string());
                result.push(ServiceInfo {
                    name: service,
                    state,
                });
            }
        }
        Ok(result)
    }

    async fn service_action(
        &self,
        connection: &RemoteTransport,
        name: &str,
        action: &str,
    ) -> RemoteResult<Option<String>> {
        let name = safe_service_name(name)?;
        if action == "stop" && is_protected_service(name) {
            return Err(super::error::RemoteError::Command(format!(
                "cannot stop protected service {name}"
            )));
        }
        match connection {
            RemoteTransport::WinRm(_) => {
                let ps_cmd = match action {
                    "start" => format!("Start-Service -Name '{name}'; (Get-Service -Name '{name}').Status.ToString()"),
                    "stop" => format!("Stop-Service -Name '{name}'; (Get-Service -Name '{name}').Status.ToString()"),
                    "restart" => format!("Restart-Service -Name '{name}'; (Get-Service -Name '{name}').Status.ToString()"),
                    _ => {
                        return Err(super::error::RemoteError::Command(
                            "invalid service action".into(),
                        ));
                    }
                };
                let state = exec_checked(connection, &ps_cmd).await?;
                Ok(Some(state).filter(|s| !s.is_empty()))
            }
            RemoteTransport::Ssh(_) => {
                let verbs: &[&str] = match action {
                    "start" => &["start"],
                    "restart" => &["stop", "start"],
                    "stop" => &["stop"],
                    _ => {
                        return Err(super::error::RemoteError::Command(
                            "invalid service action".into(),
                        ));
                    }
                };
                for verb in verbs {
                    exec_checked(connection, &format!("sc {verb} {name}")).await?;
                }
                let q = exec_ok(connection, &format!("sc query {name}")).await.ok();
                Ok(q.and_then(|text| {
                    text.lines()
                        .find(|l| l.trim().starts_with("STATE"))
                        .and_then(|l| l.split(':').nth(1))
                        .map(|s| s.trim().to_string())
                }))
            }
        }
    }

    async fn interfaces(&self, connection: &RemoteTransport) -> RemoteResult<Vec<InterfaceInfo>> {
        let script = "Get-NetIPConfiguration | ForEach-Object { [pscustomobject]@{name=$_.InterfaceAlias;ip=$_.IPv4Address.IPAddress;mac=(Get-NetAdapter -Name $_.InterfaceAlias -ErrorAction SilentlyContinue).MacAddress;prefix=$_.IPv4Address.PrefixLength;gateway=$_.IPv4DefaultGateway.NextHop;dns=@($_.DNSServer.ServerAddresses)} } | ConvertTo-Json -Compress";
        let cmd = match connection {
            RemoteTransport::WinRm(_) => script.to_string(),
            RemoteTransport::Ssh(_) => format!(
                "powershell -NoProfile -Command \"{}\"",
                script.replace('"', "\\\"")
            ),
        };
        let output = exec_ok(connection, &cmd).await.unwrap_or_default();
        let json: Value = serde_json::from_str(&output).unwrap_or(Value::Null);
        let items = match json {
            Value::Array(items) => items,
            Value::Object(_) => vec![json],
            _ => Vec::new(),
        };
        Ok(items
            .into_iter()
            .map(|item| InterfaceInfo {
                name: parse_json_string(item.get("name")).unwrap_or_else(|| "No disponible".into()),
                ip: parse_json_string(item.get("ip")),
                mac: parse_json_string(item.get("mac")),
                mask_or_prefix: item
                    .get("prefix")
                    .and_then(Value::as_u64)
                    .map(|p| format!("/{p}")),
                gateway: parse_json_string(item.get("gateway")),
                dns: item
                    .get("dns")
                    .and_then(Value::as_array)
                    .map(|values| {
                        values
                            .iter()
                            .filter_map(|v| v.as_str().map(str::to_string))
                            .collect()
                    })
                    .unwrap_or_default(),
            })
            .collect())
    }

    async fn tcp_check(
        &self,
        connection: &RemoteTransport,
        host: &str,
        port: u16,
        timeout_s: u64,
    ) -> RemoteResult<PortStatus> {
        let host = crate::apps::ping_pong::validate_host(host)?;
        let ps = format!(
            "$c=New-Object System.Net.Sockets.TcpClient;$a=$c.BeginConnect('{host}', {port}, $null, $null);$ok=$a.AsyncWaitHandle.WaitOne({}, $false);if($ok -and $c.Connected){{$c.Close();Write-Output 'OPEN'}}else{{$c.Close();Write-Output 'CLOSED'}}",
            timeout_s * 1000
        );
        let cmd = match connection {
            RemoteTransport::WinRm(_) => ps,
            RemoteTransport::Ssh(_) => format!("powershell -NoProfile -Command \"{ps}\""),
        };
        let output = connection.exec(&cmd).await?;
        let text = output.stdout.trim();
        Ok(if text.contains("OPEN") {
            PortStatus::Accepted
        } else if text.contains("CLOSED") {
            PortStatus::Rejected
        } else {
            PortStatus::Indeterminate
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_memory_and_disk() {
        let free = "Mem:           16384 8192 4096 1024 2048 6144";
        assert_eq!(parse_free_b(free), Some((10240, 16384, 6144)));
        assert_eq!(
            parse_df_last("Filesystem 1K-blocks Used Available\n/dev/sda 100 40 60"),
            Some((40, 100))
        );
    }

    #[test]
    fn parses_cpu_totals_and_processes() {
        let (total, idle) = parse_proc_stat("cpu  10 2 3 85 4 0 0 0").unwrap();
        assert_eq!(total, 104);
        assert_eq!(idle, 89);
        let processes = parse_linux_processes("1 init 0.5 4096\n2 bash 1.2 8192");
        assert_eq!(processes.len(), 2);
        assert_eq!(processes[1].memory_bytes, Some(8192 * 1024));
    }

    #[test]
    fn parses_windows_tasklist() {
        let list = "\"chrome.exe\",\"1234\",\"Console\",\"1\",\"10,000 K\"\n";
        let processes = parse_tasklist(list);
        assert_eq!(processes[0].pid, 1234);
        assert_eq!(processes[0].memory_bytes, Some(10_000 * 1024));
    }

    #[test]
    fn quotes_arguments_per_os() {
        assert_eq!(unix_quote("a'b"), "'a'\\''b'");
        assert_eq!(windows_quote("a%b\"c"), "\"a%%b\\\"c\"");
        assert!(safe_service_name("sshd; rm -rf /").is_err());
    }
}
