import { useCallback, useEffect, useRef, useState, type ReactNode } from "react";
import { useTranslation } from "react-i18next";
import { Channel, isTauri } from "@tauri-apps/api/core";
import { ArrowLeft, Pulse } from "@phosphor-icons/react";
import { NOT_AVAILABLE } from "../../hooks/useCommand";
import { StateMessage } from "../../components/StateMessage";
import { StatusPill } from "../../components/StatusPill";
import { Button } from "../../components/Button";
import { useDialogs } from "../../components/dialogs/DialogProvider";
import type { FormValues } from "../../components/dialogs/InputBox";
import { commands } from "./api";
import { BackupsPanel } from "./components/BackupsPanel";
import { FilesPanel } from "./components/FilesPanel";
import { HistoryPanel } from "./components/HistoryPanel";
import { MonitorPanel } from "./components/MonitorPanel";
import { NetworkPanel } from "./components/NetworkPanel";
import { OptimizerPanel } from "./components/OptimizerPanel";
import { ProcessesPanel } from "./components/ProcessesPanel";
import { RecoveryPanel } from "./components/RecoveryPanel";
import { ReportPanel } from "./components/ReportPanel";
import { ServerList } from "./components/ServerList";
import { SessionPanel } from "./components/SessionPanel";
import { SummaryPanel } from "./components/SummaryPanel";
import { Tabs } from "./components/Tabs";
import { TerminalPanel } from "./components/TerminalPanel";
import { TransfersPanel } from "./components/TransfersPanel";
import { describeError, errorCode, errorFingerprint } from "../../lib/errors";
import type {
  ConnectInfo,
  MetricEvent,
  MetricSample,
  ServerInput,
  ServerRecord,
  ServerSnapshot,
  SessionInfo,
  StudentProfile,
  SystemInfo,
  TransferEvent,
  TransferItem,
} from "./types";
import "./MyRemoteServers.css";

function upsertTransfer(previous: TransferItem[], event: TransferEvent): TransferItem[] {
  const index = previous.findIndex((item) => item.id === event.transferId);
  const current: TransferItem =
    index >= 0
      ? { ...previous[index] }
      : {
          id: event.transferId,
          direction: "upload",
          name: "",
          destination: "",
          transferred: 0,
          total: 0,
          percent: 0,
          speed: 0,
          averageSpeed: 0,
          elapsedMs: 0,
          etaMs: null,
          startedAt: null,
          completedAt: null,
          status: "running",
          detail: null,
          checksumMatches: null,
        };

  if (event.kind === "started") {
    current.direction = event.direction ?? "upload";
    current.name = event.fileName;
    current.destination = event.destination;
    current.total = event.totalBytes;
    current.startedAt = event.startedAtMs ?? Date.now();
    current.status = "running";
  } else if (event.kind === "progress") {
    current.transferred = event.bytesTransferred;
    current.total = event.totalBytes;
    current.percent = event.percent;
    current.speed = event.speedBps;
    current.averageSpeed = event.averageSpeedBps;
    current.elapsedMs = event.elapsedMs;
    current.etaMs = event.etaMs;
    current.status = event.status;
  } else if (event.kind === "checksum") {
    current.checksumMatches = event.checksum.matches;
  } else {
    current.status = event.status;
    current.detail = event.detail;
    if (typeof event.elapsedMs === "number") current.elapsedMs = event.elapsedMs;
    current.completedAt = event.completedAtMs ?? Date.now();
    if (event.status === "completed") {
      current.percent = 100;
      current.transferred = current.total;
    }
  }

  if (index >= 0) {
    const next = [...previous];
    next[index] = current;
    return next;
  }
  return [...previous.slice(-49), current];
}

