import { useCallback, useEffect, useId, useMemo, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { Channel } from "@tauri-apps/api/core";
import { ArrowDown, ArrowUp, FolderPlus, Copy } from "@phosphor-icons/react";
import { Button } from "../../../components/Button";
import { StateMessage } from "../../../components/StateMessage";
import { Switch } from "../../../components/Switch";
import { Tree, type TreeEntry } from "../../../components/Tree";
import { useDialogs } from "../../../components/dialogs/DialogProvider";
import { commands, pickLocalFile, pickSavePath } from "../api";
import { describeError } from "../../../lib/errors";
import type { RemoteListing, TransferEvent } from "../types";

interface FilesPanelProps {
  sessionId: string;
  makeTransferChannel: () => Channel<TransferEvent>;
}

export function FilesPanel({ sessionId, makeTransferChannel }: FilesPanelProps) {
  const { t } = useTranslation("my-remote-servers");
  const { prompt, confirm } = useDialogs();
  const hiddenLabelId = useId();
  const requestId = useRef(0);
  const [home, setHome] = useState<string | null>(null);
  const [path, setPath] = useState<string | null>(null);
  const [listing, setListing] = useState<RemoteListing | null>(null);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const [selected, setSelected] = useState<string | null>(null);
  const [showHidden, setShowHidden] = useState(false);
  const [busy, setBusy] = useState(false);

  const load = useCallback(
    async (target: string) => {
      const id = ++requestId.current;
      setLoading(true);
      try {
        const result = await commands.filesList(sessionId, target);
        if (id !== requestId.current) return;
        setListing(result);
        setError(null);
      } catch (cause) {
        if (id !== requestId.current) return;
        setError(describeError(cause));
      } finally {
        if (id === requestId.current) setLoading(false);
      }
    },
    [sessionId],
  );

  useEffect(() => {
    let active = true;
    setLoading(true);
    commands
      .filesHome(sessionId)
      .then((result) => {
        if (!active) return;
        setHome(result.home);
        setPath(result.path);
        setListing(result);
        setError(null);
        setLoading(false);
      })
      .catch((cause) => {
        if (!active) return;
        setError(describeError(cause));
        setLoading(false);
      });
    return () => {
      active = false;
    };
  }, [sessionId]);

  const reload = () => (path ? load(path) : Promise.resolve());
  const navigate = (target: string) => {
    setSelected(null);
    setPath(target);
    load(target);
  };

  const entries = useMemo<TreeEntry[] | null>(
    () =>
      listing?.entries
        .filter((entry) => showHidden || !entry.hidden)
        .map((entry) => ({
          id: entry.path,
          name: entry.name,
          kind: entry.kind === "dir" ? "folder" : "file",
          size: entry.size,
          hidden: entry.hidden,
        })) ?? null,
    [listing, showHidden],
  );

  const selectedEntry = listing?.entries.find((entry) => entry.path === selected) ?? null;

  const mkdir = async () => {
    if (!path) return;
    await prompt({
      title: t("files.mkdirTitle"),
      fields: [{ name: "name", label: t("fields.name"), defaultValue: t("files.newFolder") }],
      confirmLabel: t("actions.mkdir"),
      onSubmit: async ({ name }) => {
        try {
          const created = await commands.filesMkdir(sessionId, path, name);
          await reload();
          setSelected(created);
        } catch (cause) {
          return describeError(cause);
        }
      },
    });
  };

  const copy = async () => {
    if (!path || !selectedEntry || selectedEntry.kind === "dir") return;
    const overwrite = await confirm({
      title: t("files.copyTitle", { name: selectedEntry.name }),
      message: t("files.copyMessage"),
      options: [
        { id: "cancel", label: t("actions.cancel") },
        { id: "overwrite", label: t("files.overwrite"), variant: "danger" },
        { id: "create", label: t("files.createCopy") },
      ],
    });
    if (!overwrite || overwrite === "cancel") return;
    try {
      const created = await commands.filesCopy(sessionId, selectedEntry.path, path, overwrite === "overwrite");
      await reload();
      setSelected(created);
    } catch (cause) {
      setError(describeError(cause));
    }
  };

  const upload = async () => {
    if (!path) return;
    const local = await pickLocalFile();
    if (!local) return;
    setBusy(true);
    try {
      await commands.upload(sessionId, local, path, false, makeTransferChannel());
      await reload();
    } catch (cause) {
      setError(describeError(cause));
    } finally {
      setBusy(false);
    }
  };

  const download = async () => {
    if (!selectedEntry || selectedEntry.kind === "dir") return;
    const local = await pickSavePath(selectedEntry.name);
    if (!local) return;
    setBusy(true);
    try {
      await commands.download(sessionId, selectedEntry.path, local, makeTransferChannel());
    } catch (cause) {
      setError(describeError(cause));
    } finally {
      setBusy(false);
    }
  };

  if (!home || !path) {
    return <StateMessage kind={error ? "error" : "loading"} error={error} />;
  }

  return (
    <div className="remote-panel">
      <div className="remote-panel__intro">
        <div>
          <h3>{t("files.title")}</h3>
          <p>{t("files.help")}</p>
        </div>
        <div className="remote-inline">
          <span id={hiddenLabelId} className="my-files__switch-label">
            {t("files.hidden")}
          </span>
          <Switch checked={showHidden} labelledBy={hiddenLabelId} onChange={setShowHidden} />
          <Button icon={FolderPlus} disabled={busy} onClick={mkdir}>
            {t("actions.mkdir")}
          </Button>
          <Button icon={Copy} disabled={!selectedEntry || selectedEntry.kind === "dir" || busy} onClick={copy}>
            {t("actions.copy")}
          </Button>
          <Button icon={ArrowUp} disabled={busy} onClick={upload}>
            {t("actions.upload")}
          </Button>
          <Button icon={ArrowDown} disabled={!selectedEntry || selectedEntry.kind === "dir" || busy} onClick={download}>
            {t("actions.download")}
          </Button>
        </div>
      </div>
      <Tree
        label={t("files.title")}
        home={home}
        crumbs={listing?.crumbs ?? null}
        entries={entries}
        loading={loading}
        error={error}
        emptyMessage={t("files.empty")}
        selected={selected}
        onSelect={setSelected}
        onNavigate={navigate}
      />
    </div>
  );
}
