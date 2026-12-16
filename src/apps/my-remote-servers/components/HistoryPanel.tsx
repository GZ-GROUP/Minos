import { useCallback, useEffect, useMemo, useState } from "react";
import { useTranslation } from "react-i18next";
import { ArrowDown } from "@phosphor-icons/react";
import { Button } from "../../../components/Button";
import { CellText, DataList, type Column } from "../../../components/DataList";
import { RefreshButton } from "../../../components/RefreshButton";
import { StateMessage } from "../../../components/StateMessage";
import { StatusPill } from "../../../components/StatusPill";
import { TextField } from "../../../components/TextField";
import i18n from "../../../i18n";
import { commands, pickSavePath } from "../api";
import { describeError } from "../../../lib/errors";
import type { EventRecord, HistoryFilter, HistorySession, ServerRecord } from "../types";

interface HistoryPanelProps {
  servers: ServerRecord[];
  sessionId: string | null;
  onlyThisSession: boolean;
  onOnlyThisSessionChange: (value: boolean) => void;
}

function formatDateTime(epochMs: number): string {
  return new Intl.DateTimeFormat(i18n.language, {
    dateStyle: "medium",
    timeStyle: "medium",
  }).format(epochMs);
}

export function HistoryPanel({
  servers,
  sessionId,
  onlyThisSession,
  onOnlyThisSessionChange,
}: HistoryPanelProps) {
  const { t } = useTranslation("my-remote-servers");
  const [serverId, setServerId] = useState("");
  const [text, setText] = useState("");
  const [searchInput, setSearchInput] = useState("");
  const [result, setResult] = useState("");
  const [rows, setRows] = useState<HistorySession[] | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [loading, setLoading] = useState(true);
  const [refreshing, setRefreshing] = useState(false);

  useEffect(() => {
    const timeout = window.setTimeout(() => setText(searchInput), 250);
    return () => window.clearTimeout(timeout);
  }, [searchInput]);

  const filter = useMemo<HistoryFilter>(
    () => ({
      serverId: serverId || null,
      fromMs: null,
      toMs: null,
      sessionId,
      kind: null,
      result: result || null,
      text: text.trim() || null,
    }),
    [serverId, sessionId, result, text],
  );

  const load = useCallback(async () => {
    setRefreshing(true);
    try {
      setRows(await commands.history(filter));
      setError(null);
    } catch (cause) {
      setError(describeError(cause));
    } finally {
      setLoading(false);
      setRefreshing(false);
    }
  }, [filter]);

  useEffect(() => {
    void load();
  }, [load]);

  const exportTxt = async () => {
    const path = await pickSavePath("minos-remote-history.txt");
    if (!path) return;
    try {
      await commands.exportHistory(filter, path);
    } catch (cause) {
      setError(describeError(cause));
    }
  };

  const events = useMemo(
    () =>
      (rows ?? []).flatMap((item) =>
        item.events.map((event) => ({ ...event, serverName: item.session.serverName })),
      ),
    [rows],
  );

  const columns: Column<EventRecord & { serverName: string }>[] = [
    {
      key: "timestamp",
      header: t("fields.date"),
      width: "190px",
      sortValue: (event) => event.timestamp,
      render: (event) => <CellText primary={formatDateTime(event.timestamp)} mono />,
    },
    {
      key: "server",
      header: t("fields.server"),
      width: "145px",
      sortValue: (event) => event.serverName,
      render: (event) => <CellText primary={event.serverName} />,
    },
    {
      key: "kind",
      header: t("fields.kind"),
      width: "115px",
      sortValue: (event) => event.kind,
      render: (event) => <CellText primary={event.kind} />,
    },
    {
      key: "description",
      header: t("fields.description"),
      sortValue: (event) => event.description,
      render: (event) => (
        <CellText primary={event.description} secondary={event.detail ?? undefined} />
      ),
    },
    {
      key: "result",
      header: t("fields.result"),
      width: "100px",
      render: (event) => (
        <StatusPill tone={event.result === "ok" ? "success" : "danger"}>{event.result}</StatusPill>
      ),
    },
  ];

  return (
    <div className="remote-panel">
      <section className="remote-history-filters" aria-label={t("history.filters")}>
        <div className="remote-history-filters__row">
          <label className="remote-field">
            <span className="remote-field__label">{t("fields.server")}</span>
            <select
              className="remote-select"
              value={serverId}
              onChange={(event) => setServerId(event.target.value)}
            >
              <option value="">{t("history.allServers")}</option>
              {servers.map((server) => (
                <option key={server.id} value={server.id}>
                  {server.name}
                </option>
              ))}
            </select>
          </label>
          <TextField label={t("history.searchLabel")} value={searchInput} onChange={setSearchInput} placeholder={t("history.search")} />
          <label className="remote-field remote-history-filters__result">
            <span className="remote-field__label">{t("fields.result")}</span>
            <select className="remote-select" value={result} onChange={(event) => setResult(event.target.value)}>
              <option value="">{t("history.anyResult")}</option>
              <option value="ok">{t("history.success")}</option>
              <option value="error">{t("history.failed")}</option>
            </select>
          </label>
          <label className="remote-checkbox">
            <input
              type="checkbox"
              checked={onlyThisSession}
              onChange={(event) => onOnlyThisSessionChange(event.target.checked)}
            />
            <span>{t("history.onlyThisSession")}</span>
          </label>
        </div>
        <div className="remote-history-filters__actions">
          <Button icon={ArrowDown} disabled={!rows?.length} onClick={exportTxt}>{t("actions.export")}</Button>
        </div>
      </section>
      {loading && <StateMessage kind="loading" />}
      {!loading && (
        <DataList
          label={t("history.title")}
          columns={columns}
          rows={events}
          rowKey={(event) => `${event.sessionId}-${event.id}`}
          error={error}
          emptyMessage={t("history.empty")}
          minWidth={760}
          defaultSort={{ key: "timestamp", direction: "desc" }}
          actions={<RefreshButton onClick={() => void load()} refreshing={refreshing} />}
        />
      )}
    </div>
  );
}