export default function MyRemoteServers() {
  const { t } = useTranslation("my-remote-servers");
  const { t: tCommon } = useTranslation();
  const { prompt, confirm, alert } = useDialogs();
  const [servers, setServers] = useState<ServerRecord[] | null>(null);
  const [serverError, setServerError] = useState<string | null>(null);
  const [loadingServers, setLoadingServers] = useState(true);
  const [refreshingServers, setRefreshingServers] = useState(false);
  const [pingingServers, setPingingServers] = useState(false);
  const [summary, setSummary] = useState<ServerSnapshot[] | null>(null);
  const [student, setStudent] = useState<StudentProfile | null>(null);
  const [session, setSession] = useState<SessionInfo | null>(null);
  const [pendingActivity, setPendingActivity] = useState(0);
  const [connectingServerId, setConnectingServerId] = useState<string | null>(null);
  const sessionRef = useRef<string | null>(null);
  const [system, setSystem] = useState<SystemInfo | null>(null);
  const [activeTab, setActiveTab] = useState("session");
  const [busy, setBusy] = useState(false);
  const [samples, setSamples] = useState<MetricSample[]>([]);
  const [monitoring, setMonitoring] = useState(false);
  const [monitorInterval, setMonitorInterval] = useState(1000);
  const [transfers, setTransfers] = useState<TransferItem[]>([]);
  const [onlyThisSession, setOnlyThisSession] = useState(true);

  const loadServers = useCallback(async () => {
    setRefreshingServers(true);
    try {
      const [nextServers, nextSummary, nextStudent] = await Promise.all([
        commands.listServers(),
        commands.summary().catch(() => null),
        commands.studentGet().catch(() => null),
      ]);
      setServers(nextServers);
      setSummary(nextSummary);
      if (nextStudent) setStudent(nextStudent);
      setServerError(null);
    } catch (cause) {
      setServerError(describeError(cause));
    } finally {
      setLoadingServers(false);
      setRefreshingServers(false);
    }
  }, []);

  useEffect(() => {
    if (isTauri()) void loadServers();
    else setLoadingServers(false);
  }, [loadServers]);

  useEffect(() => {
    const sessionId = session?.sessionId;
    if (!sessionId) {
      setPendingActivity(0);
      return;
    }
    void commands
      .activityPending(session.server.id)
      .then(setPendingActivity)
      .catch(() => setPendingActivity(0));
  }, [session?.sessionId, session?.server.id]);

  const stopMonitoring = useCallback(async () => {
    if (sessionRef.current) {
      try {
        await commands.monitorStop(sessionRef.current);
      } catch {
        return;
      }
    }
    setMonitoring(false);
  }, []);

  const closeSession = useCallback(async () => {
    const id = sessionRef.current;
    sessionRef.current = null;
    await stopMonitoring();
    if (id) {
      try {
        await commands.closeSession(id);
      } catch {
        return;
      }
    }
    setSession(null);
    setSystem(null);
    setSamples([]);
    setActiveTab("session");
    await loadServers();
  }, [loadServers, stopMonitoring]);

  useEffect(
    () => () => {
      const id = sessionRef.current;
      sessionRef.current = null;
      if (id) {
        void commands.monitorStop(id);
        void commands.closeSession(id);
      }
    },
    [],
  );

  const validateServerForm = (values: FormValues, editing: ServerRecord | null): string | null => {
    if (!values.name.trim()) return t("validation.name");
    if (!values.host.trim()) return t("validation.host");
    if (!values.username.trim()) return t("validation.username");
    const port = Number(values.port);
    if (!Number.isInteger(port) || port < 1 || port > 65535) return t("validation.port");
    const protocol = values.protocol.trim().toLowerCase();
    if (protocol !== "ssh" && protocol !== "winrm") return t("validation.protocol");
    if (!editing && !values.password) return t("validation.password");
    return null;
  };

  const editServer = async (server: ServerRecord | null) => {
    await prompt({
      title: t(server ? "actions.edit" : "actions.add"),
      icon: Pulse,
      fields: [
        { name: "name", label: t("fields.name"), defaultValue: server?.name ?? "" },
        { name: "host", label: t("fields.host"), defaultValue: server?.host ?? "" },
        {
          name: "port",
          label: t("fields.port"),
          type: "number",
          defaultValue: String(server?.port ?? (server?.protocol === "winrm" ? 5985 : 22)),
        },
        {
          name: "protocol",
          label: t("fields.protocol"),
          defaultValue: server?.protocol ?? "ssh",
          placeholder: "ssh | winrm",
        },
        { name: "username", label: t("fields.username"), defaultValue: server?.username ?? "" },
        {
          name: "password",
          label: t(server ? "fields.newPassword" : "fields.password"),
          type: "password",
          defaultValue: "",
        },
      ],
      confirmLabel: tCommon("dialog.confirm"),
      validate: (values) => validateServerForm(values, server),
      onSubmit: async (values) => {
        const input: ServerInput = {
          name: values.name.trim(),
          host: values.host.trim(),
          port: Number(values.port),
          username: values.username.trim(),
          protocol: values.protocol.trim().toLowerCase(),
          password: values.password || null,
        };
        try {
          await commands.saveServer(input, server?.id ?? null);
          await loadServers();
        } catch (cause) {
          return describeError(cause);
        }
      },
    });
  };

  const removeServer = async (server: ServerRecord) => {
    const choice = await confirm({
      tone: "danger",
      title: t("delete.title", { name: server.name }),
      message: t("delete.message"),
      options: [
        { id: "cancel", label: tCommon("dialog.cancel") },
        { id: "delete", label: t("actions.delete"), variant: "danger" },
      ],
    });
    if (choice !== "delete") return;
    try {
      if (sessionRef.current && session?.server.id === server.id) await closeSession();
      await commands.deleteServer(server.id);
      await loadServers();
    } catch (cause) {
      await alert({ tone: "danger", title: t("errors.title"), message: describeError(cause) });
    }
  };

  const setPassword = async (server: ServerRecord) => {
    await prompt({
      title: t("secret.title", { name: server.name }),
      fields: [{ name: "password", label: t("fields.password"), type: "password" }],
      confirmLabel: tCommon("dialog.confirm"),
      validate: (values) => (values.password ? null : t("validation.password")),
      onSubmit: async ({ password }) => {
        try {
          const stored = await commands.setSecret(server.id, password);
          await loadServers();
          if (!stored) return t("secret.notStored");
        } catch (cause) {
          return describeError(cause);
        }
      },
    });
  };

  const ensurePassword = async (server: ServerRecord) => {
    if (server.hasSecret) return true;
    const values = await prompt({
      title: t("secret.requiredTitle", { name: server.name }),
      message: t("secret.requiredMessage"),
      fields: [{ name: "password", label: t("fields.password"), type: "password" }],
      confirmLabel: t("actions.connect"),
      validate: (form) => (form.password ? null : t("validation.password")),
    });
    if (!values?.password) return false;
    const stored = await commands.setSecret(server.id, values.password);
    await loadServers();
    if (!stored) {
      await alert({ tone: "danger", title: t("secret.title", { name: server.name }), message: t("secret.notStored") });
      return false;
    }
    return true;
  };

  const acceptChangedKey = async (cause: unknown, server: ServerRecord) => {
    if (errorCode(cause) !== "host_key_changed") return false;
    const fingerprint = errorFingerprint(cause);
    if (!fingerprint) return false;
    const choice = await confirm({
      tone: "danger",
      title: t("security.changedTitle"),
      message: t("security.changedMessage", { fingerprint }),
      options: [
        { id: "cancel", label: tCommon("dialog.cancel") },
        { id: "accept", label: t("security.changedAccept"), variant: "danger" },
      ],
    });
    if (choice !== "accept") return false;
    await commands.acceptHostKey(server.host, server.port, fingerprint);
    return true;
  };

  const openSession = async (server: ServerRecord) => {
    if (!(await ensurePassword(server))) return;
    const opened = await commands.openSession(server.id);
    sessionRef.current = opened.sessionId;
    setSession(opened);
    setSystem(await commands.monitorInfo(opened.sessionId).catch(() => null));
    setSamples([]);
    setTransfers([]);
    setActiveTab("session");
    await loadServers();
  };

  const connect = async (server: ServerRecord) => {
    if (busy) return;
    setConnectingServerId(server.id);
    setBusy(true);
    try {
      try {
        await openSession(server);
      } catch (cause) {
        if (!(await acceptChangedKey(cause, server))) throw cause;
        await openSession(server);
      }
    } catch (cause) {
      await alert({ tone: "danger", title: t("errors.title"), message: describeError(cause) });
    } finally {
      setConnectingServerId(null);
      setBusy(false);
    }
  };

  const reconnect = async () => {
    if (!session || busy) return;
    const current = session;
    setBusy(true);
    try {
      try {
        const info = await commands.connect(current.sessionId);
        setSession((previous) => (previous ? { ...previous, state: "connected", connectInfo: info } : previous));
        setSystem(await commands.monitorInfo(current.sessionId).catch(() => null));
      } catch (cause) {
        if (!(await acceptChangedKey(cause, current.server))) throw cause;
        const info = await commands.connect(current.sessionId);
        setSession((previous) => (previous ? { ...previous, state: "connected", connectInfo: info } : previous));
        setSystem(await commands.monitorInfo(current.sessionId).catch(() => null));
      }
    } catch (cause) {
      await alert({ tone: "danger", title: t("errors.title"), message: describeError(cause) });
    } finally {
      setBusy(false);
    }
  };

  const disconnect = async () => {
    if (!session) return;
    setBusy(true);
    try {
      await stopMonitoring();
      await commands.disconnect(session.sessionId);
      setSession((current) => (current ? { ...current, state: "disconnected" } : current));
      await alert({ tone: "success", title: t("session.title"), message: t("session.disconnected") });
    } catch (cause) {
      await alert({ tone: "danger", title: t("errors.title"), message: describeError(cause) });
    } finally {
      setBusy(false);
    }
  };

  const makeTransferChannel = useCallback(() => {
    const channel = new Channel<TransferEvent>();
    channel.onmessage = (event) => setTransfers((previous) => upsertTransfer(previous, event));
    return channel;
  }, []);

  const startMonitoring = async () => {
    if (!session || monitoring) return;
    const channel = new Channel<MetricEvent>();
    channel.onmessage = (event) => {
      if (event.kind !== "sample") return;
      setSamples((previous) => [...previous.slice(-59), event.sample]);
    };
    try {
      await commands.monitorStart(session.sessionId, monitorInterval, channel);
      setMonitoring(true);
    } catch (cause) {
      await alert({ tone: "danger", title: t("errors.title"), message: describeError(cause) });
    }
  };

  const pingAll = async () => {
    if (pingingServers) return;
    setPingingServers(true);
    try {
      await commands.pingAll();
      await loadServers();
    } catch (cause) {
      setServerError(describeError(cause));
    } finally {
      setPingingServers(false);
    }
  };

  const editStudent = async () => {
    const current = student ?? (await commands.studentGet().catch(() => ({ name: "", group: "", identifier: "" })));
    await prompt({
      title: t("student.title"),
      icon: Pulse,
      fields: [
        { name: "name", label: t("student.name"), defaultValue: current.name },
        { name: "group", label: t("student.group"), defaultValue: current.group },
        { name: "identifier", label: t("student.identifier"), defaultValue: current.identifier },
      ],
      confirmLabel: tCommon("dialog.confirm"),
      validate: (values) => (!values.identifier.trim() ? t("validation.studentIdentifier") : null),
      onSubmit: async (values) => {
        try {
          const saved = await commands.studentSet({
            name: values.name.trim(),
            group: values.group.trim(),
            identifier: values.identifier.trim(),
          });
          setStudent(saved);
        } catch (cause) {
          return describeError(cause);
        }
      },
    });
  };

  const prepareLab = async () => {
    if (!session) return;
    try {
      const result = await commands.labPrepare(session.sessionId);
      await alert({
        tone: result.ok ? "success" : "danger",
        title: t("lab.title"),
        message: result.ok ? t("lab.prepared", { path: result.labRoot ?? "" }) : result.detail,
      });
    } catch (cause) {
      await alert({ tone: "danger", title: t("errors.title"), message: describeError(cause) });
    }
  };

  const syncActivity = async () => {
    if (!session || pendingActivity === 0) return;
    try {
      const result = await commands.activitySync(session.sessionId);
      setPendingActivity(result.pending);
      await alert({
        tone: result.pending ? "danger" : "success",
        title: t("activity.title"),
        message: t("activity.syncResult", { synced: result.synced, pending: result.pending }),
      });
    } catch (cause) {
      await alert({ tone: "danger", title: t("errors.title"), message: describeError(cause) });
    }
  };

  const acceptFingerprint = async (info: ConnectInfo) => {
    if (!session) return;
    try {
      await commands.acceptHostKey(session.server.host, session.server.port, info.fingerprint);
      setSession((current) =>
        current?.connectInfo
          ? { ...current, connectInfo: { ...current.connectInfo, newHost: false } }
          : current,
      );
      await alert({ tone: "success", title: t("security.title"), message: t("security.accepted") });
    } catch (cause) {
      await alert({ tone: "danger", title: t("errors.title"), message: describeError(cause) });
    }
  };

  if (!isTauri()) return <StateMessage kind="error" error={NOT_AVAILABLE} />;

  const activeServer = session ? servers?.find((server) => server.id === session.server.id) ?? null : null;
  const needsConnection = (content: ReactNode) =>
    session?.state === "connected" ? (
      content
    ) : (
      <StateMessage kind="empty" message={t("session.required")} />
    );

  const tabs = [
    {
      id: "session",
      label: t("session.title"),
      group: t("groups.connection"),
      requiresSession: true,
      content: session ? (
          <SessionPanel
            session={session}
            server={activeServer}
            system={system}
            busy={busy}
            onDisconnect={() => void disconnect()}
            onReconnect={() => void reconnect()}
            onFingerprint={(info) => void acceptFingerprint(info)}
            onPrepareLab={() => void prepareLab()}
            pendingActivity={pendingActivity}
            onSyncActivity={() => void syncActivity()}
          />
        ) : (
          <StateMessage kind="empty" message={t("session.required")} />
      ),
    },
    {
      id: "terminal",
      label: t("terminal.title"),
      group: t("groups.connection"),
      requiresSession: true,
      keepMounted: true,
      content: needsConnection(session && <TerminalPanel sessionId={session.sessionId} />),
    },
    {
      id: "monitor",
      label: t("monitor.title"),
      group: t("groups.diagnostics"),
      requiresSession: true,
      content: needsConnection(
        <MonitorPanel
          samples={samples}
          system={system}
          busy={monitoring}
          intervalMs={monitorInterval}
          onIntervalChange={setMonitorInterval}
          onStart={() => void startMonitoring()}
          onStop={() => void stopMonitoring()}
        />,
      ),
    },
    {
      id: "processes",
      label: t("processes.title"),
      group: t("groups.diagnostics"),
      requiresSession: true,
      content: needsConnection(session && <ProcessesPanel sessionId={session.sessionId} />),
    },
    {
      id: "network",
      label: t("network.title"),
      group: t("groups.diagnostics"),
      requiresSession: true,
      content: needsConnection(session && <NetworkPanel sessionId={session.sessionId} />),
    },
    {
      id: "history",
      label: t("history.title"),
      group: t("groups.diagnostics"),
      content: (
        <HistoryPanel
          servers={servers ?? []}
          sessionId={onlyThisSession ? session?.sessionId ?? null : null}
          onlyThisSession={onlyThisSession}
          onOnlyThisSessionChange={setOnlyThisSession}
        />
      ),
    },
    {
      id: "files",
      label: t("files.title"),
      group: t("groups.data"),
      requiresSession: true,
      content: needsConnection(session && <FilesPanel sessionId={session.sessionId} makeTransferChannel={makeTransferChannel} />),
    },
    {
      id: "transfers",
      label: t("transfers.title"),
      group: t("groups.data"),
      requiresSession: true,
      content: needsConnection(<TransfersPanel transfers={transfers} onClear={() => setTransfers([])} />),
    },
    {
      id: "backups",
      label: t("backups.title"),
      group: t("groups.data"),
      requiresSession: true,
      content: needsConnection(
        session && <BackupsPanel sessionId={session.sessionId} serverId={session.server.id} />,
      ),
    },
    {
      id: "optimizer",
      label: t("optimizer.title"),
      group: t("groups.tools"),
      requiresSession: true,
      content: needsConnection(session && <OptimizerPanel sessionId={session.sessionId} />),
    },
    {
      id: "report",
      label: t("report.titleShort"),
      group: t("groups.tools"),
      requiresSession: true,
      content: needsConnection(session && <ReportPanel sessionId={session.sessionId} />),
    },
    {
      id: "recovery",
      label: t("recovery.title"),
      group: t("groups.tools"),
      requiresSession: true,
      content: needsConnection(session && <RecoveryPanel sessionId={session.sessionId} />),
    },
  ];

  return (
    <div className="remote-servers">
      {session ? (
        <>
          <header className="remote-session__header">
            <Button icon={ArrowLeft} disabled={busy} onClick={() => void closeSession()}>
              {t("session.backToServers")}
            </Button>
            <div className="remote-session__identity">
              <div className="remote-servers__status-bar">
                <StatusPill tone={session.state === "connected" ? "success" : "neutral"}>
                  {t(session.state === "connected" ? "session.connectedTo" : "session.disconnectedFrom", {
                    name: activeServer?.name ?? session.server.name,
                  })}
                </StatusPill>
              </div>
              <span className="remote-servers__host remote-mono">
                {activeServer ? `${activeServer.username}@${activeServer.host}:${activeServer.port}` : `${session.server.username}@${session.server.host}:${session.server.port}`}
              </span>
            </div>
          </header>
          <Tabs
            tabs={tabs}
            active={activeTab}
            onChange={setActiveTab}
            label={t("title")}
            connected={session.state === "connected"}
          />
        </>
      ) : (
        <>
          <SummaryPanel
            snapshots={summary}
            refreshing={refreshingServers}
            onRefresh={() => void loadServers()}
          />
          <ServerList
            servers={servers}
            loading={loadingServers}
            error={serverError}
            refreshing={refreshingServers}
            pinging={pingingServers}
            connectingServerId={connectingServerId}
            studentLabel={student?.identifier ? `${student.name} · ${student.group} · ${student.identifier}` : t("student.notConfigured")}
            onRefresh={() => void loadServers()}
            onPingAll={() => void pingAll()}
            onStudent={() => void editStudent()}
            onAdd={() => void editServer(null)}
            onEdit={(server) => void editServer(server)}
            onConnect={(server) => void connect(server)}
            onSecret={(server) => void setPassword(server)}
            onDelete={(server) => void removeServer(server)}
          />
        </>
      )}
    </div>
  );
}
