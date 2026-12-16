import { useCallback, useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { useDialogs } from "../../../components/dialogs/DialogProvider";
import { ArrowDown, ArrowClockwise, CloudArrowUp } from "@phosphor-icons/react";
import { Button } from "../../../components/Button";
import { StateMessage } from "../../../components/StateMessage";
import { StatusPill } from "../../../components/StatusPill";
import { commands, pickSavePath } from "../api";
import { describeError } from "../../../lib/errors";
import { formatBytes, formatDate, formatPercent } from "../../../lib/format";
import type { ReportData } from "../types";

interface ReportPanelProps {
  sessionId: string;
}

function value(input: string | number | null | undefined, t: (key: string) => string): string {
  return input === null || input === undefined || input === "" ? t("notAvailable") : String(input);
}

export function ReportPanel({ sessionId }: ReportPanelProps) {
  const { t } = useTranslation("my-remote-servers");
  const { alert } = useDialogs();
  const [report, setReport] = useState<ReportData | null>(null);
  const [text, setText] = useState("");
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  const load = useCallback(async () => {
    setBusy(true);
    try {
      const [next, content] = await Promise.all([
        commands.report(sessionId),
        commands.reportText(sessionId),
      ]);
      setReport(next);
      setText(content);
      setError(null);
    } catch (cause) {
      setError(describeError(cause));
    } finally {
      setBusy(false);
    }
  }, [sessionId]);

  useEffect(() => {
    void load();
  }, [load]);

  const save = async () => {
    const path = await pickSavePath(`${report?.serverName ?? "remote"}-report.txt`);
    if (!path) return;
    try {
      await commands.saveReport(path, text);
    } catch (cause) {
      setError(describeError(cause));
    }
  };

  const saveRemote = async () => {
    try {
      const remotePath = await commands.saveReportRemote(sessionId, text);
      setError(null);
      await alert({ tone: "success", title: t("report.titleShort"), message: t("report.savedRemote", { path: remotePath }) });
    } catch (cause) {
      const message = describeError(cause);
      setError(message);
      await alert({ tone: "danger", title: t("errors.title"), message });
    }
  };

  if (!report) return <StateMessage kind={error ? "error" : "loading"} error={error} />;

  const fields: [string, string][] = [
    [t("system.hostname"), value(report.system.hostname, t)],
    [t("system.os"), value(report.system.osName, t)],
    [t("system.version"), value(report.system.osVersion, t)],
    [t("system.arch"), value(report.system.arch, t)],
    [t("system.cpu"), value(report.system.cpu, t)],
    [t("system.memory"), value(report.system.memoryBytes === null ? null : formatBytes(report.system.memoryBytes), t)],
    [t("fields.generated"), formatDate(report.generatedAt)],
  ];

  return (
    <div className="remote-panel remote-report">
      <div className="remote-panel__intro">
        <div>
          <h3>{t("report.title", { name: report.serverName })}</h3>
          <p>{t("report.help")}</p>
        </div>
        <div className="remote-inline">
          <Button icon={ArrowClockwise} loading={busy} onClick={() => void load()}>
            {t("actions.refresh")}
          </Button>
          <Button icon={CloudArrowUp} disabled={!text} onClick={() => void saveRemote()}>
            {t("actions.saveRemote")}
          </Button>
          <Button variant="primary" icon={ArrowDown} disabled={!text} onClick={save}>
            {t("actions.export")}
          </Button>
        </div>
      </div>
      {error && <StateMessage kind="error" error={error} />}
      <div className="remote-grid">
        <section className="remote-card clay">
          <h4>{t("system.title")}</h4>
          <dl>
            {fields.map(([label, content]) => (
              <div key={label}>
                <dt>{label}</dt>
                <dd>{content}</dd>
              </div>
            ))}
          </dl>
        </section>
        <section className="remote-card clay">
          <h4>{t("student.title")}</h4>
          <dl>
            <dt>{t("student.name")}</dt>
            <dd>{value(report.student.name, t)}</dd>
            <dt>{t("student.group")}</dt>
            <dd>{value(report.student.group, t)}</dd>
            <dt>{t("student.identifier")}</dt>
            <dd>{value(report.student.identifier, t)}</dd>
            <dt>{t("report.pendingSync")}</dt>
            <dd>{report.pendingActivity}</dd>
          </dl>
        </section>
        <section className="remote-card clay">
          <h4>{t("metrics.title")}</h4>
          <dl>
            <dt>{t("metrics.cpu")}</dt>
            <dd>{report.current?.cpuPercent == null ? t("notAvailable") : formatPercent(report.current.cpuPercent)}</dd>
            <dt>{t("metrics.ram")}</dt>
            <dd>{report.current?.ramUsedBytes == null ? t("notAvailable") : formatBytes(report.current.ramUsedBytes)}</dd>
            <dt>{t("metrics.disk")}</dt>
            <dd>{report.current?.diskUsedBytes == null ? t("notAvailable") : formatBytes(report.current.diskUsedBytes)}</dd>
          </dl>
        </section>
      </div>
      <section className="remote-card clay remote-report__events">
        <h4>{t("report.events")}</h4>
        <div className="remote-log">
          {report.events.slice(-8).map((event) => (
            <div key={event.id} className="remote-log__line" data-result={event.result}>
              <span>[{formatDate(event.timestamp)}] {event.kind} · {event.description}</span>
              <StatusPill tone={event.result === "ok" ? "success" : "danger"}>
                {t(event.result === "ok" ? "history.success" : "history.failed")}
              </StatusPill>
            </div>
          ))}
          {!report.events.length && <StateMessage kind="empty" message={t("history.empty")} />}
        </div>
      </section>
    </div>
  );
}
