import { useState } from "react";
import { useTranslation } from "react-i18next";
import { Pulse } from "@phosphor-icons/react";
import { Button } from "../../../components/Button";
import { CellText, DataList, type Column } from "../../../components/DataList";
import { RefreshButton } from "../../../components/RefreshButton";
import { StatusPill } from "../../../components/StatusPill";
import { useDialogs } from "../../../components/dialogs/DialogProvider";
import { commands } from "../api";
import { describeError } from "../../../lib/errors";
import { formatBytes, formatDate, formatPercent } from "../../../lib/format";
import type { ServerSnapshot } from "../types";

interface SummaryPanelProps {
  snapshots: ServerSnapshot[] | null;
  refreshing: boolean;
  onRefresh: () => void;
}

export function SummaryPanel({ snapshots, refreshing, onRefresh }: SummaryPanelProps) {
  const { t } = useTranslation("my-remote-servers");
  const { alert } = useDialogs();
  const [busy, setBusy] = useState(false);

  const prepareAll = async () => {
    setBusy(true);
    try {
      const results = await commands.labPrepareAll();
      const failed = results.filter((result) => !result.ok);
      await alert({
        tone: failed.length ? "danger" : "success",
        title: t("summary.title"),
        message: t("summary.prepareResult", {
          ok: results.length - failed.length,
          failed: failed.length,
          detail: failed.map((result) => `${result.serverName}: ${result.detail}`).join("\n"),
        }),
      });
    } catch (cause) {
      await alert({ tone: "danger", title: t("errors.title"), message: describeError(cause) });
    } finally {
      setBusy(false);
    }
  };

  const columns: Column<ServerSnapshot>[] = [
    {
      key: "server",
      header: t("fields.server"),
      width: "minmax(140px, 1fr)",
      sortValue: (snapshot) => snapshot.serverName,
      render: (snapshot) => (
        <CellText
          primary={snapshot.serverName}
          secondary={`${snapshot.protocol.toUpperCase()} · ${snapshot.host}`}
        />
      ),
    },
    {
      key: "status",
      header: t("fields.status"),
      width: "115px",
      sortValue: (snapshot) => snapshot.status,
      render: (snapshot) => (
        <StatusPill
          tone={snapshot.status === "online" ? "success" : snapshot.status === "checking" ? "warning" : "neutral"}
          pulse={snapshot.status === "checking"}
        >
          {t(`status.${snapshot.status}`)}
        </StatusPill>
      ),
    },
    {
      key: "cpu",
      header: t("metrics.cpu"),
      width: "100px",
      align: "end",
      sortValue: (snapshot) => snapshot.cpuPercent ?? 0,
      render: (snapshot) =>
        snapshot.cpuPercent == null ? t("notAvailable") : formatPercent(snapshot.cpuPercent),
    },
    {
      key: "ram",
      header: t("metrics.ram"),
      width: "140px",
      align: "end",
      sortValue: (snapshot) => snapshot.ramUsedBytes ?? 0,
      render: (snapshot) =>
        snapshot.ramUsedBytes == null
          ? t("notAvailable")
          : `${formatBytes(snapshot.ramUsedBytes)} / ${formatBytes(snapshot.ramTotalBytes ?? 0)}`,
    },
    {
      key: "disk",
      header: t("metrics.disk"),
      width: "140px",
      align: "end",
      sortValue: (snapshot) => snapshot.diskUsedBytes ?? 0,
      render: (snapshot) =>
        snapshot.diskUsedBytes == null
          ? t("notAvailable")
          : `${formatBytes(snapshot.diskUsedBytes)} / ${formatBytes(snapshot.diskTotalBytes ?? 0)}`,
    },
    {
      key: "sampled",
      header: t("fields.date"),
      width: "160px",
      sortValue: (snapshot) => snapshot.sampledAt ?? 0,
      render: (snapshot) =>
        snapshot.sampledAt == null ? t("notAvailable") : formatDate(snapshot.sampledAt),
    },
  ];

  return (
    <DataList
      label={t("summary.title")}
      columns={columns}
      rows={snapshots}
      rowKey={(snapshot) => snapshot.serverId}
      error={null}
      emptyMessage={t("summary.empty")}
      searchText={(snapshot) => `${snapshot.serverName} ${snapshot.host} ${snapshot.protocol}`}
      defaultSort={{ key: "server", direction: "asc" }}
      minWidth={820}
      actions={
        <>
          <Button icon={Pulse} loading={busy} onClick={() => void prepareAll()}>
            {t("summary.prepareAll")}
          </Button>
          <RefreshButton onClick={onRefresh} refreshing={refreshing} />
        </>
      }
    />
  );
}
