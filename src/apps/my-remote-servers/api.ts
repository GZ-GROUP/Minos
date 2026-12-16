import { invoke, type Channel } from "@tauri-apps/api/core";
import { open, save } from "@tauri-apps/plugin-dialog";
import type {
  BackupMeta,
  ConnectInfo,
  ConnectionState,
  HistoryFilter,
  HistorySession,
  InterfaceInfo,
  LabPrepareResult,
  MetricEvent,
  MetricSample,
  OptimizationPlan,
  OptimizationResult,
  PingResult,
  PortStatus,
  ProcessInfo,
  RecoveryResult,
  RemoteEntry,
  RemoteListing,
  ReportData,
  RestoreResult,
  ServerInput,
  ServerRecord,
  ServerSnapshot,
  ServerStatus,
  ServiceActionResult,
  ServiceInfo,
  SessionInfo,
  StudentProfile,
  SyncResult,
  SystemInfo,
  TerminalEvent,
  TransferEvent,
  TransferResult,
  ChecksumResult,
} from "./types";

export const commands = {
  listServers: () => invoke<ServerRecord[]>("remote_servers_list"),
  saveServer: (input: ServerInput, id: string | null) =>
    invoke<ServerRecord>("remote_servers_save", { input, id }),
  deleteServer: (id: string) => invoke<void>("remote_servers_delete", { id }),
  setSecret: (id: string, password: string) =>
    invoke<boolean>("remote_servers_set_secret", { id, password }),
  hasSecret: (id: string) => invoke<boolean>("remote_servers_has_secret", { id }),
  ping: (host: string) => invoke<ServerStatus>("remote_servers_ping", { host }),
  pingAll: () => invoke<Record<string, ServerStatus>>("remote_servers_ping_all"),
  summary: () => invoke<ServerSnapshot[]>("remote_servers_summary"),
  studentGet: () => invoke<StudentProfile>("remote_student_get"),
  studentSet: (profile: StudentProfile) => invoke<StudentProfile>("remote_student_set", { profile }),
  labPrepare: (sessionId: string) => invoke<LabPrepareResult>("remote_lab_prepare", { sessionId }),
  labPrepareAll: () => invoke<LabPrepareResult[]>("remote_lab_prepare_all"),
  activityPending: (serverId: string) => invoke<number>("remote_activity_pending", { serverId }),
  activitySync: (sessionId: string) => invoke<SyncResult>("remote_activity_sync", { sessionId }),
  openSession: (serverId: string) => invoke<SessionInfo>("remote_session_open", { serverId }),
  closeSession: (sessionId: string) => invoke<void>("remote_session_close", { sessionId }),
  sessionStatus: (sessionId: string) =>
    invoke<ConnectionState>("remote_session_status", { sessionId }),
  connect: (sessionId: string) => invoke<ConnectInfo>("remote_connect", { sessionId }),
  disconnect: (sessionId: string) => invoke<void>("remote_disconnect", { sessionId }),
  acceptHostKey: (host: string, port: number, fingerprint: string) =>
    invoke<void>("remote_host_key_accept", { host, port, fingerprint }),
  setting: (key: string) => invoke<string>("remote_settings_get", { key }),
  setSetting: (key: string, value: string) =>
    invoke<void>("remote_settings_set", { key, value }),
  history: (filter: HistoryFilter) =>
    invoke<HistorySession[]>("remote_history_list", { filter }),
  exportHistory: (filter: HistoryFilter, path: string) =>
    invoke<void>("remote_history_export", { filter, path }),
  monitorInfo: (sessionId: string) =>
    invoke<SystemInfo>("remote_monitor_info", { sessionId }),
  monitorStart: (sessionId: string, intervalMs: number, onEvent: Channel<MetricEvent>) =>
    invoke<void>("remote_monitor_start", { sessionId, intervalMs, onEvent }),
  monitorStop: (sessionId: string) => invoke<void>("remote_monitor_stop", { sessionId }),
  processes: (sessionId: string) =>
    invoke<ProcessInfo[]>("remote_processes_list", { sessionId }),
  stopProcess: (sessionId: string, pid: number, force: boolean) =>
    invoke<void>("remote_process_stop", { sessionId, pid, force }),
  services: (sessionId: string) =>
    invoke<ServiceInfo[]>("remote_services_list", { sessionId }),
  serviceAction: (sessionId: string, name: string, action: string) =>
    invoke<ServiceActionResult>("remote_service_action", { sessionId, name, action }),
  filesHome: (sessionId: string) =>
    invoke<RemoteListing>("remote_files_home", { sessionId }),
  filesList: (sessionId: string, path: string) =>
    invoke<RemoteListing>("remote_files_list", { sessionId, path }),
  filesMkdir: (sessionId: string, parent: string, name: string) =>
    invoke<string>("remote_files_mkdir", { sessionId, parent, name }),
  filesCopy: (sessionId: string, source: string, targetDir: string, overwrite: boolean) =>
    invoke<string>("remote_files_copy", { sessionId, source, targetDir, overwrite }),
  upload: (
    sessionId: string,
    localPath: string,
    remoteDir: string,
    overwrite: boolean,
    onEvent: Channel<TransferEvent>,
  ) =>
    invoke<TransferResult>("remote_upload", {
      sessionId,
      localPath,
      remoteDir,
      overwrite,
      onEvent,
    }),
  download: (
    sessionId: string,
    remotePath: string,
    localPath: string,
    onEvent: Channel<TransferEvent>,
  ) =>
    invoke<TransferResult>("remote_download", {
      sessionId,
      remotePath,
      localPath,
      onEvent,
    }),
  pauseTransfer: (transferId: string, paused: boolean) =>
    invoke<void>("remote_transfer_pause", { transferId, paused }),
  cancelTransfer: (transferId: string) =>
    invoke<void>("remote_transfer_cancel", { transferId }),
  createBackup: (sessionId: string, remotePath: string) =>
    invoke<BackupMeta>("remote_backup_create", { sessionId, remotePath }),
  backups: (serverId: string) => invoke<BackupMeta[]>("remote_backups_list", { serverId }),
  deleteBackup: (backupId: string) => invoke<void>("remote_backup_delete", { backupId }),
  restoreBackup: (sessionId: string, backupId: string) =>
    invoke<RestoreResult>("remote_backup_restore", { sessionId, backupId }),
  tcpCheck: (sessionId: string, host: string, port: number, timeoutMs: number) =>
    invoke<PortStatus>("remote_net_tcp_check", { sessionId, host, port, timeoutMs }),
  pingRemote: (sessionId: string, host: string) =>
    invoke<PingResult>("remote_net_ping", { sessionId, host }),
  interfaces: (sessionId: string) =>
    invoke<InterfaceInfo[]>("remote_net_interfaces", { sessionId }),
  terminalOpen: (
    sessionId: string,
    cols: number,
    rows: number,
    onEvent: Channel<TerminalEvent>,
  ) =>
    invoke<string>("remote_terminal_open", { sessionId, cols, rows, onEvent }),
  terminalWrite: (terminalId: string, data: string) =>
    invoke<void>("remote_terminal_write", { terminalId, data }),
  terminalResize: (terminalId: string, cols: number, rows: number) =>
    invoke<void>("remote_terminal_resize", { terminalId, cols, rows }),
  terminalClose: (terminalId: string) =>
    invoke<void>("remote_terminal_close", { terminalId }),
  optimizeScan: (sessionId: string) =>
    invoke<OptimizationPlan>("remote_optimize_scan", { sessionId }),
  optimizeApply: (sessionId: string, planId: string, acceptedPaths: string[]) =>
    invoke<OptimizationResult>("remote_optimize_apply", {
      sessionId,
      planId,
      acceptedPaths,
    }),
  report: (sessionId: string) => invoke<ReportData>("remote_report_build", { sessionId }),
  reportText: (sessionId: string) => invoke<string>("remote_report_text", { sessionId }),
  saveReport: (path: string, content: string) =>
    invoke<void>("report_save", { path, content }),
  saveReportRemote: (sessionId: string, content: string) =>
    invoke<string>("remote_report_save_remote", { sessionId, content }),
  recoveryList: (sessionId: string, revealedPath: string) =>
    invoke<RemoteEntry[]>("remote_recovery_list", { sessionId, revealedPath }),
  recoveryDownload: (sessionId: string, remotePath: string, localPath: string) =>
    invoke<RecoveryResult>("remote_recovery_download", { sessionId, remotePath, localPath }),
};

export const pickLocalFile = () => open({ multiple: false, directory: false });

export const pickSavePath = (defaultPath?: string) =>
  save({ defaultPath, filters: [{ name: "Text", extensions: ["txt"] }] });

export const pickRecoveryPath = (defaultPath?: string) => save({ defaultPath });

export type {
  ChecksumResult,
  ConnectInfo,
  MetricEvent,
  MetricSample,
  ServerStatus,
  TerminalEvent,
  TransferEvent,
};
