import { useCallback, useState } from "react";
import { useTranslation } from "react-i18next";
import { ArrowDown, MagnifyingGlass } from "@phosphor-icons/react";
import { Button } from "../../../components/Button";
import { CellText, DataList, type Column } from "../../../components/DataList";
import { StateMessage } from "../../../components/StateMessage";
import { StatusPill } from "../../../components/StatusPill";
import { TextField } from "../../../components/TextField";
import { commands, pickRecoveryPath } from "../api";
import { describeError } from "../../../lib/errors";
import { formatBytes, formatDate } from "../../../lib/format";
import type { RecoveryResult, RemoteEntry } from "../types";

interface RecoveryPanelProps {
  sessionId: string;
}

export function RecoveryPanel({ sessionId }: RecoveryPanelProps) {
  const { t } = useTranslation("my-remote-servers");
  const [revealedPath, setRevealedPath] = useState("");
  const [entries, setEntries] = useState<RemoteEntry[] | null>(null);
  const [result, setResult] = useState<RecoveryResult | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  const list = useCallback(async () => {
    if (!revealedPath.trim()) return;
    setBusy(true);
    try {
      setEntries(await commands.recoveryList(sessionId, revealedPath.trim()));
      setResult(null);
      setError(null);
    } catch (cause) {
      setError(describeError(cause));
    } finally {
      setBusy(false);
    }
  }, [revealedPath, sessionId]);

  const download = async (entry: RemoteEntry) => {
    const localPath = await pickRecoveryPath(entry.name);
    if (!localPath) return;
    setBusy(true);
    try {
      setResult(await commands.recoveryDownload(sessionId, entry.path, localPath));
      setError(null);
    } catch (cause) {
      setError(describeError(cause));
    } finally {
      setBusy(false);
    }
  };

  const columns: Column<RemoteEntry>[] = [
    {
      key: "name",
      header: t("fields.name"),
      sortValue: (entry) => entry.name,
      render: (entry) => <CellText primary={entry.name} secondary={entry.path} mono />,
    },
    {
      key: "size",
      header: t("fields.size"),
      width: "120px",
      align: "end",
      sortValue: (entry) => entry.size,
      render: (entry) => formatBytes(entry.size),
    },
    {
      key: "actions",
      header: t("fields.actions"),
      width: "120px",
      align: "end",
      render: (entry) => (
        <Button
          iconOnly
          size="sm"
          icon={ArrowDown}
          label={t("actions.download")}
          disabled={busy}
          onClick={() => void download(entry)}
        />
      ),
    },
  ];

  return (
    <div className="remote-panel">
      <div className="remote-panel__intro">
        <div>
          <h3>{t("recovery.title")}</h3>
          <p>{t("recovery.help")}</p>
        </div>
      </div>
      <section className="remote-card clay remote-card--stack">
        <div className="remote-inline remote-inline--form">
          <TextField
            label={t("recovery.path")}
            value={revealedPath}
            onChange={setRevealedPath}
            placeholder="C:\\EvaluacionSemestral\\..."
          />
          <Button
            variant="primary"
            icon={MagnifyingGlass}
            loading={busy}
            disabled={!revealedPath.trim()}
            onClick={() => void list()}
          >
            {t("actions.list")}
          </Button>
        </div>
        {error && <StateMessage kind="error" error={error} />}
        {result && (
          <div className="remote-inline">
            <StatusPill tone={result.checksum.matches ? "success" : "danger"}>
              {t(result.checksum.matches ? "recovery.checksumOk" : "recovery.checksumBad")}
            </StatusPill>
            <span className="remote-fingerprint">{result.localPath}</span>
            <span className="remote-muted">{formatDate(Date.now())}</span>
          </div>
        )}
      </section>
      <DataList
        label={t("recovery.files")}
        columns={columns}
        rows={entries}
        rowKey={(entry) => entry.path}
        error={error}
        emptyMessage={t("recovery.empty")}
        searchText={(entry) => `${entry.name} ${entry.path}`}
        minWidth={620}
      />
    </div>
  );
}
