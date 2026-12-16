import { useTranslation } from "react-i18next";
import { ArrowsClockwise, LinkBreak, Plug } from "@phosphor-icons/react";
import { Button } from "../../../components/Button";
import { StateMessage } from "../../../components/StateMessage";
import { StatusPill } from "../../../components/StatusPill";
import { formatBytes } from "../../../lib/format";
import type { ConnectInfo, ServerRecord, SessionInfo, SystemInfo } from "../types";

interface SessionPanelProps {
  session: SessionInfo;
  server: ServerRecord | null;
  system: SystemInfo | null;
  busy: boolean;
  onDisconnect: () => void;
  onReconnect: () => void;
  onFingerprint: (info: ConnectInfo) => void;
  onPrepareLab: () => void;
  pendingActivity: number;
  onSyncActivity: () => void;
}

export function SessionPanel({
  session,
  server,
  system,
  busy,
  onDisconnect,
  onReconnect,
  onFingerprint,
  onPrepareLab,
  pendingActivity,
  onSyncActivity,
}: SessionPanelProps) {
  const { t } = useTranslation("my-remote-servers");
  const info = session.connectInfo;
  const values: [string, string | number | null | undefined, boolean?][] = [
    [t("fields.server"), server?.name ?? session.server.name, false],
    [t("fields.host"), server ? `${server.host}:${server.port}` : `${session.server.host}:${session.server.port}`, true],
    [t("fields.home"), info?.home, true],
    [t("system.hostname"), system?.hostname, true],
    [t("system.os"), system?.osName, false],
    [t("system.version"), system?.osVersion, false],
    [t("system.arch"), system?.arch, true],
    [t("system.cpu"), system?.cpu, false],
    [t("system.memory"), system?.memoryBytes == null ? null : formatBytes(system.memoryBytes), false],
    [t("fields.session"), session.sessionId, true],
  ];

  return (
    <div className="remote-session-grid">
      <section className="remote-card clay">
        <div className="remote-transfer-card__head">
          <h4>{t("session.title")}</h4>
          <StatusPill tone={session.state === "connected" ? "success" : "neutral"}>
            {t(`status.${session.state}`)}
          </StatusPill>
        </div>
        <dl>
          {values.map(([label, value, mono]) => (
            <div key={label}>
              <dt>{label}</dt>
              <dd className={mono ? "remote-mono" : undefined}>
                {value === null || value === undefined || value === "" ? t("notAvailable") : value}
              </dd>
            </div>
          ))}
        </dl>
      </section>
      <section className="remote-card clay remote-card--stack">
        <div className="remote-card__section">
          <div className="remote-transfer-card__head">
            <h4>{t("security.title")}</h4>
            {info && (
              <StatusPill tone={info.newHost ? "warning" : "success"}>
                {t(info.newHost ? "security.newHost" : "security.knownHost")}
              </StatusPill>
            )}
          </div>
          {info ? (
            <>
              <p className="remote-fingerprint remote-fingerprint--box">{info.fingerprint}</p>
              {info.newHost && (
                <div>
                  <Button
                    size="sm"
                    variant="primary"
                    disabled={busy}
                    onClick={() => onFingerprint(info)}
                  >
                    {t("security.accept")}
                  </Button>
                </div>
              )}
            </>
          ) : (
            <StateMessage kind="empty" message={t("notAvailable")} />
          )}
        </div>
        <div className="remote-card__section remote-card__section--divided">
          <h4>{t("session.details")}</h4>
          <p className="remote-muted">{t("session.help")}</p>
          <div className="remote-inline">
            <StatusPill tone={pendingActivity ? "warning" : "success"}>
              {t("activity.pending", { count: pendingActivity })}
            </StatusPill>
            <Button
              icon={ArrowsClockwise}
              disabled={busy || pendingActivity === 0}
              onClick={onSyncActivity}
            >
              {t("activity.sync")}
            </Button>
            <Button icon={Plug} disabled={busy} onClick={onPrepareLab}>
              {t("lab.prepare")}
            </Button>
            <Button icon={LinkBreak} disabled={busy} onClick={onDisconnect}>
              {t("actions.disconnect")}
            </Button>
            <Button icon={Plug} disabled={busy} onClick={onReconnect}>
              {t("actions.reconnect")}
            </Button>
          </div>
        </div>
      </section>
    </div>
  );
}
