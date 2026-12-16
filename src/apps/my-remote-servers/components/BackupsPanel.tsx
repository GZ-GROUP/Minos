import { useCallback, useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { ArrowCounterClockwise, FolderPlus, Trash } from "@phosphor-icons/react";
import { Button } from "../../../components/Button";
import { CellText, DataList, type Column } from "../../../components/DataList";
import { RefreshButton } from "../../../components/RefreshButton";
import { StateMessage } from "../../../components/StateMessage";
import { useDialogs } from "../../../components/dialogs/DialogProvider";
import { commands } from "../api";
import { describeError } from "../../../lib/errors";
import { formatBytes, formatDate } from "../../../lib/format";
import type { BackupMeta } from "../types";

interface BackupsPanelProps {
  sessionId: string;
  serverId: string;
}

export function BackupsPanel({ sessionId, serverId }: BackupsPanelProps) {
  const { t } = useTranslation("my-remote-servers");
  const { t: tCommon } = useTranslation();
  const { confirm, alert } = useDialogs();
  const { prompt } = useDialogs();
  const [backups, setBackups] = useState<BackupMeta[] | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [loading, setLoading] = useState(true);
  const [refreshing, setRefreshing] = useState(false);
  const [busy, setBusy] = useState(false);

  const load = useCallback(async () => {
    setRefreshing(true);
    try {
      setBackups(await commands.backups(serverId));
      setError(null);
    } catch (cause) {
      setError(describeError(cause));
    } finally {
      setLoading(false);
      setRefreshing(false);
    }
  }, [serverId]);

  useEffect(() => {
    void load();
  }, [load]);

  const create = async () => {
    await prompt({
      title: t("backups.createTitle"),
      icon: FolderPlus,
      fields: [{ name: "path", label: t("backups.path"), placeholder: "/home/user/documents" }],
      confirmLabel: t("actions.createBackup"),
      validate: ({ path }) => (path.trim() ? null : t("validation.backupPath")),
      onSubmit: async ({ path }) => {
        setBusy(true);
        try {
          await commands.createBackup(sessionId, path.trim());
          await load();
        } catch (cause) {
          return describeError(cause);
        } finally {
          setBusy(false);
        }
      },
    });
  };

  const restore = async (backup: BackupMeta) => {
    const choice = await confirm({
      title: t("backups.restoreTitle", { name: backup.name }),
      message: t("backups.restoreMessage"),
      options: [
        { id: "cancel", label: tCommon("dialog.cancel") },
        { id: "restore", label: t("actions.restore"), variant: "primary" },
      ],
    });
    if (choice !== "restore") return;
    try {
      const result = await commands.restoreBackup(sessionId, backup.id);
      await alert({
        tone: "success",
        title: t("backups.restored"),
        message: t("backups.restoredTo", { path: result.destination }),
      });
      await load();
    } catch (cause) {
      await alert({ tone: "danger", title: t("errors.title"), message: describeError(cause) });
    }
  };

  const remove = async (backup: BackupMeta) => {
    const choice = await confirm({
      tone: "danger",
      icon: Trash,
      title: t("backups.deleteTitle", { name: backup.name }),
      message: t("backups.deleteMessage"),
      options: [
        { id: "cancel", label: tCommon("dialog.cancel") },
        { id: "delete", label: t("actions.delete"), variant: "danger" },
      ],
    });
    if (choice !== "delete") return;
    try {
      await commands.deleteBackup(backup.id);
      await load();
    } catch (cause) {
      await alert({ tone: "danger", title: t("errors.title"), message: describeError(cause) });
    }
  };

  const columns: Column<BackupMeta>[] = [
    {
      key: "name",
      header: t("fields.name"),
      sortValue: (backup) => backup.name,
      render: (backup) => (
        <CellText primary={backup.name} secondary={backup.sourcePath} mono />
      ),
    },
    {
      key: "size",
      header: t("fields.size"),
      width: "120px",
      align: "end",
      sortValue: (backup) => backup.sizeBytes ?? 0,
      render: (backup) => (backup.sizeBytes === null ? t("notAvailable") : formatBytes(backup.sizeBytes)),
    },
    {
      key: "created",
      header: t("fields.created"),
      width: "150px",
      sortValue: (backup) => backup.createdAt,
      render: (backup) => formatDate(backup.createdAt),
    },
    {
      key: "sha",
      header: t("fields.checksum"),
      render: (backup) => (
        <CellText primary={backup.sha256 ?? t("notAvailable")} mono />
      ),
    },
    {
      key: "actions",
      header: t("fields.actions"),
      width: "150px",
      align: "end",
      render: (backup) => (
        <div className="remote-inline">
          <Button
            iconOnly
            size="sm"
            icon={ArrowCounterClockwise}
            label={t("actions.restore")}
            onClick={() => restore(backup)}
          />
          <Button
            iconOnly
            size="sm"
            variant="danger"
            icon={Trash}
            label={t("actions.delete")}
            onClick={() => remove(backup)}
          />
        </div>
      ),
    },
  ];

  return (
    <div className="remote-panel">
      {loading && <StateMessage kind="loading" />}
      {!loading && (
        <DataList
          label={t("backups.title")}
          columns={columns}
          rows={backups}
          rowKey={(backup) => backup.id}
          error={error}
          emptyMessage={t("backups.empty")}
          searchText={(backup) => `${backup.name} ${backup.sourcePath} ${backup.sha256 ?? ""}`}
          minWidth={760}
          actions={
            <>
              <Button icon={FolderPlus} variant="primary" disabled={busy} onClick={() => void create()}>
                {t("actions.createBackup")}
              </Button>
              <RefreshButton onClick={() => void load()} refreshing={refreshing} />
            </>
          }
        />
      )}
    </div>
  );
}
