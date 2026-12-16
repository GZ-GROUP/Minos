import { useState } from "react";
import { useTranslation } from "react-i18next";
import { ArrowDown, ArrowUp, Pause, Play, X } from "@phosphor-icons/react";
import { Button } from "../../../components/Button";
import { StateMessage } from "../../../components/StateMessage";
import { StatusPill } from "../../../components/StatusPill";
import { useDialogs } from "../../../components/dialogs/DialogProvider";
import { UsageBar } from "../../../components/UsageBar";
import i18n from "../../../i18n";
import { commands } from "../api";
import { formatBytes, formatDuration } from "../../../lib/format";
import { describeError } from "../../../lib/errors";
import type { TransferItem } from "../types";

interface TransfersPanelProps {
  transfers: TransferItem[];
  onClear: () => void;
}

function formatDurationMs(ms: number): string {
  if (!Number.isFinite(ms) || ms < 0) return "0 ms";
  if (ms < 1000) return `${Math.round(ms)} ms`;
  if (ms < 60_000) return `${(ms / 1000).toFixed(1)} s`;
  return formatDuration(Math.round(ms / 1000));
}

function formatRate(bytesPerSec: number): string {
  if (!Number.isFinite(bytesPerSec) || bytesPerSec <= 0) return "0 B/s";
  return `${formatBytes(bytesPerSec)}/s`;
}

function formatTimestamp(epochMs: number): string {
  return new Intl.DateTimeFormat(i18n.language, {
    dateStyle: "medium",
    timeStyle: "medium",
  }).format(epochMs);
}

export function TransfersPanel({ transfers, onClear }: TransfersPanelProps) {
  const { t } = useTranslation("my-remote-servers");
  const { t: tCommon } = useTranslation();
  const { confirm } = useDialogs();
  const [error, setError] = useState<string | null>(null);
  const items = [...transfers].reverse();
  const clear = async () => {
    const choice = await confirm({
      title: t("transfers.clearTitle"),
      message: t("transfers.clearMessage"),
      options: [
        { id: "cancel", label: tCommon("dialog.cancel") },
        { id: "clear", label: t("actions.clear"), variant: "danger" },
      ],
    });
    if (choice === "clear") onClear();
  };

  return (
    <div className="remote-panel">
      <div className="remote-panel__intro">
        <div>
          <h3>{t("transfers.title")}</h3>
          <p>{t("transfers.help")}</p>
        </div>
        <Button disabled={!items.length} onClick={() => void clear()}>
          {t("actions.clear")}
        </Button>
      </div>
      {error && <StateMessage kind="error" error={error} />}
      {items.length === 0 ? (
        <StateMessage kind="empty" message={t("transfers.empty")} />
      ) : (
        <div className="remote-grid">
          {items.map((transfer) => {
            const running = transfer.status === "running";
            const tone: "success" | "danger" | "warning" =
              transfer.status === "completed" || transfer.status === "paused"
                ? "success"
                : transfer.status === "error" || transfer.status === "cancelled"
                  ? "danger"
                  : "warning";
            const DirectionIcon = transfer.direction === "download" ? ArrowDown : ArrowUp;
            return (
              <section key={transfer.id} className="remote-card clay remote-transfer-card" data-status={transfer.status}>
                <div className="remote-transfer-card__head">
                  <h4>{transfer.name || t("notAvailable")}</h4>
                  <StatusPill tone="neutral">
                    <DirectionIcon size={12} aria-hidden="true" />
                    {t(`transfers.${transfer.direction}`)}
                  </StatusPill>
                </div>
                {transfer.destination && (
                  <p className="remote-fingerprint">{transfer.destination}</p>
                )}
                <div className="remote-metric__value remote-tabular">
                  <strong>{formatBytes(transfer.transferred)} / {formatBytes(transfer.total)}</strong>
                  <span>{transfer.percent}%</span>
                </div>
                <UsageBar value={transfer.percent} label={transfer.name || t("transfers.title")} />
                <div className="remote-inline">
                  <StatusPill tone={tone}>{t(`transferStatus.${transfer.status}`)}</StatusPill>
                  <span className="remote-tabular">
                    {running
                      ? formatRate(transfer.speed)
                      : t("transfers.avgSpeed", {
                          speed: formatRate(transfer.averageSpeed || transfer.speed),
                        })}
                  </span>
                  {transfer.checksumMatches !== null && (
                    <StatusPill tone={transfer.checksumMatches ? "success" : "danger"}>
                      {t(transfer.checksumMatches ? "transfers.checksumOk" : "transfers.checksumBad")}
                    </StatusPill>
                  )}
                </div>
                <div className="remote-transfer-card__meta remote-tabular">
                  {running && transfer.etaMs != null && transfer.etaMs > 0 && (
                    <span>{t("transfers.eta", { eta: formatDurationMs(transfer.etaMs) })}</span>
                  )}
                  {(transfer.completedAt != null || transfer.elapsedMs > 0) && (
                    <span>
                      {t("transfers.duration", { duration: formatDurationMs(transfer.elapsedMs) })}
                    </span>
                  )}
                  {transfer.completedAt != null && (
                    <span>
                      {t("transfers.completedAt", { time: formatTimestamp(transfer.completedAt) })}
                    </span>
                  )}
                </div>
                {transfer.detail && <p className="remote-fingerprint">{transfer.detail}</p>}
                {(running || transfer.status === "paused") && (
                  <div className="remote-inline">
                    {running && (
                      <Button
                        size="sm"
                        icon={Pause}
                        disabled={transfer.percent === 100}
                        onClick={() => {
                          void commands.pauseTransfer(transfer.id, true).catch((cause) => setError(describeError(cause)));
                        }}
                      >
                        {t("actions.pause")}
                      </Button>
                    )}
                    {transfer.status === "paused" && (
                      <Button
                        size="sm"
                        icon={Play}
                        onClick={() => {
                          void commands.pauseTransfer(transfer.id, false).catch((cause) => setError(describeError(cause)));
                        }}
                      >
                        {t("actions.resume")}
                      </Button>
                    )}
                    {running && (
                      <Button
                        size="sm"
                        variant="danger"
                        icon={X}
                        onClick={() => {
                          void commands.cancelTransfer(transfer.id).catch((cause) => setError(describeError(cause)));
                        }}
                      >
                        {t("actions.cancel")}
                      </Button>
                    )}
                  </div>
                )}
              </section>
            );
          })}
        </div>
      )}
    </div>
  );
}
