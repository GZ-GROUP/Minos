import { useCallback, useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { StopCircle } from "@phosphor-icons/react";
import { Button } from "../../../components/Button";
import { CellText, DataList, type Column } from "../../../components/DataList";
import { RefreshButton } from "../../../components/RefreshButton";
import { StateMessage } from "../../../components/StateMessage";
import { StatusPill } from "../../../components/StatusPill";
import { useDialogs } from "../../../components/dialogs/DialogProvider";
import { commands } from "../api";
import { describeError } from "../../../lib/errors";
import { formatBytes, formatPercent } from "../../../lib/format";
import type { ProcessInfo, ServiceInfo } from "../types";

interface ProcessesPanelProps {
  sessionId: string;
}

export function ProcessesPanel({ sessionId }: ProcessesPanelProps) {
  const { t } = useTranslation("my-remote-servers");
  const { t: tCommon } = useTranslation();
  const { confirm, alert } = useDialogs();
  const [processes, setProcesses] = useState<ProcessInfo[] | null>(null);
  const [services, setServices] = useState<ServiceInfo[] | null>(null);
  const [processError, setProcessError] = useState<string | null>(null);
  const [serviceError, setServiceError] = useState<string | null>(null);
  const [loading, setLoading] = useState(true);
  const [refreshing, setRefreshing] = useState(false);
  const [section, setSection] = useState<"processes" | "services">("processes");

  const load = useCallback(async () => {
    setRefreshing(true);
    try {
      const [processResult, serviceResult] = await Promise.allSettled([
        commands.processes(sessionId),
        commands.services(sessionId),
      ]);
      if (processResult.status === "fulfilled") {
        setProcesses(processResult.value);
        setProcessError(null);
      } else {
        setProcessError(describeError(processResult.reason));
      }
      if (serviceResult.status === "fulfilled") {
        setServices(serviceResult.value);
        setServiceError(null);
      } else {
        setServiceError(describeError(serviceResult.reason));
      }
    } finally {
      setLoading(false);
      setRefreshing(false);
    }
  }, [sessionId]);

  useEffect(() => {
    void load();
  }, [load]);

  const stop = async (process: ProcessInfo) => {
    const choice = await confirm({
      tone: "danger",
      icon: StopCircle,
      title: t("processes.stopTitle", { name: process.name }),
      message: t("processes.stopMessage", { pid: process.pid }),
      options: [
        { id: "cancel", label: tCommon("dialog.cancel") },
        { id: "term", label: t("processes.terminate") },
        { id: "kill", label: t("processes.force"), variant: "danger" },
      ],
    });
    if (!choice || choice === "cancel") return;
    try {
      await commands.stopProcess(sessionId, process.pid, choice === "kill");
      await load();
    } catch (cause) {
      await alert({ tone: "danger", title: t("errors.title"), message: describeError(cause) });
    }
  };

  const serviceAction = async (service: ServiceInfo) => {
    const choice = await confirm({
      title: t("services.actionTitle", { name: service.name }),
      message: t("services.actionMessage", { state: service.state ?? t("notAvailable") }),
      options: [
        { id: "cancel", label: tCommon("dialog.cancel") },
        { id: "start", label: t("actions.start") },
        { id: "stop", label: t("actions.stop"), variant: "danger" },
        { id: "restart", label: t("actions.restart") },
      ],
    });
    if (!choice || choice === "cancel") return;
    try {
      await commands.serviceAction(sessionId, service.name, choice);
      await load();
    } catch (cause) {
      await alert({ tone: "danger", title: t("errors.title"), message: describeError(cause) });
    }
  };

  const processColumns: Column<ProcessInfo>[] = [
    {
      key: "pid",
      header: t("fields.pid"),
      width: "100px",
      sortValue: (process) => process.pid,
      render: (process) => <CellText primary={String(process.pid)} mono />,
    },
    {
      key: "name",
      header: t("fields.name"),
      sortValue: (process) => process.name,
      render: (process) => <CellText primary={process.name} />,
    },
    {
      key: "cpu",
      header: t("metrics.cpu"),
      width: "110px",
      sortValue: (process) => process.cpuPercent ?? 0,
      align: "end",
      render: (process) =>
        process.cpuPercent === null ? t("notAvailable") : formatPercent(process.cpuPercent),
    },
    {
      key: "memory",
      header: t("metrics.memory"),
      width: "120px",
      sortValue: (process) => process.memoryBytes ?? 0,
      align: "end",
      render: (process) =>
        process.memoryBytes === null ? t("notAvailable") : formatBytes(process.memoryBytes),
    },
    {
      key: "actions",
      header: t("fields.actions"),
      width: "110px",
      align: "end",
      render: (process) => (
        <Button iconOnly size="sm" variant="danger" icon={StopCircle} label={t("actions.stop")} onClick={() => stop(process)} />
      ),
    },
  ];

  const serviceColumns: Column<ServiceInfo>[] = [
    {
      key: "name",
      header: t("fields.name"),
      sortValue: (service) => service.name,
      render: (service) => <CellText primary={service.name} />,
    },
    {
      key: "state",
      header: t("fields.status"),
      width: "160px",
      sortValue: (service) => service.state ?? "",
      render: (service) => (
        <StatusPill tone={service.state?.toLowerCase().includes("run") ? "success" : "neutral"}>
          {service.state ?? t("notAvailable")}
        </StatusPill>
      ),
    },
    {
      key: "actions",
      header: t("fields.actions"),
      width: "140px",
      align: "end",
      render: (service) => (
        <Button size="sm" onClick={() => serviceAction(service)}>
          {t("actions.manage")}
        </Button>
      ),
    },
  ];

  return (
    <div className="remote-panel">
      <div className="remote-subtabs" role="group" aria-label={t("processes.title")}>
        {(["processes", "services"] as const).map((item) => (
          <button
            key={item}
            type="button"
            aria-pressed={section === item}
            className="remote-subtabs__tab"
            onClick={() => setSection(item)}
          >
            {t(`${item}.title`)}
          </button>
        ))}
      </div>
      {loading && <StateMessage kind="loading" />}
      {!loading && (
        <>
          {section === "processes" && <DataList
            label={t("processes.title")}
            columns={processColumns}
            rows={processes}
            error={processError}
            rowKey={(process) => String(process.pid)}
            emptyMessage={t("processes.empty")}
            searchText={(process) => process.name}
            minWidth={620}
            actions={<RefreshButton onClick={() => void load()} refreshing={refreshing} />}
          />}
          {section === "services" && <DataList
            label={t("services.title")}
            columns={serviceColumns}
            rows={services}
            error={serviceError}
            rowKey={(service) => service.name}
            emptyMessage={t("services.empty")}
            searchText={(service) => service.name}
            minWidth={480}
            actions={<RefreshButton onClick={() => void load()} refreshing={refreshing} />}
          />}
        </>
      )}
    </div>
  );
}
