export type OsKind = "linux" | "macos" | "windows";
export type ServerStatus = "checking" | "online" | "offline";
export type ConnectionState = "disconnected" | "connecting" | "connected" | "error";
export type PortStatus = "accepted" | "rejected" | "indeterminate";

export interface ServerRecord {
  id: string;
  name: string;
  host: string;
  port: number;
  username: string;
  protocol: string;
  authKind: string;
  hasSecret: boolean;
  osHint: OsKind | string | null;
  status: ServerStatus;
  createdAt: number;
  updatedAt: number;
}

export interface ServerInput {
  name: string;
  host: string;
  port: number | null;
  username: string;
  protocol?: string;
  password: string | null;
}

export interface ConnectInfo {
  home: string;
  fingerprint: string;
  newHost: boolean;
}

export interface SessionInfo {
  sessionId: string;
  server: ServerRecord;
  state: ConnectionState;
  connectInfo: ConnectInfo | null;
}

export interface SystemInfo {
  hostname: string | null;
  osName: string | null;
  osVersion: string | null;
  arch: string | null;
  cpu: string | null;
  memoryBytes: number | null;
}

export interface MetricSample {
  timestampMs: number;
  cpuPercent: number | null;
  ramUsedBytes: number | null;
  ramTotalBytes: number | null;
  ramAvailableBytes: number | null;
  diskUsedBytes: number | null;
  diskTotalBytes: number | null;
  diskMount: string | null;
}

export interface ServerSnapshot {
  serverId: string;
  serverName: string;
  host: string;
  protocol: string;
  status: ServerStatus;
  cpuPercent: number | null;
  ramUsedBytes: number | null;
  ramTotalBytes: number | null;
  ramAvailableBytes: number | null;
  diskUsedBytes: number | null;
  diskTotalBytes: number | null;
  diskMount: string | null;
  sampledAt: number | null;
}

export interface StudentProfile {
  name: string;
  group: string;
  identifier: string;
}

export interface LabPrepareResult {
  serverId: string;
  serverName: string;
  ok: boolean;
  labRoot: string | null;
  detail: string;
}

export interface PingResult {
  status: ServerStatus;
  rttMs: number | null;
  method: string;
  detail: string;
}

export interface ServiceActionResult {
  name: string;
  action: string;
  state: string | null;
}

export interface ProcessInfo {
  pid: number;
  name: string;
  cpuPercent: number | null;
  memoryBytes: number | null;
}

export interface ServiceInfo {
  name: string;
  state: string | null;
}

export interface InterfaceInfo {
  name: string;
  ip: string | null;
  mac: string | null;
  maskOrPrefix: string | null;
  gateway: string | null;
  dns: string[];
}

export interface RemoteCrumb {
  name: string;
  path: string;
}

export interface RemoteEntry {
  name: string;
  path: string;
  kind: string;
  size: number;
  hidden: boolean;
}

export interface RemoteListing {
  path: string;
  home: string;
  crumbs: RemoteCrumb[];
  entries: RemoteEntry[];
}

export interface ChecksumResult {
  sourceSha256: string;
  destinationSha256: string;
  matches: boolean;
}

export interface TransferResult {
  transferId: string;
  checksum: ChecksumResult | null;
}

export type TransferDirection = "upload" | "download";

export type TransferEvent =
  | {
      kind: "started";
      transferId: string;
      direction: TransferDirection;
      fileName: string;
      destination: string;
      totalBytes: number;
      startedAtMs: number;
    }
  | {
      kind: "progress";
      transferId: string;
      bytesTransferred: number;
      totalBytes: number;
      percent: number;
      speedBps: number;
      averageSpeedBps: number;
      elapsedMs: number;
      etaMs: number | null;
      status: string;
    }
  | { kind: "checksum"; transferId: string; checksum: ChecksumResult }
  | {
      kind: "finished";
      transferId: string;
      status: string;
      detail: string | null;
      elapsedMs: number;
      completedAtMs: number;
    };

export interface TransferItem {
  id: string;
  direction: TransferDirection;
  name: string;
  destination: string;
  transferred: number;
  total: number;
  percent: number;
  speed: number;
  averageSpeed: number;
  elapsedMs: number;
  etaMs: number | null;
  startedAt: number | null;
  completedAt: number | null;
  status: string;
  detail: string | null;
  checksumMatches: boolean | null;
}

export interface BackupMeta {
  id: string;
  serverId: string;
  name: string;
  sourcePath: string;
  localDir: string;
  sizeBytes: number | null;
  sha256: string | null;
  createdAt: number;
}

export interface RestoreResult {
  destination: string;
  created: boolean;
  checksum: ChecksumResult | null;
}

export interface RecoveryResult {
  remotePath: string;
  localPath: string;
  checksum: ChecksumResult;
}

export interface SyncResult {
  synced: number;
  pending: number;
  detail: string | null;
}

export interface OptimizationItem {
  path: string;
  sizeBytes: number;
}

export interface OptimizationPlan {
  id: string;
  home: string;
  items: OptimizationItem[];
  totalBytes: number;
}

export interface OptimizationResult {
  filesRemoved: number;
  bytesFreed: number;
  failures: string[];
}

export interface EventRecord {
  id: number;
  sessionId: string;
  serverId: string;
  timestamp: number;
  kind: string;
  description: string;
  result: string;
  detail: string | null;
}

export interface SessionRecord {
  id: string;
  serverId: string;
  serverName: string;
  hostname: string | null;
  osName: string | null;
  startedAt: number;
  endedAt: number | null;
  status: ConnectionState;
}

export interface HistorySession {
  session: SessionRecord;
  events: EventRecord[];
}

export interface HistoryFilter {
  serverId: string | null;
  fromMs: number | null;
  toMs: number | null;
  sessionId: string | null;
  kind: string | null;
  result: string | null;
  text: string | null;
}

export interface ReportData {
  serverName: string;
  generatedAt: number;
  student: StudentProfile;
  pendingActivity: number;
  system: SystemInfo;
  current: MetricSample | null;
  events: EventRecord[];
}

export type MetricEvent = { kind: "sample"; sample: MetricSample };
export type TerminalEvent =
  | { kind: "data"; terminalId: string; data: string }
  | { kind: "exit"; terminalId: string; code: number | null };
