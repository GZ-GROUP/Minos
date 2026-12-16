import { useTranslation } from "react-i18next";
import { Pause, Play } from "@phosphor-icons/react";
import { Button } from "../../../components/Button";
import { NumericUpDown } from "../../../components/NumericUpDown";
import { StateMessage } from "../../../components/StateMessage";
import { StatusPill } from "../../../components/StatusPill";
import { UsageBar } from "../../../components/UsageBar";
import i18n from "../../../i18n";
import { formatBytes, formatPercent } from "../../../lib/format";
import type { MetricSample, SystemInfo } from "../types";
import { Sparkline } from "./Sparkline";

interface MonitorPanelProps {
  samples: MetricSample[];
  system: SystemInfo | null;
  busy: boolean;
  intervalMs: number;
  onIntervalChange: (value: number) => void;
  onStart: () => void;
  onStop: () => void;
}

function percent(used: number | null | undefined, total: number | null | undefined): number | null {
  if (used == null || !total) return null;
  return Math.min(100, (used / total) * 100);
}

export function MonitorPanel({
  samples,
  system,
  busy,
  intervalMs,
  onIntervalChange,
  onStart,
  onStop,
}: MonitorPanelProps) {
  const { t } = useTranslation("my-remote-servers");
  const last = samples.length > 0 ? samples[samples.length - 1] : undefined;
  const cpu = last?.cpuPercent ?? null;
  const ram = percent(last?.ramUsedBytes, last?.ramTotalBytes ?? system?.memoryBytes);
  const disk = percent(last?.diskUsedBytes, last?.diskTotalBytes);
  const lastSample = last
    ? new Intl.DateTimeFormat(i18n.language, { timeStyle: "medium" }).format(last.timestampMs)
    : null;

  const cards = [
    {
      key: "cpu",
      label: t("metrics.cpu"),
      value: cpu == null ? t("notAvailable") : formatPercent(cpu),
      usage: cpu,
      values: samples
        .map((sample) => sample.cpuPercent)
        .filter((value): value is number => value != null),
      detail: null as string | null,
    },
    {
      key: "ram",
      label: t("metrics.ram"),
      value: last?.ramUsedBytes == null ? t("notAvailable") : formatBytes(last.ramUsedBytes),
      usage: ram,
      values: samples
        .map((sample) => percent(sample.ramUsedBytes, sample.ramTotalBytes ?? system?.memoryBytes))
        .filter((value): value is number => value != null),
      detail: last?.ramTotalBytes == null ? null : `/ ${formatBytes(last.ramTotalBytes)}`,
    },
    {
      key: "disk",
      label: t("metrics.disk"),
      value: last?.diskUsedBytes == null ? t("notAvailable") : formatBytes(last.diskUsedBytes),
      usage: disk,
      values: samples
        .map((sample) => percent(sample.diskUsedBytes, sample.diskTotalBytes))
        .filter((value): value is number => value != null),
      detail: last?.diskTotalBytes == null ? null : `/ ${formatBytes(last.diskTotalBytes)}`,
    },
  ];

  return (
    <div className="remote-panel">
      <div className="remote-panel__intro">
        <div>
          <h3>{t("monitor.title")}</h3>
          <p>{t("monitor.help")}</p>
        </div>
        <div className="remote-inline remote-inline--form">
          <StatusPill tone={busy ? "success" : "neutral"} pulse={busy}>
            {t(busy ? "monitor.running" : "monitor.stopped")}
          </StatusPill>
          <NumericUpDown
            label={t("monitor.interval")}
            value={intervalMs}
            min={250}
            max={60000}
            step={250}
            disabled={busy}
            onChange={onIntervalChange}
          />
          {busy ? (
            <Button variant="danger" icon={Pause} onClick={onStop}>
              {t("actions.stop")}
            </Button>
          ) : (
            <Button variant="primary" icon={Play} onClick={onStart}>
              {t("actions.start")}
            </Button>
          )}
        </div>
      </div>

      {lastSample && <p className="remote-muted">{t("monitor.lastSample", { time: lastSample })}</p>}

      <div className="remote-grid">
        {cards.map((card) => (
          <section key={card.key} className="remote-card clay remote-metric">
            <h4>{card.label}</h4>
            <div className="remote-metric__value">
              <strong>{card.value}</strong>
              {card.detail && <span>{card.detail}</span>}
            </div>
            {card.usage != null && <UsageBar value={card.usage} label={card.label} />}
            <Sparkline values={card.values} label={`${card.label} ${t("monitor.history")}`} />
          </section>
        ))}
      </div>

      {samples.length === 0 && <StateMessage kind="empty" message={t("monitor.empty")} />}
    </div>
  );
}
