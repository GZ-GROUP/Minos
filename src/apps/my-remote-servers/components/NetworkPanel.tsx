import { useCallback, useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { MagnifyingGlass } from "@phosphor-icons/react";
import { Button } from "../../../components/Button";
import { StateMessage } from "../../../components/StateMessage";
import { CellText, DataList, type Column } from "../../../components/DataList";
import { NumericUpDown } from "../../../components/NumericUpDown";
import { RefreshButton } from "../../../components/RefreshButton";
import { StatusPill } from "../../../components/StatusPill";
import { TextField } from "../../../components/TextField";
import { commands } from "../api";
import { describeError } from "../../../lib/errors";
import type { InterfaceInfo, PingResult, PortStatus } from "../types";

interface NetworkPanelProps {
  sessionId: string;
}

export function NetworkPanel({ sessionId }: NetworkPanelProps) {
  const { t } = useTranslation("my-remote-servers");
  const [host, setHost] = useState("");
  const [port, setPort] = useState(22);
  const [timeoutMs, setTimeoutMs] = useState(3000);
  const [portStatus, setPortStatus] = useState<PortStatus | null>(null);
  const [pingResult, setPingResult] = useState<PingResult | null>(null);
  const [interfaces, setInterfaces] = useState<InterfaceInfo[] | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [refreshing, setRefreshing] = useState(false);
  const [section, setSection] = useState<"interfaces" | "diagnostics">("interfaces");

  const load = useCallback(async () => {
    setRefreshing(true);
    try {
      setInterfaces(await commands.interfaces(sessionId));
      setError(null);
    } catch (cause) {
      setError(describeError(cause));
    } finally {
      setRefreshing(false);
    }
  }, [sessionId]);

  useEffect(() => {
    void load();
  }, [load]);

  const check = async () => {
    if (!host.trim()) return;
    setBusy(true);
    setError(null);
    try {
      setPortStatus(await commands.tcpCheck(sessionId, host.trim(), port, timeoutMs));
      setPingResult(await commands.pingRemote(sessionId, host.trim()));
      setError(null);
      await load();
    } catch (cause) {
      setError(describeError(cause));
    } finally {
      setBusy(false);
    }
  };

  const columns: Column<InterfaceInfo>[] = [
    {
      key: "name",
      header: t("fields.name"),
      sortValue: (item) => item.name,
      render: (item) => <CellText primary={item.name} secondary={item.mac ?? undefined} mono />,
    },
    {
      key: "ip",
      header: t("network.ip"),
      sortValue: (item) => item.ip ?? "",
      render: (item) => <CellText primary={item.ip ?? t("notAvailable")} secondary={item.maskOrPrefix ?? undefined} mono />,
    },
    {
      key: "gateway",
      header: t("network.gateway"),
      render: (item) => <CellText primary={item.gateway ?? t("notAvailable")} mono />,
    },
    {
      key: "dns",
      header: t("network.dns"),
      render: (item) => <CellText primary={item.dns.join(", ") || t("notAvailable")} mono />,
    },
  ];

  return (
    <div className="remote-panel">
      <div className="remote-subtabs" role="group" aria-label={t("network.title")}>
        {(["interfaces", "diagnostics"] as const).map((item) => (
          <button
            key={item}
            type="button"
            aria-pressed={section === item}
            className="remote-subtabs__tab"
            onClick={() => setSection(item)}
          >
            {t(`network.${item === "interfaces" ? "interfacesTab" : "diagnosticsTab"}`)}
          </button>
        ))}
      </div>
      {section === "diagnostics" && <div className="remote-card clay remote-card--stack">
        <h4>{t("network.checkTitle")}</h4>
        {error && <StateMessage kind="error" error={error} />}
        <div className="remote-inline remote-inline--form">
          <TextField label={t("fields.host")} value={host} onChange={setHost} placeholder="example.com" />
          <NumericUpDown label={t("fields.port")} value={port} min={1} max={65535} onChange={setPort} />
          <NumericUpDown label={t("network.timeout")} value={timeoutMs} min={500} max={60000} step={500} onChange={setTimeoutMs} />
          <Button variant="primary" icon={MagnifyingGlass} loading={busy} disabled={!host.trim()} onClick={check}>
            {t("actions.check")}
          </Button>
        </div>
        {(portStatus || pingResult) && (
          <div className="remote-inline">
            {portStatus && <StatusPill tone={portStatus === "accepted" ? "success" : portStatus === "rejected" ? "danger" : "neutral"}>{t(`network.port.${portStatus}`)}</StatusPill>}
            {pingResult && (
              <StatusPill tone={pingResult.status === "online" ? "success" : "danger"}>
                {t(`status.${pingResult.status}`)}
                {pingResult.rttMs !== null ? ` · ${pingResult.rttMs} ms` : ""}
              </StatusPill>
            )}
          </div>
        )}
      </div>}
      {section === "interfaces" && <DataList
        label={t("network.interfaces")}
        columns={columns}
        rows={interfaces}
        rowKey={(item) => item.name}
        error={error}
        emptyMessage={t("network.empty")}
        searchText={(item) => `${item.name} ${item.ip ?? ""} ${item.mac ?? ""}`}
        minWidth={640}
        actions={<RefreshButton onClick={() => void load()} refreshing={refreshing} />}
      />}
    </div>
  );
}
