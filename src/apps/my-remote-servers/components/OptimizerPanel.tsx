import { useState } from "react";
import { useTranslation } from "react-i18next";
import { MagnifyingGlass } from "@phosphor-icons/react";
import { Button } from "../../../components/Button";
import { StateMessage } from "../../../components/StateMessage";
import { StatusPill } from "../../../components/StatusPill";
import { useDialogs } from "../../../components/dialogs/DialogProvider";
import { commands } from "../api";
import { describeError } from "../../../lib/errors";
import { formatBytes } from "../../../lib/format";
import type { OptimizationPlan, OptimizationResult } from "../types";

interface OptimizerPanelProps {
  sessionId: string;
}

export function OptimizerPanel({ sessionId }: OptimizerPanelProps) {
  const { t } = useTranslation("my-remote-servers");
  const { t: tCommon } = useTranslation();
  const { confirm, alert } = useDialogs();
  const [plan, setPlan] = useState<OptimizationPlan | null>(null);
  const [selected, setSelected] = useState<string[]>([]);
  const [result, setResult] = useState<OptimizationResult | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  const scan = async () => {
    setBusy(true);
    try {
      const next = await commands.optimizeScan(sessionId);
      setPlan(next);
      setSelected(next.items.map((item) => item.path));
      setResult(null);
      setError(null);
    } catch (cause) {
      setError(describeError(cause));
    } finally {
      setBusy(false);
    }
  };

  const apply = async () => {
    if (!plan || !selected.length) return;
    const choice = await confirm({
      tone: "danger",
      title: t("optimizer.confirmTitle", { count: selected.length }),
      message: t("optimizer.confirmMessage", { bytes: formatBytes(plan.items.filter((item) => selected.includes(item.path)).reduce((sum, item) => sum + item.sizeBytes, 0)) }),
      options: [
        { id: "cancel", label: tCommon("dialog.cancel") },
        { id: "delete", label: t("actions.delete"), variant: "danger" },
      ],
    });
    if (choice !== "delete") return;
    setBusy(true);
    try {
      const next = await commands.optimizeApply(sessionId, plan.id, selected);
      setResult(next);
      setPlan(null);
      setSelected([]);
      if (next.failures.length) {
        await alert({
          tone: "danger",
          title: t("optimizer.partialFailure"),
          message: next.failures.join("\n"),
        });
      }
    } catch (cause) {
      setError(describeError(cause));
    } finally {
      setBusy(false);
    }
  };

  return (
    <div className="remote-panel">
      <div className="remote-panel__intro">
        <div>
          <h3>{t("optimizer.title")}</h3>
          <p>{t("optimizer.help")}</p>
        </div>
        <Button variant="primary" icon={MagnifyingGlass} loading={busy} onClick={scan}>
          {t("actions.scan")}
        </Button>
      </div>
      {error && <StateMessage kind="error" error={error} />}
      {result && (
        <StatusPill tone={result.failures.length ? "warning" : "success"}>
          {t("optimizer.result", { count: result.filesRemoved, bytes: formatBytes(result.bytesFreed) })}
        </StatusPill>
      )}
      {plan ? (
        <section className="remote-card clay remote-card--stack">
          <div className="remote-panel__intro">
            <div>
              <h4>{t("optimizer.planTitle")}</h4>
              <p className="remote-muted">{t("optimizer.planHelp", { home: plan.home })}</p>
            </div>
            <div className="remote-inline">
              <Button
                size="sm"
                onClick={() =>
                  setSelected(
                    selected.length === plan.items.length
                      ? []
                      : plan.items.map((item) => item.path),
                  )
                }
              >
                {t(selected.length === plan.items.length ? "optimizer.deselectAll" : "optimizer.selectAll")}
              </Button>
            </div>
          </div>
          <div className="remote-optimizer-list">
            {plan.items.map((item) => (
              <label key={item.path} className="remote-optimizer-item">
                <input
                  type="checkbox"
                  checked={selected.includes(item.path)}
                  onChange={(event) =>
                    setSelected((current) =>
                      event.target.checked
                        ? [...current, item.path]
                        : current.filter((path) => path !== item.path),
                    )
                  }
                />
                <span className="remote-fingerprint remote-optimizer-item__path">{item.path}</span>
                <span className="remote-tabular remote-optimizer-item__size">
                  {formatBytes(item.sizeBytes)}
                </span>
              </label>
            ))}
          </div>
          <div className="remote-panel__intro">
            <span className="remote-muted remote-tabular">
              {t("optimizer.selectedSummary", {
                count: selected.length,
                bytes: formatBytes(
                  plan.items
                    .filter((item) => selected.includes(item.path))
                    .reduce((sum, item) => sum + item.sizeBytes, 0),
                ),
              })}
            </span>
            <Button disabled={!selected.length || busy} variant="danger" onClick={apply}>
              {t("actions.deleteSelected")}
            </Button>
          </div>
        </section>
      ) : (
        <StateMessage kind="empty" message={t("optimizer.empty")} />
      )}
    </div>
  );
}
