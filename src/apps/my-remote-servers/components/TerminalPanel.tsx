import { useEffect, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { Channel } from "@tauri-apps/api/core";
import { ArrowClockwise, Trash } from "@phosphor-icons/react";
import { Terminal } from "@xterm/xterm";
import { FitAddon } from "@xterm/addon-fit";
import "@xterm/xterm/css/xterm.css";
import { Button } from "../../../components/Button";
import { StateMessage } from "../../../components/StateMessage";
import { StatusPill } from "../../../components/StatusPill";
import { commands } from "../api";
import { describeError } from "../../../lib/errors";
import type { TerminalEvent } from "../types";

interface TerminalPanelProps {
  sessionId: string;
}

function readToken(name: string, fallback: string): string {
  if (typeof document === "undefined") return fallback;
  return getComputedStyle(document.documentElement).getPropertyValue(name).trim() || fallback;
}

function terminalTheme() {
  return {
    background: readToken("--terminal-bg", "#151515"),
    foreground: readToken("--terminal-fg", "#e8e8e8"),
    cursor: readToken("--color-primary", "#dc662d"),
  };
}

export function TerminalPanel({ sessionId }: TerminalPanelProps) {
  const { t } = useTranslation("my-remote-servers");
  const hostRef = useRef<HTMLDivElement>(null);
  const terminalRef = useRef<Terminal | null>(null);
  const terminalIdRef = useRef<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [open, setOpen] = useState(false);
  const [attempt, setAttempt] = useState(0);

  useEffect(() => {
    let active = true;
    let observer: ResizeObserver | null = null;
    let rafId = 0;
    const element = hostRef.current;
    if (!element) return;

    const terminal = new Terminal({
      cursorBlink: true,
      convertEol: false,
      fontFamily: "var(--font-mono, monospace)",
      fontSize: 13,
      lineHeight: 1.25,
      scrollback: 5000,
      theme: terminalTheme(),
    });
    const fit = new FitAddon();
    terminal.loadAddon(fit);
    terminal.open(element);
    terminalRef.current = terminal;
    terminalIdRef.current = null;

    const safeFit = (): boolean => {
      if (!active || element.clientWidth < 40 || element.clientHeight < 40) return false;
      try {
        fit.fit();
        return true;
      } catch {
        return false;
      }
    };

    const themeObserver = new MutationObserver(() => {
      terminal.options.theme = terminalTheme();
    });
    themeObserver.observe(document.documentElement, { attributes: true, attributeFilter: ["data-theme"] });

    const channel = new Channel<TerminalEvent>();
    channel.onmessage = (event) => {
      if (!active) return;
      if (terminalIdRef.current !== null && event.terminalId !== terminalIdRef.current) return;
      if (event.kind === "data") {
        terminal.write(event.data);
      } else {
        terminal.write(`\r\n[process exited with ${event.code ?? "?"}]\r\n`);
        terminalIdRef.current = null;
        setOpen(false);
      }
    };

    terminal.onData((data) => {
      const id = terminalIdRef.current;
      if (id) {
        void commands.terminalWrite(id, data).catch((cause) => setError(describeError(cause)));
      }
    });

    const start = async () => {
      safeFit();
      const cols = Math.max(20, terminal.cols || 80);
      const rows = Math.max(5, terminal.rows || 24);
      try {
        const id = await commands.terminalOpen(sessionId, cols, rows, channel);
        if (!active) {
          void commands.terminalClose(id);
          return;
        }
        terminalIdRef.current = id;
        setOpen(true);
        setError(null);
        rafId = requestAnimationFrame(() => {
          if (safeFit()) {
            void commands.terminalResize(id, terminal.cols, terminal.rows);
          }
          terminal.focus();
        });
      } catch (cause) {
        if (!active) return;
        setOpen(false);
        setError(describeError(cause));
      }
    };

    observer = new ResizeObserver(() => {
      if (!safeFit()) return;
      const id = terminalIdRef.current;
      if (id) void commands.terminalResize(id, terminal.cols, terminal.rows);
    });
    observer.observe(element);
    void start();

    return () => {
      active = false;
      if (rafId) cancelAnimationFrame(rafId);
      observer?.disconnect();
      themeObserver.disconnect();
      const id = terminalIdRef.current;
      terminalIdRef.current = null;
      if (id) void commands.terminalClose(id);
      requestAnimationFrame(() => terminal.dispose());
      terminalRef.current = null;
    };
  }, [sessionId, attempt]);

  return (
    <div className="remote-panel">
      <div className="remote-panel__intro">
        <div>
          <h3>{t("terminal.title")}</h3>
          <p>{t("terminal.help")}</p>
        </div>
        <div className="remote-inline">
          <StatusPill tone={open ? "success" : "neutral"} pulse={open}>
            {t(open ? "terminal.open" : "terminal.closed")}
          </StatusPill>
          {!open && (
            <Button
              size="sm"
              variant="primary"
              icon={ArrowClockwise}
              onClick={() => {
                setError(null);
                setAttempt((value) => value + 1);
              }}
            >
              {t("terminal.reopen")}
            </Button>
          )}
          <Button
            size="sm"
            icon={Trash}
            disabled={!open}
            onClick={() => {
              terminalRef.current?.clear();
              terminalRef.current?.focus();
            }}
          >
            {t("actions.clear")}
          </Button>
        </div>
      </div>
      {error && <StateMessage kind="error" error={error} />}
      <div
        className="remote-terminal clay"
        ref={hostRef}
        role="application"
        aria-label={t("terminal.title")}
        onMouseDown={() => terminalRef.current?.focus()}
      />
      <p className="remote-terminal__hint">{t("terminal.hint")}</p>
    </div>
  );
}
