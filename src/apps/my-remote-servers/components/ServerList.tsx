import { useTranslation } from "react-i18next";
import { Key, PencilSimple, Plus, Pulse, Trash } from "@phosphor-icons/react";
import { Button } from "../../../components/Button";
import { CellText, DataList, type Column } from "../../../components/DataList";
import { RefreshButton } from "../../../components/RefreshButton";
import { StatusPill } from "../../../components/StatusPill";
import { formatDate } from "../../../lib/format";
import type { ServerRecord } from "../types";

const OS_LABELS: Record<string, string> = {
  linux: "os.linux",
  macos: "os.macos",
  windows: "os.windows",
};

function osLabel(osHint: string | null): string {
  const normalized = osHint?.trim().toLowerCase() ?? "";
  return OS_LABELS[normalized] ?? "os.unknown";
}

interface ServerListProps {
  servers: ServerRecord[] | null;
  loading: boolean;
  error: string | null;
  refreshing: boolean;
  pinging: boolean;
  connectingServerId: string | null;
  studentLabel: string | null;
  onRefresh: () => void;
  onPingAll: () => void;
  onStudent: () => void;
  onAdd: () => void;
  onEdit: (server: ServerRecord) => void;
  onConnect: (server: ServerRecord) => void;
  onSecret: (server: ServerRecord) => void;
  onDelete: (server: ServerRecord) => void;
}

export function ServerList({
  servers,
  loading,
  error,
  refreshing,
  pinging,
  connectingServerId,
  studentLabel,
  onRefresh,
  onPingAll,
  onStudent,
  onAdd,
  onEdit,
  onConnect,
  onSecret,
  onDelete,
}: ServerListProps) {
  const { t } = useTranslation("my-remote-servers");

  const columns: Column<ServerRecord>[] = [
    {
      key: "name",
      header: t("fields.name"),
      width: "minmax(150px, 1.2fr)",
      sortValue: (server) => server.name,
      render: (server) => (
        <CellText
          primary={server.name}
          secondary={t(osLabel(server.osHint))}
        />
      ),
    },
    {
      key: "host",
      header: t("fields.host"),
      width: "minmax(140px, 1.1fr)",
      sortValue: (server) => server.host,
      render: (server) => <CellText primary={`${server.host}:${server.port}`} mono />,
    },
    {
      key: "username",
      header: t("fields.username"),
      width: "minmax(80px, 0.7fr)",
      sortValue: (server) => server.username,
      render: (server) => <CellText primary={server.username} mono />,
    },
    {
      key: "status",
      header: t("fields.status"),
      width: "115px",
      sortValue: (server) => server.status,
      render: (server) => (
        <StatusPill
          tone={
            server.status === "online" ? "success" : server.status === "checking" ? "warning" : "neutral"
          }
          pulse={server.status === "checking"}
        >
          {t(`status.${server.status}`)}
        </StatusPill>
      ),
    },
    {
      key: "secret",
      header: t("fields.password"),
      width: "110px",
      render: (server) => (
        <StatusPill tone={server.hasSecret ? "success" : "warning"}>
          {t(server.hasSecret ? "secret.saved" : "secret.missing")}
        </StatusPill>
      ),
    },
    {
      key: "updated",
      header: t("fields.updated"),
      width: "145px",
      sortValue: (server) => server.updatedAt,
      render: (server) => <CellText primary={formatDate(server.updatedAt)} />,
    },
    {
      key: "actions",
      header: t("fields.actions"),
      width: "210px",
      align: "end",
      render: (server) => (
        <div className="remote-inline">
          <Button
            className="remote-server__connect"
            size="sm"
            variant="primary"
            loading={connectingServerId === server.id}
            iconOnly={connectingServerId === server.id}
            label={t("actions.connect")}
            onClick={() => onConnect(server)}
          >
            {t("actions.connect")}
          </Button>
          <Button
            iconOnly
            size="sm"
            icon={Key}
            label={t("actions.password")}
            onClick={() => onSecret(server)}
          />
          <Button
            iconOnly
            size="sm"
            icon={PencilSimple}
            label={t("actions.edit")}
            onClick={() => onEdit(server)}
          />
          <Button
            iconOnly
            size="sm"
            variant="danger"
            icon={Trash}
            label={t("actions.delete")}
            onClick={() => onDelete(server)}
          />
        </div>
      ),
    },
  ];

  return (
    <DataList
      label={t("servers")}
      columns={columns}
      rows={servers}
      rowKey={(server) => server.id}
      loading={loading}
      error={error}
      emptyMessage={t("emptyServers")}
      searchText={(server) => `${server.name} ${server.host} ${server.username}`}
      defaultSort={{ key: "name", direction: "asc" }}
      minWidth={760}
      actions={
        <>
          {studentLabel && <span className="remote-muted">{studentLabel}</span>}
          <Button icon={PencilSimple} onClick={onStudent}>
            {t("student.edit")}
          </Button>
          <Button icon={Pulse} loading={pinging} disabled={refreshing} onClick={onPingAll}>
            {t("actions.pingAll")}
          </Button>
          <RefreshButton onClick={onRefresh} refreshing={refreshing} />
          <Button icon={Plus} variant="primary" onClick={onAdd}>
            {t("actions.add")}
          </Button>
        </>
      }
    />
  );
}
